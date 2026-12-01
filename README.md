# monitor-auto-switch

A small, dependency-free Rust utility for switching the external Dell S2725QC displays between their USB-C and HDMI inputs on Ubuntu/Linux and Apple Silicon Macs. It can run once from a keyboard shortcut or wait for the Logitech Bolt receiver used by an MX Master 4 / MX Mechanical setup.

It sends only the DDC/CI input-source write (VCP `0x60`). It does not update monitor firmware, change other monitor settings, or send commands to Logitech devices. Switching to a disconnected input can leave a display showing “No signal”; choose an input that is connected to that computer.

## Install

The installer downloads a platform-specific release, verifies its SHA-256 checksum, and installs the binary to `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/appunni-m/monitor-auto-switch/main/install.sh | sh
```

To also enable a login-time USB receiver watcher, pass the input connected to that computer. For example:

```sh
curl -fsSL https://raw.githubusercontent.com/appunni-m/monitor-auto-switch/main/install.sh | sh -s -- --watch usb-c
```

Use `--watch hdmi1` or `--watch hdmi2` on a computer connected through that input. The watcher is installed as a user `systemd` service on Linux or a macOS LaunchAgent. It starts at user login. The watcher process blocks on OS USB notifications; it does not poll or create a background worker thread. Without `--watch`, only the command-line utility is installed.

The installer supports Ubuntu/Linux `x86_64` and Apple Silicon macOS (`arm64`). Check that `~/.local/bin` is on `PATH`, then run `monitor-switch --help`.

## Use

Switch both connected external displays once:

```sh
monitor-switch hdmi1
monitor-switch hdmi2
monitor-switch usb-c
```

Run `monitor-switch watch <input>` to wait for the Logitech Bolt receiver (`046d:c548`) to attach. This is the USB switch trigger: the receiver must be plugged into the switch's shared downstream port so that selecting a computer causes it to enumerate on that computer. The watcher also switches once at startup if the receiver is already attached. If the switch keeps the receiver logically connected to both computers, or the mouse and keyboard use Bluetooth instead of the shared Bolt receiver, no attach event will occur.

On Linux, the user needs read/write permission for the display's `/dev/i2c-*` nodes, and the graphics driver must expose each external connector's DDC adapter in sysfs. On macOS, the Apple Silicon backend uses undocumented Apple `IOAVService` symbols. A macOS update may change that private interface. The Linux watcher uses kernel USB hotplug events; both watchers use one blocking event loop and no periodic scan.

For a manual keyboard shortcut instead of the USB watcher, bind a shortcut to:

```sh
/home/YOUR_USER/.local/bin/monitor-switch hdmi1
```

## Inputs and safety

The Dell S2725QC exposes USB-C, HDMI 1, and HDMI 2. This utility accepts only those names; it rejects raw numeric values and unrelated inputs. HDMI 1 and HDMI 2 use MCCS input values `0x11` and `0x12`. USB-C is sent as value `0x1b`; MCCS does not standardize a USB-C value, so confirm that mapping with the specific monitor firmware before enabling the USB-C watcher. An unsupported value can be ignored or select an unavailable input; this utility never writes another VCP feature.

Enable DDC/CI in each monitor's OSD. DDC/CI input switching is a write-only request here: the utility reports the transfer result, not a verified on-screen change. If a monitor does not respond, use its physical controls to select the active input and check DDC/CI.

## Build from source

Rust 1.82 or newer is required. The project uses only the Rust standard library.

```sh
cargo build --release
./target/release/monitor-switch hdmi1
```

Build on the target OS. The macOS binary targets Apple Silicon only; Linux uses the DRM connector-to-DDC sysfs mapping and excludes internal panel connectors.

## License

MIT. See [LICENSE](LICENSE).

## References

- [Dell S2725QC manuals](https://www.dell.com/support/product-details/en-us/product/s2725qc-monitor/resources/manuals) — input ports and DDC/CI setting.
- [ddcutil FAQ](https://www.ddcutil.com/faq/) — explains that MCCS does not define a USB-C input value.
- [Apple IOKit USB-service notifications](https://developer.apple.com/documentation/iokit/1514362-ioserviceaddmatchingnotification) — event-driven device matching on macOS.
- [Linux DRM connector documentation](https://docs.kernel.org/gpu/drm-kms.html) — connector DDC adapter exposure used by the Linux backend.
- [Logitech MX Master 4 setup](https://hub.sync.logitech.com/mx-master-4/post/getting-started---mx-master-4-LSEt5tZXsbeMP3c) — Bolt receiver and Bluetooth connection options.
