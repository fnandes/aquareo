use std::time::Duration;

use serde::Serialize;

use crate::sensor::{Reading, SensorMetadata};

pub const PAYLOAD_ONLINE: &[u8] = b"online";
pub const PAYLOAD_OFFLINE: &[u8] = b"offline";

/// Pure MQTT topic layout and Home Assistant discovery payload builder.
///
/// Kept free of ESP-IDF I/O so discovery contracts and topic consistency can be
/// tested directly on the host without mocks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HaDiscovery {
    device_id: String,
    discovery_prefix: String,
    sw_version: &'static str,
    expire_after: Duration,
}

/// A single MQTT topic + JSON/text payload ready to be published.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MqttMessage {
    pub topic: String,
    pub payload: Vec<u8>,
}

#[derive(Serialize)]
struct HaDevice<'a> {
    identifiers: [&'a str; 1],
    name: &'a str,
    manufacturer: &'a str,
    model: &'a str,
    sw_version: &'a str,
}

#[derive(Serialize)]
struct HaBinarySensorConfig<'a> {
    name: &'a str,
    unique_id: &'a str,
    state_topic: &'a str,
    payload_on: &'a str,
    payload_off: &'a str,
    device_class: &'a str,
    entity_category: &'a str,
    device: HaDevice<'a>,
}

#[derive(Serialize)]
struct HaSensorConfig<'a> {
    name: &'a str,
    unique_id: &'a str,
    state_topic: &'a str,
    availability_topic: &'a str,
    state_class: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_class: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit_of_measurement: Option<&'a str>,
    /// Seconds without a state update before HA marks the entity unavailable.
    expire_after: u64,
    device: HaDevice<'a>,
}

