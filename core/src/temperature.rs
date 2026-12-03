use std::time::{Duration, Instant};

use crate::ds18b20::{self, Ds18b20, Ds18b20Error, OneWireBus, Resolution};
use crate::sensor::Reading;

/// How often [`TemperatureProbes`] rescans the 1-Wire bus.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ScanPolicy {
    /// Rescan interval while no probes are known or any probe is failing.
    pub retry: Duration,
    /// Rescan interval while all probes are healthy (picks up hot-plugged probes).
    pub periodic: Duration,
}

/// A failed read of a known probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadFailure<E> {
    pub sensor_id: String,
    pub error: Ds18b20Error<E>,
}

#[derive(Debug)]
struct Probe {
    sensor: Ds18b20,
    healthy: bool,
}

/// Owns a 1-Wire bus and every DS18B20 seen on it.
///
/// Probes are (re)discovered according to a [`ScanPolicy`]. Probes that
/// disappear are kept and keep failing, so they surface as stale instead of
/// silently vanishing from the UI and from controllers.
#[derive(Debug)]
pub struct TemperatureProbes<B> {
    bus: B,
    resolution: Resolution,
    policy: ScanPolicy,
    probes: Vec<Probe>,
    last_scan: Option<Instant>,
}

impl<B: OneWireBus> TemperatureProbes<B> {
    pub fn new(bus: B, resolution: Resolution, policy: ScanPolicy) -> Self {
        Self {
            bus,
            resolution,
            policy,
            probes: Vec::new(),
            last_scan: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.probes.is_empty()
    }

    /// Rescans the bus if the [`ScanPolicy`] says one is due and returns the
    /// probes seen for the first time. The configured resolution is re-applied
    /// to every probe found, since a power-cycled probe reverts to its EEPROM value.
    pub fn rescan_if_due(&mut self, now: Instant) -> Result<Vec<Ds18b20>, Ds18b20Error<B::Error>> {
        if !self.scan_due(now) {
            return Ok(Vec::new());
        }
        self.last_scan = Some(now);

        let mut new_probes = Vec::new();
        for sensor in Ds18b20::discover(&mut self.bus)? {
            let configured = sensor
                .set_resolution(&mut self.bus, self.resolution)
                .is_ok();
            match self.probes.iter_mut().find(|p| p.sensor == sensor) {
                Some(probe) => probe.healthy &= configured,
                None => {
                    self.probes.push(Probe {
                        sensor: sensor.clone(),
                        healthy: configured,
                    });
                    new_probes.push(sensor);
                }
            }
        }
        Ok(new_probes)
    }

    /// Broadcasts `CONVERT T` and returns how long to wait before [`Self::read_all`].
    pub fn start_conversion(&mut self) -> Result<Duration, Ds18b20Error<B::Error>> {
        if let Err(err) = ds18b20::start_all_conversions(&mut self.bus) {
            self.probes.iter_mut().for_each(|p| p.healthy = false);
            return Err(err);
        }
        Ok(self.resolution.conversion_time())
    }

    /// Reads every known probe, marking failing ones for a faster rescan, and
    /// invokes `on_result` with the borrowed sensor ID and temperature in C.
    /// Performs no heap allocations.
    pub fn read_each(
        &mut self,
        mut on_result: impl FnMut(&str, Result<f32, Ds18b20Error<B::Error>>),
    ) {
        for probe in &mut self.probes {
            let result = probe.sensor.read_celsius(&mut self.bus);
            probe.healthy = result.is_ok();
            on_result(probe.sensor.id(), result);
        }
    }

    /// Reads every known probe, marking failing ones for a faster rescan.
    pub fn read_all(&mut self) -> Vec<Result<Reading, ReadFailure<B::Error>>> {
        let mut results = Vec::with_capacity(self.probes.len());
        self.read_each(|sensor_id, result| match result {
            Ok(value) => results.push(Ok(Reading {
                sensor_id: sensor_id.to_owned(),
                value,
                metadata: Ds18b20::metadata(),
            })),
            Err(error) => results.push(Err(ReadFailure {
                sensor_id: sensor_id.to_owned(),
                error,
            })),
        });
        results
    }

    fn scan_due(&self, now: Instant) -> bool {
        let Some(last) = self.last_scan else {
            return true;
        };
        let degraded = self.probes.is_empty() || self.probes.iter().any(|p| !p.healthy);
        let interval = if degraded {
            self.policy.retry
        } else {
            self.policy.periodic
        };
        now.saturating_duration_since(last) >= interval
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeOneWire;

    const PROBE_A: u64 = 0xAA00_0000_0000_0128;
    const PROBE_B: u64 = 0xBB00_0000_0000_0228;
    const POLICY: ScanPolicy = ScanPolicy {
        retry: Duration::from_secs(10),
        periodic: Duration::from_secs(300),
    };

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn empty_bus_is_retried_at_retry_interval_until_a_probe_appears() {
        let t0 = Instant::now();
        let mut probes = TemperatureProbes::new(FakeOneWire::default(), Resolution::Bits12, POLICY);

        assert!(probes.rescan_if_due(t0).unwrap().is_empty());
        assert!(probes.rescan_if_due(t0 + secs(5)).unwrap().is_empty()); // not due yet

        probes.bus.add_probe(PROBE_A, 0x0191, Resolution::Bits12);
        let found = probes.rescan_if_due(t0 + secs(10)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address(), PROBE_A);
        assert!(!probes.is_empty());
    }

    #[test]
    fn healthy_bus_rescans_periodically_and_reports_hot_plugged_probes_once() {
        let t0 = Instant::now();
        let mut bus = FakeOneWire::default();
        bus.add_probe(PROBE_A, 0x0191, Resolution::Bits12);
        let mut probes = TemperatureProbes::new(bus, Resolution::Bits12, POLICY);

        assert_eq!(probes.rescan_if_due(t0).unwrap().len(), 1);

        probes.bus.add_probe(PROBE_B, 0x0197, Resolution::Bits12);
        assert!(probes.rescan_if_due(t0 + secs(60)).unwrap().is_empty()); // not due yet

        let found = probes.rescan_if_due(t0 + secs(300)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address(), PROBE_B);

        assert!(probes.rescan_if_due(t0 + secs(600)).unwrap().is_empty()); // already known
    }

    #[test]
    fn unplugged_probe_keeps_failing_and_triggers_fast_rescan() {
        let t0 = Instant::now();
        let mut bus = FakeOneWire::default();
        bus.add_probe(PROBE_A, 0x0191, Resolution::Bits12);
        bus.add_probe(PROBE_B, 0x0197, Resolution::Bits12);
        let mut probes = TemperatureProbes::new(bus, Resolution::Bits12, POLICY);
        probes.rescan_if_due(t0).unwrap();

        probes.bus.remove_probe(PROBE_B);
        probes.start_conversion().unwrap();
        let results = probes.read_all();

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].as_ref().unwrap().value, 25.0625);
        let failure = results[1].as_ref().unwrap_err();
        assert_eq!(failure.sensor_id, format!("temperature_{PROBE_B:016X}"));
        assert_eq!(failure.error, Ds18b20Error::NoData);

        // Degraded bus: rescan comes after the retry interval, not the periodic one.
        assert!(probes.scan_due(t0 + secs(10)));
    }

    #[test]
    fn start_conversion_failure_marks_bus_degraded_and_probe_recovers_after_replug() {
        let t0 = Instant::now();
        let mut bus = FakeOneWire::default();
        bus.add_probe(PROBE_A, 0x0191, Resolution::Bits12);
        let mut probes = TemperatureProbes::new(bus, Resolution::Bits12, POLICY);
        probes.rescan_if_due(t0).unwrap();

        // Removing the only probe makes reset fail on CONVERT T.
        probes.bus.remove_probe(PROBE_A);
        assert!(probes.start_conversion().is_err());
        assert!(probes.scan_due(t0 + secs(10)));

        // Re-plugging and rescanning restores normal reads and periodic scan cadence.
        probes.bus.add_probe(PROBE_A, 0x0191, Resolution::Bits12);
        assert!(probes.rescan_if_due(t0 + secs(10)).unwrap().is_empty());
        probes.start_conversion().unwrap();
        let results = probes.read_all();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].as_ref().unwrap().value, 25.0625);
        assert!(!probes.scan_due(t0 + secs(20)));
        assert!(probes.scan_due(t0 + secs(310)));
    }
}
