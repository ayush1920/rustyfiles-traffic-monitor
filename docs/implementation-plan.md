# TrafficMonitor for Windows, RustyFiles and Xubuntu

**Proposed implementation plan · 28 December 2026 · No product changes in this revision**

Build on the existing Rust port. One per-user instance owns measurement, history, provider access and settings. It can draw its own panel, feed an optional RustyFiles Dock component or feed an Xfce panel plugin. The Windows add-on and standalone downloads use the same executable. Either desktop can run without RustyFiles.

**First deliverable** — start the monitor on a Windows desktop with no Explorer taskbar, no tray and no Dock integration. The user should immediately see traffic and be able to open Settings, change placement and quit. This release must be usable even if upstream never lists the add-on.

## What the user sees

| Environment | Preferred display | If that display is unavailable |
|---|---|---|
| RustyFiles with the new integration | A native item **inside** the selected left, center or right Dock section | Detached beside the requested section when geometry is available, otherwise aligned to the screen |
| Stock RustyFiles or the existing fork | The same app launched independently or as an add-on, following the live RustyFiles theme | Screen-aligned panel without Explorer, optional taskbar alignment when Explorer is present |
| Windows on its own | Screen edge, floating skin or taskbar alignment | Visible movable panel with controls independent of the tray |
| Xubuntu | A movable Xfce panel item, or the standalone Rust application | Independent edge panel on X11, or a regular floating window if precise placement is unavailable |

Keep **display mode**, **monitor**, **edge** and **alignment** separate. Offer Auto, Dock, screen edge, taskbar where available and floating. A horizontal panel uses left, center or right alignment. A vertical sidebar uses top, middle or bottom. Preserve the requested position across a temporary fallback. Use right alignment as the proposed first-run default.

**Example placement beside Start** — after installation in a compatible fork, open **TrafficMonitor → Settings → Placement → RustyFiles Dock → Left → After Start**. The intended order is **Start → live monitor → Search → Weather**. Reserve space immediately after the Start control in `dock/left.rs`, including when that row appears in the merged Dock. Preserve Start's click target and keyboard behavior. If Start is absent on a secondary monitor, place the item at the beginning of the selected section. The existing **Right of Left Island** option puts a detached panel outside the whole group and requires a live Dock geometry export.

The compact view shows upload, download and pinned quota items. A two-row view can pair related values, such as Codex short and weekly limits. Hover or keyboard focus reveals amounts, reset times, active profile and last successful update. Click opens details. The menu includes refresh, sources, placement, settings and quit. When space runs out, shorten units, collapse low-priority items into an overflow count, then offer the full view. Never cover Start, app icons, tray controls or the clock.

## Baseline and gaps

Reviewed extension `b400704`, TrafficMonitor `930f175`, local RustyFiles `7c7b21192` plus four working-tree edits, and local upstream reference `1d263d553`.

| Finding | Consequence for implementation |
|---|---|
| [Positioning](../crates/tm-app/src/positioning.rs) returns hidden `NoHostFound` without a live Dock or visible taskbar. The [floating window defaults to hidden](../crates/tm-config/src/app_config.rs). | A healthy process can have no reachable UI. Add a distinct screen-placement path. Keep deliberate hiding, fullscreen and Dock auto-hide separate from a missing host. |
| The fork exports `dock-state.json` from `rf-app/src/dock/host.rs`. Its rectangles describe occupied space. The app knows how to fit into gaps. | This can align an external window. True embedding needs a reserved area and rendering by RustyFiles. Its existing `dock/net_speed.rs` and `dock/plan.rs` provide a working reference for a two-line item. |
| [Runtime](../crates/tm-app/src/runtime.rs) reapplies the launch theme on every reload. A second launch forwards theme and language but omits the new look path. [Panel drawing](../crates/tm-app/src/panel_wnd.rs) uses the taskbar font directly. | A launch preference can override later theme changes. Attach to the live file even if the standalone process started first. Test the actual panel, dialogs and tooltips together. |
| The runtime requests panel rendering every 250 ms, polls DLLs on the UI thread and drops old updates from a four-entry queue before adding their byte deltas to history. | A slow plugin can stall the display and put history at risk. Record totals before coalescing visual updates. |
| [Core](../crates/tm-core/Cargo.toml) is already largely platform independent. Config watching, metrics, DLL hosting and UI depend on Windows APIs. The [release workflow](../.github/workflows/release.yml) builds only Windows. | Preserve the working Windows code. Isolate platform dependencies, including `rf-glass`, and add Linux build and runtime checks early. |

