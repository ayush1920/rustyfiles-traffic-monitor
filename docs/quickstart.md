# TrafficMonitor 0.1.2

## Windows

Run `rustyfiles-traffic-monitor.exe --after-start` with the patched RustyFiles Dock. The Start icon stays first. Click the monitor for Settings. **General** includes the connection selector, sample interval, font picker, link details and traffic history. Choose speed units and bits or bytes in **Placement**. Open **Plugins**, select a plugin and choose **Options**. Right-click for shortcuts. **Placement** offers left, center, right and detached. Leave the edge on **Auto** to use the Dock. Screen 0 is primary.

The same executable accepts `--standalone`, `--dock-center`, `--dock-right`, `--settings` and `--quit`. Placement commands also work on an existing instance. Without an acknowledgement from a compatible host, the monitor uses the geometry file, Windows taskbar or a screen edge. A stock release of RustyFiles cannot render the slot. A future RustyFiles update can replace the local patch.

The local package contains the monitor, a ZIP, a matching manifest and the patched host. The manifest uses an absolute path. Rebuild it after moving the directory. For a separate test, use `scripts/Test-Host.ps1` after `scripts/Package-Windows.ps1`. The test installs into a temporary folder, exercises the real pipe for all three sections and removes the add-on.

Settings and traffic history live in `%APPDATA%\rustyfiles-traffic-monitor`. The first run can import the original configuration, traffic history and Antigravity display settings. Use `--isolated --config-dir <new-directory>` for a clean test. A running instance records its attachment, monitor and slot in `dock-status.json`. The installed Dock follows the RustyFiles palette and the detached window watches `look.json`.

## Xubuntu and Xfce

Install the standalone Debian package alone, or install both together from the directory with the release files.

```sh
sha256sum -c SHA256SUMS
sudo apt install ./traffic-monitor_0.1.2_amd64.deb ./xfce4-traffic-monitor-plugin_0.1.2_amd64.deb
```

Right-click the Xfce panel, choose **Panel → Add New Items → TrafficMonitor** and move the item beside the application menu, an expanding separator, or the clock. Click it to open settings. Removing the panel item restores the independent GTK window after five seconds. The desktop launcher and `traffic-monitor --standalone` open the independent view. On Wayland the compositor may choose the position. Use X11 for precise edge placement.

Use `traffic-monitor --snapshot` to inspect a display frame. The optional Xfce Generic Monitor command is `traffic-monitor --genmon` with an existing instance. `--background` is for headless collection. Use `--refresh` to request quota data or `--quit` to stop the sampler. Remove the panel item first if you don't want it to start the sampler again.

Settings live under `$XDG_CONFIG_HOME/traffic-monitor` (default `~/.config/traffic-monitor`), history under `$XDG_STATE_HOME/traffic-monitor`, and the local display socket under `$XDG_RUNTIME_DIR/traffic-monitor`. To build, run `bash scripts/package-linux.sh` on an amd64 Ubuntu 24.04 or newer system with Rust, a linker, GTK 3, libxfce4panel 2.0 and dpkg-deb. The app alone only needs GTK 3. Use **Display** for network selection, units and font, **Items** to toggle readings, **Hardware & Alerts** to inspect active sensors and configure `notify-send` alerts, and **Traffic history** for daily, weekly, monthly, quarterly and yearly totals. Windows skins and DLLs require Windows.

## Hardware temperatures and sensors

**CPU temperature** is enabled by default. Enabling **GPU**, **Disk**, or **Board** temperature in Settings automatically turns on its matching hardware probe.

- **Linux (works out of the box, no root):** Reads `/sys/class/hwmon` (`coretemp`, `k10temp`, `zenpower`, `amdgpu`, `i915`, `xe`, `nvme`, `drivetemp`, SuperIO/EC chips), `/sys/class/thermal`, and NVIDIA `libnvidia-ml.so.1`. For SATA drive temps run `sudo modprobe drivetemp`; for unloaded motherboard SuperIO chips run `sudo apt install lm-sensors && sudo sensors-detect --auto`.
- **Windows (no drivers bundled in the Store ZIP):** GPU temperature/load (NVIDIA `nvml.dll`, AMD `atiadlxx.dll`) and NVMe/SATA disk temperatures (Storage WMI + IOCTL) work out of the box. For accurate per-core CPU package and motherboard temperatures, use any one of:
  1. **HWiNFO64** with *Settings → Shared Memory Support* enabled (auto-detected via `Global\HWiNFO_SENS_SM2`).
  2. **LibreHardwareMonitor** or **OpenHardwareMonitor** running in the background (auto-detected via WMI).
  3. Optional local bridge: run `.\scripts\Install-LhmHelper.ps1 -LhmDll "C:\path\to\LibreHardwareMonitorLib.dll"` to compile and install `tm-lhm-helper.exe` into `%APPDATA%\rustyfiles-traffic-monitor` (persists across Store updates).

