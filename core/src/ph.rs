use std::fmt;
use std::ops::RangeInclusive;

use crate::config::ConfigError;
use crate::sensor::{Reading, SensorMetadata};

/// Static Home Assistant metadata for pH sensors.
/// Home Assistant's `ph` device class requires `unit_of_measurement` to be omitted.
pub const PH_METADATA: SensorMetadata = SensorMetadata {
    name: "ph",
    device_class: Some("ph"),
    unit: None,
};

const MIN_PH: f32 = 0.0;
const MAX_PH: f32 = 14.0;
const MIN_CALIBRATION_PH_SPAN: f32 = 1.0;
const MIN_CALIBRATION_VOLTAGE_MV: f32 = 0.0;
const MAX_CALIBRATION_VOLTAGE_MV: f32 = 5000.0;
const MIN_CALIBRATION_VOLTAGE_SPAN_MV: f32 = 50.0;

/// Nominal DFRobot Gravity Analog pH Meter Kit V2 output at pH 7.0 (25 C).
const DFROBOT_V2_NEUTRAL_PH: f32 = 7.0;
const DFROBOT_V2_NEUTRAL_MV: f32 = 1500.0;
/// Nominal DFRobot Gravity Analog pH Meter Kit V2 output at pH 4.0 (25 C):
/// 1500 mV + 3 * 59.16 mV/pH * 3.0 amplifier gain = 2032.44 mV.
const DFROBOT_V2_ACID_PH: f32 = 4.0;
const DFROBOT_V2_ACID_MV: f32 = 2032.44;

/// Glass pH electrode isopotential point where Nernst temperature drift is zero.
const ISOPOTENTIAL_PH: f32 = 7.0;
const REFERENCE_TEMP_C: f32 = 25.0;
const KELVIN_OFFSET: f32 = 273.15;
const PLAUSIBLE_TEMP_RANGE_C: RangeInclusive<f32> = 0.0..=50.0;

/// Tolerates tiny zero-offset noise on single-ended ADCs while catching
/// inverted or shorted negative inputs.
const MIN_VALID_VOLTAGE_MV: f32 = -10.0;
const MAX_SAMPLE_COUNT: usize = 31;

/// Common interface for any pH sensor driver: analog boards read through an ADC
/// (e.g. DFRobot Gravity V2 + ADS1115, PH-4502C) or digital smart circuits
/// (e.g. Atlas Scientific EZO-pH over I2C/UART).
pub trait PhSensor {
    type Error: std::error::Error + 'static;

    /// Stable sensor identifier used in `SensorTable`, web UI, and MQTT topics.
    fn id(&self) -> &str;

    /// Home Assistant discovery metadata for this sensor.
    fn metadata(&self) -> SensorMetadata {
        PH_METADATA
    }

    /// Reads a validated pH measurement. Pass fresh water temperature in C
    /// when available for temperature compensation; `None` assumes 25 C.
    fn read(&mut self, temperature_c: Option<f32>) -> Result<Reading, PhError<Self::Error>>;
}

/// Single-channel millivolt reader implemented by ADC adapters (e.g. ADS1115
/// over I2C, ESP32 internal ADC) and in-memory test fakes.
pub trait VoltageReader {
    type Error: std::error::Error + 'static;

    fn read_voltage_mv(&mut self) -> Result<f32, Self::Error>;
}

/// Errors produced while reading or converting a pH measurement.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PhError<E> {
    Source(E),
    NonFiniteVoltage,
    VoltageOutOfRange {
        voltage_mv: f32,
    },
    /// Resulting pH fell outside the valid `0.0..=14.0` scale or was non-finite.
    OutOfRange {
        ph: f32,
    },
}

impl<E: fmt::Display> fmt::Display for PhError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(err) => write!(f, "pH source error: {err}"),
            Self::NonFiniteVoltage => f.write_str("ADC returned non-finite voltage"),
            Self::VoltageOutOfRange { voltage_mv } => {
                write!(f, "analog pH voltage out of range: {voltage_mv:.2} mV")
            }
            Self::OutOfRange { ph } => write!(f, "pH reading out of 0..=14 range: {ph:.2}"),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for PhError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(err) => Some(err),
            Self::NonFiniteVoltage | Self::VoltageOutOfRange { .. } | Self::OutOfRange { .. } => {
                None
            }
        }
    }
}

