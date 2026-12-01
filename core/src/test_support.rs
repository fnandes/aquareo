//! In-memory test doubles shared by core unit tests.

use std::collections::HashMap;
use std::fmt;

use crate::ds18b20::{
    crc8, OneWireBus, Resolution, CMD_CONVERT_T, CMD_MATCH_ROM, CMD_READ_SCRATCHPAD, CMD_SKIP_ROM,
    CMD_WRITE_SCRATCHPAD,
};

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
