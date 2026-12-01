#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONFIG_FILE="$ROOT_DIR/config.yaml"
PORT=""
MODE="all"
NVS_OFFSET="0x9000"
NVS_SIZE="0x6000"

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Build and flash Aquareo firmware and/or inject config.yaml into ESP32-S3 NVS.

Options:
  --config-only       Only generate and flash NVS from config.yaml (no Rust build)
  --app-only          Only build and flash firmware (leave NVS untouched)
  --config <path>     Path to YAML config file (default: ./config.yaml)
  --port <device>     Serial port (default: auto-detect /dev/ttyUSB0 or /dev/ttyACM0)
  -h, --help          Show this help
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --config-only) MODE="config"; shift ;;
        --app-only) MODE="app"; shift ;;
        --config) CONFIG_FILE="$2"; shift 2 ;;
        --port) PORT="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage; exit 1 ;;
    esac
done

if [[ -z "$PORT" ]]; then
    if [[ -e /dev/ttyUSB0 ]]; then
        PORT="/dev/ttyUSB0"
    elif [[ -e /dev/ttyACM0 ]]; then
        PORT="/dev/ttyACM0"
    else
        PORT="/dev/ttyUSB0"
    fi
fi

[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
[[ -f "$HOME/export-esp.sh" ]] && source "$HOME/export-esp.sh"

cd "$ROOT_DIR"

if [[ "$MODE" == "all" || "$MODE" == "app" ]]; then
    echo "==> Building firmware..."
    cargo build
    echo "==> Flashing firmware to $PORT..."
    espflash flash --port "$PORT" target/xtensa-esp32s3-espidf/debug/aquareo
fi

if [[ "$MODE" == "all" || "$MODE" == "config" ]]; then
    if [[ ! -f "$CONFIG_FILE" ]]; then
        echo "Error: config file not found at $CONFIG_FILE" >&2
        echo "Copy config.example.yaml to config.yaml and fill in your values." >&2
        exit 1
    fi

    IDF_PYTHON="$(compgen -G "$ROOT_DIR/.embuild/espressif/python_env/*/bin/python" | head -n 1 || true)"
    if [[ -z "$IDF_PYTHON" ]]; then
        echo "Error: ESP-IDF Python env not found in .embuild/. Run 'cargo build' once first." >&2
        exit 1
    fi

    NVS_BIN="$ROOT_DIR/target/nvs.bin"
    echo "==> Generating NVS partition from $(basename "$CONFIG_FILE")..."
    "$IDF_PYTHON" "$ROOT_DIR/scripts/gen_nvs.py" "$CONFIG_FILE" "$NVS_BIN" --size "$NVS_SIZE"

    echo "==> Flashing NVS partition to $NVS_OFFSET on $PORT..."
    espflash write-bin --port "$PORT" "$NVS_OFFSET" "$NVS_BIN"
    rm -f "$NVS_BIN"
fi

echo "==> Done."
