# AGENTS.md

Instructions for AI coding agents and human contributors working on Aquareo. Read the whole file before changing code. The rules here are requirements, not suggestions. If a task asks for something that conflicts with them, stop and say so instead of quietly picking one.

## What this project is

Aquareo is open-source aquarium controller firmware for the **ESP32-S3** (`xtensa-esp32s3-espidf`, default target N16R8: 16 MB flash, 8 MB Octal PSRAM), written in **Rust** on **ESP-IDF** (`esp-idf-svc` / `esp-idf-hal`).

It runs 24/7 and is meant to switch real equipment (heaters, pumps, dosers) in tanks with live animals. **A bug here can kill fish or overheat a heater.** Safety and reliability matter more than features, clever code, or speed of delivery.

Current state:

- Working: DS18B20 temperature probes, Wi-Fi with auto-reconnect, MQTT with Home Assistant discovery, LAN status page and `/api/status`.
- In `core/` but not wired to hardware yet: `HeaterController` (no relay driver exists).
- Planned features and hardware constraints: [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Priorities

When goals conflict, decide in this order:

1. **Safety**: livestock and equipment. Anything unknown means actuators OFF.
2. **Reliability**: runs for months without a reboot and recovers on its own from Wi-Fi, MQTT, or sensor loss.
3. **Correctness**: accurate sensing and timing.
4. **Simplicity**: the smallest readable change. No speculative code.
5. **Resource cost**: 16 MB flash, 512 KB internal SRAM, and 8 MB Octal PSRAM (keep internal SRAM lean for stacks, DMA, and ISR-safe data).

## Repository map

```text
core/                    aquareo-core: pure Rust, no ESP-IDF. All logic and tests live here.
  src/ds18b20.rs         DS18B20 driver, `OneWireBus` hardware trait, CRC, typed errors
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
_old/                    archived C++/PlatformIO firmware. Reference only: never edit or build it.
```

Reference files to copy patterns from: `core/src/ds18b20.rs` (driver, trait, errors, tests), `core/src/heater.rs` (controller), `src/infra/mqtt.rs` (worker thread and bounded queue), `src/main.rs` (wiring and control loop).

## Commands

Run `. "$HOME/.cargo/env"` first. For firmware builds, also source `$HOME/export-esp.sh` if it exists (`espup` creates it).

| Task | Command |
| --- | --- |
| Format | `cargo fmt --all` |
| Lint core | `cargo +stable clippy -p aquareo-core --target x86_64-unknown-linux-gnu --all-targets -- -D warnings` |
| Test core | `cargo +stable test -p aquareo-core --target x86_64-unknown-linux-gnu` |
| Build firmware | `cargo build` |
| Flash | `./scripts/flash.sh [--app-only \| --config-only] [--port /dev/ttyACM0]` |

- Keep the `+stable --target x86_64-unknown-linux-gnu` flags for core. `.cargo/config.toml` defaults to the ESP32-S3 target and `rust-toolchain.toml` pins the `esp` toolchain, so host tests fail without them.
- The first firmware build downloads ESP-IDF into `.embuild/`. That needs network access and takes several minutes.
- Agents never flash a board unless explicitly asked.

## How to work on a task

1. Read the files you will change and the reference files above.
2. Stay inside the task's scope. No drive-by refactors, renames, reformatting of untouched code, or dependency bumps.
3. Put logic in `core/` with tests. Keep `src/` limited to hardware access and wiring.
4. Run every check in **Definition of done** below. Report what you ran and the result. If you could not run something (no network, no board), say so. Never claim a check passed if you did not run it.
5. **Stop and ask** instead of guessing when the change:
   - alters how an actuator turns on or off, or any fail-safe;
   - adds a dependency;
   - changes NVS keys, the NVS namespace (`aquareo`), partition offsets, `sdkconfig.defaults`, or `scripts/`;
   - changes MQTT topics or discovery payloads (this breaks existing Home Assistant setups);
   - needs hardware facts you don't have (pins, part numbers, wiring).

### Recipe: adding a sensor or actuator

1. In `core/`, define a small hardware trait next to the code that uses it (like `OneWireBus`) and a typed error enum.
2. Write the driver or controller in `core/src/<module>.rs`. Add a fake to `core/src/test_support.rs` and tests at the bottom of the module.
3. Implement the trait for ESP-IDF in `src/infra/<module>.rs`. Keep it thin, with no logic.
4. Add tunables to `src/config.rs`. Construct the module in `src/main.rs` and call it from the control loop.
5. Put the new module behind a Cargo feature (names are in the ROADMAP feature table). Don't add feature gates to existing modules unless the task asks for it.
6. Actuators start OFF. A pure controller in `core/` decides the state, and `main.rs` applies it to the pin.

## ESP32-S3 hardware notes

- Target module is **ESP32-S3-N16R8** (16 MB flash, 8 MB Octal PSRAM configured in `sdkconfig.defaults`).
- The 1-Wire bus is on GPIO 4 and uses RMT channel 0 for hardware timing. It needs a 4.7 kOhm pull-up to 3.3 V.
- Reserved pins (never use for sensors or actuators):
  - GPIO 26-32: SPI flash.
  - GPIO 33-37: Octal PSRAM (used on R8 / N16R8 modules).
  - GPIO 19-20: native USB D-/D+; GPIO 43-44: UART0 TX/RX.
- Do not drive actuators from strapping pins (GPIO 0, 3, 45, 46). They are sampled on reset to pick boot mode or flash voltage (GPIO 45), and can pulse a relay at boot or prevent booting.
- Use hardware peripherals (RMT, LEDC/PWM, I2C, PCNT) instead of bit-banging or busy-waiting, so Wi-Fi traffic can't disturb timing.
- Prefer `esp-idf-hal` / `esp-idf-svc` APIs or an ESP-IDF managed component (`[[package.metadata.esp-idf-sys.extra_components]]` in `Cargo.toml`) over hand-written protocol drivers.

## Coding Rules

### Definition of done

- `cargo fmt --all` leaves no diff (default rustfmt settings).
- Core clippy passes with `-D warnings`, and `cargo build` (firmware) has no warnings.
- Host tests pass, and new `core/` logic comes with tests (see Testing below).
- No `#[allow(...)]` unless a comment explains why. No `todo!()`, `unimplemented!()`, `dbg!`, `println!`, or commented-out code.
- No new crate unless it clearly beats ~50 lines of our own code. Use `default-features = false` and enable only the features needed.

### Panics and error handling

- The firmware builds with `panic_abort`: **any panic reboots the controller** in the middle of a control cycle. Treat a panic as a crash.
- Never `unwrap()`, `expect()`, slice/index with `[i]`, or do unchecked arithmetic on values that come from hardware, the network, NVS, JSON, or users. Use `?`, `match`, `if let`, `let ... else`, `.get(i)`, `checked_*` / `saturating_*`.
- Allowed exceptions:
  - Tests.
  - `mutex.lock().unwrap()`: with `panic_abort` a lock can never be poisoned.
  - A local invariant the compiler can't see, written as `expect("why this cannot fail")`.
- `core/` returns typed error enums (manual `Display` + `std::error::Error` with `source()`; see `Ds18b20Error`). Do not add `anyhow` to `core/`.
- `src/` (firmware) uses `anyhow::Result` with `.context("what we were doing")`, and logs errors with `{err:#}` to print the full chain.
- Never silently drop a `Result`. `let _ = ...` needs a comment saying why ignoring it is safe (see `try_send` in `src/infra/mqtt.rs`).
- In loops that run forever, log state *changes* (lost/recovered, found/missing), not every cycle (see `logged_missing` in `src/main.rs`).

### Safety-critical control logic

- Controllers are pure `core/` types that return the *desired* actuator state; `src/` applies it to hardware (see `HeaterController::update`). Add `#[must_use]` to such methods.
- Every unknown, error, stale or non-finite input must lead to the safe state (usually OFF). Write the fail-safe arm first and make it explicit, e.g. `None => false`.
- Validate configs in the constructor (`fn new(cfg) -> Result<Self, _>`) so an existing value is always valid. Keep fields private when they carry invariants.
- Make invalid states unrepresentable: use enums instead of `bool` flags or magic integers, and `Option` instead of sentinel values (`-127.0`, `0xFF`).
- Check floats from sensors with `is_finite()` plus a plausible range. Never compare floats with `==` outside tests.
- Time:
  - Use `std::time::Instant` (monotonic) for intervals, timeouts and staleness. Never use wall-clock time for control: SNTP can jump it.
  - Pass `now: Instant` into `core/` logic instead of calling `Instant::now()` inside it, so tests can control time.
  - Represent durations as `Duration`, not raw integers. Use `saturating_sub` on `Duration` (plain `-` panics on underflow).
- Put units in names when the type doesn't carry them: `setpoint_c`, `flow_ml_per_min`, `volume_ml`.
- Integer casts: use `From` / `TryFrom` (`u8::try_from(x)?`) instead of `as` for anything that can truncate or change sign. `as` is fine for widening and for bit manipulation in protocol code.

### Where code goes

- `core/` is pure Rust: no ESP-IDF, no `log`, no threads, no `sleep`. It reports results and events back to the caller, and the caller logs and sleeps.
- Hardware access goes through a small trait defined in `core/` next to the code that uses it (like `OneWireBus`). The ESP-IDF adapter lives in `src/infra/`, and a fake for tests lives in `core/src/test_support.rs`.
- Firmware tunables (intervals, stack sizes, queue depths) are named `const`s in `src/config.rs`. Protocol constants are private `const`s next to the code that uses them. No magic numbers inline.
- Optional hardware modules sit behind a Cargo feature. Put `#[cfg(feature = "...")]` at module and wiring boundaries only, not scattered through function bodies.

### Concurrency (std threads on FreeRTOS)

- The control loop owns all sensors and actuators directly. Don't wrap drivers in a `Mutex`.
- Share state with other threads as `Arc<Mutex<T>>` snapshots. Hold a lock only long enough to copy data in or out; never hold it across I/O, `sleep`, network calls, or while taking another lock.
- The control loop must never block on the network. Hand off work with bounded queues (`mpsc::sync_channel` + `try_send`) and treat a full queue as a handled case.
- Spawn threads with `thread::Builder::new().name(..).stack_size(config::..._STACK_SIZE)`. A stack overflow reboots the device.
- ESP-IDF service handles (`EspWifi`, `EspHttpServer`, `EspMqttClient`, event subscriptions) stop when dropped. Keep them alive in a struct field (e.g. `_web: WebServer`).
- No `static mut`. `unsafe` is only for `esp_idf_svc::sys` FFI with no safe wrapper, and every `unsafe` block needs a `// SAFETY:` comment.

### Memory and performance

- Avoid heap allocation inside the control loop: reuse buffers, use `Vec::with_capacity` when the size is known, and keep `format!` / JSON building on the network side.
- Take borrowed parameters: `&str` instead of `&String`, `&[T]` instead of `&Vec<T>`, and `&T` / `&mut T` unless the function stores the value.
- Don't `.clone()` just to satisfy the borrow checker; restructure the code instead. Clone an `Arc` as `Arc::clone(&x)` so it's clear the clone is cheap.
- Prefer iterators (`iter().filter().map()`) over manual index loops.
- Use generics with trait bounds for hardware traits in `core/` (static dispatch, zero cost). Switch to `&mut dyn Trait` only if monomorphization noticeably bloats flash.
- Logging over UART is slow: use `debug!` / `trace!` for per-cycle detail and keep `info!` for rare events.

### API and style

- Standard Rust naming: `snake_case` functions, modules and variables; `UpperCamelCase` types and traits; `SCREAMING_SNAKE_CASE` constants.
- Use the smallest visibility that works: private, then `pub(crate)`, then `pub`.
- Derive `Debug` on public types, and `Clone`, `Copy`, `PartialEq`, `Eq` when they're cheap and meaningful. Types holding secrets (Wi-Fi password, MQTT credentials) get a manual `Debug` that redacts them.
- Prefer early returns (`?`, `let ... else`) over nested `match` / `if` pyramids. Keep functions short and single-purpose.
- Match our own enums exhaustively, without a `_ =>` arm, so a new variant forces a review of every use.
- Import order: `std`, then external crates, then `crate::` / `super::`, separated by blank lines. No glob imports except `use super::*;` in test modules.

### Comments

- Add `///` doc comments to public types, traits, and functions whose behavior isn't obvious from the name: hardware timing, register layouts, protocol details, fail-safe behavior, units.
- Explain *why*, not *what*. Don't comment obvious getters or restate the code.
- Use plain ASCII in comments and docs (`us`, `kOhm`, `C`, `-`). String literals may contain Unicode when a protocol needs it (e.g. `"°C"` for Home Assistant).

### Testing

- Tests live in a `#[cfg(test)] mod tests` at the bottom of the same `core/` file.
- Cover the fail-safe paths, not just the happy path: errors, stale readings, NaN, CRC failures, and exact boundary values (e.g. temperature exactly at the setpoint).
- Use the fakes in `core/src/test_support.rs`; no mocking frameworks.
- Name tests after the behavior they check: `heater_turns_off_when_reading_is_stale`.

## Configuration and secrets

- Wi-Fi and MQTT settings are provisioned at flash time: `config.yaml` -> `scripts/gen_nvs.py` -> NVS namespace `aquareo`. The web UI is for runtime status and control, not for entering credentials.
- `config.yaml` holds real credentials and is gitignored. **Never open, print, quote, log, or commit it.** Use `config.example.yaml` to learn the format.
- Never log passwords or tokens, including through `Debug` output.