**Baseline verification** — 13 core tests and four positioning tests passed on Windows x64. The optional test reading personal traffic history was excluded. These tests cover existing behavior. They do not establish the new no-shell path, embedded placement, live provider behavior or Linux compatibility.

## Architecture and ownership

```text
Windows or Linux samplers    Built-in quota providers    Optional plugin workers
             \                        |                        /
              +--------- Rust engine for one user profile ----+
                         history, alerts, source state
                                      |
                         immutable display snapshots
                   /                  |                   \
          Windows or Linux UI    RustyFiles Dock       Xfce panel
             in the app           optional client     optional client
```

| Component | Change |
|---|---|
| `tm-core` and `tm-config` | Keep formatting, history, alerts, skin parsing, config migration and stable item IDs portable. Split filesystem watchers and platform paths out of the shared schema. Preserve the 13 built-in IDs and legacy order. |
| `tm-metrics` | Move existing collectors behind a Windows backend. Add Linux collectors. Share counter deltas, adapter selection, rollover and reset handling. |
| New `tm-engine` and `tm-providers` | Run sampling, scheduling, history and quota sources independently of the UI. Provide immutable snapshots, subscriptions and explicit actions. Keep the engine inside the app by default. |
| New `tm-protocol` | Version the host messages and portable plugin messages separately. Share item IDs, values, availability and rendering hints. Never serialize vault records into display messages. |
| `tm-app` and desktop adapters | Keep the Win32 frontend. Add a Rust Linux frontend using GTK bindings and a thin Xfce adapter matched to the installed panel ABI. Share view state, layout decisions and settings semantics. |
| `tm-plugin-host` | Preserve the Windows x64 `ITMPlugin` ABI in a helper process. Keep options dialogs on its UI thread. Unsupported architectures continue with native providers. |

### Delivery order and completion tests

**1. Restore a visible Windows monitor.** Add regression tests to [positioning.rs](../crates/tm-app/src/positioning.rs) first. Split the pure placement decision from window probing. When the requested host disappears, clamp the panel to a usable monitor work area, including negative coordinates and DPI changes. Fix live theme precedence and reattachment in [runtime.rs](../crates/tm-app/src/runtime.rs). Keep a settings shortcut and a second-launch recovery path. Add an isolated mode for testing that bypasses automatic import from a real TrafficMonitor installation.

Pass when startup, host loss, restart, hot-plug, side edges, fullscreen and deliberate hide produce the expected visibility. Test the no-Explorer case in a VM or simulated host. Leave the user's live shell untouched.

**2. Extract the engine and make the Linux build real.** Move history accumulation and threshold evaluation onto the sampling side. Gate Win32 modules, dependencies, integration tests and the DLL worker by target. Keep the existing Windows config path and CLI. Use XDG config, state and runtime directories on Linux. Build a headless snapshot command on both platforms before adding desktop adapters.

Pass when the same fixtures produce matching formatted output, history and alerts on both systems. Include counter resets, adapter changes, sleep, local midnight, malformed config and a deliberately blocked renderer. A blocked renderer must lose zero traffic bytes.

**3. Embed in the RustyFiles fork.** Implement the small host contract below, starting with the right section, then center and left. Preserve the existing changes to `addons.json`, `addons.rs`, `addons_page.rs` and `dock/host.rs`. The local fork and upstream have diverged. Use a separate worktree to test against current upstream before preparing any optional contribution.

Pass when all three positions work with separate, merged, unified and vertical Docks at 100%, 150% and 200% scaling. Kill the monitor in a test session and confirm the Dock releases the slot. Restart the Dock and confirm only one monitor surface becomes visible.