/// One measured reference point (known buffer pH and corresponding board output).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CalibrationPoint {
    pub ph: f32,
    pub voltage_mv: f32,
}

/// Validated two-point linear calibration for any analog pH amplifier board.
///
/// Works with any pair of buffer solutions (e.g. pH 7.0 & 4.0 for freshwater,
/// pH 7.0 & 10.0 for reef tanks) and either positive or negative board slopes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PhCalibration {
    point_a: CalibrationPoint,
    point_b: CalibrationPoint,
}

impl PhCalibration {
    pub fn new(point_a: CalibrationPoint, point_b: CalibrationPoint) -> Result<Self, ConfigError> {
        validate_point(point_a)?;
        validate_point(point_b)?;

        if (point_a.ph - point_b.ph).abs() < MIN_CALIBRATION_PH_SPAN {
            return Err(ConfigError(
                "pH calibration points must differ by at least 1.0 pH",
            ));
        }
        if (point_a.voltage_mv - point_b.voltage_mv).abs() < MIN_CALIBRATION_VOLTAGE_SPAN_MV {
            return Err(ConfigError(
                "pH calibration voltages must differ by at least 50 mV",
            ));
        }

        Ok(Self { point_a, point_b })
    }

    /// Factory nominal calibration for DFRobot Gravity Analog pH Meter Kit V2
    /// (`SEN0161-V2` / `SEN0169-V2`): pH 7.0 at 1500.0 mV and pH 4.0 at 2032.44 mV.
    pub const fn dfrobot_gravity_v2() -> Self {
        Self {
            point_a: CalibrationPoint {
                ph: DFROBOT_V2_NEUTRAL_PH,
                voltage_mv: DFROBOT_V2_NEUTRAL_MV,
            },
            point_b: CalibrationPoint {
                ph: DFROBOT_V2_ACID_PH,
                voltage_mv: DFROBOT_V2_ACID_MV,
            },
        }
    }

    pub const fn point_a(&self) -> CalibrationPoint {
        self.point_a
    }

    pub const fn point_b(&self) -> CalibrationPoint {
        self.point_b
    }

    /// Converts an analog board voltage (mV) to pH, applying Nernst temperature
    /// compensation around pH 7.0 when `temperature_c` is finite and within
    /// `0..=50 C`. Out-of-range or invalid temperatures safely fall back to 25 C.
    pub fn convert_mv<E>(
        &self,
        voltage_mv: f32,
        temperature_c: Option<f32>,
    ) -> Result<f32, PhError<E>> {
        if !voltage_mv.is_finite() {
            return Err(PhError::NonFiniteVoltage);
        }
        if voltage_mv < MIN_VALID_VOLTAGE_MV {
            return Err(PhError::VoltageOutOfRange { voltage_mv });
        }

        let slope = (self.point_b.ph - self.point_a.ph)
            / (self.point_b.voltage_mv - self.point_a.voltage_mv);
        let ph_25 = self.point_a.ph + slope * (voltage_mv - self.point_a.voltage_mv);

        let ph = match temperature_c.filter(|t| t.is_finite() && PLAUSIBLE_TEMP_RANGE_C.contains(t))
        {
            Some(temp_c) => {
                let factor = (REFERENCE_TEMP_C + KELVIN_OFFSET) / (temp_c + KELVIN_OFFSET);
                ISOPOTENTIAL_PH + (ph_25 - ISOPOTENTIAL_PH) * factor
            }
            None => ph_25,
        };

        if !ph.is_finite() || !(MIN_PH..=MAX_PH).contains(&ph) {
            return Err(PhError::OutOfRange { ph });
        }
        Ok(ph)
    }
}

