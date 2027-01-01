use tm_config::{
    DockAnchor, DockMonitorState, DockRect, DockState, PanelConfig, PanelPlacementMode,
    TaskbarConfig,
};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT, STILL_ACTIVE};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::SHQueryUserNotificationState;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect, IsWindowVisible,
};
use windows::core::PCWSTR;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSnapshotInfo {
    /// Persistent Windows display device name (e.g. `\\.\DISPLAY1`).
    pub id: String,
    /// Zero-based index (primary monitor is always index `0`).
    pub index: u32,
    pub is_primary: bool,
    /// Monitor work area excluding taskbar (`rcWork`).
    pub work_area: DockRect,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlacementReason {
    DockIsland,
    DockScreenLeftFallback,
    DockLeftOfLeftIslandFallback,
    DockAboveIslandFallback,
    DockHiddenAway,
    TaskbarLeft,
    TaskbarRight,
    HiddenFullscreen,
    NoHostFound,
    Screen,
    FreeFlow,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PanelPlacement {
    pub visible: bool,
    pub rect: DockRect,
    pub is_dock_active: bool,
    pub reason: PlacementReason,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SystemTaskbarBounds {
    pub taskbar: DockRect,
    pub start_btn: Option<DockRect>,
    pub tray_notify: Option<DockRect>,
    pub taskbar_visible: bool,
    pub fullscreen_active: bool,
    pub is_win11: bool,
    pub center_aligned: bool,
    pub widgets_shown: bool,
    pub is_secondary: bool,
    pub dpi: i32,
    pub rebar: Option<DockRect>,
    pub task_list: Option<DockRect>,
    pub taskbar_hwnd: isize,
    pub parent_hwnd: isize,
    pub rebar_hwnd: isize,
    pub task_list_hwnd: isize,
}

impl Default for SystemTaskbarBounds {
    fn default() -> Self {
        Self {
            taskbar: DockRect::default(),
            start_btn: None,
            tray_notify: None,
            taskbar_visible: false,
            fullscreen_active: false,
            is_win11: false,
            center_aligned: true,
            widgets_shown: false,
            is_secondary: false,
            dpi: 96,
            rebar: None,
            task_list: None,
            taskbar_hwnd: 0,
            parent_hwnd: 0,
            rebar_hwnd: 0,
            task_list_hwnd: 0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TaskbarWndPlacement {
    pub visible: bool,
    pub rect: DockRect,
    pub reason: PlacementReason,
    pub classical: bool,
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut exit_code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut exit_code).is_ok();
        let _ = CloseHandle(handle);
        ok && exit_code == STILL_ACTIVE.0 as u32
    }
}

pub fn is_dock_state_active<F: Fn(u32) -> bool>(dock: &DockState, pid_checker: F) -> bool {
    dock.running && dock.pid > 0 && pid_checker(dock.pid)
}

pub fn rects_overlap(a: DockRect, b: DockRect) -> bool {
    a.is_valid()
        && b.is_valid()
        && a.left < b.right
        && a.right > b.left
        && a.top < b.bottom
        && a.bottom > b.top
}

fn overlaps_any_island(candidate: DockRect, mon: &DockMonitorState) -> bool {
    [mon.left_island, mon.middle_island, mon.right_island]
        .into_iter()
        .flatten()
        .any(|isl| rects_overlap(candidate, isl))
}

fn monitor_view_for_dock(dock: &DockState) -> DockMonitorState {
    if let Some(m) = dock.home_monitor() {
        return m.clone();
    }
    DockMonitorState {
        is_home: true,
        away: dock.away,
        dpi_scale: dock.dpi_scale,
        work_area: dock.work_area,
        left_island: dock.left_island,
        middle_island: dock.middle_island,
        right_island: dock.right_island,
    }
}

fn vertical_band_for_island(
    island: DockRect,
    work_area: DockRect,
    panel_h: i32,
    inset: i32,
) -> (i32, i32) {
    let isl_h = island.height().max(1);
    let desired_h = panel_h.max(20);
    let (top, bottom) = if isl_h >= desired_h + inset * 2 {
        (island.top + inset, island.bottom - inset)
    } else if isl_h >= desired_h {
        let pad = (isl_h - desired_h) / 2;
        (island.top + pad, island.top + pad + desired_h)
    } else {
        let center = (island.top + island.bottom) / 2;
        (center - desired_h / 2, center + (desired_h - desired_h / 2))
    };
    clamp_vertical(top, bottom, work_area)
}

fn clamp_vertical(top: i32, bottom: i32, work_area: DockRect) -> (i32, i32) {
    if !work_area.is_valid() {
        return (top, bottom);
    }
    let h = (bottom - top).max(1);
    let mut t = top;
    let mut b = bottom;
    if b > work_area.bottom {
        b = work_area.bottom;
        t = (b - h).max(work_area.top);
    }
    if t < work_area.top {
        t = work_area.top;
        b = (t + h).min(work_area.bottom);
    }
    (t, b)
}

/// Computes detached panel placement relative to `rustyfiles` Dock (`SPEC §4.4`).
pub fn compute_dock_panel_rect(
    dock: &DockState,
    panel_cfg: &PanelConfig,
    panel_w: i32,
    panel_h: i32,
) -> PanelPlacement {
    let mon = monitor_view_for_dock(dock);
    if dock.away || mon.away {
        return PanelPlacement {
            visible: false,
            rect: DockRect::default(),
            is_dock_active: true,
            reason: PlacementReason::DockHiddenAway,
        };
    }

    let w = panel_w.max(24);
    let h = panel_h.max(20);
    let gap = panel_cfg.gap_from_island.max(0);
    let left_gap = panel_cfg.left_gap.max(0);
    let inset = panel_cfg.vertical_inset.max(0);
    let wa = mon.work_area;

    let ref_island = mon
        .right_island
        .or(mon.left_island)
        .or(mon.middle_island)
        .unwrap_or(DockRect {
            left: wa.left + left_gap,
            top: (wa.bottom - h - 8).max(wa.top),
            right: wa.left + left_gap + w,
            bottom: (wa.bottom - 8).max(wa.top + h),
        });
    let (band_top, band_bottom) = vertical_band_for_island(ref_island, wa, h, inset);

    let effective_anchor = match panel_cfg.dock_anchor {
        DockAnchor::Auto => {
            if mon.right_island.is_some() {
                DockAnchor::LeftOfRightIsland
            } else if mon.left_island.is_some() {
                DockAnchor::RightOfLeftIsland
            } else {
                DockAnchor::ScreenLeftEdge
            }
        }
        other => other,
    };

    let try_candidate = |left: i32, top: i32, bottom: i32| -> Option<DockRect> {
        let cand = DockRect {
            left,
            top,
            right: left + w,
            bottom,
        };
        if wa.is_valid() && (cand.left < wa.left || cand.right > wa.right) {
            return None;
        }
        if overlaps_any_island(cand, &mon) {
            return None;
        }
        Some(cand)
    };

    // Primary anchor attempt when Dock islands are separate (not unified/merged).
    if !dock.unified && !dock.merged {
        match effective_anchor {
            DockAnchor::LeftOfRightIsland => {
                if let Some(right_isl) = mon.right_island {
                    let (t, b) = vertical_band_for_island(right_isl, wa, h, inset);
                    let blocker_right = mon
                        .middle_island
                        .map(|m| m.right)
                        .or_else(|| mon.left_island.map(|l| l.right))
                        .unwrap_or(wa.left);
                    let avail = right_isl.left - blocker_right;
                    if w + 2 * gap <= avail
                        && let Some(cand) = try_candidate(right_isl.left - gap - w, t, b)
                    {
                        return PanelPlacement {
                            visible: true,
                            rect: cand,
                            is_dock_active: true,
                            reason: PlacementReason::DockIsland,
                        };
                    }
                }
            }
            DockAnchor::RightOfLeftIsland => {
                if let Some(left_isl) = mon.left_island {
                    let (t, b) = vertical_band_for_island(left_isl, wa, h, inset);
                    let blocker_left = mon
                        .middle_island
                        .map(|m| m.left)
                        .or_else(|| mon.right_island.map(|r| r.left))
                        .unwrap_or(wa.right);
                    let avail = blocker_left - left_isl.right;
                    if w + 2 * gap <= avail
                        && let Some(cand) = try_candidate(left_isl.right + gap, t, b)
                    {
                        return PanelPlacement {
                            visible: true,
                            rect: cand,
                            is_dock_active: true,
                            reason: PlacementReason::DockIsland,
                        };
                    }
                }
            }
            DockAnchor::ScreenLeftEdge | DockAnchor::Auto => {
                if let Some(cand) = try_candidate(wa.left + left_gap, band_top, band_bottom) {
                    return PanelPlacement {
                        visible: true,
                        rect: cand,
                        is_dock_active: true,
                        reason: PlacementReason::DockIsland,
                    };
                }
            }
        }
    }

    // Fallback 1: left = work_area.left + left_gap if clear of all islands.
    if let Some(cand) = try_candidate(wa.left + left_gap, band_top, band_bottom) {
        return PanelPlacement {
            visible: true,
            rect: cand,
            is_dock_active: true,
            reason: PlacementReason::DockScreenLeftFallback,
        };
    }

    // Fallback 2: right = left_island.left - gap if clear.
    if let Some(left_isl) = mon.left_island {
        let (t, b) = vertical_band_for_island(left_isl, wa, h, inset);
        if let Some(cand) = try_candidate(left_isl.left - gap - w, t, b) {
            return PanelPlacement {
                visible: true,
                rect: cand,
                is_dock_active: true,
                reason: PlacementReason::DockLeftOfLeftIslandFallback,
            };
        }
    }

    // Fallback 3: stack just above the Dock island edge without overlapping any island.
    let min_island_top = [mon.left_island, mon.middle_island, mon.right_island]
        .into_iter()
        .flatten()
        .map(|r| r.top)
        .min()
        .unwrap_or(ref_island.top);
    let max_island_bottom = [mon.left_island, mon.middle_island, mon.right_island]
        .into_iter()
        .flatten()
        .map(|r| r.bottom)
        .max()
        .unwrap_or(ref_island.bottom);

    let (above_top, above_bottom) = if dock.edge.eq_ignore_ascii_case("top") {
        (max_island_bottom + 6, max_island_bottom + 6 + h)
    } else {
        (min_island_top - 6 - h, min_island_top - 6)
    };
    let (clamped_top, clamped_bottom) = clamp_vertical(above_top, above_bottom, wa);
    let preferred_left = if let Some(r_isl) = mon.right_island {
        r_isl.right - w
    } else {
        wa.right - left_gap - w
    };
    let clamped_left = if wa.is_valid() {
        preferred_left.clamp(wa.left + 4, (wa.right - w - 4).max(wa.left + 4))
    } else {
        preferred_left
    };

    PanelPlacement {
        visible: true,
        rect: DockRect {
            left: clamped_left,
            top: clamped_top,
            right: clamped_left + w,
            bottom: clamped_bottom,
        },
        is_dock_active: true,
        reason: PlacementReason::DockAboveIslandFallback,
    }
}

/// Computes detached panel placement on standard Windows 10/11 Explorer taskbar.
pub fn compute_taskbar_panel_rect(
    bounds: &SystemTaskbarBounds,
    panel_cfg: &PanelConfig,
    taskbar_cfg: &TaskbarConfig,
    panel_w: i32,
    panel_h: i32,
) -> PanelPlacement {
    if bounds.fullscreen_active {
        return PanelPlacement {
            visible: false,
            rect: DockRect::default(),
            is_dock_active: false,
            reason: PlacementReason::HiddenFullscreen,
        };
    }
    if !bounds.taskbar_visible || !bounds.taskbar.is_valid() {
        return PanelPlacement {
            visible: false,
            rect: DockRect::default(),
            is_dock_active: false,
            reason: PlacementReason::NoHostFound,
        };
    }

    let tb = bounds.taskbar;
    let w = panel_w.max(24);
    let inset = panel_cfg.vertical_inset.clamp(0, (tb.height() / 3).max(0));
    let top = (tb.top + inset).min(tb.bottom - 4);
    let bottom = (tb.bottom - inset).max(top + panel_h.min(tb.height()).max(16));
    let bottom = bottom.min(tb.bottom);

    if taskbar_cfg.tbar_wnd_on_left {
        let mut left = if taskbar_cfg.tbar_wnd_snap {
            if let Some(start) = bounds.start_btn {
                start.right + 2
            } else {
                tb.left + taskbar_cfg.taskbar_left_space_win11
            }
        } else {
            let gap = panel_cfg.left_gap.max(0);
            let offset = taskbar_cfg.window_offset_left.max(0);
            tb.left + gap.max(offset)
        };
        if left + w > tb.right {
            left = (tb.right - w).max(tb.left);
        }
        PanelPlacement {
            visible: true,
            rect: DockRect {
                left,
                top,
                right: (left + w).min(tb.right),
                bottom,
            },
            is_dock_active: false,
            reason: PlacementReason::TaskbarLeft,
        }
    } else {
        let right_edge = if let Some(notify) = bounds.tray_notify {
            notify.left - 2
        } else {
            tb.right - taskbar_cfg.taskbar_right_space_win11.max(0)
        };
        let mut right = right_edge.min(tb.right);
        if taskbar_cfg.tbar_wnd_snap {
            right = right_edge.min(tb.right);
        }
        let left = (right - w).max(tb.left);
        PanelPlacement {
            visible: true,
            rect: DockRect {
                left,
                top,
                right: (left + w).min(tb.right),
                bottom,
            },
            is_dock_active: false,
            reason: PlacementReason::TaskbarRight,
        }
    }
}

fn dpi_scale(v: i32, dpi: i32) -> i32 {
    ((v as i64 * dpi.max(96) as i64) / 96) as i32
}

/// Places the original-style taskbar window on Win10/Win11 Explorer bars.
/// Coordinates are screen pixels. Hidden or missing hosts return `visible = false`.
pub fn compute_taskbar_wnd_placement(
    bounds: &SystemTaskbarBounds,
    cfg: &TaskbarConfig,
    wnd_w: i32,
    wnd_h: i32,
) -> TaskbarWndPlacement {
    if bounds.fullscreen_active {
        return TaskbarWndPlacement {
            visible: false,
            rect: DockRect::default(),
            reason: PlacementReason::HiddenFullscreen,
            classical: false,
        };
    }
    if !bounds.taskbar_visible || !bounds.taskbar.is_valid() {
        return TaskbarWndPlacement {
            visible: false,
            rect: DockRect::default(),
            reason: PlacementReason::NoHostFound,
            classical: false,
        };
    }

    let tb = bounds.taskbar;
    let dpi = bounds.dpi.max(96);
    let w = wnd_w.max(24);
    let h = wnd_h.max(16).min(tb.height().max(16));
    let classical = !bounds.is_win11 && bounds.rebar.is_some() && bounds.task_list.is_some();
    let on_left = cfg.tbar_wnd_on_left && (!bounds.is_win11 || bounds.center_aligned);

    let mut left = if classical {
        let list = bounds.task_list.unwrap();
        if on_left {
            list.left
        } else {
            list.right - w + dpi_scale(2, dpi)
        }
    } else if on_left {
        if cfg.tbar_wnd_snap {
            if let Some(start) = bounds.start_btn {
                start.left - w - dpi_scale(2, dpi)
            } else {
                tb.left + dpi_scale(cfg.taskbar_left_space_win11.max(0), dpi)
            }
        } else if bounds.widgets_shown {
            tb.left + dpi_scale(2, dpi) + dpi_scale(cfg.taskbar_left_space_win11.max(0), dpi)
        } else {
            tb.left + dpi_scale(2, dpi)
        }
    } else {
        let notify_left = if let Some(notify) = bounds.tray_notify {
            notify.left
        } else if bounds.is_secondary {
            tb.right - dpi_scale(88, dpi)
        } else {
            tb.right - dpi_scale(cfg.taskbar_right_space_win11.max(0), dpi)
        };
        let mut x = notify_left - w + dpi_scale(2, dpi);
        if cfg.avoid_overlap_with_widgets && bounds.widgets_shown && !bounds.center_aligned {
            x -= dpi_scale(cfg.taskbar_left_space_win11.max(0), dpi);
        }
        x
    };

    left += dpi_scale(cfg.window_offset_left, dpi);
    if left + w > tb.right {
        left = (tb.right - w).max(tb.left);
    }
    if left < tb.left {
        left = tb.left;
    }

    let mut top = tb.top + (tb.height() - h) / 2 + dpi_scale(cfg.window_offset_top, dpi);
    if top + h > tb.bottom {
        top = (tb.bottom - h).max(tb.top);
    }
    if top < tb.top {
        top = tb.top;
    }

    TaskbarWndPlacement {
        visible: true,
        rect: DockRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        },
        reason: if on_left {
            PlacementReason::TaskbarLeft
        } else {
            PlacementReason::TaskbarRight
        },
        classical,
    }
}

pub fn resolve_panel_placement<F: Fn(u32) -> bool>(
    dock: Option<&DockState>,
    pid_checker: F,
    sys_taskbar: &SystemTaskbarBounds,
    panel_cfg: &PanelConfig,
    taskbar_cfg: &TaskbarConfig,
    panel_w: i32,
    panel_h: i32,
) -> PanelPlacement {
    let hide_fs = panel_cfg.hide_when_fullscreen && sys_taskbar.fullscreen_active;
    if panel_cfg.enable_standalone {
        let monitors = enumerate_monitors();
        return resolve_standalone_hud_placement(
            &monitors,
            panel_cfg,
            panel_w,
            panel_h,
            hide_fs,
        );
    }
    if panel_cfg.effective_placement_mode() == PanelPlacementMode::Dock && panel_cfg.edge == "auto" {
        if let Some(ds) = dock
            && is_dock_state_active(ds, pid_checker)
        {
            let mut panel = panel_cfg.clone();
            if panel.dock_anchor == DockAnchor::Auto {
                if panel.slot == 1 {
                    panel.dock_anchor = DockAnchor::RightOfLeftIsland;
                }
                if panel.slot == 3 {
                    panel.dock_anchor = DockAnchor::LeftOfRightIsland;
                }
            }
            let mut selected = ds.clone();
            if let Some(mon) = ds.monitors.get(panel.monitor as usize) {
                selected.away = mon.away;
                selected.monitors = vec![mon.clone()];
            }
            return compute_dock_panel_rect(&selected, &panel, panel_w, panel_h);
        }
        let p = compute_taskbar_panel_rect(sys_taskbar, panel_cfg, taskbar_cfg, panel_w, panel_h);
        if p.reason != PlacementReason::NoHostFound {
            return p;
        }
    }
    let monitors = enumerate_monitors();
    resolve_standalone_hud_placement(&monitors, panel_cfg, panel_w, panel_h, hide_fs)
}

/// Resolves Standalone HUD placement across live monitors (`FreeFlow` or `EdgeSnap`),
/// remembering monitor identity (`monitor_id`) and safely recovering onto an available
/// monitor whenever a previously used display is disconnected or coordinates are stale.
/// Guarantees the entire HUD rect stays strictly inside an active monitor's work area.
pub fn resolve_standalone_hud_placement(
    monitors: &[MonitorSnapshotInfo],
    panel_cfg: &PanelConfig,
    panel_w: i32,
    panel_h: i32,
    fullscreen: bool,
) -> PanelPlacement {
    let fallback_area = monitors
        .first()
        .map(|m| m.work_area)
        .unwrap_or(DockRect {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        });

    if panel_cfg.effective_standalone_mode() == PanelPlacementMode::EdgeSnap {
        let area = monitors
            .get(panel_cfg.monitor as usize)
            .map(|m| m.work_area)
            .unwrap_or(fallback_area);
        return screen(area, panel_cfg, panel_w, panel_h, fullscreen);
    }

    resolve_free_flow_across_monitors(monitors, panel_cfg, panel_w, panel_h, fullscreen)
}

/// Pure multi-monitor Free-Flow placement & disconnect recovery resolver:
/// 1. Unset (`free_x == -1 && free_y == -1 && monitor_id.is_empty()`): default visible spot on primary.
/// 2. Saved `monitor_id` is still connected: restores onto that exact monitor (with DPI/resolution
///    proportional adjustment if work area resized), strictly clamped inside its `work_area`.
/// 3. Saved `monitor_id` is no longer available (unplugged/restarted): recovers cleanly onto the
///    primary available monitor, strictly clamped inside its `work_area`.
/// 4. Legacy `(free_x, free_y)` without `monitor_id`: uses the active monitor containing the point;
///    if the point lies outside ALL connected monitors (obscure/stale coordinates), resets cleanly
///    onto the primary monitor's `work_area`.
pub fn resolve_free_flow_across_monitors(
    monitors: &[MonitorSnapshotInfo],
    panel_cfg: &PanelConfig,
    panel_w: i32,
    panel_h: i32,
    fullscreen: bool,
) -> PanelPlacement {
    let primary = monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first());
    let fallback_work = primary.map(|m| m.work_area).unwrap_or(DockRect {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 720,
    });

    let is_unset =
        panel_cfg.free_x == -1 && panel_cfg.free_y == -1 && panel_cfg.monitor_id.is_empty();
    if is_unset {
        return compute_free_flow_rect(fallback_work, -1, -1, panel_w, panel_h, fullscreen);
    }

    // Helper: compute proportional target inside `work` from saved monitor-relative coordinates.
    let project_rel = |work: DockRect| -> (i32, i32) {
        if panel_cfg.free_rel_x >= 0 && panel_cfg.free_rel_y >= 0 {
            let rx = if panel_cfg.monitor_work_w > 0 && panel_cfg.monitor_work_w != work.width() {
                ((panel_cfg.free_rel_x as i64 * work.width().max(1) as i64)
                    / panel_cfg.monitor_work_w as i64) as i32
            } else {
                panel_cfg.free_rel_x
            };
            let ry = if panel_cfg.monitor_work_h > 0 && panel_cfg.monitor_work_h != work.height() {
                ((panel_cfg.free_rel_y as i64 * work.height().max(1) as i64)
                    / panel_cfg.monitor_work_h as i64) as i32
            } else {
                panel_cfg.free_rel_y
            };
            (work.left + rx, work.top + ry)
        } else {
            (-1, -1)
        }
    };

    // Case 1: Match remembered persistent monitor ID.
    if !panel_cfg.monitor_id.is_empty() {
        if let Some(mon) = monitors
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(&panel_cfg.monitor_id))
        {
            let (tx, ty) = if panel_cfg.free_rel_x >= 0 && panel_cfg.free_rel_y >= 0 {
                project_rel(mon.work_area)
            } else {
                (panel_cfg.free_x, panel_cfg.free_y)
            };
            return compute_free_flow_rect(mon.work_area, tx, ty, panel_w, panel_h, fullscreen);
        }
        // Saved monitor is no longer connected! Restore cleanly on the primary available monitor.
        let (tx, ty) = project_rel(fallback_work);
        return compute_free_flow_rect(fallback_work, tx, ty, panel_w, panel_h, fullscreen);
    }

    // Case 2: Legacy saved `(free_x, free_y)` without `monitor_id` — only honor if inside an active monitor.
    if let Some(mon) = monitors.iter().find(|m| {
        panel_cfg.free_x >= m.work_area.left
            && panel_cfg.free_x < m.work_area.right
            && panel_cfg.free_y >= m.work_area.top
            && panel_cfg.free_y < m.work_area.bottom
    }) {
        return compute_free_flow_rect(
            mon.work_area,
            panel_cfg.free_x,
            panel_cfg.free_y,
            panel_w,
            panel_h,
            fullscreen,
        );
    }

    // Obscure / disconnected / out-of-desktop coordinates: restore visibly on primary monitor!
    compute_free_flow_rect(fallback_work, -1, -1, panel_w, panel_h, fullscreen)
}

/// Finds the active monitor containing `(x, y)` or nearest to it.
pub fn monitor_for_point(
    monitors: &[MonitorSnapshotInfo],
    x: i32,
    y: i32,
) -> Option<&MonitorSnapshotInfo> {
    if let Some(exact) = monitors.iter().find(|m| {
        x >= m.work_area.left
            && x < m.work_area.right
            && y >= m.work_area.top
            && y < m.work_area.bottom
    }) {
        return Some(exact);
    }
    monitors.iter().min_by_key(|m| {
        let cx = x.clamp(m.work_area.left, m.work_area.right);
        let cy = y.clamp(m.work_area.top, m.work_area.bottom);
        let dx = (x - cx) as i64;
        let dy = (y - cy) as i64;
        dx * dx + dy * dy
    })
}

/// Enumerates all active Windows monitors with persistent device IDs (`\\.\DISPLAYx`) and work areas.
/// Primary monitor is always sorted first at index `0`.
pub fn enumerate_monitors() -> Vec<MonitorSnapshotInfo> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::core::BOOL;

    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(m, &mut info.monitorInfo as *mut _) }.as_bool() {
            let list = unsafe { &mut *(l.0 as *mut Vec<MonitorSnapshotInfo>) };
            let nul = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let id = String::from_utf16_lossy(&info.szDevice[..nul]);
            let is_primary = (info.monitorInfo.dwFlags & 1) != 0;
            let work_area = rect_to_dock_rect(info.monitorInfo.rcWork);
            if work_area.is_valid() {
                list.push(MonitorSnapshotInfo {
                    id,
                    index: 0,
                    is_primary,
                    work_area,
                });
            }
        }
        true.into()
    }

    let mut list = Vec::<MonitorSnapshotInfo>::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    list.sort_by_key(|m| (!m.is_primary, m.work_area.left, m.work_area.top));
    for (idx, m) in list.iter_mut().enumerate() {
        m.index = idx as u32;
    }
    list
}

