use std::fmt;
use std::time::Duration;

use crate::sensor::{Reading, SensorMetadata};

pub const FAMILY_CODE: u8 = 0x28;

pub(crate) const CMD_MATCH_ROM: u8 = 0x55;
pub(crate) const CMD_SKIP_ROM: u8 = 0xCC;
pub(crate) const CMD_CONVERT_T: u8 = 0x44;
pub(crate) const CMD_WRITE_SCRATCHPAD: u8 = 0x4E;
pub(crate) const CMD_READ_SCRATCHPAD: u8 = 0xBE;

/// Hardware-agnostic 1-Wire bus port implemented by MCU adapters (e.g. ESP32 RMT)
/// and in-memory test doubles.
pub trait OneWireBus {
    type Error;

    /// Issues a reset pulse and fails if no device responds with a presence pulse.
    fn reset(&mut self) -> Result<(), Self::Error>;
    fn write(&mut self, data: &[u8]) -> Result<(), Self::Error>;
    fn read(&mut self, buf: &mut [u8]) -> Result<(), Self::Error>;
    /// Enumerates the 64-bit ROM addresses of all devices attached to the bus.
    fn search(&mut self) -> Result<Vec<u64>, Self::Error>;
}

/// Errors produced by [`Ds18b20`] operations, wrapping bus errors alongside
/// protocol-level integrity failures.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Ds18b20Error<E> {
    Bus(E),
    CrcMismatch {
        expected: u8,
        actual: u8,
    },
    InvalidFamilyCode {
        expected: u8,
        actual: u8,
    },
    /// Scratchpad was all `0x00` or all `0xFF` (no device answered or data line
    /// stuck). All-zero data would otherwise pass the CRC check as 0.0 C.
    NoData,
    /// Probe returned its +85 C power-on reset value, meaning it lost power or
    /// no conversion completed. Never a valid aquarium temperature.
    PowerOnReset,
    /// Decoded temperature fell outside the DS18B20 datasheet range (`-55..=125 C`).
    OutOfRange {
        raw: i16,
    },
}

impl<E: fmt::Display> fmt::Display for Ds18b20Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bus(err) => write!(f, "1-Wire bus error: {err}"),
            Self::CrcMismatch { expected, actual } => {
                write!(
                    f,
                    "CRC mismatch (expected 0x{expected:02X}, got 0x{actual:02X})"
                )
            }
            Self::InvalidFamilyCode { expected, actual } => write!(
                f,
                "invalid device family code (expected 0x{expected:02X}, got 0x{actual:02X})"
            ),
            Self::NoData => write!(f, "no data (device missing or bus stuck)"),
            Self::PowerOnReset => write!(f, "power-on reset value (85 C) returned"),
            Self::OutOfRange { raw } => write!(
                f,
                "temperature out of datasheet range (-55..=125 C): {:.4} C",
                f32::from(*raw) * CELSIUS_PER_LSB
            ),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for Ds18b20Error<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bus(err) => Some(err),
            Self::CrcMismatch { .. }
            | Self::InvalidFamilyCode { .. }
            | Self::NoData
            | Self::PowerOnReset
            | Self::OutOfRange { .. } => None,
        }
    }
}

/// DS18B20 ADC resolution, trading precision (0.5 C down to 0.0625 C)
/// against conversion latency (94 ms up to 750 ms).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Resolution {
    Bits9,
    Bits10,
    Bits11,
    Bits12,
}

impl Resolution {
    /// Configuration register byte (bits R1:R0 at positions 6:5, lower 5 bits fixed high).
    pub const fn config_byte(self) -> u8 {
        match self {
            Self::Bits9 => 0x1F,
            Self::Bits10 => 0x3F,
            Self::Bits11 => 0x5F,
            Self::Bits12 => 0x7F,
        }
    }

    /// Maximum datasheet conversion duration (`t_CONV`) to wait after `CONVERT T`.
    pub const fn conversion_time(self) -> Duration {
        match self {
            Self::Bits9 => Duration::from_millis(94),
            Self::Bits10 => Duration::from_millis(188),
            Self::Bits11 => Duration::from_millis(375),
            Self::Bits12 => Duration::from_millis(750),
        }
    }
}