fn validate_point(point: CalibrationPoint) -> Result<(), ConfigError> {
    if !point.ph.is_finite() || !(MIN_PH..=MAX_PH).contains(&point.ph) {
        return Err(ConfigError("pH calibration point must be in 0..=14"));
    }
    if !point.voltage_mv.is_finite()
        || !(MIN_CALIBRATION_VOLTAGE_MV..=MAX_CALIBRATION_VOLTAGE_MV).contains(&point.voltage_mv)
    {
        return Err(ConfigError("pH calibration voltage must be in 0..=5000 mV"));
    }
    Ok(())
}

/// Allocation-free pH sample returned by [`AnalogPhSensor::read_sample`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PhSample {
    pub ph: f32,
    pub voltage_mv: f32,
}

/// Output of [`AnalogPhSensor::read_detailed`], exposing the filtered board
/// voltage alongside the normalized [`Reading`] for calibration and diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalogPhReading {
    pub reading: Reading,
    pub voltage_mv: f32,
}

/// Analog pH probe driver backed by any [`VoltageReader`] (e.g. ADS1115) and a
/// two-point [`PhCalibration`].
///
/// Takes `sample_count` readings and uses their median to reject single-sample
/// electrical noise from aquarium heaters, relays, and pumps. Reuses an internal
/// sample buffer so reads perform no per-cycle heap allocations.
#[derive(Debug)]
pub struct AnalogPhSensor<V> {
    id: String,
    adc: V,
    calibration: PhCalibration,
    sample_count: usize,
    samples: Vec<f32>,
}

impl<V> AnalogPhSensor<V> {
    pub fn new(
        id: impl Into<String>,
        adc: V,
        calibration: PhCalibration,
        sample_count: usize,
    ) -> Result<Self, ConfigError> {
        let id = id.into();
        if id.is_empty() {
            return Err(ConfigError("pH sensor id must not be empty"));
        }
        if sample_count == 0 || sample_count > MAX_SAMPLE_COUNT {
            return Err(ConfigError("pH sample count must be in 1..=31"));
        }
        Ok(Self {
            id,
            adc,
            calibration,
            sample_count,
            samples: Vec::with_capacity(sample_count),
        })
    }

    pub fn calibration(&self) -> PhCalibration {
        self.calibration
    }
}

impl<V: VoltageReader> AnalogPhSensor<V> {
    /// Collects `sample_count` ADC readings, takes the median voltage, and
    /// converts it to a validated pH value without heap allocations.
    pub fn read_sample(
        &mut self,
        temperature_c: Option<f32>,
    ) -> Result<PhSample, PhError<V::Error>> {
        self.samples.clear();
        for _ in 0..self.sample_count {
            let mv = self.adc.read_voltage_mv().map_err(PhError::Source)?;
            if !mv.is_finite() {
                return Err(PhError::NonFiniteVoltage);
            }
            self.samples.push(mv);
        }

        let voltage_mv = median(&mut self.samples);
        let ph = self.calibration.convert_mv(voltage_mv, temperature_c)?;

        Ok(PhSample { ph, voltage_mv })
    }

    /// Collects `sample_count` ADC readings, takes the median voltage, and
    /// converts it to a validated pH [`Reading`].
    pub fn read_detailed(
        &mut self,
        temperature_c: Option<f32>,
    ) -> Result<AnalogPhReading, PhError<V::Error>> {
        let sample = self.read_sample(temperature_c)?;

        Ok(AnalogPhReading {
            reading: Reading {
                sensor_id: self.id.clone(),
                value: sample.ph,
                metadata: PH_METADATA,
            },
            voltage_mv: sample.voltage_mv,
        })
    }
}

impl<V: VoltageReader> PhSensor for AnalogPhSensor<V> {
    type Error = V::Error;

    fn id(&self) -> &str {
        &self.id
    }

    fn read(&mut self, temperature_c: Option<f32>) -> Result<Reading, PhError<Self::Error>> {
        self.read_detailed(temperature_c).map(|r| r.reading)
    }
}

