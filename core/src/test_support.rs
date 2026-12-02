//! In-memory test doubles shared by core unit tests.

use std::collections::{HashMap, VecDeque};
use std::fmt;

use crate::ads1115::{Channel, CONFIG_OS_BIT, REG_CONFIG, REG_CONVERSION};
use crate::ds18b20::{
    crc8, OneWireBus, Resolution, CMD_CONVERT_T, CMD_MATCH_ROM, CMD_READ_SCRATCHPAD, CMD_SKIP_ROM,
    CMD_WRITE_SCRATCHPAD,
};
use crate::i2c::I2cBus;
use crate::ph::VoltageReader;

/// Bus error returned when no device answers the reset pulse.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NoPresence;

impl fmt::Display for NoPresence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no 1-Wire presence pulse")
    }
}

impl std::error::Error for NoPresence {}

/// In-memory 1-Wire bus simulating DS18B20 probes. Reads addressed to a
/// missing probe return all `0xFF`, like a real idle bus held high by the pull-up.
#[derive(Debug, Default)]
pub struct FakeOneWire {
    pub scratchpads: HashMap<u64, [u8; 9]>,
    pub other_devices: Vec<u64>,
    pub conversions: u32,
    selected: Option<u64>,
}

impl FakeOneWire {
    /// Adds a probe, or replaces its current temperature if already present.
    pub fn add_probe(&mut self, addr: u64, raw_temp: i16, res: Resolution) {
        self.scratchpads
            .insert(addr, scratchpad_with_crc(raw_temp, res));
    }

    pub fn remove_probe(&mut self, addr: u64) {
        self.scratchpads.remove(&addr);
    }
}

impl OneWireBus for FakeOneWire {
    type Error = NoPresence;

    fn reset(&mut self) -> Result<(), Self::Error> {
        if self.scratchpads.is_empty() && self.other_devices.is_empty() {
            return Err(NoPresence);
        }
        self.selected = None;
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Self::Error> {
        match data {
            [CMD_SKIP_ROM, CMD_CONVERT_T] => {
                self.conversions += 1;
            }
            [CMD_MATCH_ROM, a0, a1, a2, a3, a4, a5, a6, a7, CMD_WRITE_SCRATCHPAD, th, tl, cfg] => {
                let addr = u64::from_le_bytes([*a0, *a1, *a2, *a3, *a4, *a5, *a6, *a7]);
                if let Some(sp) = self.scratchpads.get_mut(&addr) {
                    sp[2] = *th;
                    sp[3] = *tl;
                    sp[4] = *cfg;
                    sp[8] = crc8(&sp[..8]);
                }
            }
            [CMD_MATCH_ROM, a0, a1, a2, a3, a4, a5, a6, a7, CMD_READ_SCRATCHPAD] => {
                let addr = u64::from_le_bytes([*a0, *a1, *a2, *a3, *a4, *a5, *a6, *a7]);
                self.selected = Some(addr);
            }
            _ => panic!("unexpected 1-Wire frame: {data:02X?}"),
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<(), Self::Error> {
        let addr = self.selected.expect("read without MATCH ROM");
        match self.scratchpads.get(&addr) {
            Some(sp) => buf.copy_from_slice(sp),
            None => buf.fill(0xFF),
        }
        Ok(())
    }

    fn search(&mut self) -> Result<Vec<u64>, Self::Error> {
        let mut all: Vec<u64> = self.scratchpads.keys().copied().collect();
        all.sort_unstable();
        all.extend_from_slice(&self.other_devices);
        Ok(all)
    }
}

/// Builds a valid DS18B20 scratchpad (with CRC) for the given raw temperature.
pub fn scratchpad_with_crc(raw: i16, resolution: Resolution) -> [u8; 9] {
    let [lsb, msb] = raw.to_le_bytes();
    let mut buf = [
        lsb,
        msb,
        0x4B,
        0x46,
        resolution.config_byte(),
        0xFF,
        0x0C,
        0x10,
        0x00,
    ];
    buf[8] = crc8(&buf[..8]);
    buf
}

/// Bus error returned when no I2C device acknowledges the addressed slave.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct I2cNack;

impl fmt::Display for I2cNack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("I2C NACK")
    }
}

impl std::error::Error for I2cNack {}

/// In-memory I2C bus simulating a single ADS1115 device.
#[derive(Debug)]
pub struct FakeI2c {
    addr: u8,
    channels: [i16; 4],
    pub ready: bool,
    pub last_config: Option<u16>,
    active_channel: usize,
}

impl FakeI2c {
    pub fn new(addr: u8) -> Self {
        Self {
            addr,
            channels: [0; 4],
            ready: true,
            last_config: None,
            active_channel: 0,
        }
    }

