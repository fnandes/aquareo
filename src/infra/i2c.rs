use std::time::Duration;

use aquareo_core::i2c::I2cBus;
use esp_idf_svc::hal::delay::{TickType, TickType_t};
use esp_idf_svc::hal::gpio::{InputPin, OutputPin};
use esp_idf_svc::hal::i2c::{I2c, I2cConfig, I2cDriver};
use esp_idf_svc::hal::peripheral::Peripheral;
use esp_idf_svc::hal::units::Hertz;
use esp_idf_svc::sys::EspError;

/// ESP-IDF master [`I2cBus`] adapter wrapping [`I2cDriver`].
pub struct EspI2c<'a> {
    driver: I2cDriver<'a>,
    timeout_ticks: TickType_t,
}

impl<'a> EspI2c<'a> {
    pub fn new<I: I2c>(
        i2c: impl Peripheral<P = I> + 'a,
        sda: impl Peripheral<P = impl InputPin + OutputPin> + 'a,
        scl: impl Peripheral<P = impl InputPin + OutputPin> + 'a,
        frequency_hz: u32,
        timeout: Duration,
    ) -> Result<Self, EspError> {
        let cfg = I2cConfig::new().baudrate(Hertz(frequency_hz));
        let driver = I2cDriver::new(i2c, sda, scl, &cfg)?;
        let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        Ok(Self {
            driver,
            timeout_ticks: TickType::new_millis(timeout_ms).ticks(),
        })
    }
}

impl I2cBus for EspI2c<'_> {
    type Error = EspError;

    fn write(&mut self, addr: u8, bytes: &[u8]) -> Result<(), Self::Error> {
        self.driver.write(addr, bytes, self.timeout_ticks)
    }

    fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), Self::Error> {
        self.driver.read(addr, buf, self.timeout_ticks)
    }

    fn write_read(&mut self, addr: u8, write: &[u8], read: &mut [u8]) -> Result<(), Self::Error> {
        self.driver
            .write_read(addr, write, read, self.timeout_ticks)
    }
}
