# Aquareo Main Carrier Board (v1.0)

Open-source 2-layer carrier PCB (`155 mm x 108 mm`) for the **Aquareo** reef aquarium controller, designed in **KiCad 10** for **JLCPCB SMT assembly** (with pluggable/replaceable modules for saltwater durability).

## Key Features & Safety

- **12V DC Input & Protection:** Parallel 5.5x2.1 mm barrel jack (`J1`) and 5.0 mm screw terminal (`J2`), protected by a `3A` PTC resettable fuse (`F1`), `SS54` 5A reverse-polarity Schottky diode (`D2`), and `SMBJ15A` surge TVS (`D1`).
- **Onboard 12V -> 5V 3A Synchronous Buck (`U1` TPS54302):** High-efficiency TI buck regulator (`10 uH` shielded inductor, `75k / 10k` divider -> ~5.07V, `68 pF` Cff, `2x 22 uF` output caps).
- **Backfeed-Proof ESP32-S3 Power Feed:** `+5V` -> `1A PTC` (`F2`) -> `SS34` Schottky diode (`D3`) -> `JP1` 2-pin isolate jumper -> ESP32 `5VIN`. Prevents USB-to-5V supply fights so plugging USB into the ESP32 while on 12V cannot damage the board or PC.
- **Dual-Width ESP32-S3-DevKitC-1-N16R8 Socket (`J3` + `J4`):**
  - Supports **both** standard 44-pin (`2x22`) board widths on one PCB:
    - **Outer column (`25.40 mm` / `1.0"`):** Generic/Amazon N16R8 DevKitC-1 clones (e.g., 28 mm wide boards).
    - **Inner column (`22.86 mm` / `0.9"`):** Official Espressif `ESP32-S3-DevKitC-1`.
  - Solder a single `1x22` female pin socket on `J3` and one `1x22` female pin socket into whichever column of `J4` matches your physical board.
- **USB-A Host Port for EG-PMS2 Powerstrip (`J19`):** Wired to ESP32-S3 native USB (`GPIO 19` D- / `GPIO 20` D+) via `22 Ohm` series resistors (`R16/R17`), `USBLC6-2SC6` ESD protection (`U2`), `500 mA` PTC (`F4`), and `100 uF` VBUS bulk capacitor (`C8`). *(Flash/debug via the ESP32's `UART/COM` USB-C port; do not plug a cable into the devkit's native `USB` USB-C port while `J19` is in use.)*
- **Pluggable Sensors & Expansion:**
  - **2x DS18B20 Temperature Probes (`J10`, `J11`):** SMD 3.5 mm audio jacks (`PJ-320D-4A`, LCSC `C95562`: `Tip=+3V3`, `R1=GPIO 4`, `R2/Sleeve=GND`) with onboard `4.7 kOhm` pull-up (`R7`). *Power off before plugging/unplugging TRS jacks.*
  - **ADS1115 16-bit I2C ADC Socket (`J5`):** Standard `1x10` female socket (`0x48`, `ADDR` tied to `GND`), `GPIO 8/9` I2C0 with `4.7 kOhm` pull-ups (`R8/R9`).
  - **Mini DS3231 RTC (`J6`):** `1x5` `2.54 mm` footprint matching the 5-pin mini DS3231 (`+ D C NC -` = `3V3, SDA, SCL, NC, GND`). Solder a **1x5 male header** to plug the mini DS3231 straight onto the PCB (no jumper wires), or a **1x5 female socket** if you prefer jumper wires.
  - **Spare I2C Expansion (`J9`):** `1x4` header (`3V3, GND, SDA, SCL`) for OLED display or I/O expanders.
  - **pH (`J7`) & Future DFRobot EC K=10 (`J8`):** `1x3` male headers (`Pin 1: GND`, `Pin 2: +5V`, `Pin 3: DATA` — matches DFRobot Gravity 3-pin cable: black `GND`, red `5V`, blue signal) routed through `1 kOhm + 10 nF` RC filters into ADS1115 `A0` (pH) and `A1` (EC).
