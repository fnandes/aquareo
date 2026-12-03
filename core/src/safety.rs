use std::fmt;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use crate::config::ConfigError;

/// Plausible aquarium water temperature range (C). Readings outside this range
/// are treated as a sensor fault so a broken probe can never drive an actuator.
pub const PLAUSIBLE_TEMP_RANGE_C: RangeInclusive<f32> = 0.0..=50.0;

/// Hard reef setpoint bounds (C). Runtime config may only narrow this range.
pub const MIN_HEATER_SETPOINT_C: f32 = 18.0;
pub const MAX_HEATER_SETPOINT_C: f32 = 28.0;

/// Hard upper temperature limit (C): above or at this value, heating is always
/// forced OFF, cooling may be forced ON, and an over-temp fault latches.
pub const HARD_OVER_TEMP_CUTOFF_C: f32 = 29.0;

/// Hard maximum allowed spread (C) between independent valid temperature probes.
pub const HARD_MAX_PROBE_DISAGREEMENT_C: f32 = 1.5;

/// Hard minimum heater ON/OFF dwell times to prevent relay chatter.
pub const HARD_MIN_HEATER_ON_TIME: Duration = Duration::from_secs(30);
pub const HARD_MIN_HEATER_OFF_TIME: Duration = Duration::from_secs(30);

/// Hard maximum continuous heater ON duration before latching a runaway fault.
pub const HARD_MAX_HEATER_ON_TIME: Duration = Duration::from_secs(4 * 60 * 60);

/// Hard minimum cooling OFF time to protect chiller compressors from short-cycling.
pub const HARD_MIN_COOLING_OFF_TIME: Duration = Duration::from_secs(5 * 60);

/// Binary command/state for a switched actuator (heater, chiller, fan).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum SwitchState {
    #[default]
    Off,
    On,
}

impl SwitchState {
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }
}

/// Desired thermal actuator states requested by pure controllers.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct ThermalRequest {
    pub heater: SwitchState,
    pub cooling: SwitchState,
}

/// Permitted thermal actuator states emitted by [`ThermalSafetyGate`].
/// `src/main.rs` must only write this output to hardware relays.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct ThermalOutput {
    pub heater: SwitchState,
    pub cooling: SwitchState,
}

/// Critical thermal faults latched by [`ThermalSafetyGate`] until human acknowledgment.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ThermalFault {
    /// Zero valid fresh temperature probes available.
    SensorLoss,
    /// Two or more probes are installed, but fewer than two are currently valid.
    RedundantProbeLoss { valid: usize, registered: usize },
    /// Valid probes disagree by more than the configured tolerance.
    ProbeDisagreement { min_c: f32, max_c: f32 },
    /// Highest valid probe reached or exceeded the over-temperature cutoff.
    OverTemp { temperature_c: f32 },
    /// Heater ran continuously for the maximum permitted duration.
    HeaterMaxOnExceeded { elapsed_ms: u64 },
}

impl fmt::Display for ThermalFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SensorLoss => f.write_str("no valid temperature probes available"),
            Self::RedundantProbeLoss { valid, registered } => write!(
                f,
                "redundant temperature probe loss ({valid}/{registered} valid)"
            ),
            Self::ProbeDisagreement { min_c, max_c } => write!(
                f,
                "temperature probe disagreement (min={min_c:.2} C, max={max_c:.2} C)"
            ),
            Self::OverTemp { temperature_c } => {
                write!(
                    f,
                    "over-temperature cutoff triggered ({temperature_c:.2} C)"
                )
            }
            Self::HeaterMaxOnExceeded { elapsed_ms } => {
                write!(f, "heater max-on runtime exceeded ({elapsed_ms} ms)")
            }
        }
    }
}

/// Fixed-size zero-allocation set of latched thermal faults.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct LatchedThermalFaults {
    pub sensor_loss: bool,
    pub redundant_probe_loss: Option<(usize, usize)>,
    pub probe_disagreement: Option<(f32, f32)>,
    pub over_temp_c: Option<f32>,
    pub heater_max_on_ms: Option<u64>,
}

impl LatchedThermalFaults {
    pub const fn is_empty(&self) -> bool {
        !self.sensor_loss
            && self.redundant_probe_loss.is_none()
            && self.probe_disagreement.is_none()
            && self.over_temp_c.is_none()
            && self.heater_max_on_ms.is_none()
    }