## Provider setup

Each provider has independent icon, style, labels, refresh and display controls. The defaults for a clean profile leave providers off. **Apply** or **Save** starts enabled sources. Use a local snapshot file to override live access. The Dock has no hover pop-up. Two-row Dock text is capped at 14 logical pixels to keep both lines visible.

| Provider | Source and behavior |
|---|---|
| Antigravity | Reads the token-free Rainmeter file at `%LOCALAPPDATA%\AntigravityQuota\snapshot.json`. Follows the active visible account unless you enter a profile ID. On Windows, selecting `vault.dat` explicitly reads cached quota fields under the shared mutex using current-user DPAPI. AgVerse and Rainmeter retain responsibility for sign-in, switching and fresh data. A stale warning means the upstream snapshot needs refreshing. |
| Antigravity on Linux | Select a synchronized token-free snapshot or enter the HTTPS Hub base URL. Use a read-only widget token via `AGHUB_QUOTA_TOKEN` or the configured Secret Service item. Keep credentials out of the URL and config. |
| Codex | Uses the installed, signed-in Codex CLI and its app-server rate-limit response. Shows the windows reported by the CLI. |
| Kiro | Uses the local Kiro SSO cache and the regional usage API. The icon replaces the primary label. Overage, amounts and count direction are optional. |
| Copilot | Uses the selected GitHub CLI account and the Copilot internal usage endpoint. The endpoint may change. Requires `gh` and a valid sign-in. |

Smart Mode tracks decreases in the active profile. One decreasing family stays selected while idle. Simultaneous decreases show the active families without their weekly rows, then return to the first available family on the next idle sample. Argon uses its weekly allowance as its primary value. **Hide weekly** affects the secondary windows. Use comma-separated keys such as `g_5h,g_wk,c_5h,c_wk,a_wk` and labels such as `g_5h=Gem,c_5h=Claude`. Other keys include `primary,codex_wk,credits,overage,premium_interactions,chat,completions`.

## Plugins

Every Windows x64 DLL in the monitor's `plugins` folder (`%APPDATA%\rustyfiles-traffic-monitor\plugins`) is loaded when the monitor starts (unless disabled in Settings), running in a separate helper process by default. Restart after installing DLLs or enabling a native replacement. The Dock receives text values. Custom bitmaps stay in the standalone panel. A trusted DLL that requires raw handles can use the compatibility setting `in_process = true` under `[plugins]`, at the cost of crash isolation.

Place a manifest in the configuration directory at `plugins/name.toml` or `plugins/name/plugin.toml`. Reopen **Plugins** to discover it. Choose **Enable / Disable**, edit its JSON options, then **Set options** and **Apply & Save**. On Linux select its nested page under **Plugins** and save. Each worker receives its own options object on poll. Discovery alone does not run a program.

Portable workers are executable programs with the user's OS permissions. Review them before enabling. Build the included example in `examples/uptime` using `rustc --edition 2024 main.rs -o uptime.exe` on Windows or `rustc --edition 2024 main.rs -o uptime` on Linux. Set the existing `plugins` array inside `[providers]` to the absolute path of `windows.toml` or `plugin.toml`, respectively, then restart.

The manifest has a dotted ID, protocol version 1, relative executable, optional argument array and an interval in seconds. The host sends one JSON line per poll, for example `{"v":1,"method":"poll","id":"example.uptime"}`. The worker writes and flushes one line like `{"v":1,"items":[{"label":"Up","value":"42s"}],"tip":"Plugin uptime"}`. Output is limited to 8 KiB, eight items and four seconds per poll. The host retries failures with backoff. No account or vault data is part of the poll request.
