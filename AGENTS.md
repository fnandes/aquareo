# AGENTS.md

Instructions for AI coding agents and human contributors working on **Aquareo**. Follow these rules strictly. If a task conflicts with them, stop and ask instead of silently choosing one.

## Project Overview

Aquareo is open-source controller firmware for **saltwater (reef) aquariums** on the **ESP32-S3** (`xtensa-esp32s3-espidf`, target N16R8: 16 MB flash, 8 MB Octal PSRAM), written in **Rust** on **ESP-IDF** (`esp-idf-svc` / `esp-idf-hal`, `std`).

It runs 24/7 controlling real equipment (heaters, pumps, dosers) in tanks with live animals. **A bug here can kill an entire tank within hours or overheat a heater.**

**Priorities (in strict order):**
1. **Safety:** Livestock and equipment first. Unknown state -> defined safe state + visible fault.
2. **Reliability:** Runs for months without reboot; self-recovers from Wi-Fi, MQTT, or sensor loss.
3. **Correctness:** Accurate sensing, monotonic timing, integer accumulation.
4. **Simplicity:** Smallest readable diff. No speculative code or drive-by refactors.
5. **Resources:** Keep 512 KB internal SRAM lean for stacks, DMA, and ISR-safe data.

**Current state:**
- Working: DS18B20 temperature probes, Wi-Fi auto-reconnect, MQTT + Home Assistant discovery, LAN status page (`/api/status`).
- In `core/` (not wired to hardware yet): `HeaterController`.
- Roadmap & hardware constraints: [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Repository Map

```text
core/                    aquareo-core: pure Rust, no ESP-IDF. All logic and tests live here.
  src/ds18b20.rs         DS18B20 driver, `OneWireBus` trait, CRC, typed errors
  src/temperature.rs     multi-probe discovery, rescans, conversions (`TemperatureProbes`)
  src/heater.rs          hysteresis thermostat (`HeaterController`)
  src/state.rs           `SensorTable` (staleness tracking), `AppState` (status snapshot)
  src/sensor.rs          `Reading`, `SensorMetadata`
  src/mqtt.rs            MQTT topic layout and Home Assistant discovery payloads
  src/config.rs          provisioned config types and `ConfigError`
  src/test_support.rs    test fakes (`FakeOneWire`)
src/                     firmware binary (ESP-IDF)
  main.rs                startup wiring and the control loop
  config.rs              firmware tunables (intervals, stack sizes, queue depths)
  infra/                 thin ESP-IDF adapters: onewire, storage (NVS), wifi, mqtt, web
scripts/flash.sh         build and flash firmware and/or NVS config
scripts/gen_nvs.py       config.yaml -> NVS partition image
_old/                    archived C++/PlatformIO firmware. Reference only: never edit or build.
```

Reference files for patterns: `core/src/ds18b20.rs` (driver/trait/tests), `core/src/heater.rs` (controller), `src/infra/mqtt.rs` (worker thread/bounded queue), `src/main.rs` (wiring/control loop).

## Commands & Execution Safety

Source `. "$HOME/.cargo/env"` first (and `$HOME/export-esp.sh` for firmware builds).

| Task | Command |
| :--- | :--- |
| Format | `cargo fmt --all` |
| Lint core | `cargo +stable clippy -p aquareo-core --target x86_64-unknown-linux-gnu --all-targets -- -D warnings` |
| Test core | `cargo +stable test -p aquareo-core --target x86_64-unknown-linux-gnu` |
| Build firmware | `cargo build` |
| Flash (human only) | `./scripts/flash.sh [--app-only \| --config-only] [--port /dev/ttyACM0]` |

- Always keep `+stable --target x86_64-unknown-linux-gnu` for `core/` (repo defaults to ESP32-S3).
- **NEVER run unless explicitly asked in this session:** `./scripts/flash.sh`, `espflash`, `esptool*`, `cargo run` / `cargo espflash`, anything writing to a serial port, or publishing to a real MQTT broker. A board on the desk may be wired to a live tank.
- **NEVER open, print, log, or commit `config.yaml`** (holds real credentials; use `config.example.yaml` for schema).

## Reef Safety & Actuator Architecture

Every control loop and actuator must follow these rules:

1. **Controllers request, Gate decides, `main.rs` applies:** Pure controllers in `core/` return the *desired* state (`#[must_use]`). A central safety gate in `core/` enforces hard limits, interlocks, min-on/min-off, max-on, and latched faults, returning the *permitted* state. `src/main.rs` writes only the gate's output to hardware. Never wire a relay directly to a controller without the gate.
2. **Safe state per actuator:**
   - **Heaters, ATO, Dosers:** Default **OFF** on any fault, stale/NaN reading, or boot.
   - **Life-support (return pump, powerheads, skimmer, air):** **NEVER** switched off by fault handling—only by explicit user command.
   - **Cooling:** May be forced ON on over-temp, respecting compressor min-off time.
3. **Hard limits are `const`:** Runtime config and remote commands may only narrow hard limits, never widen them. Validate in constructors (`fn new(cfg) -> Result<Self, _>`).
4. **Fail safe, fail loud:** Reject DS18B20 power-on (`85.0 C`), disconnected, out-of-range, non-finite, or stale readings. Critical faults (over-temp, ATO/dose cap exceeded, controlled-loop sensor loss) **latch** until human acknowledgment.
5. **Redundant heating protection:** Heating loops require 2+ independent valid probes when available; use the **highest** valid reading for over-temp cutoff and fault on probe disagreement.
6. **At-most-once dosing & ATO:** Persist "dose started" *before* running the pump. On boot, an unconfirmed dose counts as delivered + fault. **No catch-up doses** after outages. Enforce per-event and 24 h caps in integer units (`uL`, `ms`).
7. **Autonomy:** Control loops must work with zero Wi-Fi, MQTT, SNTP, or Home Assistant.
8. **Hardware interlocks:** Assume hardware cutoffs (thermal, float switch, GFCI/RCD) exist; never write code or docs that replace them. Do not author mains wiring instructions.

## Workflow & Stop-and-Ask

1. Read target files and reference files first. Stay strictly within task scope.
2. Put all logic and unit tests in `core/`. Keep `src/` thin (hardware adapters and wiring only).
3. **Stop and ask before editing** if the task:
   - alters actuator logic, fail-safes, hard limits, or interlocks;
   - adds a crate dependency or `unsafe` block;
   - modifies NVS keys/namespace (`aquareo`), partition tables, `sdkconfig.defaults`, or `scripts/`;
   - changes MQTT topics or Home Assistant discovery payloads (breaking change);
   - requires hardware facts not in the repo (pins, relay polarity, calibration, part numbers).
4. **Adding a sensor/actuator:** Define a small trait + typed error in `core/src/<mod>.rs` -> implement fake in `core/src/test_support.rs` + tests -> implement thin ESP-IDF adapter in `src/infra/<mod>.rs` -> add tunables to `src/config.rs` -> wire in `src/main.rs` behind its ROADMAP Cargo feature.

## ESP32-S3 & ESP-IDF Rules

- **Stack boundary:** This is `std` on **ESP-IDF** (`esp-idf-hal` / `esp-idf-svc`). **Never** copy patterns from `esp-hal`, `Embassy`, or `no_std`. Check pinned crate versions in `Cargo.lock` before using APIs.
- **Pin constraints:**
  - 1-Wire bus: GPIO 4 (RMT ch 0, 4.7 kOhm pull-up to 3.3 V).
  - **Reserved (never use):** GPIO 26–32 (SPI flash), 33–37 (Octal PSRAM), 19–20 (USB), 43–44 (UART0).
  - **No actuators on strapping pins:** GPIO 0, 3, 45, 46 (can pulse relays on reset or break boot).
- **Relay polarity & reset state:** Many relay boards are active-LOW. Encode polarity explicitly in types/constructors, never as scattered `set_low()` calls. Hardware reset state must default to actuator OFF.
- **Peripherals & ADC:** Use hardware peripherals (RMT, LEDC, I2C, PCNT) instead of bit-banging. Prefer ADC1 (ADC2 conflicts with Wi-Fi; treat `ESP_ERR_TIMEOUT` as a sensor fault, not zero).
- **Watchdog & Persistence:** Control loop feeds Task WDT only after a complete cycle (WDT panics/reboots on timeout). Write NVS/state only on events (avoid flash wear), never every loop.

## Coding Standards (Rust)

### Panics & Errors
- Firmware uses `panic_abort`: **any panic reboots the controller mid-cycle.**
- Never `unwrap()`, `expect()`, `[i]` index, or do unchecked math on external/hardware/network/NVS/user data. Use `?`, `match`, `let ... else`, `.get(i)`, `checked_*` / `saturating_*`.
- Exceptions: tests, `mutex.lock().unwrap()` (cannot poison with `panic_abort`), or proven local invariants with `expect("reason")`.
- `core/` returns typed error enums (`Display` + `std::error::Error`; no `anyhow`). `src/` uses `anyhow::Result` with `.context(...)` and logs `{err:#}`.
- Never silently drop a `Result` (`let _ = ...` requires a comment explaining why). In endless loops, log state *changes* only, not every tick.

### Types, Time & Memory
- Make invalid states unrepresentable: enums over bools/magic ints; `Option` over sentinel values (`-127.0`, `85.0`).
- Use **integers** (`ms`, `uL`, `mC`) for accumulating values (dose volumes, run-times). Include units in names (`setpoint_c`, `volume_ul`).
- **Time:** Use monotonic `std::time::Instant` and `Duration` (with `saturating_sub`) for all control/staleness/timeouts. Pass `now: Instant` into `core/` functions for deterministic testing. Never use wall-clock time for control.
- Avoid heap allocations inside the control loop (reuse buffers; build JSON/strings on network threads).
- Use `From`/`TryFrom` instead of `as` for narrowing/signed casts. Match our own enums exhaustively (no `_ =>`).
- **Concurrency:** Control loop owns drivers directly (no `Mutex` around drivers). Share snapshots via `Arc<Mutex<T>>` (never hold locks across I/O or `sleep`). Offload network work via bounded `mpsc::sync_channel` + `try_send`. Always set explicit thread stack sizes from `src/config.rs`. Keep ESP-IDF handles alive in struct fields.
- **Style:** Standard Rust naming, smallest visibility, `Debug` on public types (manual redacting `Debug` for secrets), ASCII in comments/docs (Unicode allowed in protocol strings like `"°C"`).

### Testing & Definition of Done
- Put tests in `#[cfg(test)] mod tests` at the bottom of the same `core/` file using fakes from `core/src/test_support.rs` (no mocking crates).
- Test fail-safe paths, boundaries, NaN, CRC errors, stale readings, and fault injection. Bug fixes start with a failing test. Never delete or `#[ignore]` tests.
- **Done when:**
  - `cargo fmt --all` has no diff.
  - Core clippy passes with `-D warnings` and `cargo build` has no warnings.
  - All host tests pass.
  - No `todo!()`, `unimplemented!()`, `dbg!`, `println!`, commented-out code, or unexplained `#[allow(...)]`.
  - Report what was actually run; never claim a check passed if it wasn't executed.