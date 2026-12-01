use anyhow::Context;
use aquareo_core::config::{
    MqttConfig, WifiCredentials, DEFAULT_HA_DISCOVERY_PREFIX, DEFAULT_MQTT_PORT, MAX_MQTT_STR_LEN,
    MAX_PASS_LEN, MAX_SSID_LEN,
};
use esp_idf_svc::nvs::{EspDefaultNvs, EspDefaultNvsPartition, EspNvs};

use crate::config::NVS_NAMESPACE;

const KEY_WIFI_SSID: &str = "wifi_ssid";
const KEY_WIFI_PASS: &str = "wifi_pass";
const KEY_MQTT_HOST: &str = "mqtt_host";
const KEY_MQTT_PORT: &str = "mqtt_port";
const KEY_MQTT_USER: &str = "mqtt_user";
const KEY_MQTT_PASS: &str = "mqtt_pass";
const KEY_MQTT_PREFIX: &str = "mqtt_prefix";

/// ESP-IDF Non-Volatile Storage (NVS) adapter for reading provisioned config.
pub struct NvsStorage {
    nvs: EspDefaultNvs,
}

impl NvsStorage {
    pub fn new(partition: EspDefaultNvsPartition) -> anyhow::Result<Self> {
        let nvs = EspNvs::new(partition, NVS_NAMESPACE, true)
            .with_context(|| format!("opening NVS namespace '{NVS_NAMESPACE}'"))?;
        Ok(Self { nvs })
    }

    /// Loads provisioned Wi-Fi credentials, returning `Ok(None)` if not flashed yet.
    pub fn load_wifi_credentials(&self) -> anyhow::Result<Option<WifiCredentials>> {
        let mut ssid_buf = [0u8; MAX_SSID_LEN + 1];
        let Some(ssid) = self
            .nvs
            .get_str(KEY_WIFI_SSID, &mut ssid_buf)
            .context("reading wifi_ssid from NVS")?
        else {
            return Ok(None);
        };
        if ssid.is_empty() {
            return Ok(None);
        }

        let mut pass_buf = [0u8; MAX_PASS_LEN + 1];
        let password = self
            .nvs
            .get_str(KEY_WIFI_PASS, &mut pass_buf)
            .context("reading wifi_pass from NVS")?
            .unwrap_or_default();

        let creds = WifiCredentials::new(ssid, password).context("validating Wi-Fi credentials")?;
        Ok(Some(creds))
    }

    /// Loads provisioned MQTT settings, returning `Ok(None)` if MQTT is disabled.
    pub fn load_mqtt_config(&self) -> anyhow::Result<Option<MqttConfig>> {
        let mut buf = [0u8; MAX_MQTT_STR_LEN + 1];
        let Some(host) = self
            .nvs
            .get_str(KEY_MQTT_HOST, &mut buf)
            .context("reading mqtt_host from NVS")?
        else {
            return Ok(None);
        };
        if host.is_empty() {
            return Ok(None);
        }
        let host = host.to_owned();

        let port = self
            .nvs
            .get_u16(KEY_MQTT_PORT)
            .context("reading mqtt_port from NVS")?
            .unwrap_or(DEFAULT_MQTT_PORT);

        let username = self
            .nvs
            .get_str(KEY_MQTT_USER, &mut buf)
            .context("reading mqtt_user from NVS")?
            .unwrap_or_default()
            .to_owned();
        let password = self
            .nvs
            .get_str(KEY_MQTT_PASS, &mut buf)
            .context("reading mqtt_pass from NVS")?
            .unwrap_or_default()
            .to_owned();
        let discovery_prefix = self
            .nvs
            .get_str(KEY_MQTT_PREFIX, &mut buf)
            .context("reading mqtt_prefix from NVS")?
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_HA_DISCOVERY_PREFIX)
            .to_owned();

        let cfg = MqttConfig::new(host, port, username, password, discovery_prefix)
            .context("validating MQTT config")?;
        Ok(Some(cfg))
    }
}
