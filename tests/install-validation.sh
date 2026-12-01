#!/bin/sh
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)

accept() {
    MONITOR_SWITCH_VALIDATE_ONLY=1 sh "$ROOT_DIR/install.sh" --watch "$1" >/dev/null
}

reject() {
    if MONITOR_SWITCH_VALIDATE_ONLY=1 sh "$ROOT_DIR/install.sh" --watch "$1" >/dev/null 2>&1; then
        echo "expected installer to reject mapping: $1" >&2
        exit 1
    fi
}

accept '1=usb-c,2=hdmi1'
accept 'all=usb-c'
reject '1=displayport'
reject '1=usb-c,1=hdmi1'
reject '0=usb-c'
reject 'usb-c'
reject '1=usb-c,'
reject ',1=usb-c'
reject '1=usb-c,,2=hdmi1'
reject 'all=usb-c,1=hdmi1'

echo "installer mapping validation passed"
