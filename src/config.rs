use std::time::Duration;

#[cfg(feature = "ph")]
use aquareo_core::ads1115;
use aquareo_core::ds18b20::Resolution;
use aquareo_core::temperature::ScanPolicy;

pub const NVS_NAMESPACE: &str = "aquareo";

pub const WIFI_RETRY_MIN: Duration = Duration::from_secs(2);
pub const WIFI_RETRY_MAX: Duration = Duration::from_secs(60);
pub const WIFI_CHECK_INTERVAL: Duration = Duration::from_secs(5);
pub const WIFI_TASK_STACK_SIZE: usize = 6144;

pub const MQTT_KEEP_ALIVE: Duration = Duration::from_secs(30);
pub const MQTT_QUEUE_DEPTH: usize = 16;
pub const MQTT_TASK_STACK_SIZE: usize = 6144;

pub const HTTP_TASK_STACK_SIZE: usize = 8192;

pub const CONTROL_LOOP_INTERVAL: Duration = Duration::from_secs(3);
/// Task Watchdog timeout for the control loop. Must comfortably exceed
/// `CONTROL_LOOP_INTERVAL` plus worst-case sensor conversion/bus timeouts.
pub const CONTROL_LOOP_WDT_TIMEOUT: Duration = Duration::from_secs(15);
/// Readings older than this are treated as missing by controllers, the web UI
/// and Home Assistant (`expire_after`).
pub const SENSOR_STALE_AFTER: Duration = Duration::from_secs(15);

pub const TEMPERATURE_RESOLUTION: Resolution = Resolution::Bits12;
pub const TEMPERATURE_SCAN: ScanPolicy = ScanPolicy {
    retry: Duration::from_secs(10),
    periodic: Duration::from_secs(300),
};

/// Shared I2C master bus settings (100 kHz standard mode for noise immunity
/// on aquarium cabinet cable runs).
#[cfg(feature = "ph")]
pub const I2C_FREQUENCY_HZ: u32 = 100_000;
#[cfg(feature = "ph")]
pub const I2C_TIMEOUT: Duration = Duration::from_millis(100);

#[cfg(feature = "ph")]
pub const PH_SENSOR_ID: &str = "ph";
#[cfg(feature = "ph")]
pub const PH_ADS1115_ADDRESS: ads1115::Address = ads1115::Address::Gnd;
#[cfg(feature = "ph")]
pub const PH_ADS1115_CHANNEL: ads1115::Channel = ads1115::Channel::A0;
/// +/-4.096 V range covers the DFRobot Gravity V2 0..3.0 V output cleanly
/// (0.125 mV/LSB) without clipping acidic buffers (> 2.048 V).
#[cfg(feature = "ph")]
pub const PH_ADS1115_GAIN: ads1115::Gain = ads1115::Gain::Fs4_096V;
#[cfg(feature = "ph")]
pub const PH_ADS1115_DATA_RATE: ads1115::DataRate = ads1115::DataRate::Sps128;
#[cfg(feature = "ph")]
pub const PH_SAMPLE_COUNT: usize = 9;
