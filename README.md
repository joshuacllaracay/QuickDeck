# QuickDeck

A Windows 11 tray panel for changing pointer speed and volume in one click, with a
dashboard that lists every device Windows reports. Written in Rust. It works offline as a
standard user, with no account, telemetry, driver, service or administrator prompt.

![Icon: two white sliders on a blue tile](docs/icon.svg)

## Download

**[Download QuickDeck for Windows (zip)](https://github.com/joshuacllaracay/QuickDeck/raw/main/QuickDeck-windows-x64.zip)**

1. Extract the zip.
2. Run `quickdeck.exe`. There is nothing to install, and you can keep the file anywhere.

Needs 64-bit Windows 11. The EXE is not code-signed, so Windows may show "Windows protected your PC"
the first time. If you trust this download, choose **More info**, then **Run anyway**. You can also
[build it yourself](#build-it).

## Use it

- **Left-click the tray icon** to open or close the panel. Escape or a click elsewhere closes it.
- **Right-click it** for Open dashboard, Preferences and Quit.
- **Ctrl+Alt+Shift+Q** opens the panel from the keyboard. Change it in Preferences, where each
  speed preset can also have its own shortcut.
- The pencil next to *Pointer speed* renames presets and saves the current speed to them.
- Windows may first place the icon under the **^** arrow. Drag it onto the taskbar to keep it visible.

QuickDeck reads your settings when it starts and writes only when you change something. Its own
preferences are in `%LOCALAPPDATA%\QuickDeck\preferences.json`.

## Build it

Needs 64-bit Windows 11 (Windows 10 is untested) and an OpenGL-capable graphics driver.

1. Install the Microsoft C++ Build Tools with the Windows 11 SDK:

   ```powershell
   winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--passive --wait --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
   ```

2. Install Rust. `rust-toolchain.toml` selects the stable MSVC toolchain:

   ```powershell
   winget install --id Rustlang.Rustup -e
   ```

3. In a new terminal, from this folder:

   ```powershell
   cargo build --release
   ```

   The result is `target\release\quickdeck.exe`. Use `cargo run` for a debug build.

Checks:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests use stand-ins for Windows and never change your settings. A few only read them.
`cargo run --example inventory` prints how QuickDeck groups the devices on this PC.

## What it can do

| Item | Presentation | Windows interface |
| --- | --- | --- |
| Pointer speed, 1–20 | Inline, shared by all mice | `SystemParametersInfoW`, `SPI_GET/SETMOUSESPEED` |
| Wheel lines or one page | Inline, shared | `SPI_GET/SETWHEELSCROLLLINES` |
| Primary mouse button | Inline, shared | `SM_SWAPBUTTON`, `SPI_SETMOUSEBUTTONSWAP` |
| Key repeat delay and rate | Inline, shared | `SPI_GET/SETKEYBOARDDELAY`, `SPI_GET/SETKEYBOARDSPEED` |
| Playback volume and mute | Inline, per endpoint | `IAudioEndpointVolume` |
| Recording level and mute | Inline, per endpoint. Never records | `IAudioEndpointVolume` |
| Default audio device | Followed live. Changed in Windows Settings | `IMMNotificationClient` |
| Built-in panel brightness | Inline when Windows exposes it | `WmiMonitorBrightness`, `WmiMonitorBrightnessMethods` |
| External monitor brightness | Explanation and Display settings link | None used |
| Resolution and refresh rate | Read-only | `QueryDisplayConfig` |
| Bluetooth pairing and connection | Read-only and settings link | `DeviceInformation` |
| Touchpads, printers, cameras, controllers, storage, USB, network | Read-only and settings link | SetupAPI, `DeviceInformation` |
| System, virtual and unclassified entries | Read-only, behind a switch | SetupAPI |

Not included, by design: hardware DPI, polling rate, RGB, firmware, raw monitor commands and
anything that needs a vendor tool. Pointer speed may have no effect in games that read raw input.

## What the device words mean

- **Present**: Windows lists the device. A USB receiver can be present while whatever pairs with it is off.
- **Paired, not connected**: Bluetooth knows the device, and Windows says there is no link.
- **Connected**: the Bluetooth stack reports a live link.
- **Active**: one of its audio endpoints is available for use.

Functions are grouped only by the container ID or parent link Windows reports, never by name.

## How it is put together

| Path | Role |
| --- | --- |
| `src/engine.rs` | Shared state, and the queues to the workers |
| `src/edits.rs` | Coalescing, write and read-back, undo |
| `src/inventory.rs` | Grouping device nodes |
| `src/win/` | All Windows calls, one worker thread per area |
| `src/ui/` | Panel, dashboard and widgets |

Every edit carries its exact target. If a headset disconnects mid-drag, its pending edits are
dropped and nothing is sent to the device that becomes the default. Workers sleep until something
happens, and the UI draws only on input or change.

See [docs/manual-tests.md](docs/manual-tests.md) for the test checklist and what has been verified.