**4. Deliver the unified providers and Xubuntu UI.** Both depend on step 2 and can proceed independently of RustyFiles acceptance. Start with the Antigravity snapshot and a Linux traffic panel. Then integrate Codex, Kiro, Copilot and the remaining UI surfaces. Finish the portable plugin example and legacy DLL isolation before claiming plugin parity.

Pass when each provider works without its Windows DLL on both platforms. Test an AgVerse switch during refresh, a locked vault, stale snapshot, unavailable Hub, sign-out, rate limiting and a crashed plugin. The other providers and traffic totals must continue updating. Confirm that the Xfce item and standalone view agree after a panel restart.

**5. Measure and release independently.** Run the compatibility and performance checks below. Publish no repository, credentials, binaries or changes to the fork as part of planning.

## How embedding works

RustyFiles installs and launches a separate program. Its documented add-on contract covers launch, removal and appearance. I found no standard persistent slot for arbitrary add-ons in the Dock. Keep the extra integration optional and small. [RustyFiles add-on contract](https://github.com/gelenmedya/rustyfiles/blob/main/docs/addons.md)

1. **Connect.** Use a per-user named pipe on Windows and a user-only Unix socket on Linux. Restrict access to the current user, validate the peer and accept only defined messages and actions. Negotiate protocol version and capabilities. A second launch requests attachment to the existing instance for that configuration. A manually selected standalone mode stays standalone.
2. **Reserve.** The host offers the selected section, monitor, orientation, DPI, available width and height. RustyFiles reserves space in `dock/plan.rs` and the corresponding island view in `left.rs`, `middle.rs` or `right.rs`. Account for unified and merged layouts, magnification and existing network speed text. Keep the user's built-in speed setting intact and offer to hide duplicate speed items in the monitor.
3. **Draw.** Send bounded, plain display values, labels, optional progress and action IDs. The host owns drawing, hit testing, accessible names and its native theme. It acknowledges the first visible frame before the app suppresses its detached panel. A custom-drawn legacy item can use a bounded bitmap where supported, or open its original rendering in the detached view.
4. **Recover.** Report hidden, no room, unsupported version and disconnected as different states. Honor a live host's auto-hide and fullscreen. On connection loss, release the slot and restore the detached view. Reconnect with backoff. Treat the fork's existing geometry file as a compatibility fallback. Coalesce changes instead of creating a writer thread for each animation frame.

**Appearance** — in follow mode use the latest valid `RUSTYFILES_LOOK` or installed add-on `look.json`. Apply CLI theme and language only as startup fallbacks, then the OS preference. Support explicit standalone overrides. Watch atomic replacements and rebind the watcher when the host path changes. Carry light, dark, black, accent, palette, font, scale, language and material through all open views. Retain the last valid theme during a partial write. Test HyperGlass, Acrylic, Mica and solid fallback. Xfce follows its desktop theme by default.

## One settings page for four providers

Each provider can be enabled, pinned, reordered and refreshed separately. Store the provider ID, opaque account reference, metric ID, optional measurement window, unit, remaining or used amount, limit, reset time, observation time and status. Keep **zero**, **unlimited**, **stale**, **unavailable** and **sign-in required** distinct. Preserve decimal values and source timestamps. Clear the previous account's display on a switch and discard late results from the old account.

| Provider | Reuse and expected behavior |
|---|---|
| Antigravity | Follow the active AgVerse profile on Windows or explicitly pin a visible account. Preserve Gemini and Claude short and weekly windows, Argon weekly, reset countdowns, Smart Mode and compact styles. Respect model availability flags. |
| Codex | Match the short and weekly readouts of the [plugin credited by the Kiro project](https://github.com/HCLonely/TrafficMonitor_Codex_Plugin). Use the local Codex app-server `account/rateLimits/read` method when supported. Merge sparse updates or refetch. Report the windows actually returned. The installed CLI schema confirms the method and fields. Test signed-out and unsupported versions. |
| Kiro | Port the [Kiro parser](https://github.com/ayush1920/TrafficMonitor_Kiro_Plugin/blob/main/src/KiroUsageCore.cpp) and display options. Preserve credits, overage cap, precise amounts, count direction, plan and reset time. Test profile and region changes on both systems. |
| GitHub Copilot | Match the [Copilot parser](https://github.com/ayush1920/TrafficMonitor_Copilot_Plugin/blob/main/src/CopilotUsageCore.cpp) for premium, chat and completions, including unlimited buckets and reset dates. Follow the selected account. Isolate the existing internal endpoint behind an adapter and test response changes. |

Use the user's selected local sign-in source for each enabled provider. A missing source should offer a connection action. Keep provider-specific proxy and refresh preferences. Never require live accounts for CI. Verify each provider separately with consented test accounts before advertising support on a platform.

### Antigravity and the shared vault

The existing Windows path is **AgVerse → shared vault → Rainmeter bridge → display snapshot**. AgVerse marks the active account and can trigger the bridge's sync action. The bridge publishes a credential-free snapshot that still includes personal fields such as email. The older TrafficMonitor DLL can also poll and write the vault. Running every path at once risks duplicate requests and stale account data.

| Situation | Source and behavior |
|---|---|
| Rainmeter bridge available | Watch `%LOCALAPPDATA%\AntigravityQuota\snapshot.json` schema v1. Select by ID and active/visible flags. Check `quota_updated_at` per account as well as file generation time. Convert fractions to percentages exactly once. Ignore emails, project IDs and raw error URLs in panel payloads. |
| Snapshot stale or profile changes | Mark stale or switching, allow one coordinated refresh through a configured bridge, and wait for a newer account generation. Do not continuously launch sync or silently display the first account. Respect remote polling and quota-only settings. |
| Windows without the bridge | Offer an opt-in, read-only compatibility adapter for the existing current-user DPAPI vault. Use the existing `Local\AntigravityQuotaVaultMutex` briefly, handle a busy or unreadable vault without writing, and retain only display fields. Cached data alone cannot provide live refresh. Offer Hub or a separately authorized native source. |
| Xubuntu or independent use | Prefer the optional Hub `GET /api/antigravity/widget/v1` summary with a dedicated `quota:read` device token. Use a pinned Hub account unless an explicit active-profile signal exists. For users without Hub, support a local compatible snapshot and build a native sign-in and quota adapter once its flow is verified. Mark live support pending until verified. |

Keep profile switching and vault writes with AgVerse and its bridge. Opening account management is a separate action from changing which quota is displayed. Do not copy the Windows vault to Linux. Use platform secret storage for new credentials, with session-only operation when locked or unavailable. Keep secrets out of config, logs, desktop messages and plugin output. [Linux Secret Service](https://specifications.freedesktop.org/secret-service/latest/)

**Local source references** — AgVerse `c5d6f9c` in `src/AgVerse/VaultBridge.cs`, Rainmeter `3f38537` in `antigravity-limits/src/{Program,VaultAndAuth,QuotaPoller}.cs`, Antigravity plugin `5b1368c` in `src/QuotaSync.cpp` and Hub `73755c1` in `src/{server,widget}.rs`. The review used source code only. It did not read the user's actual vault or quota records.

## Portable plugins and legacy compatibility

Use a Rust trait internally for built-in providers. For independently released plugins, publish a versioned JSON Lines protocol over a persistent child process's standard streams. Include a manifest, namespaced IDs, supported platforms, settings schema, refresh hints and actions. Provide a Rust SDK and an example plugin that runs unchanged on both systems. A native executable still has the user's OS permissions. Require explicit enablement and explain its data access.

The host validates message size and type, enforces timeouts and limits restarts. Plugins can emit text, icons, progress, history samples and tooltips. Map clicks to declared actions. A plugin crash must leave traffic history and the Dock running. Test unsupported versions and malformed output. Do not claim a child process is a security sandbox.

Keep old Windows DLLs usable through the helper, including custom drawing, menu commands and options. Migrate saved item order by stable IDs with a reversible mapping. When a native provider and its old DLL both exist, let the user choose one active source. On Linux, preserve the disabled DLL entry for round trips and offer the native equivalent.

## Xubuntu first

- **Panel integration.** Ship a small Rust client of the [Xfce panel API](https://developer.xfce.org/xfce4-panel/). The panel handles ordering. Place the item near the launcher or clock, or between [expanding separators](https://docs.xfce.org/xfce/xfce4-panel/4.20/separator) for a center group. Exact screen centering depends on neighboring items. A [Genmon](https://docs.xfce.org/panel-plugins/xfce4-genmon-plugin/start) command reading cached output can validate the layout early. Avoid spawning a collector every second.
- **Standalone.** Test Xfce on X11 first, then the available Wayland session. Detect capabilities at runtime. Use [X11 dock hints](https://specifications.freedesktop.org/wm/latest/ar01s05.html) and reserve screen space only on request. Where [Wayland layer shell](https://github.com/wmww/gtk4-layer-shell#supported-desktops) is unavailable, use the Xfce item or a movable window.
- **Metrics.** Use [Linux network counters](https://docs.kernel.org/networking/statistics.html), procfs for CPU, memory and disk, and [hwmon](https://docs.kernel.org/hwmon/sysfs-interface.html) plus optional GPU backends for available sensors. Handle VPNs, bridges and interface resets without double-counting. Display unavailable hardware as `—`. No privileged daemon is planned.
- **Parity.** Keep a checklist for all 13 items, adapter details and selection, units, graphs, daily and calendar history, thresholds, tray controls, skins, drag and lock, settings, autostart and keyboard access. Compare the original app and the two Rust frontends with identical fixtures. Record platform differences explicitly.

## Performance targets and release checks

These numbers are proposed targets for release builds, pending measurements. Record hardware, display scaling, active sources and sampling interval. Compare the current Windows port and each candidate over 10 minutes, then run an overnight stability test.

| Check | Proposed acceptance criterion |
|---|---|
| CPU and memory | At 1 Hz with built-in metrics, aim below 1% of one CPU core on average and 75 MiB resident memory for the standalone app. Report incremental Dock cost, GPU use and provider helper costs separately and in total. |
| Work scheduling | One sampler per profile. Refresh expensive sensors every 5–15 seconds when needed. Default network quota refresh to 60 seconds or slower where required. Honor source limits, jitter and retry delays. No remote request per paint or hover. |
| Responsiveness | Aim for under 100 ms p95 from snapshot arrival to visible update. No UI waits on HTTP, vault access, filesystem operations or plugin calls. Cache fonts and layout. Redraw on change and suspend visual updates while hidden. |
| Correctness | Zero lost or duplicated bytes under backpressure. No duplicate pollers across launches. No stale account leakage, unbounded queue growth or sustained memory growth after warm-up. |

### Independent release paths

1. **Windows standalone** — ship the executable and required helpers together. Preserve `rustyfiles-traffic-monitor.exe` and existing settings for upgrades. Smoke-test on Windows 10 and 11 x64 without RustyFiles. Verify ARM64 separately with unsupported DLLs disabled.
2. **Private RustyFiles installation** — the extension repo is private. The local [manifest loader](https://github.com/gelenmedya/rustyfiles/blob/main/crates/rf-app/src/addons.rs) reads the upstream list by default. Test a verified local ZIP with a local manifest using `RUSTYFILES_ADDONS_MANIFEST`, isolated `RUSTYFILES_CONFIG_DIR` and `RUSTYFILES_MULTI_INSTANCE=1`. Keep the main add-on list available in the fork. Verify install, Open, Settings, update, removal and standalone recovery without touching the user's shell.
3. **Xubuntu** — provide a standalone Debian package and optional matching Xfce panel package. Test a clean install, session startup, panel restart and removal on a real Xubuntu desktop or VM. Keep user data outside installation directories.
4. **Optional public listing** — review reuse and attribution first. The original TrafficMonitor tree carries an [Anti-996 license](https://github.com/zhongyang219/TrafficMonitor/blob/master/LICENSE) and this port currently declares MIT. Inventory reused code and assets before distribution. If public release is chosen, meet the [listing requirements](https://github.com/gelenmedya/rustyfiles/blob/main/docs/addons.md) for public source, tagged CI artifacts, pinned hashes and sizes, network disclosure and live appearance. Submit the catalog entry independently of any Dock patch.

**First implementation review** should demonstrate a visible monitor without Explorer, a live theme switch without restart, and a Dock restart that preserves the user's chosen placement, traffic totals and single running instance.
