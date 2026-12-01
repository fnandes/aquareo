/// Static descriptors for a sensor type, aligned with Home Assistant MQTT discovery fields.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct SensorMetadata {
    pub name: &'static str,
    pub device_class: Option<&'static str>,
    pub unit: Option<&'static str>,
}

/// Single normalized measurement produced by any sensor driver.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub sensor_id: String,
    pub value: f32,
    pub metadata: SensorMetadata,
}
