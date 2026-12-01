use aquareo_core::ds18b20::OneWireBus;
use esp_idf_svc::hal::gpio::{InputPin, OutputPin};
use esp_idf_svc::hal::onewire::OWDriver;
use esp_idf_svc::hal::peripheral::Peripheral;
use esp_idf_svc::hal::rmt::RmtChannel;
use esp_idf_svc::sys::EspError;

/// ESP-IDF RMT-backed [`OneWireBus`] adapter wrapping [`OWDriver`].
pub struct EspOneWire<'a> {
    driver: OWDriver<'a>,
}

impl<'a> EspOneWire<'a> {
    pub fn new<C: RmtChannel>(
        pin: impl Peripheral<P = impl InputPin + OutputPin> + 'a,
        channel: impl Peripheral<P = C> + 'a,
    ) -> Result<Self, EspError> {
        Ok(Self {
            driver: OWDriver::new(pin, channel)?,
        })
    }
}

impl OneWireBus for EspOneWire<'_> {
    type Error = EspError;

    fn reset(&mut self) -> Result<(), Self::Error> {
        self.driver.reset()
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Self::Error> {
        self.driver.write(data)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<(), Self::Error> {
        self.driver.read(buf)
    }

    fn search(&mut self) -> Result<Vec<u64>, Self::Error> {
        let mut addresses = Vec::new();
        for entry in self.driver.search()? {
            addresses.push(entry?.address());
        }
        Ok(addresses)
    }
}