/// Complete DS18B20 temperature probe driver over any [`OneWireBus`], identified
/// by its 64-bit ROM address so sensor IDs remain stable across reboots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ds18b20 {
    address: u64,
    id: String,
}

impl Ds18b20 {
    pub fn new<E>(address: u64) -> Result<Self, Ds18b20Error<E>> {
        let actual = address.to_le_bytes()[0];
        if actual != FAMILY_CODE {
            return Err(Ds18b20Error::InvalidFamilyCode {
                expected: FAMILY_CODE,
                actual,
            });
        }

        Ok(Self {
            address,
            id: format!("temperature_{address:016X}"),
        })
    }

    /// Scans the 1-Wire bus and returns handles for all devices matching the
    /// DS18B20 family code (`0x28`).
    pub fn discover<B: OneWireBus>(bus: &mut B) -> Result<Vec<Self>, Ds18b20Error<B::Error>> {
        let mut sensors = Vec::new();
        for address in bus.search().map_err(Ds18b20Error::Bus)? {
            if address.to_le_bytes()[0] == FAMILY_CODE {
                sensors.push(Self::new(address)?);
            }
        }
        Ok(sensors)
    }

    pub fn address(&self) -> u64 {
        self.address
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub const fn metadata() -> SensorMetadata {
        SensorMetadata {
            name: "temperature",
            device_class: Some("temperature"),
            unit: Some("°C"),
        }
    }

    /// Updates the probe's volatile scratchpad configuration register (TH/TL
    /// alarm thresholds are left at `0x00` since software handles alarms).
    pub fn set_resolution<B: OneWireBus>(
        &self,
        bus: &mut B,
        resolution: Resolution,
    ) -> Result<(), Ds18b20Error<B::Error>> {
        bus.reset().map_err(Ds18b20Error::Bus)?;
        let mut frame = [0u8; 13];
        frame[0] = CMD_MATCH_ROM;
        frame[1..9].copy_from_slice(&self.address.to_le_bytes());
        frame[9] = CMD_WRITE_SCRATCHPAD;
        frame[10] = 0x00;
        frame[11] = 0x00;
        frame[12] = resolution.config_byte();
        bus.write(&frame).map_err(Ds18b20Error::Bus)?;
        Ok(())
    }

    /// Reads and CRC-checks the 9-byte scratchpad and decodes the last converted
    /// temperature in C. Call [`start_all_conversions`] and wait for
    /// [`Resolution::conversion_time`] beforehand to trigger a fresh sample.
    pub fn read_celsius<B: OneWireBus>(&self, bus: &mut B) -> Result<f32, Ds18b20Error<B::Error>> {
        bus.reset().map_err(Ds18b20Error::Bus)?;
        let mut frame = [0u8; 10];
        frame[0] = CMD_MATCH_ROM;
        frame[1..9].copy_from_slice(&self.address.to_le_bytes());
        frame[9] = CMD_READ_SCRATCHPAD;
        bus.write(&frame).map_err(Ds18b20Error::Bus)?;

        let mut scratchpad = [0u8; SCRATCHPAD_LEN];
        bus.read(&mut scratchpad).map_err(Ds18b20Error::Bus)?;

        decode_scratchpad(&scratchpad)
    }

    pub fn read<B: OneWireBus>(&self, bus: &mut B) -> Result<Reading, Ds18b20Error<B::Error>> {
        Ok(Reading {
            sensor_id: self.id.clone(),
            value: self.read_celsius(bus)?,
            metadata: Self::metadata(),
        })
    }
}

/// Broadcasts `CONVERT T` (`0x44`) to all probes on the bus simultaneously.
///
/// Returns immediately; sleep for [`Resolution::conversion_time`] before
/// calling [`Ds18b20::read_celsius`] or [`Ds18b20::read`].
pub fn start_all_conversions<B: OneWireBus>(bus: &mut B) -> Result<(), Ds18b20Error<B::Error>> {
    bus.reset().map_err(Ds18b20Error::Bus)?;
    bus.write(&[CMD_SKIP_ROM, CMD_CONVERT_T])
        .map_err(Ds18b20Error::Bus)?;
    Ok(())
}

const SCRATCHPAD_LEN: usize = 9;
/// Raw power-on reset value of the temperature register (+85 C).
const RAW_POWER_ON_RESET: i16 = 0x0550;
/// Signed 12.4 fixed-point LSB (1/16 C).
const CELSIUS_PER_LSB: f32 = 0.0625;
/// DS18B20 datasheet operating temperature range (C).
const VALID_TEMP_RANGE_C: std::ops::RangeInclusive<f32> = -55.0..=125.0;
/// Dallas/Maxim 1-Wire CRC-8 reflected polynomial (`x^8 + x^5 + x^4 + 1`).
const CRC8_POLY: u8 = 0x8C;

/// Validates a 9-byte DS18B20 scratchpad (uniform-data check, CRC-8, power-on
/// reset value, datasheet range) and decodes the signed 12.4 fixed-point
/// temperature in C (LSB = 1/16 C).
pub fn decode_scratchpad<E>(scratchpad: &[u8; SCRATCHPAD_LEN]) -> Result<f32, Ds18b20Error<E>> {
    if scratchpad.iter().all(|&b| b == 0x00) || scratchpad.iter().all(|&b| b == 0xFF) {
        return Err(Ds18b20Error::NoData);
    }

    let expected = crc8(&scratchpad[..8]);
    let actual = scratchpad[8];
    if expected != actual {
        return Err(Ds18b20Error::CrcMismatch { expected, actual });
    }

    let raw = i16::from_le_bytes([scratchpad[0], scratchpad[1]]);
    if raw == RAW_POWER_ON_RESET {
        return Err(Ds18b20Error::PowerOnReset);
    }

    let mask = match (scratchpad[4] >> 5) & 0x03 {
        0 => !0x07_i16,
        1 => !0x03_i16,
        2 => !0x01_i16,
        _ => !0x00_i16,
    };

    let masked = raw & mask;
    let celsius = f32::from(masked) * CELSIUS_PER_LSB;
    if !celsius.is_finite() || !VALID_TEMP_RANGE_C.contains(&celsius) {
        return Err(Ds18b20Error::OutOfRange { raw: masked });
    }

    Ok(celsius)
}

/// Dallas/Maxim 1-Wire CRC-8 (`x^8 + x^5 + x^4 + 1`, LSB-first polynomial `0x8C`).
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        let mut current = byte;
        for _ in 0..8 {
            let mix = (crc ^ current) & 0x01;
            crc >>= 1;
            if mix != 0 {
                crc ^= CRC8_POLY;
            }
            current >>= 1;
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::test_support::{scratchpad_with_crc, FakeOneWire};

    #[test]
    fn end_to_end_discover_configure_convert_and_read() {
        let probe_a = 0xAA00_0000_0000_0128_u64;
        let probe_b = 0xBB00_0000_0000_0228_u64;
        let non_ds18b20 = 0xCC00_0000_0000_0310_u64; // DS18S20 family 0x10

        let mut bus = FakeOneWire::default();
        bus.add_probe(probe_a, 0x0191, Resolution::Bits12); // 25.0625 C
        bus.add_probe(probe_b, 0x0197, Resolution::Bits12); // 25.4375 C (25.0 C at 9-bit)
        bus.other_devices.push(non_ds18b20);

        let sensors = Ds18b20::discover(&mut bus).unwrap();
        assert_eq!(sensors.len(), 2);
        assert_eq!(sensors[0].address(), probe_a);
        assert_eq!(sensors[1].address(), probe_b);

        sensors[1]
            .set_resolution(&mut bus, Resolution::Bits9)
            .unwrap();
        start_all_conversions(&mut bus).unwrap();
        assert_eq!(bus.conversions, 1);

        let reading_a = sensors[0].read(&mut bus).unwrap();
        let reading_b = sensors[1].read(&mut bus).unwrap();

        assert_eq!(reading_a.sensor_id, format!("temperature_{probe_a:016X}"));
        assert_eq!(reading_a.value, 25.0625);
        assert_eq!(reading_a.metadata.unit, Some("°C"));
        assert_eq!(reading_b.value, 25.0);
    }

    #[test]
    fn crc8_matches_maxim_datasheet_vector() {
        let rom = [0x02, 0x1C, 0xB8, 0x01, 0x00, 0x00, 0x00];
        assert_eq!(crc8(&rom), 0xA2);
    }

    #[test]
    fn decode_scratchpad_matches_datasheet_temperatures() {
        // Datasheet table, minus +85 C which is the power-on reset value.
        let cases: &[(u16, f32)] = &[
            (0x07D0, 125.0),
            (0x0191, 25.0625),
            (0x0008, 0.5),
            (0x0000, 0.0),
            (0xFFF8, -0.5),
            (0xFF5E, -10.125),
            (0xFE6F, -25.0625),
            (0xFC90, -55.0),
        ];

        for &(raw_u16, expected_c) in cases {
            let frame = scratchpad_with_crc(raw_u16 as i16, Resolution::Bits12);
            let actual = decode_scratchpad::<Infallible>(&frame).unwrap();
            assert_eq!(actual, expected_c, "raw=0x{raw_u16:04X}");
        }
    }

    #[test]
    fn decode_scratchpad_masks_undefined_lsbs_at_lower_resolutions() {
        let noisy_raw = 0x0197_i16;
        let decode = |res| decode_scratchpad::<Infallible>(&scratchpad_with_crc(noisy_raw, res));

        assert_eq!(decode(Resolution::Bits9).unwrap(), 25.0);
        assert_eq!(decode(Resolution::Bits10).unwrap(), 25.25);
        assert_eq!(decode(Resolution::Bits11).unwrap(), 25.375);
        assert_eq!(decode(Resolution::Bits12).unwrap(), 25.4375);
    }

    #[test]
    fn decode_scratchpad_rejects_corrupted_byte() {
        let mut frame = scratchpad_with_crc(0x0191, Resolution::Bits12);
        let original_crc = frame[8];
        frame[0] ^= 0x01;

        match decode_scratchpad::<Infallible>(&frame).unwrap_err() {
            Ds18b20Error::CrcMismatch { expected, actual } => {
                assert_eq!(actual, original_crc);
                assert_ne!(expected, actual);
            }
            other => panic!("expected CrcMismatch, got {other:?}"),
        }
    }

    #[test]
    fn decode_scratchpad_rejects_uniform_data_that_could_pass_crc() {
        assert_eq!(
            decode_scratchpad::<Infallible>(&[0x00; 9]),
            Err(Ds18b20Error::NoData)
        );
        assert_eq!(
            decode_scratchpad::<Infallible>(&[0xFF; 9]),
            Err(Ds18b20Error::NoData)
        );
    }

    #[test]
    fn decode_scratchpad_rejects_power_on_reset_value() {
        let frame = scratchpad_with_crc(0x0550, Resolution::Bits12);
        assert_eq!(
            decode_scratchpad::<Infallible>(&frame),
            Err(Ds18b20Error::PowerOnReset)
        );
    }

    #[test]
    fn decode_scratchpad_rejects_out_of_datasheet_range() {
        let too_hot = 0x07D1_u16 as i16; // +125.0625 C
        let too_cold = 0xFC8F_u16 as i16; // -55.0625 C

        assert_eq!(
            decode_scratchpad::<Infallible>(&scratchpad_with_crc(too_hot, Resolution::Bits12)),
            Err(Ds18b20Error::OutOfRange { raw: too_hot })
        );
        assert_eq!(
            decode_scratchpad::<Infallible>(&scratchpad_with_crc(too_cold, Resolution::Bits12)),
            Err(Ds18b20Error::OutOfRange { raw: too_cold })
        );
    }

    #[test]
    fn new_rejects_non_ds18b20_family_code() {
        let err = Ds18b20::new::<Infallible>(0xCC00_0000_0000_0310).unwrap_err();
        assert_eq!(
            err,
            Ds18b20Error::InvalidFamilyCode {
                expected: FAMILY_CODE,
                actual: 0x10,
            }
        );
    }

    #[test]
    fn error_source_exposes_only_bus_errors() {
        use std::error::Error as _;

        use crate::test_support::NoPresence;

        let bus_err = Ds18b20Error::Bus(NoPresence);
        assert!(bus_err.source().is_some());
        assert!(Ds18b20Error::<NoPresence>::NoData.source().is_none());
        assert!(Ds18b20Error::<NoPresence>::PowerOnReset.source().is_none());
        assert!(Ds18b20Error::<NoPresence>::OutOfRange { raw: 0x07D1 }
            .source()
            .is_none());
    }
}
