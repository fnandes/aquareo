use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::Context;
use aquareo_core::config::MqttConfig;
use aquareo_core::mqtt::{HaDiscovery, MqttMessage, PAYLOAD_OFFLINE, PAYLOAD_ONLINE};
use aquareo_core::sensor::{Reading, SensorMetadata};
use esp_idf_svc::mqtt::client::{
    EspMqttClient, EventPayload, LwtConfiguration, MqttClientConfiguration, QoS,
};
use log::{error, info, warn};

use crate::config;

/// Work items for the MQTT worker thread.
enum Outgoing {
    /// Re-check the pending flags in [`Shared`].
    Wake,
    Reading(Reading),
}

/// State shared between the MQTT event callback, the worker thread and callers.
///
/// The event callback runs on the ESP-IDF MQTT task and must never block
/// (a blocking publish from there would deadlock), so it only flips these
/// flags and nudges the worker with a non-blocking `try_send`.
#[derive(Default)]
struct Shared {
    connected: AtomicBool,
    subscribe_pending: AtomicBool,
    announce_pending: AtomicBool,
    sensors: Mutex<Vec<(String, SensorMetadata)>>,
}

/// ESP-IDF MQTT client adapter driving [`HaDiscovery`] and broker LWT availability.
///
/// All topic formatting and network I/O happen on a dedicated worker thread fed
/// by a bounded queue, so callers (the control loop) never block on the broker.
pub struct MqttService {
    tx: SyncSender<Outgoing>,
    shared: Arc<Shared>,
}

impl MqttService {
    /// Starts the client and worker. The ESP-IDF client reconnects on its own,
    /// so this can be called before Wi-Fi is up.
    pub fn start(cfg: &MqttConfig, device_id: String) -> anyhow::Result<Self> {
        let discovery = HaDiscovery::new(
            device_id,
            cfg.discovery_prefix(),
            env!("CARGO_PKG_VERSION"),
            config::SENSOR_STALE_AFTER,
        );
        let broker_url = cfg.broker_url();
        let client_id = discovery.client_id();
        let status_topic = discovery.status_topic();
        let ha_status_topic = discovery.ha_status_topic();

        let mqtt_cfg = MqttClientConfiguration {
            client_id: Some(&client_id),
            username: (!cfg.username().is_empty()).then_some(cfg.username()),
            password: (!cfg.password().is_empty()).then_some(cfg.password()),
            keep_alive_interval: Some(config::MQTT_KEEP_ALIVE),
            lwt: Some(LwtConfiguration {
                topic: &status_topic,
                payload: PAYLOAD_OFFLINE,
                qos: QoS::AtLeastOnce,
                retain: true,
            }),
            ..Default::default()
        };

        let (tx, rx) = mpsc::sync_channel(config::MQTT_QUEUE_DEPTH);
        let shared = Arc::new(Shared::default());

        let cb_shared = Arc::clone(&shared);
        let cb_tx = tx.clone();
        let cb_ha_topic = ha_status_topic.clone();

        info!("Connecting to MQTT broker {broker_url} (client_id={client_id})");
        let client = EspMqttClient::new_cb(&broker_url, &mqtt_cfg, move |event| {
            match event.payload() {
                EventPayload::Connected(_) => {
                    info!("MQTT connected");
                    cb_shared.connected.store(true, Ordering::Relaxed);
                    cb_shared.subscribe_pending.store(true, Ordering::Relaxed);
                    cb_shared.announce_pending.store(true, Ordering::Relaxed);
                }
                EventPayload::Disconnected => {
                    warn!("MQTT disconnected");
                    cb_shared.connected.store(false, Ordering::Relaxed);
                }
                EventPayload::Received {
                    topic: Some(topic),
                    data,
                    ..
                } if topic == cb_ha_topic && data == PAYLOAD_ONLINE => {
                    info!("Home Assistant came online; re-publishing discovery");
                    cb_shared.announce_pending.store(true, Ordering::Relaxed);
                }
                EventPayload::Error(err) => {
                    error!("MQTT client error: {err:?}");
                    return;
                }
                _ => return,
            }
            // A full queue is fine: the worker re-checks the flags after every item.
            let _ = cb_tx.try_send(Outgoing::Wake);
        })
        .context("creating ESP-IDF MQTT client")?;

        let worker = Worker {
            client,
            shared: Arc::clone(&shared),
            discovery,
            ha_status_topic,
        };
        thread::Builder::new()
            .name("mqtt".into())
            .stack_size(config::MQTT_TASK_STACK_SIZE)
            .spawn(move || worker.run(rx))
            .context("spawning MQTT worker thread")?;

        Ok(Self { tx, shared })
    }

