#!/usr/bin/env python3
"""Generate an ESP-IDF NVS partition binary from config.yaml."""

import argparse
import csv
import math
import subprocess
import sys
import tempfile
from pathlib import Path

import yaml

NVS_NAMESPACE = "aquareo"
NVS_PARTITION_SIZE = "0x6000"


def main() -> None:
    parser = argparse.ArgumentParser(description="Build NVS partition image from config.yaml")
    parser.add_argument("config", type=Path, help="Path to config.yaml")
    parser.add_argument("output", type=Path, help="Output path for nvs.bin")
    parser.add_argument(
        "--size",
        default=NVS_PARTITION_SIZE,
        help=f"NVS partition size (default: {NVS_PARTITION_SIZE})",
    )
    args = parser.parse_args()

    raw = yaml.safe_load(args.config.read_text(encoding="utf-8")) or {}
    wifi = raw.get("wifi") or {}
    mqtt = raw.get("mqtt") or {}
    ph = raw.get("ph") or {}

    ssid = str(wifi.get("ssid") or "")
    password = str(wifi.get("password") or "")
    if not ssid:
        sys.exit("Error: wifi.ssid is required in config.yaml")

    rows = [
        ("key", "type", "encoding", "value"),
        (NVS_NAMESPACE, "namespace", "", ""),
        ("wifi_ssid", "data", "string", ssid),
        ("wifi_pass", "data", "string", password),
    ]

    mqtt_host = str(mqtt.get("host") or "").strip()
    if mqtt_host:
        mqtt_port = int(mqtt.get("port") or 1883)
        mqtt_user = str(mqtt.get("username") or "")
        mqtt_pass = str(mqtt.get("password") or "")
        mqtt_prefix = str(mqtt.get("discovery_prefix") or "homeassistant").strip() or "homeassistant"
        rows.extend(
            [
                ("mqtt_host", "data", "string", mqtt_host),
                ("mqtt_port", "data", "u16", str(mqtt_port)),
                ("mqtt_user", "data", "string", mqtt_user),
                ("mqtt_pass", "data", "string", mqtt_pass),
                ("mqtt_prefix", "data", "string", mqtt_prefix),
            ]
        )

    if ph:
        required_keys = ("point1_ph", "point1_mv", "point2_ph", "point2_mv")
        missing = [k for k in required_keys if ph.get(k) is None]
        if missing:
            sys.exit(f"Error: incomplete ph calibration in config.yaml (missing: {', '.join(missing)})")
        try:
            p1_ph = float(ph["point1_ph"])
            p1_mv = float(ph["point1_mv"])
            p2_ph = float(ph["point2_ph"])
            p2_mv = float(ph["point2_mv"])
        except (TypeError, ValueError) as exc:
            sys.exit(f"Error: invalid numeric value in ph calibration: {exc}")

        if not all(math.isfinite(v) for v in (p1_ph, p1_mv, p2_ph, p2_mv)):
            sys.exit("Error: ph calibration values must be finite numbers")
        if not (0.0 <= p1_ph <= 14.0 and 0.0 <= p2_ph <= 14.0):
            sys.exit("Error: ph calibration points must be in 0..=14")
        if not (0.0 <= p1_mv <= 5000.0 and 0.0 <= p2_mv <= 5000.0):
            sys.exit("Error: ph calibration voltages must be in 0..=5000 mV")
        if abs(p1_ph - p2_ph) < 1.0:
            sys.exit("Error: ph calibration points must differ by at least 1.0 pH")
        if abs(p1_mv - p2_mv) < 50.0:
            sys.exit("Error: ph calibration voltages must differ by at least 50 mV")

        rows.extend(
            [
                ("ph_p1_mph", "data", "u32", str(round(p1_ph * 1000))),
                ("ph_p1_uv", "data", "u32", str(round(p1_mv * 1000))),
                ("ph_p2_mph", "data", "u32", str(round(p2_ph * 1000))),
                ("ph_p2_uv", "data", "u32", str(round(p2_mv * 1000))),
            ]
        )

    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", suffix=".csv", newline="", delete=True) as csv_file:
        writer = csv.writer(csv_file)
        writer.writerows(rows)
        csv_file.flush()

        subprocess.run(
            [
                sys.executable,
                "-m",
                "esp_idf_nvs_partition_gen",
                "generate",
                csv_file.name,
                str(args.output),
                args.size,
            ],
            check=True,
        )


if __name__ == "__main__":
    main()