/// Computes a Free-Flow HUD rectangle strictly clamped inside `work_area` so it NEVER hovers over the taskbar.
pub fn compute_free_flow_rect(
    work: DockRect,
    free_x: i32,
    free_y: i32,
    panel_w: i32,
    panel_h: i32,
    fullscreen: bool,
) -> PanelPlacement {
    let w = panel_w.clamp(24, work.width().max(24));
    let h = panel_h.clamp(20, work.height().max(20));
    let max_x = (work.right - w).max(work.left);
    let max_y = (work.bottom - h).max(work.top);
    let left = if free_x == -1 && free_y == -1 {
        // Sensible first-time position near bottom-right of work area (clear of taskbar)
        (work.right - w - 24).clamp(work.left, max_x)
    } else {
        free_x.clamp(work.left, max_x)
    };
    let top = if free_x == -1 && free_y == -1 {
        (work.bottom - h - 24).clamp(work.top, max_y)
    } else {
        free_y.clamp(work.top, max_y)
    };
    PanelPlacement {
        visible: !fullscreen,
        rect: DockRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        },
        is_dock_active: false,
        reason: if fullscreen {
            PlacementReason::HiddenFullscreen
        } else {
            PlacementReason::FreeFlow
        },
    }
}

/// Returns the monitor work area (`rcWork`, excluding taskbar) nearest `(x, y)` or `fallback_monitor`.
pub fn work_area_for_point(x: i32, y: i32, fallback_monitor: u32) -> DockRect {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    if x == -1 && y == -1 {
        return work_area(fallback_monitor);
    }
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() && info.rcWork.right > info.rcWork.left {
            return rect_to_dock_rect(info.rcWork);
        }
    }
    work_area(fallback_monitor)
}

