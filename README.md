# rustyfiles-traffic-monitor

A Rust desktop monitor for Windows and Xubuntu. Run it independently, embed live readings beside Start in a compatible RustyFiles Dock, or add the Xfce panel plugin. Antigravity, Codex, Kiro and GitHub Copilot share a settings page with optional icons.

**[Setup and usage](docs/quickstart.md)** · [Implementation plan](docs/implementation-plan.md) · [Portable plugin example](examples/uptime)

---

## Windows features

### 1. Real-Time System & Network Monitoring (`tm-metrics`)
- **Network Throughput & Adapters**: 64-bit `GetIfTable2` / `MIB_IF_ROW2` counters and `GetAdaptersAddresses` adapter discovery supporting **Single Adapter**, **Auto-Select** (switches automatically away from idle interfaces after 30s), and **Select All** (hardware-only or all interfaces, spike-safe against adapter resets). Tracks upload/download rates and today's traffic.
- **CPU Usage & Frequency**: Locale-invariant PDH (`PdhAddEnglishCounterW` on `\Processor Information(_Total)\% Processor Utility` / `% Processor Time`) with automatic fallback to `GetSystemTimes`, plus CPU clock frequency via `% Processor Performance` and `CallNtPowerInformation`.
- **Memory, Disk & GPU**: `GlobalMemoryStatusEx` (usage %, used, available, total), PDH `\PhysicalDisk(*)\% Idle Time` (NVMe-safe clamping), and PDH `\GPU Engine(*)\Utilization Percentage` (aggregated per engine type).
- **Hardware Temperatures & Sensors**: Non-privileged user-mode sensors via dynamic `nvml.dll` (NVIDIA GPU temp/load), `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceTemperatureProperty`), and WMI `MSAcpi_ThermalZoneTemperature` (executed off the polling thread). Unavailable sensors report `--` cleanly.

### 2. Core Formatting, Persistence & Skins (`tm-core`, `tm-config`)
- **All 13 Built-in `DisplayItem`s**: `TDI_UP`, `TDI_DOWN`, `TDI_CPU`, `TDI_MEMORY`, `TDI_GPU_USAGE`, `TDI_CPU_TEMP`, `TDI_GPU_TEMP`, `TDI_HDD_TEMP`, `TDI_MAIN_BOARD_TEMP`, `TDI_HDD_USAGE`, `TDI_TOTAL_SPEED`, `TDI_CPU_FREQ`, `TDI_TODAY_TRAFFIC` plus `item_order` mapping for plugin items (`>= 13`).
- **TrafficMonitor Formatting & History Parity**: Byte/bit units (`B/s`, `b/s`, short mode `K/M/G`, fixed `KB/s`/`MB/s`), usage `%`, `°C`, `GHz`, and exact `history_traffic.dat` (`lines: "<N>"`, `YYYY/MM/DD <up_kB>/<down_kB>`) persistence with atomic writes and date rollover.
- **Configuration & Legacy INI Interop**: Primary `<config_dir>\config.toml` with optional import from existing TrafficMonitor `config.ini` (`%APPDATA%\TrafficMonitor\config.ini`, `%LOCALAPPDATA%\TrafficMonitor\config.ini`, or `TRAFFICMONITOR_LEGACY_INI`) and `[plugin_display_str_taskbar_window]` synchronization so plugins inspecting `..\config.ini` continue to work.
- **Skin Parser**: Supports TrafficMonitor `skin.xml` and `skin.ini` floating widget layouts.
- **Threshold Alerts**: Configurable alerts (`notify_tip`) for daily traffic limits, memory usage, and CPU/GPU/HDD/mainboard temperatures with cooldown intervals.

### 3. `ITMPlugin` C++ ABI Compatibility (`tm-plugin-host`)
- Binary-compatible `#[repr(C)]` vtables for `ITMPlugin` (API v1..v8), `IPluginItem` (16 slots), `ITrafficMonitor` (12 slots), and `IPluginDrawer` (10 slots) on `x86_64-pc-windows-msvc`.
- Thread-local UTF-16 scratch buffers for `GetMonitorValueString` and `GetStringRes` so background plugin pollers remain memory-safe.
- Dual-pass 32-bit DIB rendering (`DrawItem` / `DrawItemEx`) recovering premultiplied BGRA alpha for both GDI+/`AlphaBlend` plugins (such as `AntigravityPlugin.dll`) and legacy `DrawTextW` GDI plugins.
- Every `.dll` in the `plugins` folder (`%APPDATA%\rustyfiles-traffic-monitor\plugins`) is loaded when the monitor starts (unless disabled in Settings), using a separate helper process per DLL by default (including an options dialog message loop, cached snapshots and command forwarding). Native handles stay local to the process.
- *ARM64 note*: On `aarch64-pc-windows-msvc`, x64 plugin `.dll` loading is gracefully disabled with a clear status message while all native monitoring and UI features operate normally.

