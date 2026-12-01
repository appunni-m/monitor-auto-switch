#!/bin/sh
set -eu

WATCH_SOURCE=
if [ "${1-}" = "--watch" ]; then
    WATCH_SOURCE=${2-}
    if [ "$#" -ne 2 ]; then
        echo "usage: install.sh [--watch hdmi1|hdmi2|usb-c]" >&2
        exit 2
    fi
    case "$WATCH_SOURCE" in
        hdmi1|hdmi2|usb-c) ;;
        *) echo "unsupported watcher input: $WATCH_SOURCE" >&2; exit 2 ;;
    esac
elif [ "$#" -ne 0 ]; then
    echo "usage: install.sh [--watch hdmi1|hdmi2|usb-c]" >&2
    exit 2
fi

OS=$(uname -s)
ARCH=$(uname -m)
case "$OS/$ARCH" in
    Linux/x86_64|Linux/amd64) ASSET=monitor-switch-linux-x86_64 ;;
    Darwin/arm64|Darwin/aarch64) ASSET=monitor-switch-macos-aarch64 ;;
    *) echo "unsupported platform: $OS/$ARCH" >&2; exit 1 ;;
esac

INSTALL_DIR=${MONITOR_SWITCH_INSTALL_DIR:-"$HOME/.local/bin"}
BIN_PATH=$INSTALL_DIR/monitor-switch
RELEASE_URL=https://github.com/appunni-m/monitor-auto-switch/releases/latest/download
TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

curl -fsSL --retry 3 --connect-timeout 15 --max-time 180 --progress-bar \
    "$RELEASE_URL/$ASSET" -o "$TMP_DIR/monitor-switch"
curl -fsSL --retry 3 --connect-timeout 15 --max-time 180 --progress-bar \
    "$RELEASE_URL/$ASSET.sha256" -o "$TMP_DIR/monitor-switch.sha256"
EXPECTED=$(awk 'NR == 1 {print $1}' "$TMP_DIR/monitor-switch.sha256")
case "$OS" in
    Linux) ACTUAL=$(sha256sum "$TMP_DIR/monitor-switch" | awk '{print $1}') ;;
    Darwin) ACTUAL=$(shasum -a 256 "$TMP_DIR/monitor-switch" | awk '{print $1}') ;;
esac
if [ -z "$EXPECTED" ] || [ "$EXPECTED" != "$ACTUAL" ]; then
    echo "downloaded binary checksum did not match the release checksum" >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"
chmod 755 "$TMP_DIR/monitor-switch"
mv "$TMP_DIR/monitor-switch" "$BIN_PATH"
echo "installed $BIN_PATH"

if [ -z "$WATCH_SOURCE" ]; then
    echo "Run: $BIN_PATH hdmi1"
    exit 0
fi

case "$OS" in
    Linux)
        command -v systemctl >/dev/null 2>&1 || {
            echo "systemctl is required to enable the login-time watcher" >&2
            exit 1
        }
        UNIT_DIR=$HOME/.config/systemd/user
        mkdir -p "$UNIT_DIR"
        cat > "$UNIT_DIR/monitor-switch.service" <<EOF
[Unit]
Description=Switch Dell monitor inputs when the Logitech Bolt receiver attaches

[Service]
ExecStart=$BIN_PATH watch $WATCH_SOURCE
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF
        systemctl --user daemon-reload
        systemctl --user enable --now monitor-switch.service
        echo "enabled the monitor-switch user service"
        ;;
    Darwin)
        AGENT_DIR=$HOME/Library/LaunchAgents
        AGENT_PATH=$AGENT_DIR/com.appunni.monitor-switch.plist
        mkdir -p "$AGENT_DIR"
        BIN_XML=$(printf '%s' "$BIN_PATH" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g')
        cat > "$AGENT_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.appunni.monitor-switch</string>
  <key>ProgramArguments</key><array><string>$BIN_XML</string><string>watch</string><string>$WATCH_SOURCE</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
EOF
        USER_ID=$(id -u)
        launchctl bootout "gui/$USER_ID" "$AGENT_PATH" >/dev/null 2>&1 || true
        launchctl bootstrap "gui/$USER_ID" "$AGENT_PATH"
        echo "enabled the monitor-switch LaunchAgent"
        ;;
esac