fn work_area(wanted: u32) -> DockRect {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::BOOL;
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(m, &mut info) }.as_bool() {
            let a = unsafe { &mut *(l.0 as *mut Vec<DockRect>) };
            let r = rect_to_dock_rect(info.rcWork);
            if info.dwFlags & 1 != 0 {
                a.insert(0, r)
            } else {
                a.push(r)
            }
        }
        true.into()
    }
    let mut v = Vec::<DockRect>::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut v as *mut _ as isize));
    }
    v.get(wanted as usize)
        .or(v.first())
        .copied()
        .unwrap_or(DockRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        })
}
fn screen(a: DockRect, c: &PanelConfig, w: i32, h: i32, fullscreen: bool) -> PanelPlacement {
    let w = w.clamp(1, a.width().max(1));
    let h = h.clamp(1, a.height().max(1));
    let axis = |start: i32, end: i32, size: i32| {
        let free = (end - start - size).max(0);
        let gap = c.left_gap.clamp(0, free);
        start
            + match c.alignment.as_str() {
                "center" => free / 2,
                "right" | "bottom" => free - gap,
                _ => gap,
            }
    };
    let left = match c.edge.as_str() {
        "left" => a.left,
        "right" => a.right - w,
        _ => axis(a.left, a.right, w),
    };
    let top = match c.edge.as_str() {
        "left" | "right" => axis(a.top, a.bottom, h),
        "top" => a.top,
        _ => a.bottom - h,
    };
    PanelPlacement {
        visible: !fullscreen,
        rect: DockRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        },
        is_dock_active: false,
        reason: if fullscreen {
            PlacementReason::HiddenFullscreen
        } else {
            PlacementReason::Screen
        },
    }
}

    #[cfg(test)]
    #[test]
    fn no_shell_uses_selected_edge_and_clamps() {
        let area = DockRect {
            left: -1200,
            top: 10,
            right: 0,
            bottom: 900,
        };
        let mut cfg = PanelConfig::default();
        cfg.alignment = "center".into();
        cfg.edge = "top".into();
        let p = screen(area, &cfg, 200, 42, false);
        assert!(p.visible);
        assert_eq!(p.rect.left, -700);
        assert_eq!(p.rect.top, 10);
        assert!(!screen(area, &cfg, 300, 100, true).visible);
        cfg.edge = "right".into();
        assert_eq!(screen(area, &cfg, 1500, 1100, false).rect, area);
    }

    #[cfg(test)]
    #[test]
    fn free_flow_clamps_strictly_inside_work_area_and_never_covers_taskbar() {
        // 1920x1080 screen with 48px bottom taskbar -> work_area bottom is 1032
        let work = DockRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        // Attempting to drag onto the taskbar (y = 1050) clamps cleanly above y = 1032 - 36 = 996
        let p = compute_free_flow_rect(work, 400, 1050, 220, 36, false);
        assert!(p.visible);
        assert_eq!(p.reason, PlacementReason::FreeFlow);
        assert_eq!(p.rect.left, 400);
        assert_eq!(p.rect.bottom, 1032);
        assert_eq!(p.rect.top, 996);

        // Attempting to drag past left/top edges clamps inside work area
        let p2 = compute_free_flow_rect(work, -80, -40, 220, 36, false);
        assert_eq!(p2.rect.left, 0);
        assert_eq!(p2.rect.top, 0);

        // First-time default (-1, -1) lands neatly in bottom-right above taskbar
        let p3 = compute_free_flow_rect(work, -1, -1, 220, 36, false);
        assert!(p3.rect.right <= work.right && p3.rect.bottom <= work.bottom);
    }

    #[cfg(test)]
    #[test]
    fn free_flow_remembers_monitor_recovers_when_disconnected_and_never_leaves_desktop() {
        let mon1 = MonitorSnapshotInfo {
            id: r"\\.\DISPLAY1".into(),
            index: 0,
            is_primary: true,
            work_area: DockRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1032,
            },
        };
        let mon2 = MonitorSnapshotInfo {
            id: r"\\.\DISPLAY2".into(),
            index: 1,
            is_primary: false,
            work_area: DockRect {
                left: 1920,
                top: 0,
                right: 4480,
                bottom: 1392,
            },
        };

        // 1. Saved on DISPLAY2 at (2400, 300) -> restores accurately on DISPLAY2
        let mut cfg = PanelConfig::default();
        cfg.set_standalone_enabled(true);
        cfg.monitor_id = r"\\.\DISPLAY2".into();
        cfg.free_x = 2400;
        cfg.free_y = 300;
        cfg.free_rel_x = 480;
        cfg.free_rel_y = 300;
        cfg.monitor_work_w = 2560;
        cfg.monitor_work_h = 1392;

        let p_two = resolve_free_flow_across_monitors(&[mon1.clone(), mon2], &cfg, 260, 44, false);
        assert!(p_two.visible);
        assert_eq!(p_two.rect.left, 2400);
        assert_eq!(p_two.rect.top, 300);

        // 2. DISPLAY2 is unplugged -> cleanly recovers onto DISPLAY1 inside its work area
        let p_one = resolve_free_flow_across_monitors(&[mon1.clone()], &cfg, 260, 44, false);
        assert!(p_one.visible);
        assert!(p_one.rect.left >= mon1.work_area.left);
        assert!(p_one.rect.top >= mon1.work_area.top);
        assert!(p_one.rect.right <= mon1.work_area.right);
        assert!(p_one.rect.bottom <= mon1.work_area.bottom);

        // 3. Stale obscure coordinates (-9999, 8888) without monitor_id -> resets visibly on DISPLAY1
        let mut obscure = PanelConfig::default();
        obscure.set_standalone_enabled(true);
        obscure.free_x = -9999;
        obscure.free_y = 8888;
        let p_obs = resolve_free_flow_across_monitors(&[mon1.clone()], &obscure, 260, 44, false);
        assert!(p_obs.visible);
        assert!(p_obs.rect.left >= mon1.work_area.left && p_obs.rect.right <= mon1.work_area.right);
        assert!(p_obs.rect.top >= mon1.work_area.top && p_obs.rect.bottom <= mon1.work_area.bottom);

        // 4. Toggling Standalone HUD OFF -> ON resets saved location and monitor affinity
        cfg.set_standalone_enabled(false);
        assert_eq!(cfg.free_x, -1);
        assert_eq!(cfg.free_y, -1);
        assert!(cfg.monitor_id.is_empty());
        cfg.set_standalone_enabled(true);
        assert_eq!(cfg.free_x, -1);
        assert!(cfg.monitor_id.is_empty());
    }