### 4. `rustyfiles` Integration (`tm-app`)
- **Live Look & HyperGlass**: Reads `RUSTYFILES_LOOK` (or `..\..\look.json`), watches for live changes via `ReadDirectoryChangesW`, applies `rf-glass` HyperGlass when `material == "glass"`, and falls back cleanly to Win32 Acrylic (`SetWindowCompositionAttribute`) or Solid fills.
- **Dock & Taskbar Detached Panel**: Reads `<addons_root>\dock-state.json` exported by `rustyfiles --dock`, validates Dock PID liveness via `OpenProcess`, aligns relative to `left_island` / `middle_island` / `right_island` with automatic overlap/clearance fallback (for `unified`, `merged`, or narrow gaps), and falls back to Windows `Shell_TrayWnd` / `TrayNotifyWnd` when the Dock is not running.
- **Display Surfaces**: Non-activating (`WS_EX_NOACTIVATE`) detached panel, skinnable floating window, system tray icon, multi-line hover tooltip, context menus, and Settings / Network Details / History Traffic / Plugins dialogs.

---

## Workspace Layout

```text
rustyfiles-traffic-monitor/
├── Cargo.toml                     # Workspace (edition = "2024", windows = "0.62", pinned rf-glass)
├── LICENSE                        # MIT
├── README.md
├── assets/
│   └── icon-256.png               # 256x256 RGBA add-on icon
├── .github/workflows/release.yml  # Tag CI build for x64 & arm64 zips + SHA256
├── crates/
│   ├── tm-core/                   # Domain types, DisplayItem, formatting, history, skin parser, alerts
│   ├── tm-config/                 # config.toml, config.ini interop, look.json & dock-state.json watchers
│   ├── tm-metrics/                # IP Helper, PDH English counters, memory, disk, GPU, sensors
│   ├── tm-plugin-host/            # #[repr(C)] ITMPlugin ABI host & dual-pass GDI/GDI+ DIB renderer
│   └── tm-app/                    # Binary `rustyfiles-traffic-monitor`: UI, panel, tray, CLI
└── tests/                         # Workspace integration & verification tests
```

---

## CLI Arguments

| Argument | Description |
|---|---|
| `--theme <system\|light\|dark\|black>` | Initial theme override (passed by `rustyfiles`) |
| `--lang <code>` | Initial language code (e.g., `en`, `tr`) |
| `--settings` | Opens (or focuses) the Settings window |
| `--quit` | Signals the running instance to exit cleanly |
| `--uninstall` | Removes user-enabled autostart entries and exits any running instance cleanly |
| `--config-dir <path>` | Overrides config directory (also via `TRAFFICMONITOR_CONFIG_DIR`) |

Unknown arguments are accepted quietly per `rustyfiles/docs/addons.md`.

---

## Building & Testing

### Prerequisites
- Windows 10 / 11 (`x86_64-pc-windows-msvc`, or `aarch64-pc-windows-msvc` for ARM64 cross-builds)
- Current stable Rust with Edition 2024 support

### Build & Run Tests
```powershell
# Run all workspace unit and integration tests
cargo test --workspace

# Build release binary (target\release\rustyfiles-traffic-monitor.exe)
cargo build --release
```

To run optional live plugin compatibility tests against a local `ITMPlugin` DLL:
```powershell
$env:TRAFFICMONITOR_TEST_PLUGIN_DLL = 'C:\path\to\AntigravityPlugin.dll'
cargo test -p tm-plugin-host
```

To cross-check ARM64 compilation:
```powershell
rustup target add aarch64-pc-windows-msvc
cargo check --target aarch64-pc-windows-msvc --workspace
```

---

## Installing in `rustyfiles`

Install **TrafficMonitor** from **Settings › Add-ons › Add-on store**, then press **Open**.
- Launches as a standalone detached panel aligned beside the rustyfiles Dock or Windows taskbar (plus an optional floating skinnable widget and tray icon), and follows rustyfiles' live `look.json` appearance automatically.
- Pressing **Open** again (or double-clicking / right-clicking the panel or tray icon) opens **Settings**.
- Settings and traffic history are kept in `%APPDATA%\rustyfiles-traffic-monitor` (retained on uninstall so your history isn't lost). Removing the add-on invokes `--uninstall`, which removes any user-enabled sign-in autostart entry and exits the running instance cleanly.

### Network & Privacy
With default settings, **all network and system monitoring stays 100% local** — nothing leaves your machine. Optional AI usage providers (Antigravity, Codex, Kiro, GitHub Copilot) start **disabled by default** and only query their respective endpoints (`management.<region>.kiro.dev`, `api.github.com/copilot_internal/user`, local `codex` CLI, or a user-configured HTTPS Hub URL) if you explicitly enable them in **Settings › Plugins**.

For advanced placement, Linux/Xfce packaging, and portable plugin workers, see [the quickstart](docs/quickstart.md).

---

## License

[MIT](LICENSE)
