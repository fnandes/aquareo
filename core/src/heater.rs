use crate::config::ConfigError;

/// Plausible aquarium setpoint range (C), to catch typos like `260` for `26.0`.
const SETPOINT_RANGE_C: std::ops::RangeInclusive<f32> = 15.0..=35.0;
const MAX_HYSTERESIS_C: f32 = 2.0;
/// Plausible aquarium water temperature range (C). Readings outside this range
/// are treated as a sensor fault so a broken probe can never drive the heater.
const PLAUSIBLE_TEMP_RANGE_C: std::ops::RangeInclusive<f32> = 0.0..=50.0;

/// Thermostat settings for a heater outlet.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HeaterConfig {
    /// Heater switches OFF once the temperature reaches this value (C).
    pub setpoint_c: f32,
    /// Heater switches back ON below `setpoint_c - hysteresis_c`.
    pub hysteresis_c: f32,
}

impl HeaterConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !SETPOINT_RANGE_C.contains(&self.setpoint_c) {
            return Err(ConfigError("heater setpoint must be 15..=35 C"));
        }
        if !(self.hysteresis_c > 0.0 && self.hysteresis_c <= MAX_HYSTERESIS_C) {
            return Err(ConfigError("heater hysteresis must be in (0, 2] C"));
        }
        Ok(())
    }
}

/// Bang-bang heater thermostat with hysteresis.
///
/// Fail-safe: the heater is OFF whenever the temperature is unknown (stale,
/// failed, non-finite, or outside the plausible `0..=50 C` water range), and
/// it starts OFF. Pure logic; the control loop applies the returned state to
/// the actual relay.
#[derive(Debug)]
pub struct HeaterController {
    config: HeaterConfig,
    on: bool,
}

impl HeaterController {
    pub fn new(config: HeaterConfig) -> Result<Self, ConfigError> {
        config.validate()?;
        Ok(Self { config, on: false })
    }

    /// Returns the desired heater state for the latest *fresh* temperature
    /// (`None` when the probe is stale or failing). Non-finite values and
    /// readings outside `0..=50 C` force the heater OFF.
    #[must_use]
    pub fn update(&mut self, temperature_c: Option<f32>) -> bool {
        let HeaterConfig {
            setpoint_c,
            hysteresis_c,
        } = self.config;

        self.on =
            match temperature_c.filter(|t| t.is_finite() && PLAUSIBLE_TEMP_RANGE_C.contains(t)) {
                None => false,
                Some(t) if t >= setpoint_c => false,
                Some(t) if t < setpoint_c - hysteresis_c => true,
                Some(_) => self.on,
            };
        self.on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heater() -> HeaterController {
        HeaterController::new(HeaterConfig {
            setpoint_c: 25.0,
            hysteresis_c: 0.5,
        })
        .unwrap()
    }

    #[test]
    fn cycles_with_hysteresis_band() {
        let mut h = heater();

        assert!(!h.update(Some(24.7))); // inside band, starts OFF
        assert!(!h.update(Some(24.5))); // exact lower boundary stays OFF
        assert!(h.update(Some(24.4))); // below band -> ON
        assert!(h.update(Some(24.5))); // exact lower boundary stays ON
        assert!(h.update(Some(24.8))); // inside band, stays ON
        assert!(!h.update(Some(25.0))); // setpoint reached -> OFF
        assert!(!h.update(Some(24.6))); // inside band, stays OFF
        assert!(h.update(Some(24.49))); // below band again -> ON
    }

    #[test]
    fn unknown_temperature_forces_off() {
        let mut h = heater();
        assert!(h.update(Some(20.0)));

        assert!(!h.update(None));
        assert!(h.update(Some(20.0)));
        assert!(!h.update(Some(f32::NAN)));
        assert!(h.update(Some(20.0)));
        assert!(!h.update(Some(f32::INFINITY)));
        assert!(h.update(Some(20.0)));
        assert!(!h.update(Some(f32::NEG_INFINITY)));
        assert!(!h.update(Some(24.8))); // back in band: stays OFF until below band
    }

    #[test]
    fn implausible_temperature_forces_off() {
        let mut h = heater();
        assert!(h.update(Some(0.0))); // exact lower plausible bound -> ON

        assert!(!h.update(Some(-0.1))); // below plausible range -> OFF
        assert!(h.update(Some(20.0)));
        assert!(!h.update(Some(-40.0))); // faulty cold probe -> OFF
        assert!(h.update(Some(20.0)));
        assert!(!h.update(Some(50.1))); // above plausible range -> OFF
        assert!(!h.update(Some(24.8))); // back in band: stays OFF until below band
    }

    #[test]
    fn rejects_implausible_config() {
        let bad = |setpoint_c, hysteresis_c| {
            HeaterController::new(HeaterConfig {
                setpoint_c,
                hysteresis_c,
            })
            .is_err()
        };

        assert!(bad(260.0, 0.5));
        assert!(bad(f32::NAN, 0.5));
        assert!(bad(25.0, 0.0));
        assert!(bad(25.0, f32::NAN));
        assert!(bad(25.0, 5.0));
    }
}
