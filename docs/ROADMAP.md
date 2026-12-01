# Aquareo Roadmap & Architecture

This document outlines the planned capabilities, modular architecture, and hardware/ESP-IDF constraints for Aquareo.

## Modular Build Architecture

Aquareo is designed so users only compile (and pay the RAM/flash cost for) the hardware modules they actually wire up. Modules are toggled via Cargo `[features]` and `#[cfg(feature = "...")]`, keeping optional driver crates and heavy stacks (such as BLE or HTTP) completely out of the binary when unused.

Planned feature flags:

| Feature | Purpose |
| --- | --- |
| `temperature` | 1-Wire bus + DS18B20 temperature probes |
| `ph` | pH sensing (e.g. ADS1115 + PH4502C over I²C) |
| `salinity` | Conductivity / salinity probe |
| `wifi` | Station + SoftAP networking (`esp_idf_svc::wifi`) |
| `mqtt` | MQTT telemetry & Home Assistant auto-discovery |
| `web` | Embedded HTTP server (`EspHttpServer`), setup portal & dashboard |
| `display` | Local OLED / LCD / TFT status display (`embedded-graphics`) |
| `doser` | Scheduled peristaltic dosing pumps |
| `ato` | Auto top-off water level sensing, pump control & fail-safes |
| `relays` | 5V/12V device switching (heaters, fans, chillers, valves) |
| `ble_light` | BLE client control for AI Prime 16HD / Mobius-protocol lights |

Example custom builds:

```bash
# Minimal temperature-only monitor
cargo build --no-default-features --features "std,temperature"

# Monitoring + MQTT + web dashboard (no BLE overhead)
cargo build --no-default-features --features "std,temperature,ph,wifi,mqtt,web"
```

New modules follow the ports-and-adapters layout described in [`AGENTS.md`](../AGENTS.md): logic lives in the host-tested `core/` crate, and the firmware only adds thin ESP-IDF adapters and wiring.

```text
core/src/              # aquareo-core: pure Rust, no ESP-IDF, unit-tested on the host
  <module>.rs          # One file per driver or controller (e.g. ph.rs, ato.rs, doser.rs, relay.rs),
                       # with its small hardware trait, typed errors and tests
  test_support.rs      # In-memory fakes for the hardware traits
src/                   # aquareo firmware (ESP-IDF)
  main.rs              # Wiring, feature-gated module construction, control loop
  config.rs            # Firmware tunables (intervals, stack sizes, queue depths)
  infra/<module>.rs    # Thin ESP-IDF implementations of the core hardware traits
```

---

## Feature Roadmap

### Phase 1 - Core & Sensors
- [x] Rust + ESP-IDF project scaffolding (`xtensa-esp32s3-espidf`, N16R8 with 16 MB flash + 8 MB Octal PSRAM)
- [x] 1-Wire bus driver & DS18B20 multi-probe discovery over serial
- [ ] Cargo feature-flag gating for modular builds
- [ ] pH sensor support (ADS1115 over I²C + calibration parameters in NVS)
- [ ] Salinity sensor support

### Phase 2 - Connectivity & Configuration
- [x] Persistent config storage via ESP-IDF NVS (`esp_idf_svc::nvs`)
- [x] Flash-time Wi-Fi & MQTT provisioning from `config.yaml` into NVS (`scripts/flash.sh` + `scripts/gen_nvs.py`)
- [x] MQTT client + Home Assistant auto-discovery (connectivity status via LWT + sensor telemetry)
- [x] Always-on LAN web UI (`EspHttpServer`) for device status and future user settings / doser controls
- [ ] Optional captive-portal fallback for non-CLI setup (defer until needed)

### Phase 3 - Local UI & Control Loops
- [ ] Local LCD/OLED/TFT status display (`embedded-graphics` + `ssd1306` / `sh1106` / `mipidsi` / `hd44780-driver`)
- [ ] 5V/12V device control (heaters, fans, chillers, solenoids) via optocoupled relays or logic-level MOSFETs
- [ ] Temperature controller (target setpoint, hysteresis, sensor-failure fail-safe)
- [ ] Auto Top-Off (ATO): float / optical level sensors with max-runtime timeout, cooldown, and dual-sensor redundancy
- [ ] Dosing automation: NVS-stored schedules, SNTP time sync (+ optional I²C DS3231 RTC backup for offline accuracy), PWM/GPIO peristaltic pump control and ml/s calibration

### Phase 4 - Dashboard & Lighting
- [ ] Self-hosted web dashboard with temperature & pH charts
  - Serve a lightweight gzipped SPA (inline SVG or `uPlot`, ~15 KB gzipped) backed by `/api/status` and `/api/history` JSON endpoints
  - Store recent history in a fixed-size ring buffer in RAM (e.g. 1 sample/min × 24h ≈ 17 KB), with optional LittleFS/SD persistence for multi-day history
- [ ] Direct AI Prime 16HD LED control over BLE
  - The AI Prime 16HD is BLE-only (unencrypted GATT/Mobius protocol, reverse-engineered by projects like `hydrabridge-esp32` and `ha-mobius`)
  - Implement a BLE GATT client using `esp32-nimble` behind the `ble_light` feature flag

---

## Hardware & Resource Constraints to Keep in Mind

1. **RAM & Flash budget (Wi-Fi + BLE coexistence)**
   - Default target is **ESP32-S3-N16R8** (512 KB internal SRAM, 8 MB Octal PSRAM, 16 MB flash).
   - Keep internal SRAM lean for FreeRTOS task stacks, DMA buffers, and ISR-safe data; large buffers (history ring buffer, HTTP responses, Wi-Fi/lwIP buffers) can use PSRAM.
   - Always prefer **NimBLE** over Bluedroid for BLE and keep `ble_light` opt-in via Cargo features.
   - Add a custom `partitions.csv` once Wi-Fi + HTTP + MQTT/BLE push past the default 1 MB factory app partition (with 16 MB flash there is ample room for dual OTA partitions plus LittleFS).
2. **GPIO expansion & reserved pins (ESP32-S3-N16R8)**
   - Avoid reserved pins: GPIO 26-32 (SPI flash), GPIO 33-37 (Octal PSRAM), GPIO 19-20 (USB D-/D+), GPIO 43-44 (UART0), and strapping pins GPIO 0, 3, 45, 46 for actuators.
   - When combining sensors, display, dosers, ATO, and relays, offload extra I/O onto the shared 2-pin I²C bus using **PCF8574 / MCP23017** (digital I/O) and **PCA9685** (16-channel PWM for pumps/fans).
3. **Timekeeping & fail-safes**
   - Pair SNTP with an inexpensive I²C **DS3231 RTC** so dosing schedules continue accurately across Wi-Fi or power outages.
   - All actuators (heaters, ATO pumps, dosers) should default to OFF on boot, enforce hard maximum run-time limits, and shut off cleanly if sensor readings become stale or fail CRC checks.
