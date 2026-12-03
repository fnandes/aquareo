use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::sensor::{Reading, SensorMetadata};

/// Point-in-time view of one sensor, exposed by the LAN status API.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SensorStatus {
    pub id: String,
    /// Last good value, or `None` if the sensor never reported successfully.
    pub value: Option<f32>,
    pub unit: Option<&'static str>,
    /// Seconds since the last good reading.
    pub age_secs: Option<u64>,
    /// True when no good reading arrived within the stale timeout.
    pub stale: bool,
}

#[derive(Debug)]
struct Entry {
    id: String,
    device_class: Option<&'static str>,
    unit: Option<&'static str>,
    last: Option<(f32, Instant)>,
}

/// Latest reading of every known sensor, with staleness tracking.
///
/// Owned by the control loop. Controllers must read through
/// [`SensorTable::fresh_value`], so a lost or failing probe can never drive an
/// actuator from an old value.
#[derive(Debug)]
pub struct SensorTable {
    stale_after: Duration,
    entries: Vec<Entry>,
}

impl SensorTable {
    pub fn new(stale_after: Duration) -> Self {
        Self {
            stale_after,
            entries: Vec::new(),
        }
    }

    /// Adds a sensor without a reading, so it shows up (as stale) before it reports.
    pub fn register(&mut self, sensor_id: &str, metadata: SensorMetadata) {
        if self.entry(sensor_id).is_none() {
            self.entries.push(Entry {
                id: sensor_id.to_owned(),
                device_class: metadata.device_class,
                unit: metadata.unit,
                last: None,
            });
        }
    }

    /// Records a reading if its value is finite. Non-finite values are ignored
    /// so a bad sample can never reset staleness or overwrite the last good value.
    pub fn record(&mut self, reading: &Reading, now: Instant) {
        self.record_value(&reading.sensor_id, reading.value, reading.metadata, now);
    }

    /// Records a value by borrowed sensor ID, performing no heap allocation
    /// once the sensor has already been registered.
    pub fn record_value(
        &mut self,
        sensor_id: &str,
        value: f32,
        metadata: SensorMetadata,
        now: Instant,
    ) {
        self.register(sensor_id, metadata);
        if !value.is_finite() {
            return;
        }
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == sensor_id) {
            entry.last = Some((value, now));
        }
    }

    /// Returns the latest value only if it is younger than the stale timeout.
    pub fn fresh_value(&self, sensor_id: &str, now: Instant) -> Option<f32> {
        let (value, at) = self.entry(sensor_id)?.last?;
        self.is_fresh(at, now).then_some(value)
    }

    /// Returns the mean of all fresh readings with the given `device_class`
    /// (for example `"temperature"` to feed pH temperature compensation).
    pub fn fresh_mean_for_class(&self, device_class: &str, now: Instant) -> Option<f32> {
        let mut sum = 0.0_f32;
        let mut count = 0_u16;
        for entry in &self.entries {
            if entry.device_class != Some(device_class) {
                continue;
            }
            if let Some((value, at)) = entry.last {
                if self.is_fresh(at, now) {
                    sum += value;
                    count = count.saturating_add(1);
                }
            }
        }
        (count > 0).then(|| sum / f32::from(count))
    }

    /// Clears `out`, fills it with all fresh readings for `device_class`, and
    /// returns the total number of registered sensors of that class.
    ///
    /// Designed for feeding [`crate::safety::ThermalSafetyGate::evaluate`]
    /// without per-cycle heap allocations.
    pub fn fill_fresh_values_for_class(
        &self,
        device_class: &str,
        now: Instant,
        out: &mut Vec<f32>,
    ) -> usize {
        out.clear();
        let mut registered = 0usize;
        for entry in &self.entries {
            if entry.device_class != Some(device_class) {
                continue;
            }
            registered += 1;
            if let Some((value, at)) = entry.last {
                if self.is_fresh(at, now) {
                    out.push(value);
                }
            }
        }
        registered
    }

    /// Updates `out` in place with current statuses, avoiding per-cycle `Vec`
    /// and `String` allocations once sensors are registered.
    pub fn fill_statuses(&self, now: Instant, out: &mut Vec<SensorStatus>) {
        out.truncate(self.entries.len());
        for (idx, entry) in self.entries.iter().enumerate() {
            let value = entry.last.map(|(v, _)| v);
            let age_secs = entry
                .last
                .map(|(_, at)| now.saturating_duration_since(at).as_secs());
            let stale = !entry.last.is_some_and(|(_, at)| self.is_fresh(at, now));

            if let Some(slot) = out.get_mut(idx) {
                if slot.id != entry.id {
                    slot.id.clone_from(&entry.id);
                }
                slot.value = value;
                slot.unit = entry.unit;
                slot.age_secs = age_secs;
                slot.stale = stale;
            } else {
                out.push(SensorStatus {
                    id: entry.id.clone(),
                    value,
                    unit: entry.unit,
                    age_secs,
                    stale,
                });
            }
        }
    }

    pub fn statuses(&self, now: Instant) -> Vec<SensorStatus> {
        let mut out = Vec::with_capacity(self.entries.len());
        self.fill_statuses(now, &mut out);
        out
    }

    fn entry(&self, sensor_id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == sensor_id)
    }

    fn is_fresh(&self, at: Instant, now: Instant) -> bool {
        now.saturating_duration_since(at) < self.stale_after
    }
}

