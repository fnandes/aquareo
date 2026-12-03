mod config;
mod infra;

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use anyhow::Context;
use aquareo_core::ds18b20::Ds18b20;
use aquareo_core::sensor::Reading;
use aquareo_core::state::{AppState, SensorTable};
use aquareo_core::temperature::TemperatureProbes;
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::watchdog::{TWDTConfig, TWDTDriver, WatchdogSubscription};
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use log::{debug, error, info, warn};

#[cfg(feature = "ph")]
use crate::infra::i2c::EspI2c;
use crate::infra::mqtt::MqttService;
use crate::infra::onewire::EspOneWire;
#[cfg(feature = "ph")]
use crate::infra::ph::PhRunner;
use crate::infra::storage::NvsStorage;
use crate::infra::web::WebServer;
use crate::infra::wifi::WifiManager;

/// Hardware peripherals owned by the control loop.
struct Hardware {
    onewire: EspOneWire<'static>,
    #[cfg(feature = "ph")]
    ph: Option<PhRunner>,
}

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    info!("Aquareo starting");

    let peripherals = Peripherals::take().context("taking ESP-IDF peripherals")?;
    let sysloop = EspSystemEventLoop::take().context("taking ESP-IDF system event loop")?;
    let nvs = EspDefaultNvsPartition::take().context("taking default NVS partition")?;

    let onewire = EspOneWire::new(peripherals.pins.gpio4, peripherals.rmt.channel0)
        .context("initializing 1-Wire bus on GPIO4")?;

    #[cfg(feature = "ph")]
    let ph = EspI2c::new(
        peripherals.i2c0,
        peripherals.pins.gpio8,
        peripherals.pins.gpio9,
        config::I2C_FREQUENCY_HZ,
        config::I2C_TIMEOUT,
    )
    .context("initializing I2C0 on GPIO8 (SDA) / GPIO9 (SCL)")
    .and_then(|i2c| PhRunner::start(i2c, nvs.clone()))
    .map_or_else(
        |err| {
            error!("pH sensor initialization failed: {err:#}; continuing without pH");
            None
        },
        Some,
    );

    let hardware = Hardware {
        onewire,
        #[cfg(feature = "ph")]
        ph,
    };

    // Networking is best-effort: the control loop runs no matter what happens here.
    let network = start_network(peripherals.modem, sysloop, nvs).unwrap_or_else(|err| {
        error!("Network startup failed: {err:#}; running offline");
        None
    });

    let twdt_cfg = TWDTConfig {
        duration: config::CONTROL_LOOP_WDT_TIMEOUT,
        panic_on_trigger: true,
        ..Default::default()
    };
    let mut twdt = TWDTDriver::new(peripherals.twdt, &twdt_cfg)
        .context("initializing ESP-IDF Task Watchdog Timer")?;
    let wdt = twdt
        .watch_current_task()
        .context("subscribing control loop to Task Watchdog Timer")?;

    run_control_loop(hardware, network.as_ref(), wdt)
}

/// Network-side consumers of control-loop output. Must be kept alive, since
/// dropping it stops the HTTP server.
struct Network {
    state: Arc<Mutex<AppState>>,
    mqtt: Option<Arc<MqttService>>,
    _web: WebServer,
}

