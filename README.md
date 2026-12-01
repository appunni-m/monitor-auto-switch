# monitor-auto-switch

A compact Rust utility for selecting inputs on the two external Dell S2725QC monitors in this setup. It supports Ubuntu/Linux and Apple Silicon macOS, and can react to a Logitech Bolt receiver reconnecting through a USB switch.

The interactive menu lists the connected external displays and asks which ones to change. You can select one monitor or several, then choose an input separately for each selected display. Displays you leave unselected receive no DDC command.

## Install

The installer downloads the latest platform release, verifies its SHA-256 checksum, and places `monitor-switch` in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/appunni-m/monitor-auto-switch/main/install.sh | sh
```

To install and register a login watcher in one step, provide one assignment per display. The index comes from the list shown by the interactive menu:

```sh
curl -fsSL https://raw.githubusercontent.com/appunni-m/monitor-auto-switch/main/install.sh | sh -s -- --watch '1=usb-c,2=hdmi1'
```

The watcher starts at login as a user `systemd` service on Linux or a macOS LaunchAgent. The installer supports Ubuntu/Linux `x86_64` and Apple Silicon macOS (`arm64`). Make sure `~/.local/bin` is on `PATH` if you want to run the command without its full path.

## Select displays and switch

Start without arguments for the interactive menu:

```sh
monitor-switch
```

Choose **Choose displays and switch them now**, select display numbers such as `2` or `1,2`, then select an input for each. Enter `a` to select every listed display.

For keyboard shortcuts or scripts, pass explicit display-to-input assignments:

```sh
monitor-switch switch 1=hdmi1
monitor-switch switch 2=usb-c
monitor-switch switch 1=usb-c,2=hdmi1
```

Display numbers on Linux follow ascending DDC adapter numbers; the menu includes the DRM connector, adapter, and EDID model and serial when readable. On macOS the list uses the order of external Apple DDC endpoints; those endpoints have generic labels, and their order can change after displays are reconnected. Check the menu before saving a macOS assignment if the physical monitors could have changed order.

The command requires an explicit display assignment. To deliberately send the same input to every connected external display, use `all=`:

```sh
monitor-switch switch all=hdmi1
```

This keeps a forgotten display selection from silently turning into a multi-monitor change.

## USB switch watcher and startup

Choose **Choose displays and watch the Logitech Bolt USB switch** to run the watcher in the foreground, or use a saved mapping directly:

```sh
monitor-switch watch 1=usb-c,2=hdmi1
monitor-switch watch 2=usb-c --dry-run
```

The watcher listens for the Logitech Bolt receiver USB ID `046d:c548`. Put that receiver in the USB switch's shared downstream port; switching computers should detach it from one computer and attach it to the other. The watcher also reacts once at startup if the receiver is already present. It does not detect the MX devices when they are paired over Bluetooth, and it cannot detect a USB switch that keeps the receiver connected to both computers.

To register the watcher at login from the menu, select **Register selected displays to switch at login** and choose an input for each selected monitor. The equivalent command is:

```sh
monitor-switch startup register 1=usb-c,2=hdmi1
```

Manage the registration from the menu or with these commands:

```sh
monitor-switch startup status       # show whether the watcher is registered and running
monitor-switch startup stop         # stop it now; keep the login registration
monitor-switch startup deregister   # stop it and remove the login registration
monitor-switch uninstall            # confirm, then deregister and remove this executable
```

The watcher blocks on the operating system's USB event notification mechanism. It does not poll, grab keyboard or mouse input, or create a worker thread. `Ctrl-C` stops a foreground watcher.

For a keyboard shortcut that switches one display without running a watcher, bind a key to a command such as:

```sh
~/.local/bin/monitor-switch switch 2=hdmi1
```

## Safety and supported inputs

Each change sends only the DDC/CI Input Source write, VCP `0x60`, to the selected display endpoints. It does not access firmware-update features or alter other monitor settings. A write requests an input change; this utility does not read the monitor back to verify the result. If the selected computer is not sending video to that input, the monitor may show “No signal”; use the monitor's physical controls to select a working input.

The accepted inputs are `hdmi1`, `hdmi2`, and `usb-c`. HDMI 1 and HDMI 2 use MCCS values `0x11` and `0x12`. MCCS does not define a universal USB-C value for VCP `0x60`; this utility uses `0x1b`, which must match the monitor firmware. Try any new mapping with a single selected display before registering it for automatic use. Enable DDC/CI in each monitor's on-screen menu.

On Linux, the user needs read/write permission for each mapped `/dev/i2c-*` node, and the graphics driver must expose the external display's DDC adapter in sysfs. On Apple Silicon macOS, the DDC backend uses undocumented Apple `IOAVService` symbols, which may change in a macOS update.

## Build and test

Rust 1.82 or newer is required. The project uses only the Rust standard library.

```sh
cargo test --locked
cargo build --release
./target/release/monitor-switch
```

Tests use mock display targets and a mock service-command runner; they do not send DDC writes to real displays. Build on the target OS. The macOS binary targets Apple Silicon only; Linux uses the DRM connector-to-DDC sysfs mapping and excludes internal panels.

## License

MIT. See [LICENSE](LICENSE).

## References

- [Dell S2725QC product details](https://www.dell.com/en-us/shop/monitors/apd/dell-s-27-4k-usb-c-monitor-s2725qc/s2725qc_monitor/-) — input ports and monitor specifications.
- [Dell S2725QC manuals](https://www.dell.com/support/product-details/en-us/product/s2725qc-monitor/resources/manuals) — user guide and DDC/CI setting.
- [ddcutil FAQ](https://www.ddcutil.com/faq/) — VCP `0x60` values and the lack of a standardized USB-C value.
- [Apple IOKit USB-service notifications](https://developer.apple.com/documentation/iokit/1514362-ioserviceaddmatchingnotification) — event-driven device matching on macOS.
- [Linux DRM connector documentation](https://docs.kernel.org/gpu/drm-kms.html) — connector DDC adapter exposure used by the Linux backend.
