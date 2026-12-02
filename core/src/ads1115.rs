use std::fmt;
use std::time::Duration;

use crate::i2c::I2cBus;

pub(crate) const REG_CONVERSION: u8 = 0x00;
pub(crate) const REG_CONFIG: u8 = 0x01;

/// Bit 15 of the config register: write `1` to start a single-shot conversion;
/// reads `1` when the device is idle / conversion is complete.
pub(crate) const CONFIG_OS_BIT: u16 = 0x8000;
/// Bit 8: single-shot power-down operating mode.
const CONFIG_MODE_SINGLE_SHOT: u16 = 0x0100;
/// Bits 1:0 = `11` disables the alert/ready comparator.
const CONFIG_COMP_DISABLE: u16 = 0x0003;

/// ADS1115 7-bit I2C address, selected by the `ADDR` pin strapping.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Address {
    Gnd = 0x48,
    Vdd = 0x49,
    Sda = 0x4A,
    Scl = 0x4B,
}

impl Address {
    pub const fn raw(self) -> u8 {
        self as u8
    }
}

/// Single-ended analog input channel (`AINx` referenced to GND).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Channel {
    A0,
    A1,
    A2,
    A3,
}

impl Channel {
    const fn mux_bits(self) -> u16 {
        match self {
            Self::A0 => 0x4000,
            Self::A1 => 0x5000,
            Self::A2 => 0x6000,
            Self::A3 => 0x7000,
        }
    }
}

/// Programmable gain amplifier full-scale input range.
///
/// The input pin must never exceed `VDD + 0.3 V` regardless of the selected
/// full-scale range (e.g. `Fs4_096V` on a 3.3 V rail still caps safely at 3.3 V).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Gain {
    Fs6_144V,
    Fs4_096V,
    Fs2_048V,
    Fs1_024V,
    Fs0_512V,
    Fs0_256V,
}

impl Gain {
    const fn pga_bits(self) -> u16 {
        match self {
            Self::Fs6_144V => 0x0000,
            Self::Fs4_096V => 0x0200,
            Self::Fs2_048V => 0x0400,
            Self::Fs1_024V => 0x0600,
            Self::Fs0_512V => 0x0800,
            Self::Fs0_256V => 0x0A00,
        }
    }

    pub const fn full_scale_mv(self) -> f32 {
        match self {
            Self::Fs6_144V => 6144.0,
            Self::Fs4_096V => 4096.0,
            Self::Fs2_048V => 2048.0,
            Self::Fs1_024V => 1024.0,
            Self::Fs0_512V => 512.0,
            Self::Fs0_256V => 256.0,
        }
    }

    /// Millivolts per least-significant bit (`full_scale_mv / 2^15`).
    pub const fn mv_per_lsb(self) -> f32 {
        self.full_scale_mv() / 32_768.0
    }
}

/// ADS1115 ADC conversion rate (samples per second).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DataRate {
    Sps8,
    Sps16,
    Sps32,
    Sps64,
    Sps128,
    Sps250,
    Sps475,
    Sps860,
}

impl DataRate {
    const fn dr_bits(self) -> u16 {
        match self {
            Self::Sps8 => 0x0000,
            Self::Sps16 => 0x0020,
            Self::Sps32 => 0x0040,
            Self::Sps64 => 0x0060,
            Self::Sps128 => 0x0080,
            Self::Sps250 => 0x00A0,
            Self::Sps475 => 0x00C0,
            Self::Sps860 => 0x00E0,
        }
    }

    /// Worst-case single-shot conversion duration, including the datasheet's
    /// +/-10% internal oscillator tolerance plus a small scheduling margin.
    pub const fn conversion_time(self) -> Duration {
        match self {
            Self::Sps8 => Duration::from_millis(140),
            Self::Sps16 => Duration::from_millis(70),
            Self::Sps32 => Duration::from_millis(36),
            Self::Sps64 => Duration::from_millis(19),
            Self::Sps128 => Duration::from_millis(10),
            Self::Sps250 => Duration::from_millis(6),
            Self::Sps475 => Duration::from_millis(4),
            Self::Sps860 => Duration::from_millis(3),
        }
    }
}