    /// Calls `visitor` for each currently latched fault without allocating.
    pub fn for_each(&self, mut visitor: impl FnMut(ThermalFault)) {
        if self.sensor_loss {
            visitor(ThermalFault::SensorLoss);
        }
        if let Some((valid, registered)) = self.redundant_probe_loss {
            visitor(ThermalFault::RedundantProbeLoss { valid, registered });
        }
        if let Some((min_c, max_c)) = self.probe_disagreement {
            visitor(ThermalFault::ProbeDisagreement { min_c, max_c });
        }
        if let Some(temperature_c) = self.over_temp_c {
            visitor(ThermalFault::OverTemp { temperature_c });
        }
        if let Some(elapsed_ms) = self.heater_max_on_ms {
            visitor(ThermalFault::HeaterMaxOnExceeded { elapsed_ms });
        }
    }
}

/// Runtime safety limits for [`ThermalSafetyGate`].
///
/// Every parameter may only narrow the compile-time reef hard limits, never
/// widen them, and is validated on construction.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThermalSafetyConfig {
    over_temp_cutoff_c: f32,
    max_probe_disagreement_c: f32,
    heater_min_on: Duration,
    heater_min_off: Duration,
    heater_max_on: Duration,
    cooling_min_off: Duration,
}

impl ThermalSafetyConfig {
    pub const fn reef_default() -> Self {
        Self {
            over_temp_cutoff_c: HARD_OVER_TEMP_CUTOFF_C,
            max_probe_disagreement_c: HARD_MAX_PROBE_DISAGREEMENT_C,
            heater_min_on: HARD_MIN_HEATER_ON_TIME,
            heater_min_off: HARD_MIN_HEATER_OFF_TIME,
            heater_max_on: HARD_MAX_HEATER_ON_TIME,
            cooling_min_off: HARD_MIN_COOLING_OFF_TIME,
        }
    }

    pub fn new(
        over_temp_cutoff_c: f32,
        max_probe_disagreement_c: f32,
        heater_min_on: Duration,
        heater_min_off: Duration,
        heater_max_on: Duration,
        cooling_min_off: Duration,
    ) -> Result<Self, ConfigError> {
        if !over_temp_cutoff_c.is_finite()
            || !(MIN_HEATER_SETPOINT_C..=HARD_OVER_TEMP_CUTOFF_C).contains(&over_temp_cutoff_c)
        {
            return Err(ConfigError(
                "over-temp cutoff must be within 18.0..=29.0 C hard limit",
            ));
        }
        if !max_probe_disagreement_c.is_finite()
            || max_probe_disagreement_c <= 0.0
            || max_probe_disagreement_c > HARD_MAX_PROBE_DISAGREEMENT_C
        {
            return Err(ConfigError(
                "probe disagreement tolerance must be in (0, 1.5] C",
            ));
        }
        if heater_min_on < HARD_MIN_HEATER_ON_TIME {
            return Err(ConfigError("heater min-on cannot be below 30 s hard limit"));
        }
        if heater_min_off < HARD_MIN_HEATER_OFF_TIME {
            return Err(ConfigError(
                "heater min-off cannot be below 30 s hard limit",
            ));
        }
        if heater_max_on > HARD_MAX_HEATER_ON_TIME {
            return Err(ConfigError("heater max-on cannot exceed 4 h hard limit"));
        }
        if heater_min_on > heater_max_on {
            return Err(ConfigError("heater min-on cannot exceed heater max-on"));
        }
        if cooling_min_off < HARD_MIN_COOLING_OFF_TIME {
            return Err(ConfigError(
                "cooling min-off cannot be below 5 min hard limit",
            ));
        }

        Ok(Self {
            over_temp_cutoff_c,
            max_probe_disagreement_c,
            heater_min_on,
            heater_min_off,
            heater_max_on,
            cooling_min_off,
        })
    }

    pub const fn over_temp_cutoff_c(&self) -> f32 {
        self.over_temp_cutoff_c
    }

    pub const fn max_probe_disagreement_c(&self) -> f32 {
        self.max_probe_disagreement_c
    }

    pub const fn heater_min_on(&self) -> Duration {
        self.heater_min_on
    }

    pub const fn heater_min_off(&self) -> Duration {
        self.heater_min_off
    }

    pub const fn heater_max_on(&self) -> Duration {
        self.heater_max_on
    }