fn rect_to_dock_rect(r: RECT) -> DockRect {
    DockRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn find_window_w(class_name: &str) -> Option<HWND> {
    let w: Vec<u16> = class_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { FindWindowW(PCWSTR(w.as_ptr()), None).ok() }.filter(|h| !h.0.is_null())
}

fn find_child_w(parent: HWND, class_name: &str) -> Option<HWND> {
    let w: Vec<u16> = class_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { FindWindowExW(Some(parent), None, PCWSTR(w.as_ptr()), None).ok() }
        .filter(|h| !h.0.is_null())
}

fn window_rect_if_visible(hwnd: HWND) -> Option<DockRect> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            let rect = rect_to_dock_rect(r);
            if rect.is_valid() {
                return Some(rect);
            }
        }
    }
    None
}

fn read_hkcu_dword(subkey: &str, value: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let sub = subkey
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let val = value
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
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
        ok.then_some(data)
    }
}

fn enumerate_secondary_taskbars() -> Vec<HWND> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    use windows::core::BOOL;

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let mut cls = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut cls) };
        if len > 0 {
            let name = String::from_utf16_lossy(&cls[..len as usize]);
            if name == "Shell_SecondaryTrayWnd" {
                let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
                list.push(hwnd);
            }
        }
        true.into()
    }

    let mut list = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|hwnd| {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(*hwnd, &mut r);
        }
        (r.left, r.top)
    });
    list
}