/// Errors produced by [`Ads1115`] conversions.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Ads1115Error<E> {
    Bus(E),
    /// Conversion register was read while the `OS` bit still indicated busy.
    ConversionNotReady,
    /// Conversion saturated at the positive or negative full-scale rail
    /// (`i16::MAX` or `i16::MIN`), indicating over-voltage or a shorted input.
    Saturated {
        raw: i16,
    },
}

impl<E: fmt::Display> fmt::Display for Ads1115Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bus(err) => write!(f, "I2C bus error: {err}"),
            Self::ConversionNotReady => f.write_str("ADS1115 conversion not ready"),
            Self::Saturated { raw } => write!(f, "ADS1115 input saturated (raw={raw})"),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for Ads1115Error<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bus(err) => Some(err),
            Self::ConversionNotReady | Self::Saturated { .. } => None,
        }
    }
}

/// Pure-Rust TI ADS1115 16-bit I2C ADC driver operating in single-shot mode.
///
/// Call [`Self::start_conversion`], wait the returned [`Duration`], and then
/// call [`Self::read_voltage_mv`]. Keeping the wait outside `core/` avoids
/// sleeping in library code and makes host tests deterministic.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Ads1115 {
    address: Address,
    gain: Gain,
    data_rate: DataRate,
}

impl Ads1115 {
    pub const fn new(address: Address, gain: Gain, data_rate: DataRate) -> Self {
        Self {
            address,
            gain,
            data_rate,
        }
    }

    pub const fn address(&self) -> Address {
        self.address
    }

    pub const fn gain(&self) -> Gain {
        self.gain
    }

    pub const fn data_rate(&self) -> DataRate {
        self.data_rate
    }

    /// Triggers one single-shot conversion on `channel` and returns the
    /// duration the caller should wait before reading the result.
    pub fn start_conversion<B: I2cBus>(
        &self,
        bus: &mut B,
        channel: Channel,
    ) -> Result<Duration, Ads1115Error<B::Error>> {
        let cfg = CONFIG_OS_BIT
            | channel.mux_bits()
            | self.gain.pga_bits()
            | CONFIG_MODE_SINGLE_SHOT
            | self.data_rate.dr_bits()
            | CONFIG_COMP_DISABLE;
        let [msb, lsb] = cfg.to_be_bytes();
        bus.write(self.address.raw(), &[REG_CONFIG, msb, lsb])
            .map_err(Ads1115Error::Bus)?;
        Ok(self.data_rate.conversion_time())
    }

    /// Returns `true` when the ADC reports no conversion in progress (`OS = 1`).
    pub fn is_ready<B: I2cBus>(&self, bus: &mut B) -> Result<bool, Ads1115Error<B::Error>> {
        let mut buf = [0u8; 2];
        bus.write_read(self.address.raw(), &[REG_CONFIG], &mut buf)
            .map_err(Ads1115Error::Bus)?;
        Ok((u16::from_be_bytes(buf) & CONFIG_OS_BIT) != 0)
    }

