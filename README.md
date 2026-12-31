# rustyfiles-traffic-monitor

A native Rust system, network, hardware-temperature, and AI-quota monitor for **Windows** and **Linux (Ubuntu / Xubuntu / Debian)**. Run it as a standalone HUD, integrate it with [rustyfiles](https://github.com/gelenmedya/rustyfiles), or dock it in the Xfce panel.

**[Quickstart & Advanced Setup](docs/quickstart.md)** · **[Latest Releases (Windows ZIP & Linux .deb)](https://github.com/ayush1920/rustyfiles-traffic-monitor/releases)** · [Implementation plan](docs/implementation-plan.md) · [Portable plugin example](examples/uptime)

---

## Platform Support

| Platform | Surfaces | Sensors | Release Artifact |
|---|---|---|---|
| **Windows 10 / 11** (`x64`, `arm64`) | Standalone HUD (free-flow or edge-snapped), rustyfiles Dock integration, classic TrafficMonitor skins, tray icon | NVML, AMD ADL, Storage WMI/IOCTL, ACPI, plus auto-detected HWiNFO64 / LibreHardwareMonitor | `rustyfiles-traffic-monitor-<ver>-{x64,arm64}.zip` (also in rustyfiles Add-on Store) |
| **Linux** (`amd64` / Xubuntu / Ubuntu / Debian & GTK 3 distros) | Standalone GTK 3 HUD, native Xfce 4 panel plugin, `--snapshot` JSON & `--genmon` CLI output | Native unprivileged `/sys/class/hwmon`, `/sys/class/thermal`, and dynamic NVIDIA `libnvidia-ml.so.1` | `traffic-monitor_<ver>_amd64.deb` + `xfce4-traffic-monitor-plugin_<ver>_amd64.deb` |

---

## Hardware Temperatures & Sensor Setup

CPU temperature monitoring is enabled by default (`CPU` probe + **CPU temperature** display item). Whenever you toggle **CPU / GPU / Disk / Board temperature** in Settings, TrafficMonitor automatically enables the corresponding hardware probe.

### What works out of the box

| Sensor | Linux (out of the box, no root) | Windows (out of the box, no drivers/admin) | Windows (with optional external/local source) |
|---|---|---|---|
| **CPU temperature** | **Full per-core / package / average** (`coretemp`, `k10temp`, `zenpower`, `x86_pkg_temp`, ARM `cpu_thermal`, `/sys/class/thermal`) | ACPI Thermal Zone fallback (often coarse/static on Windows) | **Full per-core / package / average** via HWiNFO64, LibreHardwareMonitor, or optional `tm-lhm-helper.exe` |
| **GPU temperature & load** | **Full** (`amdgpu`, `radeon`, `nouveau`, `i915`, `xe`, plus NVIDIA via `libnvidia-ml.so.1`) | **Full** (NVIDIA via `nvml.dll`, AMD Radeon via `atiadlxx.dll`, PDH GPU Engine) | **Full** |
| **NVMe / SATA disk temp** | **Full** (`nvme` and `drivetemp` `hwmon` chips, matched to block device & model) | **Full** (`MSFT_StorageReliabilityCounter` WMI + `IOCTL_STORAGE_QUERY_PROPERTY`) | **Full** |
| **Mainboard / EC temp** | **Full** (SuperIO `nct6*`/`it8*`/`lm7*` and laptop ECs: ThinkPad, Dell, HP, ASUS, MSI, Apple, etc.) | ACPI Thermal Zone fallback | **Full** via HWiNFO64, LibreHardwareMonitor, or optional `tm-lhm-helper.exe` |

### Linux: Getting all sensors in 30 seconds

Linux reads temperatures directly from kernel `sysfs` (`/sys/class/hwmon` and `/sys/class/thermal`) and NVIDIA's `libnvidia-ml.so.1` **with no root privileges and no extra daemons**:

1. **Install and start TrafficMonitor** (see [Installing on Linux](#installing-on-linux-ubuntu--xubuntu--debian) below). CPU, NVMe, and GPU temperatures usually appear immediately.
2. **Optional — enable SATA HDD/SSD temperatures** (NVMe works automatically):
   ```bash
   sudo modprobe drivetemp
   # Persist across reboots:
   echo drivetemp | sudo tee /etc/modules-load.d/drivetemp.conf
   ```
3. **Optional — expose motherboard SuperIO / fan-controller chips** if your board sensors aren't loaded by default:
   ```bash
   sudo apt install lm-sensors
   sudo sensors-detect --auto
   ```
4. **Pick sensors & alerts in UI:** Click the monitor (or run `traffic-monitor --settings`) → **Items** to show CPU/GPU/Disk/Board temperatures → **Hardware & Alerts** to verify the active backend, choose a specific CPU sensor (`Average Temperature`, `Package id 0`, `Tdie`, individual cores) or disk, and set desktop `notify-send` alerts.

### Windows: Getting full CPU core & motherboard temperatures

The Store / GitHub release ZIP intentionally ships **without kernel drivers** (like WinRing0) so it stays clean for Windows Defender and the rustyfiles Add-on Store. GPU and NVMe/SATA temperatures already work natively. For accurate per-core CPU package and motherboard temperatures, pick **any one** of these three options (TrafficMonitor detects them automatically in priority order when **Sensor Backend** is set to **Auto**):

1. **HWiNFO64 (recommended, zero extra files):**
   - Run [HWiNFO64](https://www.hwinfo.com/) in *Sensors-only* mode and enable **Settings → Main Settings → Shared Memory Support**.
   - TrafficMonitor automatically reads `Global\HWiNFO_SENS_SM2` in pure Rust — no configuration needed.
2. **LibreHardwareMonitor or OpenHardwareMonitor (background app):**
   - Run [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases) (or OpenHardwareMonitor) minimized in the tray.
   - TrafficMonitor automatically queries WMI `ROOT\LibreHardwareMonitor` / `ROOT\OpenHardwareMonitor`.
3. **Optional local `tm-lhm-helper.exe` bridge (no separate tray app):**
   - Download `LibreHardwareMonitorLib.dll` from [LibreHardwareMonitor Releases](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases) and run the included installer script (uses Windows' built-in `.NET Framework 4.x` `csc.exe`, no SDK needed):
     ```powershell
     .\scripts\Install-LhmHelper.ps1 -LhmDll "C:\path\to\LibreHardwareMonitorLib.dll"
     ```
   - This compiles `tm-lhm-helper.exe` and installs it alongside `LibreHardwareMonitorLib.dll` into `%APPDATA%\rustyfiles-traffic-monitor`, which persists across rustyfiles Add-on Store updates. Restart TrafficMonitor afterward.

**Selecting sensors in Windows Settings:** Open **Settings → HUD & Dock** to toggle CPU/GPU/HDD/Mainboard temperatures, and **Settings → System → Hardware Sensors & Storage** to view the active backend, switch between `Auto` / `LHM` / `Native`, select a CPU sensor (`Average Temperature`, `Core Average`, `CPU Package`, or individual cores), pick a disk, and configure tray temperature alerts.

---

## Key Features

### 1. Real-Time System & Network Monitoring (`tm-metrics`)
- **Network Throughput & Adapters**: Windows 64-bit `GetIfTable2` / `MIB_IF_ROW2` + `GetAdaptersAddresses` and Linux `/proc/net/dev` + `/sys/class/net`, supporting **Single Adapter**, **Auto-Select** (switches automatically away from idle interfaces after 30s), and **Select All** (hardware-only or all interfaces, spike-safe against adapter resets).
- **CPU Usage & Frequency**: Locale-invariant Windows PDH (`PdhAddEnglishCounterW` on `\Processor Information(_Total)\% Processor Utility` / `% Processor Time` with `GetSystemTimes` fallback) + `CallNtPowerInformation`, and Linux `/proc/stat` + `cpufreq/scaling_cur_freq` (`/proc/cpuinfo` fallback).
- **Memory, Disk & GPU**: `GlobalMemoryStatusEx` / `/proc/meminfo`, PDH `\PhysicalDisk(*)\% Idle Time` (NVMe-safe clamping) / `/proc/diskstats`, drive space (`df` / Windows volume queries), and PDH `\GPU Engine(*)\Utilization Percentage` / `amdgpu` `gpu_busy_percent` / NVML.
- **Hardware Temperatures & Sensors**: Multi-tier sensor pipeline on Windows (optional isolated LHM helper → HWiNFO64 shared memory → external LHM/OHM WMI → NVML / AMD ADL → Storage WMI / IOCTL → ACPI fallback) and native unprivileged `hwmon` + `thermal_zone` + `libnvidia-ml.so.1` on Linux. Unavailable sensors report `--` cleanly.

### 2. Formatting, Persistence, Alerts & AI Quotas (`tm-core`, `tm-config`, `tm-engine`)
- **All Built-in Display Items**: Upload, Download, CPU, Memory, GPU, CPU/GPU/Disk/Board Temp, Disk Usage, Total Speed, CPU Frequency, Today's Traffic, and Drive Space, plus plugin items.
- **TrafficMonitor History & Legacy INI Parity**: Byte/bit units (`B/s`, `b/s`, short `K/M/G`, fixed `KB/s`/`MB/s`), exact `history_traffic.dat` persistence with atomic writes and daily/weekly/monthly/quarterly/yearly views, classic `skin.xml` / `skin.ini` skin parsing (Windows), and optional import from legacy TrafficMonitor `config.ini`.
- **Threshold Alerts**: Configurable alerts for daily traffic, memory %, and CPU/GPU/disk/mainboard temperatures with cooldown intervals (Windows tray balloon notifications / Linux `notify-send`).
- **Optional AI Quota Providers**: Unified settings for Antigravity, Codex, Kiro, and GitHub Copilot (all **disabled by default**).

### 3. `ITMPlugin` C++ ABI Compatibility (Windows x64, `tm-plugin-host`)
- Binary-compatible `#[repr(C)]` vtables for `ITMPlugin` (API v1..v8), `IPluginItem`, `ITrafficMonitor`, and `IPluginDrawer` on `x86_64-pc-windows-msvc`, with dual-pass 32-bit DIB alpha recovery for GDI+ and GDI plugins.
- Every `.dll` in the `plugins` folder (`%APPDATA%\rustyfiles-traffic-monitor\plugins`) is loaded when the monitor starts (unless disabled in Settings), using a separate helper process per DLL by default (including an options dialog message loop, cached snapshots and command forwarding). Native handles stay local to the process.
- *ARM64 note*: On `aarch64-pc-windows-msvc`, x64 plugin `.dll` loading is gracefully disabled with a clear status message while all native monitoring and UI features operate normally.
- Cross-platform portable JSON-line plugin workers (`plugins/<name>.toml` or `plugins/<name>/plugin.toml`) are supported on both Windows and Linux (see [examples/uptime](examples/uptime)).

### 4. `rustyfiles` & Desktop Integration (`tm-app`, `tm-xfce`)
- **Live Look & HyperGlass (Windows)**: Reads `RUSTYFILES_LOOK` (or `..\..\look.json`), watches live edits via `ReadDirectoryChangesW`, applies Dark/Light/Black theme, accent, font, and Glass/Acrylic/Mica/Solid backdrop.
- **Flexible Placement**: Free-flow draggable HUD, screen edge snapping, rustyfiles Dock integration, Always-on-Top / Normal / Desktop (behind windows) Z-order layers, system tray icon, and multi-line hover tooltip.
- **Linux Desktop & Xfce Panel**: Native GTK 3 standalone window (`traffic-monitor --standalone`), native Xfce 4 panel plugin (`libtrafficmonitor.so`), headless `--background` sampler, `--snapshot` JSON output, and `--genmon` Xfce Generic Monitor formatting.

---

## Installing

### Installing in `rustyfiles` (Windows)

Install **TrafficMonitor** from **Settings › Add-ons › Add-on store** (or download the `x64` / `arm64` ZIP from [GitHub Releases](https://github.com/ayush1920/rustyfiles-traffic-monitor/releases)), then press **Open**.
- Launches as a standalone HUD aligned beside the rustyfiles Dock or Windows taskbar (with tray icon) and follows rustyfiles' live `look.json` appearance automatically.
- Pressing **Open** again (or double-clicking / right-clicking the panel or tray icon) opens **Settings**.
- Settings and traffic history live in `%APPDATA%\rustyfiles-traffic-monitor` (retained on uninstall). Removing the add-on invokes `--uninstall`, which cleans up any user-enabled sign-in autostart entry and exits the running instance cleanly.

### Installing on Linux (Ubuntu / Xubuntu / Debian)

Download the `.deb` packages from [GitHub Releases](https://github.com/ayush1920/rustyfiles-traffic-monitor/releases):

```bash
# Verify checksums
sha256sum -c SHA256SUMS.txt --ignore-missing

# Install standalone GTK monitor + Xfce 4 panel plugin (or install only traffic-monitor_*.deb)
sudo apt install ./traffic-monitor_*_amd64.deb ./xfce4-traffic-monitor-plugin_*_amd64.deb
```

- **Standalone HUD:** Launch **TrafficMonitor** from your application menu or run `traffic-monitor --standalone`.
- **Xfce panel:** Right-click the Xfce panel → **Panel → Add New Items → TrafficMonitor** and position it anywhere on the panel.
- **CLI / scripting:** `traffic-monitor --snapshot` outputs the live frame JSON; `traffic-monitor --genmon` formats markup for Xfce Generic Monitor; `traffic-monitor --settings` opens Settings; `traffic-monitor --quit` stops the sampler.
- Config lives in `$XDG_CONFIG_HOME/traffic-monitor` (`~/.config/traffic-monitor`) and traffic history in `$XDG_STATE_HOME/traffic-monitor` (`~/.local/state/traffic-monitor`).

---

## Workspace Layout

```text
rustyfiles-traffic-monitor/
├── Cargo.toml                     # Workspace (edition = "2024", windows = "0.62")
├── LICENSE                        # MIT
├── README.md
├── assets/
│   ├── icon.svg                   # Transparent plain vector add-on icon
│   ├── icon.ico                   # Multi-size Windows taskbar/exe icon (16..256px)
│   ├── icon-256.png               # 256x256 transparent RGBA add-on icon
│   └── providers/                 # Optional AI provider SVG icons & license
├── .github/workflows/release.yml  # Tag CI for Windows x64/arm64 ZIPs & Ubuntu/Xfce .deb packages
├── docs/
│   └── quickstart.md              # Detailed Windows, Linux/Xfce, provider & plugin guide
├── helpers/
│   └── tm-lhm-helper/             # Optional crash-isolated LibreHardwareMonitor bridge (Program.cs)
├── scripts/
│   ├── Install-LhmHelper.ps1      # One-command installer for optional tm-lhm-helper.exe on Windows
│   ├── Package-Windows.ps1        # Local Windows bundle helper
│   └── package-linux.sh           # Debian/Ubuntu/Xfce .deb packager
├── crates/
│   ├── tm-core/                   # Domain types, DisplayItem, formatting, history, skins, alerts
│   ├── tm-engine/                 # Display frame layout, AI quota providers, portable plugin runner
│   ├── tm-config/                 # config.toml, config.ini interop, look.json & dock-state.json watchers
│   ├── tm-metrics/                # Windows & Linux network/CPU/mem/disk/GPU/temperature sensors
│   ├── tm-plugin-host/            # Windows x64 #[repr(C)] ITMPlugin ABI host & isolated worker
│   ├── tm-app/                    # Binary `rustyfiles-traffic-monitor`: Windows & Linux GTK UI, tray, CLI
│   └── tm-xfce/                   # Native Xfce 4 panel plugin (`libtrafficmonitor.so`)
└── tests/                         # Workspace integration & verification tests
```

---

## CLI Arguments

| Argument | Description |
|---|---|
| `--theme <system\|light\|dark\|black>` | Initial theme override (passed by `rustyfiles`) |
| `--lang <code>` | Initial language code (e.g., `en`, `tr`) |
| `--settings` | Opens (or focuses) the Settings window |
| `--standalone` | Launches or switches to the standalone HUD window |
| `--quit` | Signals the running instance to exit cleanly |
| `--uninstall` | Removes user-enabled autostart entries and exits any running instance cleanly |
| `--config-dir <path>` | Overrides config directory (also via `TRAFFICMONITOR_CONFIG_DIR`) |
| `--snapshot` / `--genmon` / `--background` | Linux headless snapshot JSON, Xfce GenMon markup, or background sampler |

Unknown arguments are accepted quietly per `rustyfiles/docs/addons.md`.

---

## Building & Testing from Source

### Windows (`x86_64-pc-windows-msvc` / `aarch64-pc-windows-msvc`)
```powershell
# Run all workspace unit and integration tests
cargo test --workspace --locked

# Build release binary (target\release\rustyfiles-traffic-monitor.exe)
cargo build --release --locked -p tm-app

# Optional: cross-check ARM64 compilation
rustup target add aarch64-pc-windows-msvc
cargo check --target aarch64-pc-windows-msvc --workspace --locked
```

### Linux (Ubuntu / Xubuntu / Debian & other distros)
```bash
# Runtime/build libraries (GTK 3 for standalone app; libxfce4panel optional for Xfce plugin)
sudo apt install libgtk-3-0t64 libxfce4panel-2.0-4

# Run library tests
cargo test --workspace --locked --lib

# Build standalone binary (target/release/rustyfiles-traffic-monitor)
cargo build --release --locked -p tm-app

# Build Debian packages (dist/linux/*.deb) for standalone + Xfce panel plugin
bash scripts/package-linux.sh
```

---

## Network & Privacy

With default settings, **all network, system, and temperature monitoring stays 100% local** — nothing leaves your machine. Optional AI usage providers (Antigravity, Codex, Kiro, GitHub Copilot) start **disabled by default** and only query their respective endpoints (`management.<region>.kiro.dev`, `api.github.com/copilot_internal/user`, local `codex` CLI, or a user-configured HTTPS Hub URL) if you explicitly enable them in **Settings › Plugins**.

For advanced placement, Linux/Xfce packaging, and portable plugin workers, see [the quickstart](docs/quickstart.md).

---

## License

[MIT](LICENSE)