/// Computes the median of a non-empty slice of finite values.
fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::test_support::{FakeVoltageError, FakeVoltageReader};

    fn assert_close(actual: f32, expected: f32, tol: f32) {
        assert!(
            (actual - expected).abs() <= tol,
            "expected {expected} +/- {tol}, got {actual}"
        );
    }

    #[test]
    fn dfrobot_v2_defaults_match_neutral_acid_and_alkaline_points() {
        let cal = PhCalibration::dfrobot_gravity_v2();

        assert_close(
            cal.convert_mv::<FakeVoltageError>(1500.0, None).unwrap(),
            7.0,
            1e-4,
        );
        assert_close(
            cal.convert_mv::<FakeVoltageError>(2032.44, None).unwrap(),
            4.0,
            1e-4,
        );
        // pH 10.0 is symmetric around 1500 mV: 1500 - 532.44 = 967.56 mV.
        assert_close(
            cal.convert_mv::<FakeVoltageError>(967.56, None).unwrap(),
            10.0,
            1e-4,
        );
    }

    #[test]
    fn supports_reef_7_and_10_calibration_and_positive_slope_boards() {
        // Reef two-point calibration (7.0 and 10.0) on DFRobot V2.
        let reef = PhCalibration::new(
            CalibrationPoint {
                ph: 7.0,
                voltage_mv: 1510.0,
            },
            CalibrationPoint {
                ph: 10.0,
                voltage_mv: 970.0,
            },
        )
        .unwrap();
        assert_close(
            reef.convert_mv::<FakeVoltageError>(1240.0, None).unwrap(),
            8.5,
            1e-4,
        );

        // Hypothetical positive-slope board (higher voltage = higher pH).
        let pos = PhCalibration::new(
            CalibrationPoint {
                ph: 4.0,
                voltage_mv: 1000.0,
            },
            CalibrationPoint {
                ph: 7.0,
                voltage_mv: 2000.0,
            },
        )
        .unwrap();
        assert_close(
            pos.convert_mv::<FakeVoltageError>(1500.0, None).unwrap(),
            5.5,
            1e-4,
        );
    }

    #[test]
    fn nernst_temperature_compensation_anchors_at_ph7_and_scales_away_from_25c() {
        let cal = PhCalibration::dfrobot_gravity_v2();

        // Isopotential point pH 7.0 is unaffected by temperature.
        assert_close(
            cal.convert_mv::<FakeVoltageError>(1500.0, Some(10.0))
                .unwrap(),
            7.0,
            1e-4,
        );

        // At 25 C compensation is an identity transform.
        assert_close(
            cal.convert_mv::<FakeVoltageError>(2032.44, Some(25.0))
                .unwrap(),
            4.0,
            1e-4,
        );

        // At 10 C (283.15 K), same mV offset from pH 7 gives a slightly lower pH:
        // 7.0 + (-3.0) * (298.15 / 283.15) = 3.84107...
        let cold = cal
            .convert_mv::<FakeVoltageError>(2032.44, Some(10.0))
            .unwrap();
        assert_close(cold, 3.8411, 1e-3);

        // Invalid or implausible temperatures safely fall back to 25 C.
        assert_close(
            cal.convert_mv::<FakeVoltageError>(2032.44, Some(f32::NAN))
                .unwrap(),
            4.0,
            1e-4,
        );
        assert_close(
            cal.convert_mv::<FakeVoltageError>(2032.44, Some(85.0))
                .unwrap(),
            4.0,
            1e-4,
        );
    }

    #[test]
    fn rejects_invalid_calibration_points() {
        let p7 = CalibrationPoint {
            ph: 7.0,
            voltage_mv: 1500.0,
        };

        // Identical or too-close pH values.
        assert!(PhCalibration::new(
            p7,
            CalibrationPoint {
                ph: 7.5,
                voltage_mv: 1200.0,
            }
        )
        .is_err());

        // Identical or too-close voltages.
        assert!(PhCalibration::new(
            p7,
            CalibrationPoint {
                ph: 4.0,
                voltage_mv: 1520.0,
            }
        )
        .is_err());

        // Out-of-range pH or voltage or NaN.
        assert!(PhCalibration::new(
            p7,
            CalibrationPoint {
                ph: 14.5,
                voltage_mv: 500.0,
            }
        )
        .is_err());
        assert!(PhCalibration::new(
            p7,
            CalibrationPoint {
                ph: 4.0,
                voltage_mv: -5.0,
            }
        )
        .is_err());
        assert!(PhCalibration::new(
            p7,
            CalibrationPoint {
                ph: f32::NAN,
                voltage_mv: 2000.0,
            }
        )
        .is_err());
    }

    #[test]
    fn median_filter_rejects_emi_spikes() {
        // 7 samples around 1500 mV (pH 7.0) with two extreme EMI spikes.
        let adc = FakeVoltageReader::from_samples([
            1502.0, 2900.0, 1499.0, 100.0, 1500.0, 1501.0, 1498.0,
        ]);
        let mut sensor =
            AnalogPhSensor::new("ph", adc, PhCalibration::dfrobot_gravity_v2(), 7).unwrap();

        let detailed = sensor.read_detailed(Some(25.0)).unwrap();
        assert_eq!(detailed.voltage_mv, 1500.0);
        assert_close(detailed.reading.value, 7.0, 1e-4);
        assert_eq!(detailed.reading.sensor_id, "ph");
        assert_eq!(detailed.reading.metadata, PH_METADATA);
    }

    #[test]
    fn rejects_disconnected_shorted_and_non_finite_samples() {
        // 0 mV on DFRobot V2 corresponds to pH ~15.45 -> OutOfRange (disconnected wire).
        let mut disconnected = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::from_samples([0.0]),
            PhCalibration::dfrobot_gravity_v2(),
            1,
        )
        .unwrap();
        assert!(matches!(
            disconnected.read(None),
            Err(PhError::OutOfRange { .. })
        ));

        // 3300 mV rail short corresponds to negative pH -> OutOfRange.
        let mut shorted = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::from_samples([3300.0]),
            PhCalibration::dfrobot_gravity_v2(),
            1,
        )
        .unwrap();
        assert!(matches!(
            shorted.read(None),
            Err(PhError::OutOfRange { .. })
        ));

        // Negative voltage -> VoltageOutOfRange.
        let mut negative = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::from_samples([-50.0]),
            PhCalibration::dfrobot_gravity_v2(),
            1,
        )
        .unwrap();
        assert!(matches!(
            negative.read(None),
            Err(PhError::VoltageOutOfRange { .. })
        ));

        // NaN sample -> NonFiniteVoltage.
        let mut nan_probe = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::from_samples([1500.0, f32::NAN, 1500.0]),
            PhCalibration::dfrobot_gravity_v2(),
            3,
        )
        .unwrap();
        assert_eq!(nan_probe.read(None), Err(PhError::NonFiniteVoltage));
    }

    #[test]
    fn propagates_source_error_and_validates_constructor() {
        let mut sensor = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::failing(),
            PhCalibration::dfrobot_gravity_v2(),
            3,
        )
        .unwrap();

        let err = sensor.read(None).unwrap_err();
        assert_eq!(err, PhError::Source(FakeVoltageError));
        assert!(err.source().is_some());

        let range_err: PhError<FakeVoltageError> = PhError::OutOfRange { ph: 15.0 };
        assert!(range_err.source().is_none());

        assert!(AnalogPhSensor::new(
            "",
            FakeVoltageReader::failing(),
            PhCalibration::dfrobot_gravity_v2(),
            1
        )
        .is_err());
        assert!(AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::failing(),
            PhCalibration::dfrobot_gravity_v2(),
            0
        )
        .is_err());
        assert!(AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::failing(),
            PhCalibration::dfrobot_gravity_v2(),
            32
        )
        .is_err());
    }

    #[test]
    fn ph_sensor_trait_works_polymorphically() {
        fn read_any<S: PhSensor>(sensor: &mut S) -> f32 {
            sensor.read(Some(25.0)).unwrap().value
        }

        let mut analog = AnalogPhSensor::new(
            "ph",
            FakeVoltageReader::from_samples([1500.0, 1500.0, 1500.0]),
            PhCalibration::dfrobot_gravity_v2(),
            3,
        )
        .unwrap();
        assert_close(read_any(&mut analog), 7.0, 1e-4);
    }
}
