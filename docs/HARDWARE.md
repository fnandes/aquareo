# Aquareo Hardware Guide & BOM

Workbench reference for wiring and soldering Aquareo. Build the **Core** first, then add only the modules you need.

---

## 1. Core (Dry Main Box)

Mount in a dry area away from sump splash and salt creep.

- **ESP32-S3-N16R8** dev board (16 MB flash, 8 MB Octal PSRAM)
- **12V DC regulated PSU** (2A - 5A depending on 12V loads) + **5.5 x 2.1 mm** panel barrel jack + **2A - 3A inline fuse**
- **12V -> 5V buck converter** (1A - 2A, e.g. MP1584EN / LM2596) feeding ESP32 `5V`/`VIN` + **100-470 uF** & **100 nF** decoupling caps
- Perfboard, **2.54 mm female headers** (socket the ESP32), screw terminals, 18-20 AWG (power) / 22-24 AWG (signal) wire, project box

---

## 2. Temperature (`temperature` - Implemented)

- **Waterproof DS18B20** probe(s) (titanium or silicone sheath for saltwater)
- **4.7 kOhm** resistor (1/4 W, one per bus)
- **3.5 mm TRS audio jack** (panel-mount female) + male TRS plug(s)

| DS18B20 wire | TRS contact | ESP32-S3 pin | Notes |
| --- | --- | --- | --- |
| VCC (red) | Tip | `3.3V` | |
| DQ / data (yellow) | Ring | `GPIO 4` | 4.7 kOhm pull-up to `3.3V` |
| GND (black) | Sleeve | `GND` | |

> [!WARNING]
> **Power off before plugging/unplugging 3.5 mm TRS jacks:** inserting a TRS plug briefly shorts tip/ring/sleeve and can reboot the ESP32.

---

## 3. pH (`ph` - Implemented)

- **DFRobot Gravity Analog pH Sensor V2** (`SEN0161-V2`, BNC probe + board)
- **ADS1115** 16-bit I2C ADC breakout
- **pH 4.00 & 7.00** calibration buffers (+ pH 10.00 for reef, KCl storage solution)

| Signal | ADS1115 | Connects to | Notes |
| --- | --- | --- | --- |
| Power | `VDD` | ESP32 `3.3V` | Keeps I2C at 3.3V; covers DFRobot V2 0 - 3.0 V output |
| Ground | `GND` | ESP32 `GND` | Shared with DFRobot V2 board |
| I2C data / clock | `SDA` / `SCL` | `GPIO 8` / `GPIO 9` | I2C0 at 100 kHz |
| Address | `ADDR` | `GND` | Sets I2C address `0x48` |
| Analog in | `A0` | DFRobot V2 `A` | +/-4.096 V PGA range |

---

## 4. Balling Doser - 3 Pumps (`doser` - Planned)

Split-box design: **Main Box** (dry) links to an **IP65 Doser Box** (next to the sump) over a single **GX16 aviation connector** carrying 12V power and 3 pump control signals. Keyed aviation plugs prevent accidental mis-plugging and handle up to ~5A per pin.

**Main Box (dry side):**
- **DS3231 I2C RTC** (+ CR2032 battery) on I2C0 (`GPIO 8/9`) for offline schedule accuracy
- **GX16-5** panel-mount jack (or **GX16-6** to keep 1 spare pin) + **1A - 2A fuse** on `+12V`

**Cable:**
- 5-conductor (or 6-conductor) cable, 20-22 AWG, with matching GX16 plugs

**Doser Box (sump side):**
- **IP65 enclosure** + matching **GX16** panel-mount jack
- **3x 12V DC peristaltic pumps** (Mg, Ca, KH; ~0.2 - 0.5 A each)
- **3x logic-level N-channel MOSFETs** (e.g. IRLZ44N / LR7843, TO-220 pinout `G - D - S`)
- **3x 220 Ohm** gate series resistors + **3x 10 kOhm** gate pull-downs + **3x 1N4007 / SS34** flyback diodes
- **1x 220 uF / 25V+** (or 100 - 470 uF, >=25V) electrolytic decoupling capacitor across `+12V` and `GND`
- Silicone / PharMed tubing + **3x check valves** + tube holder

