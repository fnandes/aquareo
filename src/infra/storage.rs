use anyhow::Context;
use aquareo_core::config::{
    MqttConfig, WifiCredentials, DEFAULT_HA_DISCOVERY_PREFIX, DEFAULT_MQTT_PORT, MAX_MQTT_STR_LEN,
    MAX_PASS_LEN, MAX_SSID_LEN,
};
#[cfg(feature = "ph")]
use aquareo_core::ph::{CalibrationPoint, PhCalibration};
use esp_idf_svc::nvs::{EspDefaultNvs, EspDefaultNvsPartition, EspNvs};

use crate::config::NVS_NAMESPACE;

const KEY_WIFI_SSID: &str = "wifi_ssid";
const KEY_WIFI_PASS: &str = "wifi_pass";
const KEY_MQTT_HOST: &str = "mqtt_host";
const KEY_MQTT_PORT: &str = "mqtt_port";
const KEY_MQTT_USER: &str = "mqtt_user";
const KEY_MQTT_PASS: &str = "mqtt_pass";
const KEY_MQTT_PREFIX: &str = "mqtt_prefix";
#[cfg(feature = "ph")]
const KEY_PH_P1_MPH: &str = "ph_p1_mph";
#[cfg(feature = "ph")]
const KEY_PH_P1_UV: &str = "ph_p1_uv";
#[cfg(feature = "ph")]
const KEY_PH_P2_MPH: &str = "ph_p2_mph";
#[cfg(feature = "ph")]
const KEY_PH_P2_UV: &str = "ph_p2_uv";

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

    /// Loads optional two-point pH calibration provisioned into NVS, returning
    /// `Ok(None)` when none was provisioned so callers can fall back to defaults.
    #[cfg(feature = "ph")]
    pub fn load_ph_calibration(&self) -> anyhow::Result<Option<PhCalibration>> {
        let p1_mph = self
            .nvs
            .get_u32(KEY_PH_P1_MPH)
            .context("reading ph_p1_mph from NVS")?;
        let p1_uv = self
            .nvs
            .get_u32(KEY_PH_P1_UV)
            .context("reading ph_p1_uv from NVS")?;
        let p2_mph = self
            .nvs
            .get_u32(KEY_PH_P2_MPH)
            .context("reading ph_p2_mph from NVS")?;
        let p2_uv = self
            .nvs
            .get_u32(KEY_PH_P2_UV)
            .context("reading ph_p2_uv from NVS")?;

        match (p1_mph, p1_uv, p2_mph, p2_uv) {
            (None, None, None, None) => Ok(None),
            (Some(p1_mph), Some(p1_uv), Some(p2_mph), Some(p2_uv)) => {
                let cal = PhCalibration::new(
                    CalibrationPoint {
                        ph: millis_to_f32(p1_mph).context("decoding ph_p1_mph")?,
                        voltage_mv: millis_to_f32(p1_uv).context("decoding ph_p1_uv")?,
                    },
                    CalibrationPoint {
                        ph: millis_to_f32(p2_mph).context("decoding ph_p2_mph")?,
                        voltage_mv: millis_to_f32(p2_uv).context("decoding ph_p2_uv")?,
                    },
                )
                .context("validating pH calibration from NVS")?;
                Ok(Some(cal))
            }
            _ => anyhow::bail!("incomplete pH calibration in NVS (expected all 4 keys)"),
        }
    }
}

/// Converts a milli-unit unsigned integer (e.g. millipH or microvolts -> mV)
/// into `f32` without lossy `as` casts.
#[cfg(feature = "ph")]
fn millis_to_f32(millis: u32) -> anyhow::Result<f32> {
    let whole = u16::try_from(millis / 1000).context("NVS calibration value out of range")?;
    let frac = u16::try_from(millis % 1000).expect("remainder < 1000 always fits in u16");
    Ok(f32::from(whole) + f32::from(frac) / 1000.0)
}
