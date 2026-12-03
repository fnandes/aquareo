use std::thread;
use std::time::Instant;

use anyhow::Context;
use aquareo_core::ads1115::{Ads1115, Ads1115Error, Channel};
use aquareo_core::i2c::I2cBus;
use aquareo_core::ph::{AnalogPhSensor, PhCalibration, PhSensor, VoltageReader, PH_METADATA};
use aquareo_core::sensor::Reading;
use aquareo_core::state::SensorTable;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use log::{debug, error, info};

use crate::config;
use crate::infra::i2c::EspI2c;
use crate::infra::mqtt::MqttService;
use crate::infra::storage::NvsStorage;

/// Single-channel [`VoltageReader`] driving an [`Ads1115`] over any [`I2cBus`].
#[derive(Debug)]
pub struct Ads1115Channel<B> {
    bus: B,
    adc: Ads1115,
    channel: Channel,
}

impl<B> Ads1115Channel<B> {
    pub const fn new(bus: B, adc: Ads1115, channel: Channel) -> Self {
        Self { bus, adc, channel }
    }
}

impl<B: I2cBus> VoltageReader for Ads1115Channel<B>
where
    B::Error: std::error::Error + 'static,
{
    type Error = Ads1115Error<B::Error>;

    fn read_voltage_mv(&mut self) -> Result<f32, Self::Error> {
        let wait = self.adc.start_conversion(&mut self.bus, self.channel)?;
        thread::sleep(wait);
        self.adc.read_voltage_mv(&mut self.bus)
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum PollState {
    Init,
    Healthy,
    Failing,
}

/// Control-loop owner for the analog pH probe (DFRobot Gravity V2 + ADS1115),
/// handling NVS calibration loading, state-change error logging, and publishing.
pub struct PhRunner {
    sensor: AnalogPhSensor<Ads1115Channel<EspI2c<'static>>>,
    state: PollState,
}

impl PhRunner {
    pub fn start(i2c: EspI2c<'static>, nvs: EspDefaultNvsPartition) -> anyhow::Result<Self> {
        let storage = NvsStorage::new(nvs).context("opening NVS storage for pH calibration")?;
        let calibration = match storage
            .load_ph_calibration()
            .context("loading pH calibration")?
        {
            Some(cal) => {
                let a = cal.point_a();
                let b = cal.point_b();
                info!(
                    "Loaded pH calibration from NVS: ({:.2} pH @ {:.2} mV, {:.2} pH @ {:.2} mV)",
                    a.ph, a.voltage_mv, b.ph, b.voltage_mv
                );
                cal
            }
            None => {
                info!("No pH calibration in NVS; using DFRobot Gravity V2 defaults");
                PhCalibration::dfrobot_gravity_v2()
            }
        };

        let adc = Ads1115::new(
            config::PH_ADS1115_ADDRESS,
            config::PH_ADS1115_GAIN,
            config::PH_ADS1115_DATA_RATE,
        );
        let channel = Ads1115Channel::new(i2c, adc, config::PH_ADS1115_CHANNEL);
        let sensor = AnalogPhSensor::new(
            config::PH_SENSOR_ID,
            channel,
            calibration,
            config::PH_SAMPLE_COUNT,
        )
        .context("initializing analog pH sensor")?;

        Ok(Self {
            sensor,
            state: PollState::Init,
        })
    }

    pub fn register(&self, sensors: &mut SensorTable, mqtt: Option<&MqttService>) {
        sensors.register(self.sensor.id(), self.sensor.metadata());
        if let Some(service) = mqtt {
            service.register_sensor(self.sensor.id(), self.sensor.metadata());
        }
    }

    pub fn poll(&mut self, sensors: &mut SensorTable, mqtt: Option<&MqttService>) {
        let now = Instant::now();
        let temp_c = sensors.fresh_mean_for_class("temperature", now);

        match self.sensor.read_sample(temp_c) {
            Ok(sample) => {
                let sensor_id = self.sensor.id();
                match self.state {
                    PollState::Failing => {
                        info!(
                            "[{sensor_id}] read recovered ({:.2} pH, {:.2} mV)",
                            sample.ph, sample.voltage_mv
                        );
                    }
                    PollState::Init => {
                        info!(
                            "[{sensor_id}] {:.2} pH ({:.2} mV)",
                            sample.ph, sample.voltage_mv
                        );
                    }
                    PollState::Healthy => {
                        debug!(
                            "[{sensor_id}] {:.2} pH ({:.2} mV)",
                            sample.ph, sample.voltage_mv
                        );
                    }
                }
                self.state = PollState::Healthy;

                sensors.record_value(sensor_id, sample.ph, PH_METADATA, Instant::now());
                if let Some(service) = mqtt.filter(|s| s.is_connected()) {
                    service.publish_reading(Reading {
                        sensor_id: sensor_id.to_owned(),
                        value: sample.ph,
                        metadata: PH_METADATA,
                    });
                }
            }
            Err(err) => match self.state {
                PollState::Init | PollState::Healthy => {
                    error!("[{}] read failed: {err}", self.sensor.id());
                    self.state = PollState::Failing;
                }
                PollState::Failing => {
                    debug!("[{}] read still failing: {err}", self.sensor.id());
                }
            },
        }
    }
}