### GX16 Pinout (Main Box -> Doser Box)

Matches [`docs/schematic.svg`](schematic.svg) (using a GX16-6 leaves Pin 6 spare):

| GX16 Pin | Signal | Connects to | Notes |
| --- | --- | --- | --- |
| 1 | `GND` | Common `GND` | Star-ground directly to 12V PSU `-` (keep motor return current off the pH/ADS1115 breadboard ground) |
| 2 | `+12V` | Common pump `+` | Fused 1A - 2A in main box |
| 3 | `PUMP_1` (Mg) | `GPIO 13` -> 220 Ohm -> MOSFET 1 gate | 10 kOhm pull-down to `GND` in doser box |
| 4 | `PUMP_2` (Ca) | `GPIO 14` -> 220 Ohm -> MOSFET 2 gate | 10 kOhm pull-down to `GND` in doser box |
| 5 | `PUMP_3` (KH) | `GPIO 21` -> 220 Ohm -> MOSFET 3 gate | 10 kOhm pull-down to `GND` in doser box |
| 6 | *(Spare)* | Unconnected | Optional on GX16-6 |

### How the MOSFET Driver Works (Why Each Part Is Needed)

Each channel uses **low-side switching**: all three pumps share a permanent **`+12V`** rail on their `+` lead, and each N-channel MOSFET switches its pump's **`-` (ground)** path (`Drain -> Source -> GND`) when the ESP32 drives its Gate to `3.3V`.

```text
                     +12V rail
                       |          |
                       |        --+--  1N4007 / SS34 flyback diode
                   [ Pump ]     --^--  (cathode/stripe to +12V)
                       |          |
                       +----------+
                       |
                    Drain (D)
GPIO --[220 Ohm]--+-- Gate (G)   IRLZ44N / LR7843
                  |  Source (S)
              [10 kOhm]  |
                  |      |
                  +------+------ GND rail
```

- **10 kOhm pull-down (`Gate -> GND`, inside the doser box):** Hardware fail-safe. A MOSFET gate is electrically isolated and can float HIGH from stray charge when ESP32 pins float during boot/reset or if the aviation cable is unplugged. The pull-down forces every pump **OFF** unless actively driven to `3.3V`.
- **220 Ohm series resistor (`GPIO -> Gate`):** Protects the ESP32 pin. A MOSFET gate behaves like a small uncharged capacitor that briefly looks like a short during switching; `220 Ohm` caps inrush current to ~`15 mA`, damps ringing on the cable, and protects the GPIO if a wire shorts to `GND`. (Together with the `10 kOhm` pull-down, the gate still receives ~`3.23V` when ON.)
- **1N4007 / SS34 flyback diode (across each pump, silver cathode stripe to `+12V`):** Absorbs the high-voltage inductive kickback spike generated when a spinning DC motor switches off. Without it, spikes can destroy the MOSFET or reboot the ESP32.
- **220 uF / 25V+ capacitor (across `+12V` and `GND` in the doser box):** Local power reservoir that supplies the brief startup current surge (2 - 4x running current) when a pump kicks on, preventing voltage dips and motor brush noise from propagating back to the main box. Use a capacitor rated **>=25V** (never 10V or 16V on a 12V rail) and verify its `-` stripe goes to `GND`.

> [!IMPORTANT]
> **Fail-safe & operation:** Always keep the `10 kOhm` pull-downs on the **doser box** side of the aviation connector so unplugging the cable turns all pumps OFF. Run only **one pump at a time** in firmware (keeps current low and avoids Mg/Ca/KH precipitation).

---

## 5. Other Planned Modules

