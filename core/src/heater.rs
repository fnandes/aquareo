use crate::config::ConfigError;
use crate::safety::{
    SwitchState, MAX_HEATER_SETPOINT_C, MIN_HEATER_SETPOINT_C, PLAUSIBLE_TEMP_RANGE_C,
};

const MAX_HYSTERESIS_C: f32 = 2.0;

/// Thermostat settings for a heater outlet.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HeaterConfig {
    /// Heater requests OFF once the temperature reaches this value (C).
    pub setpoint_c: f32,
    /// Heater requests ON below `setpoint_c - hysteresis_c`.
    pub hysteresis_c: f32,
}

impl HeaterConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !(MIN_HEATER_SETPOINT_C..=MAX_HEATER_SETPOINT_C).contains(&self.setpoint_c) {
            return Err(ConfigError("heater setpoint must be 18..=28 C"));
        }
        if !(self.hysteresis_c > 0.0 && self.hysteresis_c <= MAX_HYSTERESIS_C) {
            return Err(ConfigError("heater hysteresis must be in (0, 2] C"));
        }
        Ok(())
    }
}

/// Bang-bang heater thermostat with hysteresis.
///
/// Fail-safe: requests [`SwitchState::Off`] whenever the temperature is unknown
/// (stale, failed, non-finite, or outside the plausible `0..=50 C` water
/// range), and starts OFF. Pure logic: returns the *desired* state, which must
/// pass through [`crate::safety::ThermalSafetyGate`] before `src/main.rs`
/// writes to hardware.
#[derive(Debug)]
pub struct HeaterController {
    config: HeaterConfig,
    state: SwitchState,
}

impl HeaterController {
    pub fn new(config: HeaterConfig) -> Result<Self, ConfigError> {
        config.validate()?;
        Ok(Self {
            config,
            state: SwitchState::Off,
        })
    }

    /// Returns the desired heater state for the latest *fresh* temperature
    /// (`None` when probes are stale or failing). Non-finite values and
    /// readings outside `0..=50 C` request OFF.
    #[must_use]
    pub fn update(&mut self, temperature_c: Option<f32>) -> SwitchState {
        let HeaterConfig {
            setpoint_c,
            hysteresis_c,
        } = self.config;

        self.state =
            match temperature_c.filter(|t| t.is_finite() && PLAUSIBLE_TEMP_RANGE_C.contains(t)) {
                None => SwitchState::Off,
                Some(t) if t >= setpoint_c => SwitchState::Off,
                Some(t) if t < setpoint_c - hysteresis_c => SwitchState::On,
                Some(_) => self.state,
            };
        self.state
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

        assert_eq!(h.update(Some(24.7)), SwitchState::Off); // inside band, starts OFF
        assert_eq!(h.update(Some(24.5)), SwitchState::Off); // exact lower boundary stays OFF
        assert_eq!(h.update(Some(24.4)), SwitchState::On); // below band -> ON
        assert_eq!(h.update(Some(24.5)), SwitchState::On); // exact lower boundary stays ON
        assert_eq!(h.update(Some(24.8)), SwitchState::On); // inside band, stays ON
        assert_eq!(h.update(Some(25.0)), SwitchState::Off); // setpoint reached -> OFF
        assert_eq!(h.update(Some(24.6)), SwitchState::Off); // inside band, stays OFF
        assert_eq!(h.update(Some(24.49)), SwitchState::On); // below band again -> ON
    }

    #[test]
    fn unknown_temperature_forces_off() {
        let mut h = heater();
        assert_eq!(h.update(Some(20.0)), SwitchState::On);

        assert_eq!(h.update(None), SwitchState::Off);
        assert_eq!(h.update(Some(20.0)), SwitchState::On);
        assert_eq!(h.update(Some(f32::NAN)), SwitchState::Off);
        assert_eq!(h.update(Some(20.0)), SwitchState::On);
        assert_eq!(h.update(Some(f32::INFINITY)), SwitchState::Off);
        assert_eq!(h.update(Some(20.0)), SwitchState::On);
        assert_eq!(h.update(Some(f32::NEG_INFINITY)), SwitchState::Off);
        assert_eq!(h.update(Some(24.8)), SwitchState::Off); // back in band: stays OFF until below band
    }

    #[test]
    fn implausible_temperature_forces_off() {
        let mut h = heater();
        assert_eq!(h.update(Some(0.0)), SwitchState::On); // exact lower plausible bound -> ON

        assert_eq!(h.update(Some(-0.1)), SwitchState::Off); // below plausible range -> OFF
        assert_eq!(h.update(Some(20.0)), SwitchState::On);
        assert_eq!(h.update(Some(-40.0)), SwitchState::Off); // faulty cold probe -> OFF
        assert_eq!(h.update(Some(20.0)), SwitchState::On);
        assert_eq!(h.update(Some(50.1)), SwitchState::Off); // above plausible range -> OFF
        assert_eq!(h.update(Some(24.8)), SwitchState::Off); // back in band: stays OFF until below band
    }

    #[test]
    fn rejects_implausible_config() {
        let ok = |setpoint_c, hysteresis_c| {
            HeaterController::new(HeaterConfig {
                setpoint_c,
                hysteresis_c,
            })
            .is_ok()
        };

        assert!(ok(18.0, 0.5));
        assert!(ok(28.0, 2.0));
        assert!(!ok(17.9, 0.5));
        assert!(!ok(28.1, 0.5));
        assert!(!ok(260.0, 0.5));
        assert!(!ok(f32::NAN, 0.5));
        assert!(!ok(25.0, 0.0));
        assert!(!ok(25.0, f32::NAN));
        assert!(!ok(25.0, 5.0));
    }
}