    /// Reads the completed conversion in millivolts. Fails if the conversion
    /// is still running or if the sample hit the full-scale saturation rail.
    pub fn read_voltage_mv<B: I2cBus>(&self, bus: &mut B) -> Result<f32, Ads1115Error<B::Error>> {
        if !self.is_ready(bus)? {
            return Err(Ads1115Error::ConversionNotReady);
        }
        let mut buf = [0u8; 2];
        bus.write_read(self.address.raw(), &[REG_CONVERSION], &mut buf)
            .map_err(Ads1115Error::Bus)?;
        let raw = i16::from_be_bytes(buf);
        if raw == i16::MAX || raw == i16::MIN {
            return Err(Ads1115Error::Saturated { raw });
        }
        Ok(f32::from(raw) * self.gain.mv_per_lsb())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::test_support::{FakeI2c, I2cNack};

    #[test]
    fn start_conversion_writes_expected_single_shot_config_word() {
        let mut bus = FakeI2c::new(Address::Gnd.raw());
        let adc = Ads1115::new(Address::Gnd, Gain::Fs4_096V, DataRate::Sps128);

        let wait = adc.start_conversion(&mut bus, Channel::A0).unwrap();

        assert_eq!(wait, Duration::from_millis(10));
        // OS=1 (0x8000) | A0 (0x4000) | FS4.096 (0x0200) | SingleShot (0x0100)
        // | 128 SPS (0x0080) | CompDisable (0x0003) = 0xC383
        assert_eq!(bus.last_config, Some(0xC383));
    }

    #[test]
    fn reads_millivolts_across_channels_and_gains() {
        let mut bus = FakeI2c::new(Address::Gnd.raw());
        // 12000 * 0.125 mV = 1500.0 mV (nominal DFRobot Gravity V2 pH 7.0)
        bus.set_channel_raw(Channel::A0, 12_000);
        // 16260 * 0.125 mV = 2032.5 mV (near nominal DFRobot Gravity V2 pH 4.0)
        bus.set_channel_raw(Channel::A2, 16_260);

        let adc = Ads1115::new(Address::Gnd, Gain::Fs4_096V, DataRate::Sps128);

        adc.start_conversion(&mut bus, Channel::A0).unwrap();
        assert_eq!(adc.read_voltage_mv(&mut bus).unwrap(), 1500.0);

        adc.start_conversion(&mut bus, Channel::A2).unwrap();
        assert_eq!(adc.read_voltage_mv(&mut bus).unwrap(), 2032.5);

        // Verify another gain scaling (Fs2_048V => 0.0625 mV/LSB).
        let adc_2v = Ads1115::new(Address::Gnd, Gain::Fs2_048V, DataRate::Sps64);
        bus.set_channel_raw(Channel::A1, 16_000);
        adc_2v.start_conversion(&mut bus, Channel::A1).unwrap();
        assert_eq!(adc_2v.read_voltage_mv(&mut bus).unwrap(), 1000.0);
    }

    #[test]
    fn rejects_read_while_conversion_is_busy() {
        let mut bus = FakeI2c::new(Address::Gnd.raw());
        bus.ready = false;
        let adc = Ads1115::new(Address::Gnd, Gain::Fs4_096V, DataRate::Sps128);

        adc.start_conversion(&mut bus, Channel::A0).unwrap();
        assert_eq!(
            adc.read_voltage_mv(&mut bus),
            Err(Ads1115Error::ConversionNotReady)
        );
    }

    #[test]
    fn rejects_saturated_full_scale_readings() {
        let mut bus = FakeI2c::new(Address::Gnd.raw());
        let adc = Ads1115::new(Address::Gnd, Gain::Fs4_096V, DataRate::Sps128);

        bus.set_channel_raw(Channel::A0, i16::MAX);
        adc.start_conversion(&mut bus, Channel::A0).unwrap();
        assert_eq!(
            adc.read_voltage_mv(&mut bus),
            Err(Ads1115Error::Saturated { raw: i16::MAX })
        );

        bus.set_channel_raw(Channel::A0, i16::MIN);
        adc.start_conversion(&mut bus, Channel::A0).unwrap();
        assert_eq!(
            adc.read_voltage_mv(&mut bus),
            Err(Ads1115Error::Saturated { raw: i16::MIN })
        );
    }

    #[test]
    fn propagates_bus_errors_and_exposes_source() {
        let mut bus = FakeI2c::new(Address::Vdd.raw());
        // Wrong address triggers NACK.
        let adc = Ads1115::new(Address::Gnd, Gain::Fs4_096V, DataRate::Sps128);

        let err = adc.start_conversion(&mut bus, Channel::A0).unwrap_err();
        assert_eq!(err, Ads1115Error::Bus(I2cNack));
        assert!(err.source().is_some());

        let ready_err: Ads1115Error<I2cNack> = Ads1115Error::ConversionNotReady;
        assert!(ready_err.source().is_none());
    }
}