    pub const fn cooling_min_off(&self) -> Duration {
        self.cooling_min_off
    }
}

/// Summary of valid fresh temperature probes for one control cycle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ProbeSummary {
    pub valid_count: usize,
    pub min_c: f32,
    pub max_c: f32,
}

/// Summarizes valid (finite, within [`PLAUSIBLE_TEMP_RANGE_C`]) probe readings.
/// Returns `None` when no valid readings are present.
pub fn summarize_valid_probes(readings_c: &[f32]) -> Option<ProbeSummary> {
    let mut valid_count = 0usize;
    let mut min_c = f32::INFINITY;
    let mut max_c = f32::NEG_INFINITY;

    for &temp_c in readings_c {
        if temp_c.is_finite() && PLAUSIBLE_TEMP_RANGE_C.contains(&temp_c) {
            valid_count += 1;
            if temp_c < min_c {
                min_c = temp_c;
            }
            if temp_c > max_c {
                max_c = temp_c;
            }
        }
    }

    (valid_count > 0).then_some(ProbeSummary {
        valid_count,
        min_c,
        max_c,
    })
}

/// Central thermal safety gate sitting between pure controllers and relays.
///
/// Enforces:
/// - Redundant temperature probe checks (requires 2+ valid probes when 2+ are
///   registered; uses the highest valid probe for over-temp cutoff; latches
///   fault on probe disagreement).
/// - Hard over-temperature cutoff (forces heater OFF immediately, may force
///   cooling ON while respecting compressor min-off time).
/// - Thermal interlock (heater is never permitted ON while cooling is active or
///   requested).
/// - Heater min-on, min-off, and max-on runtime limits (safety overrides min-on).
/// - Latched faults requiring explicit human acknowledgment via
///   [`Self::acknowledge_faults`].
#[derive(Debug)]
pub struct ThermalSafetyGate {
    config: ThermalSafetyConfig,
    heater: SwitchState,
    heater_changed_at: Option<Instant>,
    heater_on_since: Option<Instant>,
    cooling: SwitchState,
    /// Initialized to boot time so a chiller compressor cannot short-cycle
    /// across brief power flickers or reboots.
    cooling_off_since: Instant,
    faults: LatchedThermalFaults,
}

impl ThermalSafetyGate {
    /// Creates a new gate in the safe OFF state. Pass the monotonic boot/start
    /// instant so compressor min-off protection applies from power-on.
    pub fn new(config: ThermalSafetyConfig, started_at: Instant) -> Self {
        Self {
            config,
            heater: SwitchState::Off,
            heater_changed_at: None,
            heater_on_since: None,
            cooling: SwitchState::Off,
            cooling_off_since: started_at,
            faults: LatchedThermalFaults::default(),
        }
    }

    pub const fn config(&self) -> ThermalSafetyConfig {
        self.config
    }

    pub const fn faults(&self) -> &LatchedThermalFaults {
        &self.faults
    }

    pub const fn has_latched_fault(&self) -> bool {
        !self.faults.is_empty()
    }

    /// Human acknowledgment clearing all latched faults. If any fault condition
    /// is still present, the next [`Self::evaluate`] call will re-latch it.
    pub fn acknowledge_faults(&mut self) {
        self.faults = LatchedThermalFaults::default();
    }