fn fill_taskbar_children(out: &mut SystemTaskbarBounds, tb_hwnd: HWND) {
    unsafe {
        out.taskbar_hwnd = tb_hwnd.0 as isize;
        out.taskbar_visible = IsWindowVisible(tb_hwnd).as_bool();
        let mut r = RECT::default();
        if GetWindowRect(tb_hwnd, &mut r).is_ok() {
            out.taskbar = rect_to_dock_rect(r);
        }
        if out.taskbar.is_valid() && (out.taskbar.width() <= 2 || out.taskbar.height() <= 2) {
            out.taskbar_visible = false;
        }
        out.is_win11 = find_child_w(tb_hwnd, "Windows.UI.Composition.DesktopWindowContentBridge")
            .is_some();
        if let Some(start_hwnd) = find_child_w(tb_hwnd, "Start") {
            out.start_btn = window_rect_if_visible(start_hwnd);
        }
        if let Some(notify_hwnd) = find_child_w(tb_hwnd, "TrayNotifyWnd") {
            out.tray_notify = window_rect_if_visible(notify_hwnd);
        }
        let rebar = find_child_w(tb_hwnd, "ReBarWindow32")
            .or_else(|| find_child_w(tb_hwnd, "WorkerW"));
        if let Some(rebar_hwnd) = rebar {
            out.rebar_hwnd = rebar_hwnd.0 as isize;
            out.rebar = window_rect_if_visible(rebar_hwnd);
            let task_list = find_child_w(rebar_hwnd, "MSTaskSwWClass")
                .or_else(|| find_child_w(rebar_hwnd, "MSTaskListWClass"));
            if let Some(list_hwnd) = task_list {
                out.task_list_hwnd = list_hwnd.0 as isize;
                out.task_list = window_rect_if_visible(list_hwnd);
            }
        }
        out.parent_hwnd = if out.is_win11 {
            tb_hwnd.0 as isize
        } else if out.rebar_hwnd != 0 {
            out.rebar_hwnd
        } else {
            tb_hwnd.0 as isize
        };
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(tb_hwnd) as i32;
        out.dpi = if dpi > 0 { dpi } else { 96 };
        out.center_aligned = read_hkcu_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "TaskbarAl",
        )
        .unwrap_or(1)
            != 0;
        out.widgets_shown = read_hkcu_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "TaskbarDa",
        )
        .unwrap_or(0)
            != 0;
    }
}