/// Starts the Wi-Fi supervisor, MQTT client and web server. All of them
/// (re)connect in the background, so this returns without waiting for a link.
fn start_network(
    modem: Modem,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> anyhow::Result<Option<Network>> {
    let storage = NvsStorage::new(nvs.clone()).context("opening NVS storage")?;
    let Some(wifi_creds) = storage
        .load_wifi_credentials()
        .context("loading Wi-Fi credentials")?
    else {
        error!("No Wi-Fi config found in NVS. Provision it with ./scripts/flash.sh --config-only");
        return Ok(None);
    };

    let wifi = WifiManager::new(modem, sysloop, nvs).context("creating Wi-Fi manager")?;
    let device_id = wifi.device_id().context("reading device ID")?;
    let state = Arc::new(Mutex::new(AppState::new(device_id.clone())));

    let wifi_state = Arc::clone(&state);
    wifi.spawn_supervisor(wifi_creds, move |ip| wifi_state.lock().unwrap().ip = ip)
        .context("starting Wi-Fi supervisor")?;

    let mqtt = match storage
        .load_mqtt_config()
        .context("loading MQTT configuration")?
    {
        Some(cfg) => match MqttService::start(&cfg, device_id) {
            Ok(service) => Some(Arc::new(service)),
            Err(err) => {
                error!("Failed to start MQTT client: {err:#}");
                None
            }
        },
        None => {
            info!("MQTT not configured; skipping Home Assistant integration");
            None
        }
    };

    let web = WebServer::start(Arc::clone(&state), mqtt.as_ref().map(Arc::clone))
        .context("starting LAN web server")?;

    Ok(Some(Network {
        state,
        mqtt,
        _web: web,
    }))
}

/// Fixed-rate control loop: owns all sensors (and, later, actuators), keeps the
/// [`SensorTable`] current and pushes snapshots to the network side. It only
/// talks to the network through non-blocking calls and feeds the Task Watchdog
/// only after a complete cycle.
fn run_control_loop(
    hardware: Hardware,
    network: Option<&Network>,
    mut wdt: WatchdogSubscription<'_>,
) -> ! {
    let Hardware {
        onewire,
        #[cfg(feature = "ph")]
        mut ph,
    } = hardware;
    let mqtt = network.and_then(|n| n.mqtt.as_deref());
    let mut probes = TemperatureProbes::new(
        onewire,
        config::TEMPERATURE_RESOLUTION,
        config::TEMPERATURE_SCAN,
    );
    let mut sensors = SensorTable::new(config::SENSOR_STALE_AFTER);
    #[cfg(feature = "ph")]
    if let Some(ph) = ph.as_ref() {
        ph.register(&mut sensors, mqtt);
    }
    let mut logged_missing = false;
    let mut scan_failing = false;
    let mut conversion_failing = false;
    let mut failing_probes: Vec<String> = Vec::new();

    loop {
        let cycle_start = Instant::now();

        match probes.rescan_if_due(cycle_start) {
            Ok(found) => {
                if scan_failing {
                    info!("1-Wire bus scan recovered");
                    scan_failing = false;
                }
                for sensor in found {
                    info!(
                        "Found DS18B20: id={} addr={:016X}",
                        sensor.id(),
                        sensor.address()
                    );
                    sensors.register(sensor.id(), Ds18b20::metadata());
                    if let Some(service) = mqtt {
                        service.register_sensor(sensor.id(), Ds18b20::metadata());
                    }
                }
            }
            Err(err) => {
                if !scan_failing {
                    error!("1-Wire bus scan failed: {err}");
                    scan_failing = true;
                } else {
                    debug!("1-Wire bus scan still failing: {err}");
                }
            }
        }

        if probes.is_empty() {
            if !logged_missing {
                warn!("No DS18B20 sensors found on GPIO4 (check wiring and 4.7k pull-up); retrying...");
                logged_missing = true;
            }
        } else {
            match probes.start_conversion() {
                Ok(wait) => {
                    if conversion_failing {
                        info!("Temperature conversion recovered");
                        conversion_failing = false;
                    }
                    thread::sleep(wait);
                    let now = Instant::now();
                    let temp_meta = Ds18b20::metadata();
                    probes.read_each(|sensor_id, result| match result {
                        Ok(value) => {
                            if let Some(pos) = failing_probes.iter().position(|id| id == sensor_id)
                            {
                                failing_probes.swap_remove(pos);
                                info!("[{sensor_id}] read recovered");
                            }
                            debug!(
                                "[{sensor_id}] {:.2} {}",
                                value,
                                temp_meta.unit.unwrap_or_default()
                            );
                            sensors.record_value(sensor_id, value, temp_meta, now);
                            if let Some(service) = mqtt.filter(|s| s.is_connected()) {
                                service.publish_reading(Reading {
                                    sensor_id: sensor_id.to_owned(),
                                    value,
                                    metadata: temp_meta,
                                });
                            }
                        }
                        Err(err) => {
                            if !failing_probes.iter().any(|id| id == sensor_id) {
                                error!("[{sensor_id}] read failed: {err}");
                                failing_probes.push(sensor_id.to_owned());
                            } else {
                                debug!("[{sensor_id}] read still failing: {err}");
                            }
                        }
                    });
                }
                Err(err) => {
                    if !conversion_failing {
                        error!("Failed to start temperature conversion: {err}");
                        conversion_failing = true;
                    } else {
                        debug!("Temperature conversion still failing: {err}");
                    }
                }
            }
        }

        #[cfg(feature = "ph")]
        if let Some(ph) = ph.as_mut() {
            ph.poll(&mut sensors, mqtt);
        }

        if let Some(network) = network {
            let mut state = network.state.lock().unwrap();
            sensors.fill_statuses(Instant::now(), &mut state.sensors);
        }

        if let Err(err) = wdt.feed() {
            error!("Failed to feed Task Watchdog Timer: {err}");
        }

        thread::sleep(config::CONTROL_LOOP_INTERVAL.saturating_sub(cycle_start.elapsed()));
    }
}