    /// Evaluates desired thermal commands against all safety invariants and
    /// returns the permitted relay states. Performs no heap allocations.
    #[must_use]
    pub fn evaluate(
        &mut self,
        registered_probes: usize,
        fresh_temps_c: &[f32],
        request: ThermalRequest,
        now: Instant,
    ) -> ThermalOutput {
        let summary = summarize_valid_probes(fresh_temps_c);

        // 1. Over-temperature check uses the highest valid probe reading.
        let active_over_temp = match summary {
            Some(s) if s.max_c >= self.config.over_temp_cutoff_c => {
                self.faults.over_temp_c = Some(match self.faults.over_temp_c {
                    Some(prev) if prev > s.max_c => prev,
                    _ => s.max_c,
                });
                true
            }
            Some(_) | None => false,
        };

        // 2. Sensor availability, redundancy, and probe agreement checks.
        let sensors_healthy = match summary {
            None => {
                self.faults.sensor_loss = true;
                false
            }
            Some(s) => {
                let mut healthy = true;
                if registered_probes >= 2 && s.valid_count < 2 {
                    self.faults.redundant_probe_loss = Some((s.valid_count, registered_probes));
                    healthy = false;
                }
                if s.valid_count >= 2 && (s.max_c - s.min_c) > self.config.max_probe_disagreement_c
                {
                    self.faults.probe_disagreement = Some((s.min_c, s.max_c));
                    healthy = false;
                }
                healthy
            }
        };

        // 3. Continuous heater max-on runtime limit (tracked in integer ms).
        if let Some(on_since) = self.heater_on_since {
            let elapsed = now.saturating_duration_since(on_since);
            if elapsed >= self.config.heater_max_on {
                let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
                self.faults.heater_max_on_ms = Some(elapsed_ms);
            }
        }

        // 4. Cooling decision: forced ON during active over-temp (subject to
        //    compressor min-off), OFF when sensors are unhealthy, otherwise
        //    follows the controller request while respecting compressor min-off.
        let desired_cooling = if active_over_temp {
            SwitchState::On
        } else if !sensors_healthy {
            SwitchState::Off
        } else {
            request.cooling
        };

        let next_cooling = match (self.cooling, desired_cooling) {
            (SwitchState::Off, SwitchState::On) => {
                if now.saturating_duration_since(self.cooling_off_since)
                    >= self.config.cooling_min_off
                {
                    SwitchState::On
                } else {
                    SwitchState::Off
                }
            }
            (SwitchState::On, SwitchState::Off) => {
                self.cooling_off_since = now;
                SwitchState::Off
            }
            (current, _) => current,
        };
        self.cooling = next_cooling;

        // 5. Heater decision: ANY latched fault, active over-temp, unhealthy
        //    sensors, or cooling interlock immediately cuts power (bypassing
        //    heater_min_on). Normal transitions obey min-on and min-off.
        let interlock_active = next_cooling.is_on() || (sensors_healthy && request.cooling.is_on());
        let heater_forced_off =
            self.has_latched_fault() || active_over_temp || !sensors_healthy || interlock_active;

        let next_heater = if heater_forced_off {
            SwitchState::Off
        } else {
            match (self.heater, request.heater) {
                (SwitchState::Off, SwitchState::On) => {
                    let off_ok = match self.heater_changed_at {
                        None => true,
                        Some(changed_at) => {
                            now.saturating_duration_since(changed_at) >= self.config.heater_min_off
                        }
                    };
                    if off_ok {
                        SwitchState::On
                    } else {
                        SwitchState::Off
                    }
                }
                (SwitchState::On, SwitchState::Off) => {
                    let on_ok = match self.heater_changed_at {
                        None => true,
                        Some(changed_at) => {
                            now.saturating_duration_since(changed_at) >= self.config.heater_min_on
                        }
                    };
                    if on_ok {
                        SwitchState::Off
                    } else {
                        SwitchState::On
                    }
                }
                (current, _) => current,
            }
        };

        if next_heater != self.heater {
            self.heater = next_heater;
            self.heater_changed_at = Some(now);
            self.heater_on_since = match next_heater {
                SwitchState::On => Some(now),
                SwitchState::Off => None,
            };
        }

        ThermalOutput {
            heater: self.heater,
            cooling: self.cooling,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn mins(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }

    fn gate(t0: Instant) -> ThermalSafetyGate {
        ThermalSafetyGate::new(ThermalSafetyConfig::reef_default(), t0)
    }

    #[test]
    fn config_rejects_widening_hard_limits_and_accepts_narrowing() {
        // Narrowing all limits succeeds.
        let narrowed = ThermalSafetyConfig::new(
            27.5,
            1.0,
            secs(60),
            secs(60),
            Duration::from_secs(2 * 3600),
            mins(10),
        );
        assert!(narrowed.is_ok());

        // Over-temp above hard limit or non-finite fails.
        assert!(ThermalSafetyConfig::new(
            29.1,
            1.5,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());
        assert!(ThermalSafetyConfig::new(
            f32::NAN,
            1.5,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());

        // Disagreement above hard limit or <= 0 fails.
        assert!(ThermalSafetyConfig::new(
            29.0,
            1.6,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());
        assert!(ThermalSafetyConfig::new(
            29.0,
            0.0,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());

        // Timing limits wider than hard limits fail.
        assert!(ThermalSafetyConfig::new(
            29.0,
            1.5,
            secs(29),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());
        assert!(ThermalSafetyConfig::new(
            29.0,
            1.5,
            secs(30),
            secs(29),
            HARD_MAX_HEATER_ON_TIME,
            mins(5),
        )
        .is_err());
        assert!(ThermalSafetyConfig::new(
            29.0,
            1.5,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME + secs(1),
            mins(5),
        )
        .is_err());
        assert!(ThermalSafetyConfig::new(
            29.0,
            1.5,
            secs(30),
            secs(30),
            HARD_MAX_HEATER_ON_TIME,
            secs(299),
        )
        .is_err());
    }

    #[test]
    fn heater_respects_min_on_and_min_off_under_normal_operation() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };
        let heat_off = ThermalRequest::default();

        // Starts OFF; turns ON immediately when valid probes request heat.
        assert_eq!(
            g.evaluate(2, &[24.0, 24.1], heat_on, t0).heater,
            SwitchState::On
        );

        // Requesting OFF before 30 s min-on holds heater ON.
        assert_eq!(
            g.evaluate(2, &[25.0, 25.1], heat_off, t0 + secs(29)).heater,
            SwitchState::On
        );
        // At exact 30 s boundary, heater turns OFF.
        assert_eq!(
            g.evaluate(2, &[25.0, 25.1], heat_off, t0 + secs(30)).heater,
            SwitchState::Off
        );

        // Requesting ON before 30 s min-off holds heater OFF.
        assert_eq!(
            g.evaluate(2, &[24.0, 24.1], heat_on, t0 + secs(59)).heater,
            SwitchState::Off
        );
        // At exact 30 s min-off boundary, heater turns back ON.
        assert_eq!(
            g.evaluate(2, &[24.0, 24.1], heat_on, t0 + secs(60)).heater,
            SwitchState::On
        );
    }

    #[test]
    fn over_temp_uses_highest_probe_latches_fault_and_forces_cooling_after_min_off() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };

        // Heater turns ON at t0.
        assert_eq!(
            g.evaluate(2, &[25.0, 25.2], heat_on, t0).heater,
            SwitchState::On
        );

        // At t0+5s (inside heater_min_on and inside cooling_min_off from boot):
        // highest probe hits exact 29.0 C cutoff -> heater cut OFF immediately,
        // cooling still held OFF by compressor min-off.
        let out = g.evaluate(2, &[28.0, 29.0], heat_on, t0 + secs(5));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(out.cooling, SwitchState::Off);
        assert_eq!(g.faults().over_temp_c, Some(29.0));

        // At t0+5min, compressor min-off has elapsed -> cooling forced ON.
        let out = g.evaluate(2, &[28.2, 29.2], heat_on, t0 + mins(5));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(out.cooling, SwitchState::On);
        assert_eq!(g.faults().over_temp_c, Some(29.2));

        // Even after temperature drops back to 24.0 C, fault stays latched -> heater stays OFF.
        let out = g.evaluate(2, &[24.0, 24.0], heat_on, t0 + mins(10));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(out.cooling, SwitchState::Off);
        assert!(g.has_latched_fault());

        // Human acknowledgment clears latch -> heater allowed ON again.
        g.acknowledge_faults();
        assert!(!g.has_latched_fault());
        let out = g.evaluate(2, &[24.0, 24.0], heat_on, t0 + mins(10) + secs(1));
        assert_eq!(out.heater, SwitchState::On);
    }

    #[test]
    fn probe_disagreement_and_redundant_probe_loss_latch_and_force_heater_off() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };

        // 1.5 C exact spread is still permitted.
        assert_eq!(
            g.evaluate(2, &[24.0, 25.5], heat_on, t0).heater,
            SwitchState::On
        );

        // 1.6 C spread -> latches ProbeDisagreement and cuts heater immediately (even inside min-on).
        let out = g.evaluate(2, &[24.0, 25.6], heat_on, t0 + secs(2));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(g.faults().probe_disagreement, Some((24.0, 25.6)));

        // Acknowledging while disagreement persists re-latches immediately.
        g.acknowledge_faults();
        assert_eq!(
            g.evaluate(2, &[24.0, 25.6], heat_on, t0 + secs(40)).heater,
            SwitchState::Off
        );
        assert!(g.faults().probe_disagreement.is_some());

        // Now probes agree again, acknowledge -> recovers.
        g.acknowledge_faults();
        assert_eq!(
            g.evaluate(2, &[24.0, 24.2], heat_on, t0 + secs(80)).heater,
            SwitchState::On
        );

        // One of the two registered probes goes stale (only 1 fresh reading left).
        let out = g.evaluate(2, &[24.0], heat_on, t0 + secs(85));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(g.faults().redundant_probe_loss, Some((1, 2)));
    }

    #[test]
    fn single_installed_probe_works_and_sensor_loss_or_invalid_readings_latch() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };

