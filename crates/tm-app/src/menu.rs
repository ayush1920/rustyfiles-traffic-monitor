use crate::ipc::to_wide_null;
use tm_config::AppConfig;
use tm_core::{AdapterInfo, DisplayItem};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx,
};
use windows::core::PCWSTR;

const ID_CONN_AUTO: u32 = 1001;
const ID_CONN_ALL: u32 = 1002;
const ID_CONN_BASE: u32 = 1100;
const ID_DISP_BASE: u32 = 2000;
const ID_PLUGIN_ITEM_BASE: u32 = 2200;
const ID_PLUGIN_OPT_BASE: u32 = 3000;
const ID_PLUGIN_INFO_BASE: u32 = 3200;
const ID_PLUGIN_CMD_BASE: u32 = 4000; // + p_idx * 100 + cmd_idx
const ID_SHOW_PANEL: u32 = 5001;
const ID_SHOW_FLOATING: u32 = 5002;
const ID_MORE_INFO: u32 = 5003;
const ID_ALWAYS_ON_TOP: u32 = 5004;
const ID_LOCK_POS: u32 = 5005;
const ID_MOUSE_PENETRATE: u32 = 5006;
const ID_OPEN_CONN_INFO: u32 = 5010;
const ID_OPEN_HISTORY: u32 = 5011;
const ID_OPEN_SETTINGS: u32 = 5012;
const ID_EXIT: u32 = 5099;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    None,
    SelectAutoConnection,
    SelectAllConnections,
    SelectConnection(String),
    ToggleDisplayItem(DisplayItem),
    TogglePluginItem(String),
    PluginOptions(usize),
    PluginInfo(usize),
    PluginCommand(usize, usize),
    TogglePanel,
    ToggleFloating,
    ToggleMoreInfo,
    ToggleAlwaysOnTop,
    ToggleLockPos,
    ToggleMousePenetrate,
    OpenConnectionDetails,
    OpenHistory,
    OpenSettings,
    Quota(u32),
    Exit,
}

fn append_str(
    menu: HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) {
    let w = to_wide_null(text);
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
    }
}