- **Salinity (`salinity`):** EC probe + interface board (K=10.0 for reef, e.g. DFRobot EC V2 on ADS1115 `A1` or Atlas EZO-EC on I2C0) + calibration standard (12.88 or 53 mS/cm).
- **Relays (`relays`):** Logic-level MOSFETs + flyback diodes + 10 kOhm pull-downs for 12V loads. For mains AC (heaters/chillers), use an optocoupled relay (10A/250V) or SSR in a **separate enclosed box**, and always keep the heater's built-in thermostat as a backup cutoff (+1 - 2 C).
- **Auto Top-Off (`ato`):** Primary optical or float level sensor + backup high-level float switch, 12V pump + MOSFET + flyback diode, tubing + **siphon break**.
- **Local Display (`display`):** 0.96" SSD1306 or 1.3" SH1106 I2C OLED (3.3V) on I2C0 (`GPIO 8/9`).
- **BLE Lighting (`ble_light`):** No extra hardware (uses built-in ESP32-S3 Bluetooth 5.0 / NimBLE).

---

## 6. ESP32-S3-N16R8 Pin Reference

| GPIO(s) | Status | Usage / Rule |
| --- | --- | --- |
| `4` | **Used** | 1-Wire bus (DS18B20, RMT ch0) |
| `8`, `9` | **Used** | I2C0 `SDA` / `SCL` (ADS1115, future DS3231 / OLED / expanders) |
| `13, 14, 21` | **Planned** | Doser MOSFET gates (`PUMP_1` Mg, `PUMP_2` Ca, `PUMP_3` KH in [`schematic.svg`](schematic.svg)) |
| `0, 3, 45, 46` | **Strapping** | Never use for pumps, relays, or actuators (sampled on reset) |
| `19, 20` | **Reserved** | Native USB D- / D+ |
| `26 - 37` | **Reserved** | SPI flash (`26 - 32`) & Octal PSRAM (`33 - 37`) |
| `43, 44` | **Reserved** | UART0 TX / RX (console & flashing) |
| `1, 2, 5-7, 10-12, 15-18, 38-42, 47` | **Free** | Safe general-purpose I/O (`48` is onboard RGB LED on DevKitC-1) |

---

## 7. Alternatives & Optional Upgrades

- **Galvanic isolation (pH / EC):** If analog pH or EC readings drift or jump when submerged alongside DS18B20 probes, heaters, or pumps, add a **DFRobot Analog Signal Isolator (`DFR0504`)** or isolated I2C board to break water ground loops.
- **Hot-pluggable temperature connectors:** Replace 3.5 mm TRS jacks with keyed **GX12-3** aviation or **JST-XH 3-pin** connectors if you want to plug/unplug probes while powered.
- **Doser box alternatives (for >4 pumps or longer runs):**
  - **RJ45 + Cat5e/Cat6 (pure copper 24 AWG, never CCA):** Cheap cable alternative to GX16. Double up `+12V` (2 wires) and `GND` (2 wires), keep 4 wires for pumps, and clearly label both jacks `"12V - NOT ETHERNET"`.
  - **Differential I2C (`PCA9615`) + `PCA9685`:** Up to 16 PWM pumps without a second MCU. Pull `PCA9685 /OE` HIGH in the doser box so a disconnected cable disables all outputs.
  - **RS-485 (`MAX485` / `SP3485`) + small MCU (e.g. ESP32-C3 / RP2040):** Best EMI immunity on long runs (>3 m), supports local prime buttons/LEDs and a local heartbeat watchdog (auto-OFF if main box stops talking).
- **I/O expansion & richer displays:** Add **PCF8574 / MCP23017** (I2C digital I/O) or **PCA9685** (16-ch I2C PWM) on I2C0 when running low on pins, or swap the I2C OLED for a color **ST7789 / ILI9341** SPI TFT (needs 4 - 6 free GPIOs).