/// Shared runtime state rendered by the LAN web UI and JSON API.
#[derive(Clone, Debug, PartialEq)]
pub struct AppState {
    pub device_id: String,
    /// Current station IP, `None` while Wi-Fi is down.
    pub ip: Option<Ipv4Addr>,
    pub sensors: Vec<SensorStatus>,
}

impl AppState {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            ip: None,
            sensors: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: SensorMetadata = SensorMetadata {
        name: "temperature",
        device_class: Some("temperature"),
        unit: Some("°C"),
    };

    fn reading(id: &str, value: f32) -> Reading {
        Reading {
            sensor_id: id.into(),
            value,
            metadata: META,
        }
    }

    #[test]
    fn readings_go_stale_after_timeout() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        table.record(&reading("t1", 25.0), t0);

        assert_eq!(
            table.fresh_value("t1", t0 + Duration::from_secs(14)),
            Some(25.0)
        );
        assert_eq!(table.fresh_value("t1", t0 + Duration::from_secs(15)), None);
        assert_eq!(table.fresh_value("unknown", t0), None);

        let status = &table.statuses(t0 + Duration::from_secs(20))[0];
        assert_eq!(status.value, Some(25.0)); // last value still shown...
        assert_eq!(status.age_secs, Some(20));
        assert!(status.stale); // ...but flagged
    }

    #[test]
    fn registered_sensor_without_readings_is_stale() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        table.register("t1", META);

        let statuses = table.statuses(t0);
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].value, None);
        assert!(statuses[0].stale);
    }

    #[test]
    fn record_upserts_without_duplicates() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        table.register("t1", META);
        table.record(&reading("t1", 25.0), t0);
        table.record(&reading("t2", 26.5), t0);
        table.record(&reading("t1", 25.25), t0);

        let statuses = table.statuses(t0);
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses[0].id, "t1");
        assert_eq!(statuses[0].value, Some(25.25));
        assert!(!statuses[0].stale);
        assert_eq!(statuses[1].id, "t2");
        assert_eq!(statuses[1].unit, Some("°C"));
    }

    #[test]
    fn non_finite_reading_is_ignored_and_does_not_refresh_staleness() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));

        table.record(&reading("t1", f32::NAN), t0);
        assert_eq!(table.fresh_value("t1", t0), None);
        assert!(table.statuses(t0)[0].stale);

        table.record(&reading("t1", 25.0), t0);
        table.record(&reading("t1", f32::INFINITY), t0 + Duration::from_secs(10));
        // The non-finite sample at t0+10 must not extend freshness past t0+15.
        assert_eq!(table.fresh_value("t1", t0 + Duration::from_secs(15)), None);
        assert_eq!(
            table.statuses(t0 + Duration::from_secs(15))[0].value,
            Some(25.0)
        );
    }

    #[test]
    fn fresh_mean_for_class_averages_only_fresh_matching_sensors() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        let ph_meta = SensorMetadata {
            name: "ph",
            device_class: Some("ph"),
            unit: None,
        };

        table.record(&reading("t1", 24.0), t0);
        table.record(&reading("t2", 26.0), t0 + Duration::from_secs(10));
        table.record(
            &Reading {
                sensor_id: "ph".into(),
                value: 7.2,
                metadata: ph_meta,
            },
            t0 + Duration::from_secs(10),
        );

        assert_eq!(
            table.fresh_mean_for_class("temperature", t0 + Duration::from_secs(10)),
            Some(25.0)
        );
        // At t0+15, t1 is stale while t2 is still fresh.
        assert_eq!(
            table.fresh_mean_for_class("temperature", t0 + Duration::from_secs(15)),
            Some(26.0)
        );
        // At t0+25, both temperature probes are stale.
        assert_eq!(
            table.fresh_mean_for_class("temperature", t0 + Duration::from_secs(25)),
            None
        );
    }

    #[test]
    fn fill_fresh_values_tracks_registered_count_and_reuses_buffer() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        table.register("t1", META);
        table.register("t2", META);
        table.record_value("t1", 25.0, META, t0);
        table.record_value("t2", 25.5, META, t0 + Duration::from_secs(10));

        let mut buf = Vec::with_capacity(4);
        let registered = table.fill_fresh_values_for_class(
            "temperature",
            t0 + Duration::from_secs(10),
            &mut buf,
        );
        assert_eq!(registered, 2);
        assert_eq!(buf, vec![25.0, 25.5]);

        // At t0+15, t1 is stale while both remain registered.
        let registered = table.fill_fresh_values_for_class(
            "temperature",
            t0 + Duration::from_secs(15),
            &mut buf,
        );
        assert_eq!(registered, 2);
        assert_eq!(buf, vec![25.5]);
    }

    #[test]
    fn fill_statuses_updates_existing_buffer_in_place() {
        let t0 = Instant::now();
        let mut table = SensorTable::new(Duration::from_secs(15));
        table.record_value("t1", 25.0, META, t0);

        let mut statuses = Vec::new();
        table.fill_statuses(t0, &mut statuses);
        assert_eq!(statuses.len(), 1);
        let id_ptr = statuses[0].id.as_ptr();

        table.record_value("t1", 26.0, META, t0 + Duration::from_secs(5));
        table.fill_statuses(t0 + Duration::from_secs(5), &mut statuses);
        assert_eq!(statuses[0].value, Some(26.0));
        assert_eq!(statuses[0].id.as_ptr(), id_ptr); // no String reallocation
    }
}