impl HaDiscovery {
    /// `expire_after` makes Home Assistant show a sensor as unavailable when no
    /// reading was published for that long (e.g. probe unplugged or failing).
    pub fn new(
        device_id: impl Into<String>,
        discovery_prefix: impl Into<String>,
        sw_version: &'static str,
        expire_after: Duration,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            discovery_prefix: discovery_prefix.into(),
            sw_version,
            expire_after,
        }
    }

    pub fn client_id(&self) -> String {
        format!("aquareo-{}", self.device_id)
    }

    /// Retained availability/LWT topic (`"online"` on connect, `"offline"` on LWT).
    pub fn status_topic(&self) -> String {
        format!("aquareo/{}/status", self.device_id)
    }

    /// Home Assistant birth topic monitored to re-publish discovery after HA restarts.
    pub fn ha_status_topic(&self) -> String {
        format!("{}/status", self.discovery_prefix)
    }

    pub fn sensor_state_topic(&self, sensor_id: &str) -> String {
        format!("aquareo/{}/sensor/{sensor_id}/state", self.device_id)
    }

    /// Builds the discovery message for the diagnostic connectivity binary sensor.
    pub fn status_discovery(&self) -> serde_json::Result<MqttMessage> {
        let device_identifier = self.device_identifier();
        let unique_id = format!("{device_identifier}_status");
        let status_topic = self.status_topic();
        let topic = format!(
            "{}/binary_sensor/{device_identifier}/status/config",
            self.discovery_prefix
        );

        let cfg = HaBinarySensorConfig {
            name: "Status",
            unique_id: &unique_id,
            state_topic: &status_topic,
            payload_on: "online",
            payload_off: "offline",
            device_class: "connectivity",
            entity_category: "diagnostic",
            device: self.ha_device(&device_identifier),
        };

        Ok(MqttMessage {
            topic,
            payload: serde_json::to_vec(&cfg)?,
        })
    }

    /// Builds the discovery message for a measurement sensor under the same Aquareo device.
    pub fn sensor_discovery(
        &self,
        sensor_id: &str,
        metadata: SensorMetadata,
    ) -> serde_json::Result<MqttMessage> {
        let device_identifier = self.device_identifier();
        let unique_id = format!("{device_identifier}_{sensor_id}");
        let state_topic = self.sensor_state_topic(sensor_id);
        let status_topic = self.status_topic();
        let topic = format!(
            "{}/sensor/{device_identifier}/{sensor_id}/config",
            self.discovery_prefix
        );

        let cfg = HaSensorConfig {
            name: sensor_id,
            unique_id: &unique_id,
            state_topic: &state_topic,
            availability_topic: &status_topic,
            state_class: "measurement",
            device_class: metadata.device_class,
            unit_of_measurement: metadata.unit,
            expire_after: self.expire_after.as_secs(),
            device: self.ha_device(&device_identifier),
        };

        Ok(MqttMessage {
            topic,
            payload: serde_json::to_vec(&cfg)?,
        })
    }

    /// Formats a sensor reading into its MQTT state topic and decimal payload.
    pub fn reading_message(&self, reading: &Reading) -> MqttMessage {
        MqttMessage {
            topic: self.sensor_state_topic(&reading.sensor_id),
            payload: format!("{:.2}", reading.value).into_bytes(),
        }
    }

    fn device_identifier(&self) -> String {
        format!("aquareo_{}", self.device_id)
    }

    fn ha_device<'a>(&self, device_identifier: &'a str) -> HaDevice<'a> {
        HaDevice {
            identifiers: [device_identifier],
            name: "Aquareo",
            manufacturer: "Aquareo",
            model: "ESP32",
            sw_version: self.sw_version,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn discovery() -> HaDiscovery {
        HaDiscovery::new(
            "c8f09e742dd0",
            "homeassistant",
            "0.1.0",
            Duration::from_secs(15),
        )
    }

    #[test]
    fn status_discovery_matches_ha_connectivity_contract() {
        let ha = discovery();
        let msg = ha.status_discovery().unwrap();

        assert_eq!(
            msg.topic,
            "homeassistant/binary_sensor/aquareo_c8f09e742dd0/status/config"
        );

        let json: Value = serde_json::from_slice(&msg.payload).unwrap();
        assert_eq!(json["unique_id"], "aquareo_c8f09e742dd0_status");
        assert_eq!(json["state_topic"], ha.status_topic());
        assert_eq!(json["payload_on"], "online");
        assert_eq!(json["payload_off"], "offline");
        assert_eq!(json["device_class"], "connectivity");
        assert_eq!(json["entity_category"], "diagnostic");
        // Status binary_sensor must not gate itself on availability_topic,
        // otherwise LWT marks it "Unavailable" instead of "Disconnected".
        assert!(json.get("availability_topic").is_none());
        assert_eq!(json["device"]["identifiers"][0], "aquareo_c8f09e742dd0");
        assert_eq!(json["device"]["sw_version"], "0.1.0");
    }

    #[test]
    fn temperature_sensor_discovery_shares_device_and_matches_state_topic() {
        let ha = discovery();
        let meta = SensorMetadata {
            name: "temperature",
            device_class: Some("temperature"),
            unit: Some("°C"),
        };

        let discovery_msg = ha.sensor_discovery("temperature_28FF01", meta).unwrap();
        let reading_msg = ha.reading_message(&Reading {
            sensor_id: "temperature_28FF01".into(),
            value: 25.3125,
            metadata: meta,
        });

        assert_eq!(
            discovery_msg.topic,
            "homeassistant/sensor/aquareo_c8f09e742dd0/temperature_28FF01/config"
        );

        let json: Value = serde_json::from_slice(&discovery_msg.payload).unwrap();
        assert_eq!(json["state_topic"], reading_msg.topic);
        assert_eq!(json["availability_topic"], ha.status_topic());
        assert_eq!(json["state_class"], "measurement");
        assert_eq!(json["device_class"], "temperature");
        assert_eq!(json["unit_of_measurement"], "°C");
        assert_eq!(json["expire_after"], 15);
        assert_eq!(json["device"]["identifiers"][0], "aquareo_c8f09e742dd0");
        assert_eq!(reading_msg.payload, b"25.31");
    }

    #[test]
    fn sensor_without_optional_metadata_omits_null_fields() {
        let ha = discovery();
        let ph_meta = SensorMetadata {
            name: "ph",
            device_class: None,
            unit: None,
        };

        let msg = ha.sensor_discovery("ph", ph_meta).unwrap();
        let json: Value = serde_json::from_slice(&msg.payload).unwrap();

        assert!(json.get("device_class").is_none());
        assert!(json.get("unit_of_measurement").is_none());
        assert_eq!(json["state_class"], "measurement");
    }

    #[test]
    fn ph_sensor_discovery_sets_ph_device_class_without_unit() {
        let ha = discovery();
        let msg = ha.sensor_discovery("ph", crate::ph::PH_METADATA).unwrap();
        let json: Value = serde_json::from_slice(&msg.payload).unwrap();

        assert_eq!(
            msg.topic,
            "homeassistant/sensor/aquareo_c8f09e742dd0/ph/config"
        );
        assert_eq!(json["device_class"], "ph");
        assert!(json.get("unit_of_measurement").is_none());
        assert_eq!(json["state_class"], "measurement");
    }

    #[test]
    fn custom_discovery_prefix_applies_to_birth_and_config_topics() {
        let ha = HaDiscovery::new(
            "aabbccddeeff",
            "custom_ha",
            "0.2.0",
            Duration::from_secs(15),
        );

        assert_eq!(ha.ha_status_topic(), "custom_ha/status");
        assert_eq!(
            ha.status_discovery().unwrap().topic,
            "custom_ha/binary_sensor/aquareo_aabbccddeeff/status/config"
        );
    }
}