- **Doser Link (`J12`, 6-Pin Header):**
  - `1: GND`, `2: +12V` (`2A PTC F3`), `3: PUMP_1 (GPIO 13)`, `4: PUMP_2 (GPIO 14)`, `5: PUMP_3 (GPIO 21)`, `6: PUMP_4_SPARE (GPIO 15)` — each signal protected by an onboard `220 Ohm` series resistor (`R12-R15`). Keep the `10 kOhm` MOSFET gate pull-downs inside the sump doser box as documented in [`docs/HARDWARE.md`](../../docs/HARDWARE.md).
- **Spare Power Outputs:**
  - **2x Spare USB-A 5V Power-Only Ports (`J20`, `J21`):** `1A PTC` each (`F5`, `F6`).
  - **3x Spare 5V Screw Terminals (`J16-J18`):** Shared `1.5A PTC` (`F7`).
  - **3x Spare 12V Screw Terminals (`J13-J15`):** Shared `2A PTC` (`F8`).
- **Status LEDs:** `D4` (+12V Red), `D5` (+5V Green), `D6` (+3.3V Blue).

---

## Files & Manufacturing Outputs

| File / Folder | Purpose |
| --- | --- |
| `aquareo-main.kicad_pro` / `.kicad_sch` / `.kicad_pcb` | KiCad 10 source project (open in KiCad 10 to inspect/edit) |
| `output/schematic-renders/aquareo-main.png` | Rendered A2 schematic preview |
| `output/3d/pcb_top_3d.png` & `pcb_bottom_3d.png` | Rendered 3D PCB top & bottom previews |
| `output/jlcpcb/aquareo-main-gerbers.zip` | Gerbers + Excellon drill archive |
| `output/jlcpcb/bom_jlcpcb.csv` & `cpl_jlcpcb.csv` | Economic SMD-only JLCPCB BOM + CPL (56 SMD parts including the 2x SMD 3.5 mm audio jacks) |

---

## Pre-Order Checklist (Before Uploading to JLCPCB)

1. **Open `aquareo-main.kicad_pcb` in KiCad 10** and press **`B`** to fill the bottom `B.Cu` `GND` copper pour, run DRC (`Inspect -> Design Rules Checker`), and re-export Gerbers (`File -> Fabrication Outputs -> Gerbers` + `Drill`) so the filled ground plane is included in your final fabrication ZIP. *(All `GND` connections are already explicitly routed as tracks too.)*
2. **Verify your physical ESP32-S3-DevKitC-1 pinout** silkscreen against `J3` (left) and `J4` (right) with antenna at the TOP and USB-C at the BOTTOM, especially `5V` (`J3-21`), `GND` (`J3-22`, `J4-1/21/22`), `GPIO 19/20` (`J4-20/19`), `GPIO 4` (`J3-4`), `GPIO 8/9` (`J3-12/15`), and `GPIO 13/14/21` (`J3-19/20`, `J4-18`).
3. **Verify JLCPCB SMD preview rotations:** In JLCPCB's online 3D assembly preview, double-check polarity/Pin-1 orientation of `U1` (TPS54302), `U2` (USBLC6-2SC6), `D1` (SMBJ15A), `D2` (SS54), `D3` (SS34), `C1`/`C8` (electrolytics), and `D4-D6` (LEDs).
4. **Save money on assembly:** Have JLCPCB assemble all **SMD parts** (buck converter, fuses, diodes, resistors, caps, LEDs, ESD IC) and hand-solder the through-hole connectors (`PinSocket`, `PinHeader`, screw terminals, USB-A, 3.5 mm jacks, barrel jack) yourself—this avoids JLCPCB's THT hand-soldering surcharge (~$15-$25).
5. **First power-up test (BEFORE plugging in the ESP32-S3!):** Pull jumper `JP1`, apply 12V DC, verify `LED_12V` and `LED_5V` light up, and measure `+5V` (~5.0V) and `ESP_5V_DIODE` (~4.6-4.8V) with a multimeter before installing `JP1` and inserting the ESP32-S3.