    pub fn is_connected(&self) -> bool {
        self.shared.connected.load(Ordering::Relaxed)
    }

    /// Registers a sensor for Home Assistant auto-discovery. It is announced as
    /// soon as the broker is connected, and again on reconnects/HA restarts.
    pub fn register_sensor(&self, sensor_id: &str, metadata: SensorMetadata) {
        {
            let mut sensors = self.shared.sensors.lock().unwrap();
            if sensors.iter().any(|(id, _)| id == sensor_id) {
                return;
            }
            sensors.push((sensor_id.to_owned(), metadata));
        }
        self.shared.announce_pending.store(true, Ordering::Relaxed);
        // A full queue is fine: the worker re-checks announce_pending after every item.
        let _ = self.tx.try_send(Outgoing::Wake);
    }

    /// Queues a sensor measurement for publishing. Never blocks; drops the
    /// reading if offline or if the queue is full.
    pub fn publish_reading(&self, reading: Reading) {
        if !self.is_connected() {
            return;
        }
        match self.tx.try_send(Outgoing::Reading(reading)) {
            Ok(()) => {}
            Err(TrySendError::Full(Outgoing::Reading(reading))) => {
                warn!(
                    "MQTT queue full; dropping reading for {}",
                    reading.sensor_id
                );
            }
            Err(TrySendError::Full(Outgoing::Wake)) => {}
            Err(TrySendError::Disconnected(_)) => {
                error!("MQTT worker channel closed; dropping reading");
            }
        }
    }
}

/// Owns the ESP-IDF client and performs all (blocking) broker I/O.
struct Worker {
    client: EspMqttClient<'static>,
    shared: Arc<Shared>,
    discovery: HaDiscovery,
    ha_status_topic: String,
}

impl Worker {
    fn run(mut self, rx: Receiver<Outgoing>) {
        while let Ok(item) = rx.recv() {
            let connected = self.shared.connected.load(Ordering::Relaxed);
            if !connected {
                continue;
            }

            match item {
                Outgoing::Wake => {}
                Outgoing::Reading(reading) => {
                    let msg = self.discovery.reading_message(&reading);
                    self.publish(&msg, QoS::AtMostOnce, false);
                }
            }
            if self.shared.subscribe_pending.swap(false, Ordering::Relaxed) {
                if let Err(err) = self
                    .client
                    .subscribe(&self.ha_status_topic, QoS::AtLeastOnce)
                {
                    warn!("Failed to subscribe to {}: {err}", self.ha_status_topic);
                }
            }
            if self.shared.announce_pending.swap(false, Ordering::Relaxed) {
                self.announce();
            }
        }
    }

    /// Publishes the retained online status and all discovery configs.
    fn announce(&mut self) {
        let status_topic = self.discovery.status_topic();
        if let Err(err) = self
            .client
            .publish(&status_topic, QoS::AtLeastOnce, true, PAYLOAD_ONLINE)
        {
            error!("Failed to publish online status: {err}");
            return;
        }

        let sensors = self.shared.sensors.lock().unwrap().clone();
        let messages = std::iter::once(self.discovery.status_discovery()).chain(
            sensors
                .iter()
                .map(|(id, metadata)| self.discovery.sensor_discovery(id, *metadata)),
        );
        for msg in messages {
            match msg {
                Ok(msg) => {
                    if publish_message(&mut self.client, &msg, QoS::AtLeastOnce, true) {
                        info!("Published Home Assistant discovery ({})", msg.topic);
                    }
                }
                Err(err) => error!("Failed to serialize HA discovery: {err}"),
            }
        }
    }

    fn publish(&mut self, msg: &MqttMessage, qos: QoS, retain: bool) -> bool {
        publish_message(&mut self.client, msg, qos, retain)
    }
}

fn publish_message(
    client: &mut EspMqttClient<'static>,
    msg: &MqttMessage,
    qos: QoS,
    retain: bool,
) -> bool {
    match client.publish(&msg.topic, qos, retain, &msg.payload) {
        Ok(_) => true,
        Err(err) => {
            warn!("MQTT publish failed for {}: {err}", msg.topic);
            false
        }
    }
}
