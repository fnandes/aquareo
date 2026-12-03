use std::sync::{Arc, Mutex};

use anyhow::Context;
use aquareo_core::state::{AppState, SensorStatus};
use esp_idf_svc::http::server::{Configuration as HttpConfig, EspHttpServer};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::Write;
use serde::Serialize;

use crate::config;
use crate::infra::mqtt::MqttService;

const UI_HTML: &str = include_str!("ui.html");

#[derive(Serialize)]
struct StatusResponse<'a> {
    version: &'static str,
    device_id: &'a str,
    ip: Option<String>,
    mqtt_configured: bool,
    mqtt_connected: bool,
    sensors: &'a [SensorStatus],
}

/// Always-on LAN HTTP server adapter hosting the Aquareo control panel and JSON API.
pub struct WebServer {
    _server: EspHttpServer<'static>,
}

impl WebServer {
    pub fn start(
        state: Arc<Mutex<AppState>>,
        mqtt: Option<Arc<MqttService>>,
    ) -> anyhow::Result<Self> {
        let http_cfg = HttpConfig {
            stack_size: config::HTTP_TASK_STACK_SIZE,
            ..Default::default()
        };
        let mut server = EspHttpServer::new(&http_cfg).context("starting HTTP server")?;

        server
            .fn_handler("/", Method::Get, |req| -> anyhow::Result<()> {
                let mut resp = req
                    .into_response(
                        200,
                        Some("OK"),
                        &[
                            ("Content-Type", "text/html; charset=utf-8"),
                            ("Cache-Control", "no-store"),
                        ],
                    )
                    .context("starting '/' response")?;
                resp.write_all(UI_HTML.as_bytes())
                    .context("writing '/' body")?;
                Ok(())
            })
            .context("registering '/' HTTP handler")?;

        server
            .fn_handler("/favicon.ico", Method::Get, |req| -> anyhow::Result<()> {
                // Dropping the empty response commits the 204 status.
                let _ = req
                    .into_status_response(204)
                    .context("sending 204 for '/favicon.ico'")?;
                Ok(())
            })
            .context("registering '/favicon.ico' HTTP handler")?;

        server
            .fn_handler(
                "/api/status",
                Method::Get,
                move |req| -> anyhow::Result<()> {
                    let (mqtt_configured, mqtt_connected) = match &mqtt {
                        Some(svc) => (true, svc.is_connected()),
                        None => (false, false),
                    };

                    let payload = {
                        let guard = state.lock().unwrap();
                        serde_json::to_vec(&StatusResponse {
                            version: env!("CARGO_PKG_VERSION"),
                            device_id: &guard.device_id,
                            ip: guard.ip.map(|ip| ip.to_string()),
                            mqtt_configured,
                            mqtt_connected,
                            sensors: &guard.sensors,
                        })
                        .context("serializing '/api/status' JSON")?
                    };

                    let mut resp = req
                        .into_response(
                            200,
                            Some("OK"),
                            &[
                                ("Content-Type", "application/json"),
                                ("Cache-Control", "no-store"),
                            ],
                        )
                        .context("starting '/api/status' response")?;
                    resp.write_all(&payload)
                        .context("writing '/api/status' body")?;
                    Ok(())
                },
            )
            .context("registering '/api/status' HTTP handler")?;

        Ok(Self { _server: server })
    }
}