        // Only 1 probe installed -> allowed.
        assert_eq!(g.evaluate(1, &[24.0], heat_on, t0).heater, SwitchState::On);

        // NaN or out-of-range reading -> zero valid probes -> SensorLoss latches.
        let out = g.evaluate(1, &[f32::NAN], heat_on, t0 + secs(5));
        assert_eq!(out.heater, SwitchState::Off);
        assert!(g.faults().sensor_loss);

        g.acknowledge_faults();
        let out = g.evaluate(1, &[-5.0], heat_on, t0 + secs(40));
        assert_eq!(out.heater, SwitchState::Off);
        assert!(g.faults().sensor_loss);
    }

    #[test]
    fn heater_max_on_exceeded_latches_fault_and_cuts_power() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };

        assert_eq!(g.evaluate(1, &[23.0], heat_on, t0).heater, SwitchState::On);
        assert_eq!(
            g.evaluate(1, &[23.5], heat_on, t0 + HARD_MAX_HEATER_ON_TIME - secs(1))
                .heater,
            SwitchState::On
        );

        // At exact 4 h boundary -> latches HeaterMaxOnExceeded and cuts heater OFF.
        let out = g.evaluate(1, &[23.5], heat_on, t0 + HARD_MAX_HEATER_ON_TIME);
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(g.faults().heater_max_on_ms, Some(4 * 60 * 60 * 1000));
    }

    #[test]
    fn thermal_interlock_never_permits_heating_and_cooling_together() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let both_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::On,
        };

        // Before cooling min-off elapses, interlock still blocks heater because cooling is requested.
        let out = g.evaluate(2, &[25.0, 25.0], both_on, t0);
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(out.cooling, SwitchState::Off);

        // After cooling min-off elapses, cooling runs and heater stays OFF.
        let out = g.evaluate(2, &[25.0, 25.0], both_on, t0 + mins(5));
        assert_eq!(out.heater, SwitchState::Off);
        assert_eq!(out.cooling, SwitchState::On);
    }

    #[test]
    fn cooling_compressor_min_off_enforced_after_turning_off() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let cool_on = ThermalRequest {
            heater: SwitchState::Off,
            cooling: SwitchState::On,
        };
        let all_off = ThermalRequest::default();

        // Turns ON after boot min-off.
        assert_eq!(
            g.evaluate(1, &[27.0], cool_on, t0 + mins(5)).cooling,
            SwitchState::On
        );
        // Turns OFF immediately when no longer needed.
        assert_eq!(
            g.evaluate(1, &[26.0], all_off, t0 + mins(6)).cooling,
            SwitchState::Off
        );
        // Cannot restart before 5 min compressor rest even on over-temp.
        assert_eq!(
            g.evaluate(1, &[29.5], cool_on, t0 + mins(10) + secs(59))
                .cooling,
            SwitchState::Off
        );
        // Restarts at exact 5 min boundary.
        assert_eq!(
            g.evaluate(1, &[29.5], cool_on, t0 + mins(11)).cooling,
            SwitchState::On
        );
    }

    #[test]
    fn for_each_fault_reports_all_latched_faults_and_formats_display() {
        let t0 = Instant::now();
        let mut g = gate(t0);
        let heat_on = ThermalRequest {
            heater: SwitchState::On,
            cooling: SwitchState::Off,
        };

        // Over-temp + disagreement at the same time.
        let _ = g.evaluate(2, &[26.0, 29.5], heat_on, t0);

        let mut collected = Vec::new();
        g.faults().for_each(|fault| collected.push(fault));
        assert_eq!(collected.len(), 2);
        assert!(collected
            .iter()
            .any(|f| matches!(f, ThermalFault::OverTemp { .. })));
        assert!(collected
            .iter()
            .any(|f| matches!(f, ThermalFault::ProbeDisagreement { .. })));
        for fault in collected {
            assert!(!fault.to_string().is_empty());
        }
    }
}
