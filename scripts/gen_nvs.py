#!/usr/bin/env python3
"""Generate an ESP-IDF NVS partition binary from config.yaml."""

import argparse
import csv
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
