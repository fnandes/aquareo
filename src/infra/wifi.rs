use std::fmt::Write as _;
use std::net::Ipv4Addr;
use std::thread;

use anyhow::{anyhow, Context};
use aquareo_core::config::WifiCredentials;
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::wifi::{
    AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi, WifiDeviceId,
};
use log::{info, warn};

use crate::config;

/// ESP-IDF Wi-Fi station adapter.
pub struct WifiManager {
    wifi: BlockingWifi<EspWifi<'static>>,
}

impl WifiManager {
    pub fn new(
        modem: Modem,
        sysloop: EspSystemEventLoop,
        nvs: EspDefaultNvsPartition,
    ) -> anyhow::Result<Self> {
        let esp_wifi = EspWifi::new(modem, sysloop.clone(), Some(nvs))
            .context("initializing ESP-IDF Wi-Fi driver")?;
        let wifi =
            BlockingWifi::wrap(esp_wifi, sysloop).context("wrapping Wi-Fi in BlockingWifi")?;
        Ok(Self { wifi })
    }

    /// Returns the station MAC address formatted as 12 lowercase hex characters
    /// for stable per-board MQTT client and Home Assistant device IDs.
    pub fn device_id(&self) -> anyhow::Result<String> {
        let mac = self
            .wifi
            .wifi()
            .driver()
            .get_mac(WifiDeviceId::Sta)
            .context("reading Wi-Fi station MAC address")?;
        let mut id = String::with_capacity(mac.len() * 2);
        for byte in mac {
            write!(id, "{byte:02x}").expect("writing hex byte into String cannot fail");
        }
        Ok(id)
    }

    /// Configures station mode and spawns a supervisor thread that joins the
    /// network and re-joins it whenever the link or DHCP lease is lost, with
    /// exponential backoff. Never gives up, and never blocks the caller.
    ///
    /// `on_ip_change` is called with the new IP on connect and `None` on loss.
    pub fn spawn_supervisor(
        mut self,
        creds: WifiCredentials,
        mut on_ip_change: impl FnMut(Option<Ipv4Addr>) + Send + 'static,
    ) -> anyhow::Result<()> {
        self.configure(&creds)?;

        thread::Builder::new()
            .name("wifi".into())
            .stack_size(config::WIFI_TASK_STACK_SIZE)
            .spawn(move || {
                let mut backoff = config::WIFI_RETRY_MIN;
                let mut was_up = false;
                loop {
                    if self.wifi.is_up().unwrap_or(false) {
                        thread::sleep(config::WIFI_CHECK_INTERVAL);
                        continue;
                    }
                    if was_up {
                        warn!("Wi-Fi connection lost");
                        on_ip_change(None);
                        was_up = false;
                    }

                    info!("Connecting to Wi-Fi '{}'...", creds.ssid());
                    match self.connect() {
                        Ok(ip) => {
                            info!("Wi-Fi connected, IP: {ip}");
                            on_ip_change(Some(ip));
                            was_up = true;
                            backoff = config::WIFI_RETRY_MIN;
                        }
                        Err(err) => {
                            warn!(
                                "Wi-Fi connect failed: {err:#}; retrying in {}s",
                                backoff.as_secs()
                            );
                            // Best-effort cleanup before retrying; the station may not be associated.
                            let _ = self.wifi.disconnect();
                            thread::sleep(backoff);
                            backoff = backoff.saturating_mul(2).min(config::WIFI_RETRY_MAX);
                        }
                    }
                }
            })
            .context("spawning Wi-Fi supervisor thread")?;
        Ok(())
    }

    fn configure(&mut self, creds: &WifiCredentials) -> anyhow::Result<()> {
        let auth_method = if creds.password().is_empty() {
            AuthMethod::None
        } else {
            AuthMethod::WPA2Personal
        };

        let client_cfg = ClientConfiguration {
            ssid: creds
                .ssid()
                .try_into()
                .map_err(|_| anyhow!("SSID exceeds 32 bytes"))?,
            password: creds
                .password()
                .try_into()
                .map_err(|_| anyhow!("password exceeds 64 bytes"))?,
            auth_method,
            ..Default::default()
        };

        self.wifi
            .set_configuration(&Configuration::Client(client_cfg))
            .context("applying Wi-Fi station configuration")?;
        self.wifi.start().context("starting Wi-Fi driver")?;
        Ok(())
    }

    /// Associates with the AP and waits for a DHCP lease.
    fn connect(&mut self) -> anyhow::Result<Ipv4Addr> {
        self.wifi.connect().context("associating with Wi-Fi AP")?;
        self.wifi
            .wait_netif_up()
            .context("waiting for Wi-Fi DHCP lease")?;
        Ok(self
            .wifi
            .wifi()
            .sta_netif()
            .get_ip_info()
            .context("reading station IP info")?
            .ip)
    }
}