    pub fn set_channel_raw(&mut self, channel: Channel, raw: i16) {
        let idx = match channel {
            Channel::A0 => 0,
            Channel::A1 => 1,
            Channel::A2 => 2,
            Channel::A3 => 3,
        };
        self.channels[idx] = raw;
    }
}

impl I2cBus for FakeI2c {
    type Error = I2cNack;

    fn write(&mut self, addr: u8, bytes: &[u8]) -> Result<(), Self::Error> {
        if addr != self.addr {
            return Err(I2cNack);
        }
        match bytes {
            [REG_CONFIG, msb, lsb] => {
                let cfg = u16::from_be_bytes([*msb, *lsb]);
                self.last_config = Some(cfg);
                let mux = (cfg >> 12) & 0x07;
                if let Some(ch) = mux.checked_sub(4) {
                    self.active_channel = usize::from(ch);
                }
            }
            _ => panic!("unexpected ADS1115 I2C write: {bytes:02X?}"),
        }
        Ok(())
    }

    fn read(&mut self, addr: u8, _buf: &mut [u8]) -> Result<(), Self::Error> {
        if addr != self.addr {
            return Err(I2cNack);
        }
        Ok(())
    }

    fn write_read(&mut self, addr: u8, write: &[u8], read: &mut [u8]) -> Result<(), Self::Error> {
        if addr != self.addr {
            return Err(I2cNack);
        }
        match (write, read.len()) {
            ([REG_CONFIG], 2) => {
                let base = self.last_config.unwrap_or(0) & !CONFIG_OS_BIT;
                let word = if self.ready {
                    base | CONFIG_OS_BIT
                } else {
                    base
                };
                read.copy_from_slice(&word.to_be_bytes());
            }
            ([REG_CONVERSION], 2) => {
                let raw = self.channels[self.active_channel];
                read.copy_from_slice(&raw.to_be_bytes());
            }
            _ => panic!("unexpected ADS1115 I2C write_read: {write:02X?}"),
        }
        Ok(())
    }
}

/// Synthetic error returned by [`FakeVoltageReader`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FakeVoltageError;

impl fmt::Display for FakeVoltageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("simulated ADC failure")
    }
}

impl std::error::Error for FakeVoltageError {}

/// In-memory [`VoltageReader`] replaying scripted millivolt samples.
#[derive(Debug)]
pub struct FakeVoltageReader {
    samples: VecDeque<Result<f32, FakeVoltageError>>,
}

impl FakeVoltageReader {
    pub fn from_samples(values: impl IntoIterator<Item = f32>) -> Self {
        Self {
            samples: values.into_iter().map(Ok).collect(),
        }
    }

    pub fn failing() -> Self {
        Self {
            samples: VecDeque::from([Err(FakeVoltageError)]),
        }
    }
}

impl VoltageReader for FakeVoltageReader {
    type Error = FakeVoltageError;

    fn read_voltage_mv(&mut self) -> Result<f32, Self::Error> {
        self.samples.pop_front().unwrap_or(Err(FakeVoltageError))
    }
}
