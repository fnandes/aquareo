# Aquareo

Open-source, modular aquarium controller firmware for the **ESP32-S3**, written in **Rust** on **ESP-IDF**.

Aquareo monitors your tank, reports to [Home Assistant](https://www.home-assistant.io/) over MQTT, and serves a status page on your local network. It is being built up into a full controller (heater, auto top-off, dosing, lighting) where you only compile the modules for hardware you actually wire up.

> [!WARNING]
> Aquareo is in early development. It currently **monitors only** and does not switch any equipment yet. Once it does, always keep independent hardware safeguards in place (for example a heater with its own built-in thermostat, or a float switch wired in series with the ATO pump). The software is provided as-is under the MIT license, with no warranty.

## Features

- **Temperature probes**: any number of DS18B20 probes on one 1-Wire bus. They are found automatically, rescanned for hot-plugged probes, CRC-checked, and flagged as stale when they stop reporting.
- **Home Assistant**: MQTT auto-discovery with an online/offline status (MQTT last will). Discovery is re-sent when Home Assistant restarts.
- **Local web status page** at `http://<device-ip>/`, plus a JSON API at `/api/status`.
- **Resilient networking**: Wi-Fi reconnects with backoff, and the control loop keeps running when Wi-Fi or MQTT is down.
- **No credentials in the firmware**: Wi-Fi and MQTT settings are written to the ESP32's NVS storage at flash time from a local `config.yaml`.

## Roadmap

- [x] DS18B20 temperature probes
- [x] Wi-Fi and MQTT provisioning via `config.yaml` -> NVS
- [x] MQTT + Home Assistant auto-discovery
- [x] LAN web status page and `/api/status`
- [ ] Cargo feature flags for modular builds
- [ ] pH and salinity sensors
- [ ] Relays (heater/chiller/fan control), auto top-off, dosing pumps
- [ ] Local display, history charts, BLE lighting control

Details: [docs/ROADMAP.md](docs/ROADMAP.md).

## Hardware

Minimum setup to get started (temperature monitoring):

- An **ESP32-S3-N16R8** dev board (16 MB flash, 8 MB Octal PSRAM)
- One or more waterproof DS18B20 probes
- One 4.7 kOhm resistor

| DS18B20 pin | ESP32-S3 pin |
| --- | --- |
| VCC (red) | 3.3V |
| GND (black) | GND |
| DQ / data (yellow) | GPIO 4, with the 4.7 kOhm resistor between GPIO 4 and 3.3V |

All probes share the same three wires. Each probe is identified by its unique 64-bit ROM address, so its ID stays the same across reboots.

For the full Bill of Materials across all modules (power/step-down converter, audio jacks, pH/ADS1115 wiring, relays, ATO, split-box Balling doser with GX16 aviation link, and ESP32-S3 pin reference), see [docs/HARDWARE.md](docs/HARDWARE.md).

## Getting started

### 1. Install the toolchain

Install [Rust](https://rustup.rs/), then the ESP32 Rust toolchain and flashing tools:

```bash
cargo install espup ldproxy espflash
espup install --targets esp32s3
. "$HOME/export-esp.sh"   # run this in every new shell (or add it to your shell profile)
```

On Linux you may also need:

- Serial port access: add your user to the `dialout` group (Debian/Ubuntu/Fedora) or `uucp` (Arch), then log in again.
- On Arch Linux, the `libxml2-legacy` package (ESP-IDF's `esp-clang` needs it).

### 2. Configure

```bash
cp config.example.yaml config.yaml
```

Edit `config.yaml` (it is gitignored):

| Key | Required | Description |
| --- | --- | --- |
| `wifi.ssid`, `wifi.password` | yes | Your 2.4 GHz Wi-Fi network |
| `mqtt.host` | no | MQTT broker address. Leave empty to disable MQTT |
| `mqtt.port` | no | Default `1883` |
| `mqtt.username`, `mqtt.password` | no | Broker credentials, if your broker requires them |
| `mqtt.discovery_prefix` | no | Home Assistant discovery prefix, default `homeassistant` |

### 3. Build and flash

Connect the board over USB and run:

```bash
./scripts/flash.sh
```

This builds the firmware, flashes it, and writes your `config.yaml` into NVS. The first build downloads ESP-IDF and takes several minutes.

| Option | Effect |
| --- | --- |
| `--app-only` | Rebuild and flash the firmware, leave the NVS settings untouched |
| `--config-only` | Only update the settings from `config.yaml` (no Rust build, takes seconds) |
| `--port <device>` | Serial port (default: auto-detect `/dev/ttyUSB0` or `/dev/ttyACM0`) |
| `--config <path>` | Use a different config file |

To watch the device logs: `espflash monitor`.

### 4. Use it

- **Web**: open `http://<device-ip>/` from any device on your network. The IP is printed in the serial log and shown in your router's client list.
- **Home Assistant**: with the [MQTT integration](https://www.home-assistant.io/integrations/mqtt/) set up, an **Aquareo** device shows up automatically with a connectivity sensor and one entity per probe.

MQTT topics (`<id>` is the device's Wi-Fi MAC address in lowercase hex):

| Topic | Payload |
| --- | --- |
| `aquareo/<id>/status` | `online` / `offline` (retained, last will) |
| `aquareo/<id>/sensor/<sensor_id>/state` | Reading as a decimal number, e.g. `25.44` |
| `<discovery_prefix>/...` | Home Assistant discovery configs |

## Development

The workspace has two crates:

- `core/` (`aquareo-core`): pure Rust with no ESP-IDF dependency. It holds all drivers, protocol code, and control logic, and is unit-tested on the host.
- `src/` (`aquareo`): the ESP32 firmware. It contains thin ESP-IDF adapters (`src/infra/`) and the control loop (`src/main.rs`).

Run the host tests and lints:

```bash
cargo +stable test -p aquareo-core --target x86_64-unknown-linux-gnu
cargo +stable clippy -p aquareo-core --target x86_64-unknown-linux-gnu --all-targets -- -D warnings
cargo fmt --all
```

The previous C++/Arduino (PlatformIO) firmware is archived in [`_old/`](_old/) for reference.

## Contributing

Issues and pull requests are welcome. Please read [AGENTS.md](AGENTS.md) first: it holds the architecture and coding rules for both human and AI contributors. Also see the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

[MIT](LICENSE)