pub fn show_context_menu(
    owner_hwnd: HWND,
    screen_x: i32,
    screen_y: i32,
    cfg: &AppConfig,
    adapters: &[AdapterInfo],
    plugins: &PluginManager,
) -> MenuAction {
    unsafe {
        let Ok(root) = CreatePopupMenu() else {
            return MenuAction::None;
        };

        // Connection submenu
        let mut conn_names: Vec<String> = Vec::new();
        if let Ok(conn_menu) = CreatePopupMenu() {
            let target = cfg.connection.connection_name.trim();
            let is_auto = !cfg.connection.select_all
                && (cfg.connection.auto_select || target.is_empty());
            let auto_flag = if is_auto {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            append_str(conn_menu, auto_flag, ID_CONN_AUTO as usize, "Auto Select");
            let all_flag = if cfg.connection.select_all {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            append_str(conn_menu, all_flag, ID_CONN_ALL as usize, "Select All");
            let _ = AppendMenuW(conn_menu, MF_SEPARATOR, 0, None);

            for a in adapters {
                if !cfg.general.show_all_interface && a.is_loopback {
                    continue;
                }
                let label = if !a.description.is_empty() {
                    a.description.clone()
                } else if !a.friendly_name.is_empty() {
                    a.friendly_name.clone()
                } else {
                    a.name.clone()
                };
                if label.is_empty()
                    || conn_names.iter().any(|existing| existing.eq_ignore_ascii_case(&label))
                {
                    continue;
                }
                let idx = conn_names.len();
                let checked = !is_auto
                    && !cfg.connection.select_all
                    && (target.eq_ignore_ascii_case(&label)
                        || target.eq_ignore_ascii_case(&a.name)
                        || target.eq_ignore_ascii_case(&a.friendly_name));
                let fl = if checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                append_str(conn_menu, fl, (ID_CONN_BASE as usize) + idx, &label);
                conn_names.push(label);
            }
            append_str(
                root,
                MF_POPUP,
                conn_menu.0 as usize,
                "Select Network Connection",
            );
        }

        // Display Items submenu (built-ins + plugin items)
        let mut plugin_item_ids: Vec<String> = Vec::new();
        if let Ok(disp_menu) = CreatePopupMenu() {
            let set = cfg.display_item_set();
            for item in DisplayItem::ALL {
                let fl = if set.contains(item) {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                append_str(
                    disp_menu,
                    fl,
                    (ID_DISP_BASE as usize) + item.index(),
                    item.display_name(),
                );
            }
            let p_items = plugins.all_items();
            if !p_items.is_empty() {
                let _ = AppendMenuW(disp_menu, MF_SEPARATOR, 0, None);
                for (_, _, item) in p_items {
                    let id = item.id().to_string();
                    let checked = cfg.taskbar.plugin_display_items.iter().any(|x| x == &id);
                    let fl = if checked {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    let idx = plugin_item_ids.len();
                    append_str(
                        disp_menu,
                        fl,
                        (ID_PLUGIN_ITEM_BASE as usize) + idx,
                        item.name(),
                    );
                    plugin_item_ids.push(id);
                }
            }
            append_str(root, MF_POPUP, disp_menu.0 as usize, "Display Settings");
        }

        // Plugins submenu
        let loaded_plugins = plugins.plugins();
        if let Ok(plugins_menu) = CreatePopupMenu() {
            for (p_idx, plugin) in loaded_plugins.iter().enumerate() {
                let label = if plugin.metadata.name.is_empty() {
                    &plugin.file_name
                } else {
                    &plugin.metadata.name
                };
                if !plugin.is_loaded() {
                    append_str(
                        plugins_menu,
                        MF_STRING | MF_GRAYED,
                        0,
                        &format!("{label} (Inactive)"),
                    );
                    continue;
                }
                if let Ok(sub) = CreatePopupMenu() {
                    append_str(
                        sub,
                        MF_STRING,
                        (ID_PLUGIN_OPT_BASE as usize) + p_idx,
                        "Options...",
                    );
                    append_str(
                        sub,
                        MF_STRING,
                        (ID_PLUGIN_INFO_BASE as usize) + p_idx,
                        "Plugin Details...",
                    );
                    let cmds = plugin.commands();
                    if !cmds.is_empty() {
                        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                        for cmd in cmds {
                            if cmd.index >= 100 {
                                break;
                            }
                            let fl = if cmd.checked {
                                MF_STRING | MF_CHECKED
                            } else {
                                MF_STRING | MF_UNCHECKED
                            };
                            append_str(
                                sub,
                                fl,
                                (ID_PLUGIN_CMD_BASE as usize) + p_idx * 100 + cmd.index,
                                &cmd.name,
                            );
                        }
                    }
                    append_str(plugins_menu, MF_POPUP, sub.0 as usize, label);
                }
            }
            append_str(plugins_menu, MF_STRING, 6100, "Refresh quotas now");
            for (i, name) in tm_config::PLATFORMS.iter().enumerate() {
                let Ok(sub) = CreatePopupMenu() else { continue };
                let s = &cfg.providers.sources[i];
                let o = &cfg.providers.options[i];
                let cap = tm_config::provider_capability(i);
                let has = |flag: u32| cap.is_some_and(|c| c.features.has(flag));
                let base = 6100 + 32 * i;
                let toggle = |id: usize, label: &str, on: bool| {
                    append_str(
                        sub,
                        if on {
                            MF_STRING | MF_CHECKED
                        } else {
                            MF_STRING
                        },
                        base + id,
                        label,
                    )
                };
                toggle(1, "Enable provider", s.enabled);
                toggle(2, "Show provider icon", s.show_icon);
                if has(tm_config::ProviderFeatures::DYNAMIC_SWITCHING) {
                    toggle(3, "Dynamic Switch (Smart Mode)", o.smart_mode);
                }
                if has(tm_config::ProviderFeatures::WEEKLY_WINDOW) {
                    toggle(4, "Hide weekly limit", o.hide_weekly);
                }
                if has(tm_config::ProviderFeatures::MONTHLY_WINDOW) {
                    toggle(13, "Hide monthly limit", o.hide_monthly);
                }
                toggle(5, "Hide reset time", o.hide_reset);
                toggle(6, "Short countdown", o.short_reset);
                toggle(7, "Hide labels", o.hide_labels);
                toggle(8, "Hide %", o.hide_percent);
                toggle(9, "Show used", o.count_up);
                if has(tm_config::ProviderFeatures::AMOUNTS) {
                    toggle(10, "Show amounts", o.show_amounts);
                }
                if has(tm_config::ProviderFeatures::OVERAGE) {
                    toggle(11, "Show overage", o.show_overage);
                }
                toggle(12, "Two rows", o.two_lines);
                let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                for (style, title) in [
                    "Classic",
                    "Typographic hierarchy",
                    "Micro progress bars",
                    "Minimal status dots",
                    "Stacked pill badges",
                ]
                .iter()
                .enumerate()
                {
                    toggle(16 + style, title, o.style == style as u8);
                }
                append_str(plugins_menu, MF_POPUP, sub.0 as usize, name);
            }
            append_str(root, MF_POPUP, plugins_menu.0 as usize, "Plugins");
        }

        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_str(
            root,
            if cfg.taskbar.show_taskbar_wnd {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_SHOW_PANEL as usize,
            "Show Detached Panel",
        );
        append_str(
            root,
            if !cfg.main_wnd.hide_main_window {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_SHOW_FLOATING as usize,
            "Show Floating Window",
        );
        append_str(
            root,
            if cfg.main_wnd.show_more_info {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_MORE_INFO as usize,
            "Show More Info (Floating)",
        );
        append_str(
            root,
            if cfg.main_wnd.always_on_top {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_ALWAYS_ON_TOP as usize,
            "Always on Top",
        );
        append_str(
            root,
            if cfg.main_wnd.lock_window_pos {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_LOCK_POS as usize,
            "Lock Floating Position",
        );
        append_str(
            root,
            if cfg.main_wnd.mouse_penetrate {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            },
            ID_MOUSE_PENETRATE as usize,
            "Mouse Penetrate (Floating)",
        );

        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_str(
            root,
            MF_STRING,
            ID_OPEN_CONN_INFO as usize,
            "Connection Details...",
        );
        append_str(
            root,
            MF_STRING,
            ID_OPEN_HISTORY as usize,
            "Traffic History...",
        );
        append_str(root, MF_STRING, ID_OPEN_SETTINGS as usize, "Options...");
        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_str(root, MF_STRING, ID_EXIT as usize, "Exit");

        let _ = SetForegroundWindow(owner_hwnd);
        let cmd = TrackPopupMenuEx(
            root,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
            screen_x,
            screen_y,
            owner_hwnd,
            None,
        );
        let _ = DestroyMenu(root);

        let id = cmd.0 as u32;
        if id == 0 {
            return MenuAction::None;
        }
        match id {
            ID_CONN_AUTO => MenuAction::SelectAutoConnection,
            ID_CONN_ALL => MenuAction::SelectAllConnections,
            ID_SHOW_PANEL => MenuAction::TogglePanel,
            ID_SHOW_FLOATING => MenuAction::ToggleFloating,
            ID_MORE_INFO => MenuAction::ToggleMoreInfo,
            ID_ALWAYS_ON_TOP => MenuAction::ToggleAlwaysOnTop,
            ID_LOCK_POS => MenuAction::ToggleLockPos,
            ID_MOUSE_PENETRATE => MenuAction::ToggleMousePenetrate,
            ID_OPEN_CONN_INFO => MenuAction::OpenConnectionDetails,
            ID_OPEN_HISTORY => MenuAction::OpenHistory,
            6100..=6216 => MenuAction::Quota(id - 6100),
            ID_OPEN_SETTINGS => MenuAction::OpenSettings,
            ID_EXIT => MenuAction::Exit,
            _ if (ID_CONN_BASE..ID_CONN_BASE + 500).contains(&id) => {
                let idx = (id - ID_CONN_BASE) as usize;
                conn_names
                    .get(idx)
                    .cloned()
                    .map(MenuAction::SelectConnection)
                    .unwrap_or(MenuAction::None)
            }
            _ if (ID_DISP_BASE..ID_DISP_BASE + 32).contains(&id) => {
                let idx = (id - ID_DISP_BASE) as usize;
                DisplayItem::from_index(idx)
                    .map(MenuAction::ToggleDisplayItem)
                    .unwrap_or(MenuAction::None)
            }
            _ if (ID_PLUGIN_ITEM_BASE..ID_PLUGIN_ITEM_BASE + 200).contains(&id) => {
                let idx = (id - ID_PLUGIN_ITEM_BASE) as usize;
                plugin_item_ids
                    .get(idx)
                    .cloned()
                    .map(MenuAction::TogglePluginItem)
                    .unwrap_or(MenuAction::None)
            }
            _ if (ID_PLUGIN_OPT_BASE..ID_PLUGIN_OPT_BASE + 100).contains(&id) => {
                MenuAction::PluginOptions((id - ID_PLUGIN_OPT_BASE) as usize)
            }
            _ if (ID_PLUGIN_INFO_BASE..ID_PLUGIN_INFO_BASE + 100).contains(&id) => {
                MenuAction::PluginInfo((id - ID_PLUGIN_INFO_BASE) as usize)
            }
            _ if id >= ID_PLUGIN_CMD_BASE && id < ID_PLUGIN_CMD_BASE + 10_000 => {
                let rel = (id - ID_PLUGIN_CMD_BASE) as usize;
                MenuAction::PluginCommand(rel / 100, rel % 100)
            }
            _ => MenuAction::None,
        }
    }
}