/// Queries live Windows `Shell_TrayWnd`, `Start`, `TrayNotifyWnd`, and fullscreen state.
pub fn probe_system_taskbar(own_hwnds: &[isize]) -> SystemTaskbarBounds {
    probe_taskbar_host(own_hwnds, false, 0)
}

/// Probes the primary or a secondary Explorer taskbar for the embedded taskbar window.
pub fn probe_taskbar_host(
    own_hwnds: &[isize],
    secondary: bool,
    secondary_index: usize,
) -> SystemTaskbarBounds {
    let mut out = SystemTaskbarBounds::default();
    out.fullscreen_active = is_fullscreen_foreground(own_hwnds);
    out.is_secondary = secondary;

    let tb_hwnd = if secondary {
        enumerate_secondary_taskbars()
            .get(secondary_index)
            .copied()
            .or_else(|| find_window_w("Shell_SecondaryTrayWnd"))
    } else {
        find_window_w("Shell_TrayWnd")
    };
    let Some(tb_hwnd) = tb_hwnd else {
        return out;
    };
    fill_taskbar_children(&mut out, tb_hwnd);
    out.fullscreen_active = is_fullscreen_foreground(own_hwnds);
    out.is_secondary = secondary;
    out
}

pub fn is_fullscreen_foreground(own_hwnds: &[isize]) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            // Focus Assist and a missing Explorer shell are not fullscreen.
            if state == windows::Win32::UI::Shell::QUNS_RUNNING_D3D_FULL_SCREEN {
                return true;
            }
        }
        let fg = GetForegroundWindow();
        if fg.0.is_null() || own_hwnds.contains(&(fg.0 as isize)) {
            return false;
        }
        let mut cls = [0u16; 64];
        let len = GetClassNameW(fg, &mut cls);
        if len > 0 {
            let name = String::from_utf16_lossy(&cls[..len as usize]);
            if matches!(
                name.as_str(),
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW"
            ) {
                return false;
            }
        }
        let mut fg_rect = RECT::default();
        if GetWindowRect(fg, &mut fg_rect).is_err() {
            return false;
        }
        let screen_w = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
        );
        let screen_h = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
        );
        fg_rect.left <= 0
            && fg_rect.top <= 0
            && fg_rect.right >= screen_w
            && fg_rect.bottom >= screen_h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_dock(unified: bool, merged: bool, away: bool) -> DockState {
        DockState {
            version: 1,
            pid: 4242,
            running: true,
            edge: "bottom".to_string(),
            away,
            autohide: false,
            unified,
            merged,
            dpi_scale: 1.0,
            work_area: DockRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            left_island: Some(DockRect {
                left: 12,
                top: 1020,
                right: 260,
                bottom: 1068,
            }),
            middle_island: Some(DockRect {
                left: 600,
                top: 1020,
                right: 1320,
                bottom: 1068,
            }),
            right_island: Some(DockRect {
                left: 1520,
                top: 1020,
                right: 1908,
                bottom: 1068,
            }),
            monitors: vec![],
        }
    }

    #[test]
    fn dock_default_fallback_starts_after_left_island() {
        let dock = sample_dock(false, false, false);
        let cfg = PanelConfig::default();
        let res = resolve_panel_placement(
            Some(&dock),
            |pid| pid == 4242,
            &SystemTaskbarBounds::default(),
            &cfg,
            &TaskbarConfig::default(),
            160,
            36,
        );
        assert_eq!(
            res.rect.left,
            dock.left_island.unwrap().right + cfg.gap_from_island
        );
        assert!(res.visible && res.is_dock_active);
    }

    #[test]
    fn dock_anchor_left_of_right_island_with_clearance() {
        let dock = sample_dock(false, false, false);
        let cfg = PanelConfig {
            slot: 3,
            ..PanelConfig::default()
        };
        let res = resolve_panel_placement(
            Some(&dock),
            |pid| pid == 4242,
            &SystemTaskbarBounds::default(),
            &cfg,
            &TaskbarConfig::default(),
            160,
            36,
        );
        assert!(res.visible);
        assert!(res.is_dock_active);
        assert_eq!(res.reason, PlacementReason::DockIsland);
        // right_island.left (1520) - gap (8) = 1512
        assert_eq!(res.rect.right, 1512);
        assert_eq!(res.rect.left, 1352);
        assert!(!rects_overlap(res.rect, dock.middle_island.unwrap()));
        assert!(!rects_overlap(res.rect, dock.right_island.unwrap()));
    }

    #[test]
    fn dock_away_hides_panel_and_dead_pid_falls_back_to_taskbar() {
        let dock_away = sample_dock(false, false, true);
        let cfg = PanelConfig::default();
        let res_away = resolve_panel_placement(
            Some(&dock_away),
            |_| true,
            &SystemTaskbarBounds::default(),
            &cfg,
            &TaskbarConfig::default(),
            160,
            36,
        );
        assert!(!res_away.visible);
        assert_eq!(res_away.reason, PlacementReason::DockHiddenAway);

        let sys_tb = SystemTaskbarBounds {
            taskbar: DockRect {
                left: 0,
                top: 1032,
                right: 1920,
                bottom: 1080,
            },
            start_btn: Some(DockRect {
                left: 10,
                top: 1034,
                right: 54,
                bottom: 1078,
            }),
            tray_notify: Some(DockRect {
                left: 1680,
                top: 1032,
                right: 1920,
                bottom: 1080,
            }),
            taskbar_visible: true,
            fullscreen_active: false,
            ..Default::default()
        };
        let mut tb_cfg = TaskbarConfig::default();
        tb_cfg.tbar_wnd_on_left = true;
        let res_dead_pid = resolve_panel_placement(
            Some(&dock_away),
            |_| false, // dead PID
            &sys_tb,
            &cfg,
            &tb_cfg,
            180,
            40,
        );
        assert!(res_dead_pid.visible);
        assert!(!res_dead_pid.is_dock_active);
        assert_eq!(res_dead_pid.reason, PlacementReason::TaskbarLeft);
        assert_eq!(res_dead_pid.rect.left, 12);
    }

    #[test]
    fn dock_unified_and_narrow_fallback_avoids_overlapping_islands() {
        let mut dock = sample_dock(true, false, false);
        // Occupy the screen left edge too so it falls back to stacking above Dock
        dock.left_island = Some(DockRect {
            left: 12,
            top: 1020,
            right: 500,
            bottom: 1068,
        });
        let cfg = PanelConfig::default();
        let res = compute_dock_panel_rect(&dock, &cfg, 180, 36);
        assert!(res.visible);
        assert_eq!(res.reason, PlacementReason::DockAboveIslandFallback);
        assert_eq!(res.rect.bottom, 1014);
        assert!(!rects_overlap(res.rect, dock.left_island.unwrap()));
        assert!(!rects_overlap(res.rect, dock.middle_island.unwrap()));
        assert!(!rects_overlap(res.rect, dock.right_island.unwrap()));
    }

    #[test]
    fn taskbar_right_and_snap_positioning() {
        let sys_tb = SystemTaskbarBounds {
            taskbar: DockRect {
                left: 0,
                top: 1032,
                right: 1920,
                bottom: 1080,
            },
            start_btn: Some(DockRect {
                left: 8,
                top: 1034,
                right: 56,
                bottom: 1078,
            }),
            tray_notify: Some(DockRect {
                left: 1700,
                top: 1032,
                right: 1920,
                bottom: 1080,
            }),
            taskbar_visible: true,
            fullscreen_active: false,
            ..Default::default()
        };
        let cfg = PanelConfig::default();
        let mut tb_cfg = TaskbarConfig::default();
        tb_cfg.tbar_wnd_on_left = false;
        let res_r = compute_taskbar_panel_rect(&sys_tb, &cfg, &tb_cfg, 150, 38);
        assert!(res_r.visible);
        assert_eq!(res_r.reason, PlacementReason::TaskbarRight);
        assert_eq!(res_r.rect.right, 1698);
        assert_eq!(res_r.rect.left, 1548);

        tb_cfg.tbar_wnd_on_left = true;
        tb_cfg.tbar_wnd_snap = true;
        let res_snap = compute_taskbar_panel_rect(&sys_tb, &cfg, &tb_cfg, 150, 38);
        assert_eq!(res_snap.rect.left, 58);
    }

    fn win11_bounds() -> SystemTaskbarBounds {
        SystemTaskbarBounds {
            taskbar: DockRect {
                left: 0,
                top: 1032,
                right: 1920,
                bottom: 1080,
            },
            start_btn: Some(DockRect {
                left: 860,
                top: 1036,
                right: 908,
                bottom: 1076,
            }),
            tray_notify: Some(DockRect {
                left: 1680,
                top: 1032,
                right: 1920,
                bottom: 1080,
            }),
            taskbar_visible: true,
            fullscreen_active: false,
            is_win11: true,
            center_aligned: true,
            widgets_shown: false,
            dpi: 96,
            ..Default::default()
        }
    }

    #[test]
    fn taskbar_wnd_right_left_missing_anchors_widgets_secondary_and_hidden() {
        let mut cfg = TaskbarConfig::default();
        cfg.window_offset_left = 0;
        cfg.window_offset_top = 0;
        cfg.tbar_wnd_on_left = false;
        let bounds = win11_bounds();
        let right = compute_taskbar_wnd_placement(&bounds, &cfg, 150, 32);
        assert!(right.visible);
        assert_eq!(right.reason, PlacementReason::TaskbarRight);
        assert_eq!(right.rect.right, 1680 - 150 + 2 + 150);
        assert_eq!(right.rect.left, 1680 - 150 + 2);

        cfg.tbar_wnd_on_left = true;
        let left = compute_taskbar_wnd_placement(&bounds, &cfg, 150, 32);
        assert_eq!(left.reason, PlacementReason::TaskbarLeft);
        assert_eq!(left.rect.left, 2);

        cfg.tbar_wnd_snap = true;
        let snap = compute_taskbar_wnd_placement(&bounds, &cfg, 150, 32);
        assert_eq!(snap.rect.right, 860 - 2);

        let mut no_start = bounds;
        no_start.start_btn = None;
        cfg.tbar_wnd_snap = true;
        let fallback_left = compute_taskbar_wnd_placement(&no_start, &cfg, 150, 32);
        assert_eq!(fallback_left.rect.left, cfg.taskbar_left_space_win11);

        let mut no_notify = bounds;
        no_notify.tray_notify = None;
        cfg.tbar_wnd_on_left = false;
        cfg.tbar_wnd_snap = false;
        let fallback_right = compute_taskbar_wnd_placement(&no_notify, &cfg, 150, 32);
        assert_eq!(
            fallback_right.rect.left,
            1920 - cfg.taskbar_right_space_win11 - 150 + 2
        );

        let mut widgets = bounds;
        widgets.center_aligned = false;
        widgets.widgets_shown = true;
        cfg.avoid_overlap_with_widgets = true;
        cfg.tbar_wnd_on_left = false;
        let avoided = compute_taskbar_wnd_placement(&widgets, &cfg, 150, 32);
        assert_eq!(
            avoided.rect.left,
            1680 - 150 + 2 - cfg.taskbar_left_space_win11
        );

        let mut left_align = bounds;
        left_align.center_aligned = false;
        cfg.avoid_overlap_with_widgets = false;
        cfg.tbar_wnd_on_left = true;
        let forced_right = compute_taskbar_wnd_placement(&left_align, &cfg, 150, 32);
        assert_eq!(forced_right.reason, PlacementReason::TaskbarRight);

        let mut secondary = bounds;
        secondary.is_secondary = true;
        secondary.tray_notify = None;
        cfg.tbar_wnd_on_left = false;
        let sec = compute_taskbar_wnd_placement(&secondary, &cfg, 120, 32);
        assert_eq!(sec.rect.left, 1920 - 88 - 120 + 2);

        let mut hidden = bounds;
        hidden.taskbar_visible = false;
        let hid = compute_taskbar_wnd_placement(&hidden, &cfg, 150, 32);
        assert!(!hid.visible);
        assert_eq!(hid.reason, PlacementReason::NoHostFound);

        let mut fs = bounds;
        fs.fullscreen_active = true;
        let hidden_fs = compute_taskbar_wnd_placement(&fs, &cfg, 150, 32);
        assert!(!hidden_fs.visible);
        assert_eq!(hidden_fs.reason, PlacementReason::HiddenFullscreen);
    }

    #[test]
    fn classical_taskbar_wnd_uses_task_list_edges() {
        let bounds = SystemTaskbarBounds {
            taskbar: DockRect {
                left: 0,
                top: 1040,
                right: 1920,
                bottom: 1080,
            },
            taskbar_visible: true,
            is_win11: false,
            rebar: Some(DockRect {
                left: 60,
                top: 1040,
                right: 1600,
                bottom: 1080,
            }),
            task_list: Some(DockRect {
                left: 60,
                top: 1040,
                right: 1600,
                bottom: 1080,
            }),
            dpi: 96,
            ..Default::default()
        };
        let mut cfg = TaskbarConfig::default();
        cfg.window_offset_left = 0;
        cfg.window_offset_top = 0;
        cfg.tbar_wnd_on_left = false;
        let right = compute_taskbar_wnd_placement(&bounds, &cfg, 140, 28);
        assert!(right.classical);
        assert_eq!(right.rect.left, 1600 - 140 + 2);

        cfg.tbar_wnd_on_left = true;
        let left = compute_taskbar_wnd_placement(&bounds, &cfg, 140, 28);
        assert_eq!(left.rect.left, 60);
    }
}
