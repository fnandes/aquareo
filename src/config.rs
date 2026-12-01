use std::time::Duration;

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
/// Readings older than this are treated as missing by controllers, the web UI
/// and Home Assistant (`expire_after`).
pub const SENSOR_STALE_AFTER: Duration = Duration::from_secs(15);

pub const TEMPERATURE_RESOLUTION: Resolution = Resolution::Bits12;
pub const TEMPERATURE_SCAN: ScanPolicy = ScanPolicy {
    retry: Duration::from_secs(10),
    periodic: Duration::from_secs(300),
};
