use crate::autostart::{remove_all_autostart, set_registry_autorun, set_task_scheduler_autorun};
use crate::cli::CliArgs;
use crate::events::{
    MouseClickKind, UiEvent, WM_APP_DOCK_CHANGED, WM_APP_IPC_COMMAND, WM_APP_LOOK_CHANGED,
    WM_APP_METRICS_UPDATE, WM_APP_PLUGIN_NOTIFY, WM_APP_TRAY_CALLBACK, WM_APP_UI_EVENT,
    drain_ui_events, set_coordinator_hwnd,
};
use crate::floating_wnd::FloatingWindow;
use crate::gdi_util::GdiplusGuard;
use crate::ipc::{
    IpcCommand, SingleInstanceGuard, decode_wm_copydata, find_running_ipc_window,
    ipc_window_name_for_config_dir, send_ipc_command, to_wide_null,
};
use crate::menu::{MenuAction, show_context_menu};
use crate::panel_layout::resolve_panel_default_text_color;
use crate::panel_wnd::DetachedPanelWindow;
use crate::tooltip_wnd::TooltipWindow;
use crate::tray::TrayIcon;
use crate::ui_dialogs::{
    open_or_focus_connection_details, open_or_focus_history, open_or_focus_settings,
    open_plugin_details_dialog, refresh_settings_from_config, set_settings_status,
    settings_hwnd_if_open, take_settings_draft, update_connection_details, update_history_window,
};
use chrono::Local;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tm_config::{
    AppConfig, ConfigFileWatcher, DockState, LookConfig, detect_legacy_ini_candidates,
    import_traffic_monitor_ini, resolve_config_dir, resolve_dock_state_path, resolve_look_path,
    sync_plugin_display_str_ini,
};
use tm_core::{
    DoubleClickAction, HistoryTrafficFile, format_speed, usage_to_string,
};
use tm_metrics::{MetricsConfig, MetricsPoller, MetricsUpdate};
use tm_plugin_host::{
    ExtendedInfoSettings, MouseEventFlag, MouseEventType, OptionReturn, PluginManager,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    KillTimer, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage,
    WM_COPYDATA, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_POPUP,
};
use windows::core::PCWSTR;

const TIMER_PLACEMENT_ID: usize = 1;
const TIMER_HISTORY_SAVE_ID: usize = 2;
const TIMER_HEADLESS_SMOKE_ID: usize = 3;
const TEN_MIB: u64 = 10 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
struct RuntimeSmokeStatus {
    pid: u32,
    metrics_ticks: u64,
    adapters_count: usize,
    active_adapter: Option<String>,
    cpu_usage: i32,
    memory_usage: i32,
    plugins_loaded: Vec<String>,
    plugin_items_count: usize,
}

struct SharedQueues {
    metrics: Mutex<VecDeque<MetricsUpdate>>,
    ipc: Mutex<VecDeque<IpcCommand>>,
    notifies: Mutex<VecDeque<String>>,
}

thread_local! {
    static SHARED_QUEUES_PTR: RefCell<Option<Arc<SharedQueues>>> = const { RefCell::new(None) };
    static COORD_HWND_FOR_HOOK: RefCell<HWND> = RefCell::new(HWND::default());
}

