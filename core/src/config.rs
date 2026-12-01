use std::fmt;

pub const DEFAULT_MQTT_PORT: u16 = 1883;
pub const DEFAULT_HA_DISCOVERY_PREFIX: &str = "homeassistant";

pub const MAX_SSID_LEN: usize = 32;
pub const MAX_PASS_LEN: usize = 64;
pub const MAX_MQTT_STR_LEN: usize = 128;

/// Validation error for user-provisioned configuration values.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ConfigError(pub &'static str);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Placeholder printed instead of secrets in `Debug` output.
const REDACTED: &str = "<redacted>";

/// Wi-Fi station credentials provisioned into non-volatile storage.
/// `Debug` redacts the password so it can never end up in logs.
#[derive(Clone, Eq, PartialEq)]
pub struct WifiCredentials {
    ssid: String,
    password: String,
}

impl fmt::Debug for WifiCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WifiCredentials")
            .field("ssid", &self.ssid)
            .field("password", &REDACTED)
            .finish()
    }
}

impl WifiCredentials {
    pub fn new(ssid: impl Into<String>, password: impl Into<String>) -> Result<Self, ConfigError> {
        let ssid = ssid.into();
        let password = password.into();
        if ssid.is_empty() || ssid.len() > MAX_SSID_LEN {
            return Err(ConfigError("SSID must be 1..=32 bytes"));
        }
        if password.len() > MAX_PASS_LEN {
            return Err(ConfigError("password must be <= 64 bytes"));
        }
        Ok(Self { ssid, password })
    }

    pub fn ssid(&self) -> &str {
        &self.ssid
    }

    pub fn password(&self) -> &str {
        &self.password
    }
}

/// MQTT broker and Home Assistant discovery settings provisioned into storage.
/// `Debug` redacts the password so it can never end up in logs.
#[derive(Clone, Eq, PartialEq)]
pub struct MqttConfig {
    host: String,
    port: u16,
    username: String,
    password: String,
    discovery_prefix: String,
}

impl fmt::Debug for MqttConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MqttConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &REDACTED)
            .field("discovery_prefix", &self.discovery_prefix)
            .finish()
    }
}

impl MqttConfig {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
        discovery_prefix: impl Into<String>,
    ) -> Result<Self, ConfigError> {
        let host = host.into();
        let username = username.into();
        let password = password.into();
        let discovery_prefix = discovery_prefix.into();
        if host.is_empty() || host.len() > MAX_MQTT_STR_LEN {
            return Err(ConfigError("MQTT host must be 1..=128 bytes"));
        }
        if port == 0 {
            return Err(ConfigError("MQTT port must be 1..=65535"));
        }
        if username.len() > MAX_MQTT_STR_LEN || password.len() > MAX_MQTT_STR_LEN {
            return Err(ConfigError("MQTT credentials must be <= 128 bytes"));
        }
        if discovery_prefix.is_empty() || discovery_prefix.len() > MAX_MQTT_STR_LEN {
            return Err(ConfigError("discovery prefix must be 1..=128 bytes"));
        }
        Ok(Self {
            host,
            port,
            username,
            password,
            discovery_prefix,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    pub fn discovery_prefix(&self) -> &str {
        &self.discovery_prefix
    }

    pub fn broker_url(&self) -> String {
        format!("mqtt://{}:{}", self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_debug_redacts_password() {
        let creds = WifiCredentials::new("tank-net", "hunter2-secret").unwrap();
        let out = format!("{creds:?}");
        assert!(out.contains("tank-net"));
        assert!(out.contains(REDACTED));
        assert!(!out.contains("hunter2-secret"));
    }

    #[test]
    fn wifi_credentials_enforces_length_bounds() {
        let max_ssid = "s".repeat(MAX_SSID_LEN);
        let max_pass = "p".repeat(MAX_PASS_LEN);
        assert!(WifiCredentials::new(max_ssid.as_str(), "").is_ok());
        assert!(WifiCredentials::new(max_ssid.as_str(), max_pass.as_str()).is_ok());

        assert!(WifiCredentials::new("", "secret").is_err());
        assert!(WifiCredentials::new("s".repeat(MAX_SSID_LEN + 1), "secret").is_err());
        assert!(WifiCredentials::new("tank-net", "p".repeat(MAX_PASS_LEN + 1)).is_err());
    }

    #[test]
    fn mqtt_debug_redacts_password() {
        let cfg = MqttConfig::new(
            "broker.local",
            DEFAULT_MQTT_PORT,
            "aquareo",
            "hunter2-secret",
            DEFAULT_HA_DISCOVERY_PREFIX,
        )
        .unwrap();
        let out = format!("{cfg:?}");
        assert!(out.contains("broker.local"));
        assert!(out.contains(REDACTED));
        assert!(!out.contains("hunter2-secret"));
    }

    #[test]
    fn mqtt_config_enforces_bounds_and_formats_broker_url() {
        let max = "a".repeat(MAX_MQTT_STR_LEN);
        let too_long = "a".repeat(MAX_MQTT_STR_LEN + 1);

        let valid = MqttConfig::new(max.as_str(), 1, "", "", max.as_str()).unwrap();
        assert_eq!(valid.broker_url(), format!("mqtt://{max}:1"));
        assert!(MqttConfig::new("broker.local", 65535, max.as_str(), max.as_str(), "ha").is_ok());

        assert!(MqttConfig::new("", 1883, "", "", "ha").is_err());
        assert!(MqttConfig::new(too_long.as_str(), 1883, "", "", "ha").is_err());
        assert!(MqttConfig::new("broker.local", 0, "", "", "ha").is_err());
        assert!(MqttConfig::new("broker.local", 1883, too_long.as_str(), "", "ha").is_err());
        assert!(MqttConfig::new("broker.local", 1883, "", too_long.as_str(), "ha").is_err());
        assert!(MqttConfig::new("broker.local", 1883, "", "", "").is_err());
        assert!(MqttConfig::new("broker.local", 1883, "", "", too_long.as_str()).is_err());
    }
}