fn post_to_coord(msg: u32) {
    COORD_HWND_FOR_HOOK.with(|c| {
        let h = *c.borrow();
        if !h.0.is_null() {
            unsafe {
                let _ = PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn build_extended_info(cfg: &AppConfig, look: &LookConfig) -> ExtendedInfoSettings {
    let mut ext = ExtendedInfoSettings::from_app_config(cfg);
    if !cfg.taskbar.specify_each_item_color {
        let resolved = resolve_panel_default_text_color(cfg, look);
        ext.label_text_color = resolved;
        ext.value_text_color = resolved;
    }
    ext
}

fn apply_theme_override(look: &mut LookConfig, theme: Option<&str>) {
    let Some(t) = theme else {
        return;
    };
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "light" => look.theme = "light".to_string(),
        "dark" => look.theme = "dark".to_string(),
        "black" => look.theme = "black".to_string(),
        "system" => {
            // Query Windows AppsUseLightTheme if available; fallback to dark.
            look.theme = if is_windows_light_theme() {
                "light".to_string()
            } else {
                "dark".to_string()
            };
        }
        _ => {}
    }
}

fn is_windows_light_theme() -> bool {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegQueryValueExW, RegOpenKeyExW,
    };
    let sub = to_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = to_wide_null("AppsUseLightTheme");
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey)
            .is_err()
        {
            return false;
        }
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            None,
            Some((&mut data as *mut u32).cast::<u8>()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && data != 0
    }
}

fn wait_for_existing_exit(config_dir: &Path) {
    for _ in 0..30 {
        if find_running_ipc_window(config_dir).is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn load_or_import_initial_config(
    config_dir: &Path,
    config_toml_path: &Path,
    history_dat_path: &Path,
) -> (AppConfig, bool) {
    let existed = config_toml_path.exists();
    if existed {
        let cfg = AppConfig::load_or_default(config_toml_path).unwrap_or_default();
        return (cfg, true);
    }

    let mut cfg = AppConfig::default();
    let candidates = detect_legacy_ini_candidates();
    if let Some(ini_path) = candidates.first() {
        if let Ok(imported) = import_traffic_monitor_ini(ini_path) {
            cfg = imported;
        }
        if !history_dat_path.exists()
            && let Some(parent) = ini_path.parent()
        {
            let legacy_hist = parent.join("history_traffic.dat");
            if legacy_hist.exists()
                && let Ok(mut hist) = HistoryTrafficFile::load(&legacy_hist)
            {
                let _ = hist.save(history_dat_path);
            }
        }
    }
    let _ = cfg.save_atomic(config_toml_path);
    let _ = sync_plugin_display_str_ini(
        config_dir,
        &cfg.taskbar.plugin_display_strings,
        Some(&cfg.main_wnd.plugin_display_strings),
    );
    (cfg, false)
}

struct AppController {
    config_dir: PathBuf,
    config_toml_path: PathBuf,
    history_dat_path: PathBuf,
    look_path: Option<PathBuf>,
    dock_path: Option<PathBuf>,
    cli_theme: Option<String>,
    cfg: AppConfig,
    look: LookConfig,
    dock_state: Option<DockState>,
    history: HistoryTrafficFile,
    plugins: PluginManager,
    latest_metrics: MetricsUpdate,
    poller: MetricsPoller,
    panel: Option<DetachedPanelWindow>,
    floating: Option<FloatingWindow>,
    tooltip: Option<TooltipWindow>,
    tray: TrayIcon,
    coord_hwnd: HWND,
    metrics_ticks: u64,
    write_status_file: bool,
    config_dirty: bool,
    hover_on_panel: bool,
    hover_on_floating: bool,
}

impl AppController {
    fn own_hwnds(&self) -> Vec<isize> {
        let mut v = vec![self.coord_hwnd.0 as isize];
        if let Some(ref p) = self.panel {
            v.push(p.hwnd().0 as isize);
            v.push(p.backdrop_hwnd().0 as isize);
        }
        if let Some(ref f) = self.floating {
            v.push(f.hwnd().0 as isize);
        }
        v
    }

    fn reload_look(&mut self) {
        let mut look = self
            .look_path
            .as_deref()
            .and_then(|p| LookConfig::load(p).ok())
            .unwrap_or_default();
        apply_theme_override(&mut look, self.cli_theme.as_deref());
        self.look = look;
        if let Some(accent) = self.look.accent_color_ref() {
            self.plugins.update_theme_color(accent);
        }
        self.plugins
            .push_extended_info(build_extended_info(&self.cfg, &self.look));
        if let Some(ref mut p) = self.panel {
            p.force_backdrop_refresh();
        }
        self.render_all();
    }

    fn reload_dock(&mut self) {
        self.dock_state = self
            .dock_path
            .as_deref()
            .and_then(|p| DockState::load(p).ok());
        self.render_panel();
    }

    fn on_metrics_update(&mut self, upd: MetricsUpdate) {
        self.metrics_ticks += 1;
        let rolled = self.history.add_today_traffic_bytes(
            upd.delta_up_bytes,
            upd.delta_down_bytes,
            Local::now().date_naive(),
        );
        if rolled {
            let _ = self.history.save(&self.history_dat_path);
        }

        if let Some(ref mut p) = self.panel {
            p.push_speed_sample(upd.snapshot.up_speed_bps, upd.snapshot.down_speed_bps);
        }

        for alert in &upd.alerts {
            self.tray.show_balloon(&alert.title, &alert.message);
        }

        self.plugins.poll_all(&upd.snapshot);
        self.latest_metrics = upd;

        self.render_all();
        update_connection_details(&self.latest_metrics.connection_details);
        update_history_window(&self.history);

        if self.write_status_file {
            self.write_runtime_status();
        }
    }

    fn write_runtime_status(&self) {
        let loaded_plugins: Vec<String> = self
            .plugins
            .plugins()
            .iter()
            .filter(|p| p.is_loaded())
            .map(|p| {
                if p.metadata.name.is_empty() {
                    p.file_name.clone()
                } else {
                    p.metadata.name.clone()
                }
            })
            .collect();
        let status = RuntimeSmokeStatus {
            pid: std::process::id(),
            metrics_ticks: self.metrics_ticks,
            adapters_count: self.latest_metrics.adapters.len(),
            active_adapter: self.latest_metrics.snapshot.active_adapter_name.clone(),
            cpu_usage: self.latest_metrics.snapshot.cpu_usage,
            memory_usage: self.latest_metrics.snapshot.memory_usage,
            plugins_loaded: loaded_plugins,
            plugin_items_count: self.plugins.all_items().len(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&status) {
            let path = self.config_dir.join("runtime-status.json");
            let tmp = self.config_dir.join("runtime-status.json.tmp");
            if std::fs::write(&tmp, json.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    fn render_panel(&mut self) {
        let own = self.own_hwnds();
        if let Some(ref mut panel) = self.panel {
            panel.update_and_render(
                &self.cfg,
                &self.look,
                self.dock_state.as_ref(),
                &self.latest_metrics.snapshot,
                &self.plugins,
                &own,
            );
        }
    }

    fn render_floating(&mut self) {
        let own = self.own_hwnds();
        if let Some(ref mut flt) = self.floating {
            flt.update_and_render(
                &self.config_dir,
                &self.cfg,
                &self.look,
                &self.latest_metrics.snapshot,
                &self.plugins,
                &own,
            );
        }
    }

    fn sync_tray(&mut self) {
        let snap = &self.latest_metrics.snapshot;
        let fmt = &self.cfg.taskbar.format;
        let tip = format!(
            "TrafficMonitor\n↑ {}  ↓ {}\nCPU: {}  Mem: {}",
            format_speed(snap.up_speed_bps, fmt),
            format_speed(snap.down_speed_bps, fmt),
            usage_to_string(snap.cpu_usage, fmt),
            usage_to_string(snap.memory_usage, fmt),
        );
        let active = snap.up_speed_bps > 0 || snap.down_speed_bps > 0;
        self.tray
            .sync(self.cfg.general.show_notify_icon, self.look.is_dark(), active, &tip);
    }

    fn render_all(&mut self) {
        self.render_panel();
        self.render_floating();
        self.sync_tray();
    }

    fn persist_config(&mut self) {
        self.cfg.normalize();
        let _ = self.cfg.save_atomic(&self.config_toml_path);
        let _ = sync_plugin_display_str_ini(
            &self.config_dir,
            &self.cfg.taskbar.plugin_display_strings,
            Some(&self.cfg.main_wnd.plugin_display_strings),
        );
        self.config_dirty = false;
    }

    fn apply_updated_config(&mut self, new_cfg: AppConfig) {
        let prev_autorun = self.cfg.general.auto_run;
        let prev_sched = self.cfg.general.auto_run_by_task_scheduler;
        self.cfg = new_cfg;
        self.cfg.normalize();

        if self.cfg.general.auto_run != prev_autorun {
            let _ = set_registry_autorun(self.cfg.general.auto_run);
        }
        if self.cfg.general.auto_run_by_task_scheduler != prev_sched {
            let _ = set_task_scheduler_autorun(self.cfg.general.auto_run_by_task_scheduler);
        }

        self.poller
            .update_config(MetricsConfig::from_app_config(&self.cfg));
        self.plugins.update_host_formats(
            self.cfg.main_wnd.format.clone(),
            self.cfg.taskbar.format.clone(),
            self.cfg.main_wnd.swap_up_down,
        );
        self.plugins
            .push_extended_info(build_extended_info(&self.cfg, &self.look));
        if let Some(ref mut p) = self.panel {
            p.force_backdrop_refresh();
        }
        if let Some(ref mut f) = self.floating {
            f.invalidate_skin_cache();
        }
        self.persist_config();
        self.render_all();
    }

    fn run_double_click_action(&mut self, action: DoubleClickAction, custom_exe: &str) {
        match action {
            DoubleClickAction::ConnectionInfo => {
                open_or_focus_connection_details(&self.latest_metrics.connection_details, &self.look);
            }
            DoubleClickAction::HistoryTraffic => {
                open_or_focus_history(&self.history, &self.cfg, &self.look);
            }
            DoubleClickAction::ShowMoreInfo => {
                self.cfg.main_wnd.show_more_info = !self.cfg.main_wnd.show_more_info;
                self.persist_config();
                self.render_floating();
            }
            DoubleClickAction::Options => {
                open_or_focus_settings(&self.config_dir, &self.cfg, &self.look, &self.plugins);
            }
            DoubleClickAction::TaskManager => {
                let _ = Command::new(r"C:\Windows\System32\Taskmgr.exe")
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
            DoubleClickAction::SpecificApp => {
                if !custom_exe.trim().is_empty() {
                    let _ = Command::new(custom_exe.trim()).spawn();
                }
            }
            DoubleClickAction::ChangeSkin | DoubleClickAction::None => {}
        }
    }

    fn execute_menu_action(&mut self, action: MenuAction, owner_hwnd: HWND) {
        match action {
            MenuAction::None => {}
            MenuAction::SelectAutoConnection => {
                self.cfg.connection.auto_select = true;
                self.cfg.connection.select_all = false;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::SelectAllConnections => {
                self.cfg.connection.auto_select = false;
                self.cfg.connection.select_all = true;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::SelectConnection(name) => {
                self.cfg.connection.auto_select = false;
                self.cfg.connection.select_all = false;
                self.cfg.connection.connection_name = name;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleDisplayItem(item) => {
                let mut set = self.cfg.display_item_set();
                if set.contains(item) {
                    set.remove(item);
                } else {
                    set.add(item);
                }
                self.cfg.set_display_item_set(&set);
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::TogglePluginItem(pid) => {
                if let Some(pos) = self
                    .cfg
                    .taskbar
                    .plugin_display_items
                    .iter()
                    .position(|x| x == &pid)
                {
                    self.cfg.taskbar.plugin_display_items.remove(pos);
                } else {
                    self.cfg.taskbar.plugin_display_items.push(pid);
                }
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::PluginOptions(p_idx) => {
                self.invoke_plugin_options(p_idx, owner_hwnd.0 as isize);
            }
            MenuAction::PluginInfo(p_idx) => {
                open_plugin_details_dialog(&self.plugins, p_idx, &self.look);
            }
            MenuAction::PluginCommand(p_idx, cmd_idx) => {
                if let Some(p) = self.plugins.plugin(p_idx) {
                    p.on_plugin_command(cmd_idx, owner_hwnd.0 as isize, 0);
                    self.render_all();
                }
            }
            MenuAction::TogglePanel => {
                self.cfg.taskbar.show_taskbar_wnd = !self.cfg.taskbar.show_taskbar_wnd;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleFloating => {
                self.cfg.main_wnd.hide_main_window = !self.cfg.main_wnd.hide_main_window;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleMoreInfo => {
                self.cfg.main_wnd.show_more_info = !self.cfg.main_wnd.show_more_info;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleAlwaysOnTop => {
                self.cfg.main_wnd.always_on_top = !self.cfg.main_wnd.always_on_top;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleLockPos => {
                self.cfg.main_wnd.lock_window_pos = !self.cfg.main_wnd.lock_window_pos;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::ToggleMousePenetrate => {
                self.cfg.main_wnd.mouse_penetrate = !self.cfg.main_wnd.mouse_penetrate;
                self.apply_updated_config(self.cfg.clone());
            }
            MenuAction::OpenConnectionDetails => {
                open_or_focus_connection_details(&self.latest_metrics.connection_details, &self.look);
            }
            MenuAction::OpenHistory => {
                open_or_focus_history(&self.history, &self.cfg, &self.look);
            }
            MenuAction::OpenSettings => {
                open_or_focus_settings(&self.config_dir, &self.cfg, &self.look, &self.plugins);
            }
            MenuAction::Exit => {
                unsafe { PostQuitMessage(0) };
            }
        }
    }

    fn invoke_plugin_options(&mut self, p_idx: usize, preferred_parent: isize) {
        let Some(plugin) = self.plugins.plugin(p_idx) else {
            return;
        };
        let parent = if preferred_parent != 0 {
            preferred_parent
        } else {
            let s_hwnd = settings_hwnd_if_open();
            if s_hwnd != 0 {
                s_hwnd
            } else {
                self.coord_hwnd.0 as isize
            }
        };
        match plugin.show_options_dialog(parent) {
            OptionReturn::OptionChanged => {
                self.plugins
                    .push_extended_info(build_extended_info(&self.cfg, &self.look));
                self.render_all();
                set_settings_status("Plugin options updated.");
            }
            OptionReturn::OptionUnchanged => {
                set_settings_status("Plugin options unchanged.");
            }
            OptionReturn::OptionNotProvided => {
                set_settings_status("This plugin does not provide an options dialog.");
                self.tray.show_balloon(
                    "Plugin Options",
                    "Selected plugin does not provide an options dialog.",
                );
            }
        }
    }

    fn handle_ui_event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::PanelPaint => self.render_panel(),
            UiEvent::PanelDpiChanged(dpi) => {
                if let Some(ref mut p) = self.panel {
                    p.set_dpi(dpi);
                }
                let f_dpi = self.floating.as_ref().map(|f| f.dpi()).unwrap_or(96);
                self.plugins.update_dpi(f_dpi, dpi);
                self.render_panel();
            }
            UiEvent::PanelHover(_x, _y) => {
                self.hover_on_panel = true;
                if let Some(ref p) = self.panel {
                    p.notify_pointer_over();
                    if self.cfg.taskbar.show_tool_tip
                        && let Some(ref mut tip) = self.tooltip
                    {
                        let mut cur = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut cur);
                        }
                        tip.show_or_update(
                            p.window_rect(),
                            cur,
                            p.dpi(),
                            &self.cfg,
                            &self.look,
                            &self.latest_metrics.snapshot,
                            &self.plugins,
                        );
                    }
                }
            }
            UiEvent::PanelLeave => {
                self.hover_on_panel = false;
                if !self.hover_on_floating
                    && let Some(ref mut tip) = self.tooltip
                {
                    tip.hide();
                }
            }
            UiEvent::PanelMouse {
                kind,
                x,
                y,
                ctrl,
                shift,
            } => {
                let panel_hwnd = self
                    .panel
                    .as_ref()
                    .map(|p| p.hwnd())
                    .unwrap_or(self.coord_hwnd);

                // For WM_MOUSEWHEEL, lparam coordinates are screen coordinates; convert to client.
                let (cx, cy) = if matches!(kind, MouseClickKind::Wheel(_)) {
                    let wr = self
                        .panel
                        .as_ref()
                        .map(|p| p.window_rect())
                        .unwrap_or_default();
                    (x - wr.left, y - wr.top)
                } else {
                    (x, y)
                };

                let hit_plugin = self.panel.as_ref().and_then(|p| {
                    p.plan().hit_test(cx, cy).and_then(|placed| {
                        placed
                            .item
                            .plugin_indices
                            .map(|(pi, ii)| (pi, ii, cx - placed.x, cy - placed.y))
                    })
                });

                let mut handled_by_plugin = false;
                if let Some((p_idx, i_idx, rel_x, rel_y)) = hit_plugin
                    && !(matches!(kind, MouseClickKind::Wheel(_)) && (ctrl || shift))
                    && let Some(plugin) = self.plugins.plugin(p_idx)
                    && let Some(p_item) = plugin.item(i_idx)
                {
                    let m_type = match kind {
                        MouseClickKind::LeftUp => MouseEventType::LeftClick,
                        MouseClickKind::DoubleClick => MouseEventType::DoubleClick,
                        MouseClickKind::RightUp => MouseEventType::RightClick,
                        MouseClickKind::Wheel(d) => {
                            if d > 0 {
                                MouseEventType::WheelUp
                            } else {
                                MouseEventType::WheelDown
                            }
                        }
                    };
                    if p_item.on_mouse_event(
                        m_type,
                        rel_x,
                        rel_y,
                        panel_hwnd.0 as isize,
                        MouseEventFlag::TaskbarWnd,
                    ) != 0
                    {
                        handled_by_plugin = true;
                        self.render_panel();
                    }
                }

                if !handled_by_plugin {
                    match kind {
                        MouseClickKind::LeftUp => {}
                        MouseClickKind::DoubleClick => {
                            let act = self.cfg.taskbar.double_click_action;
                            let exe = self.cfg.taskbar.double_click_exe.clone();
                            self.run_double_click_action(act, &exe);
                        }
                        MouseClickKind::RightUp => {
                            if let Some(ref mut tip) = self.tooltip {
                                tip.hide();
                            }
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                            }
                            let act = show_context_menu(
                                self.coord_hwnd,
                                pt.x,
                                pt.y,
                                &self.cfg,
                                &self.latest_metrics.adapters,
                                &self.plugins,
                            );
                            self.execute_menu_action(act, self.coord_hwnd);
                        }
                        MouseClickKind::Wheel(delta) => {
                            let step: i32 = if delta > 0 { 16 } else { -16 };
                            let next = ((self.cfg.panel.opacity as i32) + step).clamp(32, 240) as u8;
                            if next != self.cfg.panel.opacity {
                                self.cfg.panel.opacity = next;
                                self.config_dirty = true;
                                self.persist_config();
                                self.render_panel();
                            }
                        }
                    }
                }
            }
            UiEvent::FloatingPaint => self.render_floating(),
            UiEvent::FloatingDpiChanged(dpi) => {
                if let Some(ref mut f) = self.floating {
                    f.set_dpi(dpi);
                }
                let p_dpi = self.panel.as_ref().map(|p| p.dpi()).unwrap_or(96);
                self.plugins.update_dpi(dpi, p_dpi);
                self.render_floating();
            }
            UiEvent::FloatingMoved(x, y) => {
                self.cfg.main_wnd.position_x = x;
                self.cfg.main_wnd.position_y = y;
                self.persist_config();
            }
            UiEvent::FloatingHover(_x, _y) => {
                self.hover_on_floating = true;
                if self.cfg.main_wnd.show_tool_tip
                    && let Some(ref f) = self.floating
                    && let Some(ref mut tip) = self.tooltip
                {
                    let mut cur = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut cur);
                    }
                    tip.show_or_update(
                        f.window_rect(),
                        cur,
                        f.dpi(),
                        &self.cfg,
                        &self.look,
                        &self.latest_metrics.snapshot,
                        &self.plugins,
                    );
                }
            }
            UiEvent::FloatingLeave => {
                self.hover_on_floating = false;
                if !self.hover_on_panel
                    && let Some(ref mut tip) = self.tooltip
                {
                    tip.hide();
                }
            }
            UiEvent::FloatingMouse { kind, x, y } => {
                let flt_hwnd = self
                    .floating
                    .as_ref()
                    .map(|f| f.hwnd())
                    .unwrap_or(self.coord_hwnd);
                let hit = self
                    .floating
                    .as_ref()
                    .and_then(|f| f.hit_test_plugin(x, y).cloned());
                let mut handled = false;
                if let Some(h) = hit
                    && let Some(plugin) = self.plugins.plugin(h.p_idx)
                    && let Some(p_item) = plugin.item(h.i_idx)
                {
                    let m_type = match kind {
                        MouseClickKind::LeftUp => MouseEventType::LeftClick,
                        MouseClickKind::DoubleClick => MouseEventType::DoubleClick,
                        MouseClickKind::RightUp => MouseEventType::RightClick,
                        MouseClickKind::Wheel(d) => {
                            if d > 0 {
                                MouseEventType::WheelUp
                            } else {
                                MouseEventType::WheelDown
                            }
                        }
                    };
                    if p_item.on_mouse_event(
                        m_type,
                        x - h.x,
                        y - h.y,
                        flt_hwnd.0 as isize,
                        MouseEventFlag::None,
                    ) != 0
                    {
                        handled = true;
                        self.render_floating();
                    }
                }
                if !handled {
                    match kind {
                        MouseClickKind::DoubleClick => {
                            let act = self.cfg.main_wnd.double_click_action;
                            let exe = self.cfg.main_wnd.double_click_exe.clone();
                            self.run_double_click_action(act, &exe);
                        }
                        MouseClickKind::RightUp => {
                            if let Some(ref mut tip) = self.tooltip {
                                tip.hide();
                            }
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                            }
                            let act = show_context_menu(
                                self.coord_hwnd,
                                pt.x,
                                pt.y,
                                &self.cfg,
                                &self.latest_metrics.adapters,
                                &self.plugins,
                            );
                            self.execute_menu_action(act, self.coord_hwnd);
                        }
                        _ => {}
                    }
                }
            }
            UiEvent::TrayLeftClick | UiEvent::TrayDoubleClick => {
                let act = self.cfg.main_wnd.double_click_action;
                let exe = self.cfg.main_wnd.double_click_exe.clone();
                self.run_double_click_action(act, &exe);
            }
            UiEvent::TrayRightClick => {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                let act = show_context_menu(
                    self.coord_hwnd,
                    pt.x,
                    pt.y,
                    &self.cfg,
                    &self.latest_metrics.adapters,
                    &self.plugins,
                );
                self.execute_menu_action(act, self.coord_hwnd);
            }
            UiEvent::OpenSettingsDialog => {
                open_or_focus_settings(&self.config_dir, &self.cfg, &self.look, &self.plugins);
            }
            UiEvent::OpenConnectionDialog => {
                open_or_focus_connection_details(&self.latest_metrics.connection_details, &self.look);
            }
            UiEvent::OpenHistoryDialog => {
                open_or_focus_history(&self.history, &self.cfg, &self.look);
            }
            UiEvent::OpenPluginDetailsDialog(idx) => {
                open_plugin_details_dialog(&self.plugins, idx, &self.look);
            }
            UiEvent::InvokePluginOptions(idx) => {
                let parent = settings_hwnd_if_open();
                self.invoke_plugin_options(idx, parent);
            }
            UiEvent::ConfigUpdatedFromUi => {
                if let Some(draft) = take_settings_draft() {
                    self.apply_updated_config(draft);
                }
            }
            UiEvent::ImportLegacyConfigRequested => {
                let candidates = detect_legacy_ini_candidates();
                if let Some(ini_path) = candidates.first() {
                    match import_traffic_monitor_ini(ini_path) {
                        Ok(imported) => {
                            if let Some(parent) = ini_path.parent() {
                                let hist_path = parent.join("history_traffic.dat");
                                if hist_path.exists()
                                    && let Ok(other_hist) = HistoryTrafficFile::load(&hist_path)
                                {
                                    self.history.merge(
                                        &other_hist,
                                        true,
                                        Local::now().date_naive(),
                                    );
                                    let _ = self.history.save(&self.history_dat_path);
                                }
                            }
                            self.apply_updated_config(imported);
                            refresh_settings_from_config(&self.cfg, &self.plugins);
                            set_settings_status(&format!("Imported {}", ini_path.display()));
                        }
                        Err(err) => {
                            set_settings_status(&format!("Import failed: {err}"));
                        }
                    }
                } else {
                    set_settings_status("No TrafficMonitor config.ini found.");
                }
            }
            UiEvent::TogglePluginEnabled(idx) => {
                if let Some(p) = self.plugins.plugin(idx) {
                    let fname = p.file_name.clone();
                    if let Some(pos) = self
                        .cfg
                        .plugins
                        .disabled
                        .iter()
                        .position(|d| d.eq_ignore_ascii_case(&fname))
                    {
                        self.cfg.plugins.disabled.remove(pos);
                        set_settings_status(&format!("Enabled {fname} (restart to load)."));
                    } else {
                        self.cfg.plugins.disabled.push(fname.clone());
                        set_settings_status(&format!("Disabled {fname} (restart to unload)."));
                    }
                    self.persist_config();
                    refresh_settings_from_config(&self.cfg, &self.plugins);
                }
            }
            UiEvent::RequestExit => unsafe { PostQuitMessage(0) },
        }
    }

    fn handle_ipc_command(&mut self, cmd: IpcCommand) {
        match cmd {
            IpcCommand::OpenSettings => {
                open_or_focus_settings(&self.config_dir, &self.cfg, &self.look, &self.plugins);
            }
            IpcCommand::Quit => unsafe {
                PostQuitMessage(0);
            },
            IpcCommand::Uninstall => {
                remove_all_autostart();
                unsafe {
                    PostQuitMessage(0);
                }
            }
            IpcCommand::ApplyCli { theme, lang } => {
                if theme.is_some() {
                    self.cli_theme = theme;
                    self.reload_look();
                }
                if let Some(l) = lang {
                    self.cfg.general.language = l;
                    self.persist_config();
                }
            }
        }
    }
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let cli = CliArgs::parse_env();
    let config_dir = resolve_config_dir(cli.config_dir.as_deref());
    let _ = std::fs::create_dir_all(&config_dir);

    if cli.uninstall {
        remove_all_autostart();
        let _ = send_ipc_command(&config_dir, &IpcCommand::Uninstall);
        wait_for_existing_exit(&config_dir);
        return 0;
    }

    if cli.quit {
        let _ = send_ipc_command(&config_dir, &IpcCommand::Quit);
        wait_for_existing_exit(&config_dir);
        return 0;
    }

    let guard = match SingleInstanceGuard::acquire(&config_dir) {
        Ok(g) => g,
        Err(_) => return 1,
    };

    if guard.already_running {
        if cli.settings {
            let _ = send_ipc_command(&config_dir, &IpcCommand::OpenSettings);
        } else if cli.theme.is_some() || cli.lang.is_some() {
            let _ = send_ipc_command(
                &config_dir,
                &IpcCommand::ApplyCli {
                    theme: cli.theme.clone(),
                    lang: cli.lang.clone(),
                },
            );
        } else {
            let _ = send_ipc_command(&config_dir, &IpcCommand::OpenSettings);
        }
        return 0;
    }

    let _gdiplus = GdiplusGuard::startup();

    let config_toml_path = config_dir.join("config.toml");
    let history_dat_path = config_dir.join("history_traffic.dat");
    let (mut cfg, config_existed) =
        load_or_import_initial_config(&config_dir, &config_toml_path, &history_dat_path);

    if let Some(ref lang) = cli.lang {
        cfg.general.language = lang.clone();
    }

    let _ = sync_plugin_display_str_ini(
        &config_dir,
        &cfg.taskbar.plugin_display_strings,
        Some(&cfg.main_wnd.plugin_display_strings),
    );

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let look_path = resolve_look_path(exe_dir.as_deref());
    let dock_path = resolve_dock_state_path(look_path.as_deref(), exe_dir.as_deref());

    let mut look = look_path
        .as_deref()
        .and_then(|p| LookConfig::load(p).ok())
        .unwrap_or_default();
    apply_theme_override(&mut look, cli.theme.as_deref());

    let dock_state = dock_path.as_deref().and_then(|p| DockState::load(p).ok());
    let history = HistoryTrafficFile::load(&history_dat_path)
        .unwrap_or_else(|_| HistoryTrafficFile::new_now());

    // Create hidden IPC / Coordinator HWND
    let coord_hwnd = match create_coordinator_window(&config_dir) {
        Some(h) => h,
        None => return 1,
    };
    set_coordinator_hwnd(coord_hwnd);
    COORD_HWND_FOR_HOOK.with(|c| {
        *c.borrow_mut() = coord_hwnd;
    });

    let queues = Arc::new(SharedQueues {
        metrics: Mutex::new(VecDeque::with_capacity(8)),
        ipc: Mutex::new(VecDeque::with_capacity(8)),
        notifies: Mutex::new(VecDeque::with_capacity(8)),
    });
    SHARED_QUEUES_PTR.with(|c| {
        *c.borrow_mut() = Some(Arc::clone(&queues));
    });

    let notify_queues = Arc::clone(&queues);
    let notify_cb: tm_plugin_host::NotifyCallback = Arc::new(move |msg: &str| {
        if let Ok(mut g) = notify_queues.notifies.lock() {
            g.push_back(msg.to_string());
        }
        post_to_coord(WM_APP_PLUGIN_NOTIFY);
    });

    let mut plugins = PluginManager::from_app_config(&config_dir, &cfg, Some(notify_cb), None);
    let _ = plugins.load_plugins(&cfg.plugins.disabled);

    // On a fresh config without INI import, auto-enable discovered plugin items by default.
    if !config_existed && cfg.taskbar.plugin_display_items.is_empty() {
        let discovered = plugins.item_ids();
        if !discovered.is_empty() {
            cfg.taskbar.plugin_display_items = discovered;
            let _ = cfg.save_atomic(&config_toml_path);
        }
    }

    if let Some(accent) = look.accent_color_ref() {
        plugins.update_theme_color(accent);
    }
    plugins.push_extended_info(build_extended_info(&cfg, &look));

    let panel = DetachedPanelWindow::create();
    let floating = FloatingWindow::create();
    let tooltip = TooltipWindow::create();
    let tray = TrayIcon::new(coord_hwnd);

    plugins.update_hwnds(
        floating.as_ref().map(|f| f.hwnd().0 as isize).unwrap_or(0),
        panel.as_ref().map(|p| p.hwnd().0 as isize).unwrap_or(0),
    );
    plugins.update_dpi(
        floating.as_ref().map(|f| f.dpi()).unwrap_or(96),
        panel.as_ref().map(|p| p.dpi()).unwrap_or(96),
    );

    let metrics_queues = Arc::clone(&queues);
    let metrics_cfg = MetricsConfig::from_app_config(&cfg);
    let poller = MetricsPoller::start_with_initial_today::<fn(&MetricsUpdate)>(
        metrics_cfg,
        history.today_up_bytes(),
        history.today_down_bytes(),
        Some(Box::new(move |upd: &MetricsUpdate| {
            if let Ok(mut g) = metrics_queues.metrics.lock() {
                if g.len() >= 4 {
                    g.pop_front();
                }
                g.push_back(upd.clone());
            }
            post_to_coord(WM_APP_METRICS_UPDATE);
        })),
    );

    let initial_metrics = poller.latest();
    plugins.poll_all(&initial_metrics.snapshot);

    // Watch look.json & dock-state.json
    let mut watch_paths = Vec::new();
    if let Some(ref lp) = look_path {
        watch_paths.push(lp.clone());
    }
    if let Some(ref dp) = dock_path {
        watch_paths.push(dp.clone());
    }
    let look_watch_target = look_path.clone();
    let dock_watch_target = dock_path.clone();
    let mut _watcher = if !watch_paths.is_empty() {
        ConfigFileWatcher::watch(watch_paths, move |ev| {
            let tm_config::FileWatchEvent::Changed(p) = ev;
            if look_watch_target.as_ref() == Some(&p) {
                post_to_coord(WM_APP_LOOK_CHANGED);
            } else if dock_watch_target.as_ref() == Some(&p) {
                post_to_coord(WM_APP_DOCK_CHANGED);
            }
        })
        .ok()
    } else {
        None
    };

    let write_status_file = cli.headless_smoke_ms.is_some()
        || std::env::var_os("TRAFFICMONITOR_WRITE_STATUS").is_some();

    let mut controller = AppController {
        config_dir,
        config_toml_path,
        history_dat_path,
        look_path,
        dock_path,
        cli_theme: cli.theme.clone(),
        cfg,
        look,
        dock_state,
        history,
        plugins,
        latest_metrics: initial_metrics,
        poller,
        panel,
        floating,
        tooltip,
        tray,
        coord_hwnd,
        metrics_ticks: 0,
        write_status_file,
        config_dirty: false,
        hover_on_panel: false,
        hover_on_floating: false,
    };

    controller.render_all();
    if controller.write_status_file {
        controller.write_runtime_status();
    }
    if cli.settings {
        open_or_focus_settings(
            &controller.config_dir,
            &controller.cfg,
            &controller.look,
            &controller.plugins,
        );
    }

    unsafe {
        let _ = SetTimer(Some(coord_hwnd), TIMER_PLACEMENT_ID, 250, None);
        let _ = SetTimer(Some(coord_hwnd), TIMER_HISTORY_SAVE_ID, 30_000, None);
        if let Some(ms) = cli.headless_smoke_ms {
            let _ = SetTimer(
                Some(coord_hwnd),
                TIMER_HEADLESS_SMOKE_ID,
                ms.clamp(50, 60_000) as u32,
                None,
            );
        }
    }

    // Standard Win32 message loop
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);

            // Process queued events outside WndProc re-entrancy
            for ev in drain_ui_events() {
                controller.handle_ui_event(ev);
            }
            while let Some(upd) = queues.metrics.lock().ok().and_then(|mut g| g.pop_front()) {
                controller.on_metrics_update(upd);
            }
            while let Some(cmd) = queues.ipc.lock().ok().and_then(|mut g| g.pop_front()) {
                controller.handle_ipc_command(cmd);
            }
            while let Some(note) = queues.notifies.lock().ok().and_then(|mut g| g.pop_front()) {
                controller.tray.show_balloon("Plugin Notification", &note);
            }

            if unsafe_take_look_dirty() {
                controller.reload_look();
            }
            if unsafe_take_dock_dirty() {
                controller.reload_dock();
            }
            if unsafe_take_placement_tick() {
                controller.render_panel();
            }
            if unsafe_take_history_save_tick()
                && controller.history.should_autosave(TEN_MIB)
            {
                let _ = controller.history.save(&controller.history_dat_path);
            }
        }
    }

    // Clean shutdown
    unsafe {
        let _ = KillTimer(Some(coord_hwnd), TIMER_PLACEMENT_ID);
        let _ = KillTimer(Some(coord_hwnd), TIMER_HISTORY_SAVE_ID);
        if cli.headless_smoke_ms.is_some() {
            let _ = KillTimer(Some(coord_hwnd), TIMER_HEADLESS_SMOKE_ID);
        }
    }

    if let Some(mut w) = _watcher.take() {
        w.stop();
    }
    controller.poller.stop();
    let _ = controller.history.save(&controller.history_dat_path);
    if controller.config_dirty {
        controller.persist_config();
    }
    if controller.write_status_file {
        controller.write_runtime_status();
    }
    controller.tray.remove();
    controller.panel.take();
    controller.floating.take();
    controller.tooltip.take();
    controller.plugins.unload_all();

    unsafe {
        let _ = DestroyWindow(coord_hwnd);
    }
    SHARED_QUEUES_PTR.with(|c| {
        *c.borrow_mut() = None;
    });
    drop(guard);
    0
}

use std::sync::atomic::{AtomicBool, Ordering};
static FLAG_LOOK_DIRTY: AtomicBool = AtomicBool::new(false);
static FLAG_DOCK_DIRTY: AtomicBool = AtomicBool::new(false);
static FLAG_PLACEMENT_TICK: AtomicBool = AtomicBool::new(false);
static FLAG_HISTORY_SAVE_TICK: AtomicBool = AtomicBool::new(false);

fn unsafe_take_look_dirty() -> bool {
    FLAG_LOOK_DIRTY.swap(false, Ordering::AcqRel)
}
fn unsafe_take_dock_dirty() -> bool {
    FLAG_DOCK_DIRTY.swap(false, Ordering::AcqRel)
}
fn unsafe_take_placement_tick() -> bool {
    FLAG_PLACEMENT_TICK.swap(false, Ordering::AcqRel)
}
fn unsafe_take_history_save_tick() -> bool {
    FLAG_HISTORY_SAVE_TICK.swap(false, Ordering::AcqRel)
}

fn create_coordinator_window(config_dir: &Path) -> Option<HWND> {
    let win_name = ipc_window_name_for_config_dir(config_dir);
    let win_w = to_wide_null(&win_name);
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(coord_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(win_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        CreateWindowExW(
            Default::default(),
            PCWSTR(win_w.as_ptr()),
            PCWSTR(win_w.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .ok()
    }
}

unsafe extern "system" fn coord_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            if let Some(cmd) = unsafe { decode_wm_copydata(lparam) } {
                SHARED_QUEUES_PTR.with(|c| {
                    if let Some(ref q) = *c.borrow()
                        && let Ok(mut g) = q.ipc.lock()
                    {
                        g.push_back(cmd);
                    }
                });
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_IPC_COMMAND, WPARAM(0), LPARAM(0));
                }
                return LRESULT(1);
            }
            LRESULT(0)
        }
        WM_APP_LOOK_CHANGED => {
            FLAG_LOOK_DIRTY.store(true, Ordering::Release);
            LRESULT(0)
        }
        WM_APP_DOCK_CHANGED => {
            FLAG_DOCK_DIRTY.store(true, Ordering::Release);
            LRESULT(0)
        }
        WM_APP_TRAY_CALLBACK => {
            let ev_msg = (lparam.0 & 0xFFFF) as u32;
            match ev_msg {
                WM_LBUTTONUP => crate::events::push_ui_event(UiEvent::TrayLeftClick),
                WM_LBUTTONDBLCLK => crate::events::push_ui_event(UiEvent::TrayDoubleClick),
                WM_RBUTTONUP => crate::events::push_ui_event(UiEvent::TrayRightClick),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_PLACEMENT_ID => {
                    FLAG_PLACEMENT_TICK.store(true, Ordering::Release);
                }
                TIMER_HISTORY_SAVE_ID => {
                    FLAG_HISTORY_SAVE_TICK.store(true, Ordering::Release);
                }
                TIMER_HEADLESS_SMOKE_ID => unsafe {
                    PostQuitMessage(0);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_UI_EVENT | WM_APP_METRICS_UPDATE | WM_APP_PLUGIN_NOTIFY | WM_APP_IPC_COMMAND => {
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
