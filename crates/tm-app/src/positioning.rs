use tm_config::{DockAnchor, DockMonitorState, DockRect, DockState, PanelConfig, TaskbarConfig};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT, STILL_ACTIVE};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect, IsWindowVisible,
};
use windows::core::PCWSTR;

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
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PanelPlacement {
    pub visible: bool,
    pub rect: DockRect,
    pub is_dock_active: bool,
    pub reason: PlacementReason,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemTaskbarBounds {
    pub taskbar: DockRect,
    pub start_btn: Option<DockRect>,
    pub tray_notify: Option<DockRect>,
    pub taskbar_visible: bool,
    pub fullscreen_active: bool,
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

pub fn resolve_panel_placement<F: Fn(u32) -> bool>(
    dock: Option<&DockState>,
    pid_checker: F,
    sys_taskbar: &SystemTaskbarBounds,
    panel_cfg: &PanelConfig,
    taskbar_cfg: &TaskbarConfig,
    panel_w: i32,
    panel_h: i32,
) -> PanelPlacement {
    if let Some(ds) = dock
        && is_dock_state_active(ds, pid_checker)
    {
        return compute_dock_panel_rect(ds, panel_cfg, panel_w, panel_h);
    }
    compute_taskbar_panel_rect(sys_taskbar, panel_cfg, taskbar_cfg, panel_w, panel_h)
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
    let w: Vec<u16> = class_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowW(PCWSTR(w.as_ptr()), None).ok() }.filter(|h| !h.0.is_null())
}

fn find_child_w(parent: HWND, class_name: &str) -> Option<HWND> {
    let w: Vec<u16> = class_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowExW(Some(parent), None, PCWSTR(w.as_ptr()), None).ok() }
        .filter(|h| !h.0.is_null())
}

/// Queries live Windows `Shell_TrayWnd`, `Start`, `TrayNotifyWnd`, and fullscreen state.
pub fn probe_system_taskbar(own_hwnds: &[isize]) -> SystemTaskbarBounds {
    let mut out = SystemTaskbarBounds::default();
    out.fullscreen_active = is_fullscreen_foreground(own_hwnds);

    let Some(tb_hwnd) = find_window_w("Shell_TrayWnd") else {
        return out;
    };
    unsafe {
        out.taskbar_visible = IsWindowVisible(tb_hwnd).as_bool();
        let mut r = RECT::default();
        if GetWindowRect(tb_hwnd, &mut r).is_ok() {
            out.taskbar = rect_to_dock_rect(r);
        }
        if let Some(start_hwnd) = find_child_w(tb_hwnd, "Start") {
            let mut sr = RECT::default();
            if IsWindowVisible(start_hwnd).as_bool() && GetWindowRect(start_hwnd, &mut sr).is_ok() {
                out.start_btn = Some(rect_to_dock_rect(sr));
            }
        }
        if let Some(notify_hwnd) = find_child_w(tb_hwnd, "TrayNotifyWnd") {
            let mut nr = RECT::default();
            if IsWindowVisible(notify_hwnd).as_bool() && GetWindowRect(notify_hwnd, &mut nr).is_ok()
            {
                out.tray_notify = Some(rect_to_dock_rect(nr));
            }
        }
    }
    out
}

pub fn is_fullscreen_foreground(own_hwnds: &[isize]) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            // Anything other than QUNS_ACCEPTS_NOTIFICATIONS indicates busy/D3D fullscreen/presentation mode.
            if state != QUNS_ACCEPTS_NOTIFICATIONS {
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
    fn dock_anchor_left_of_right_island_with_clearance() {
        let dock = sample_dock(false, false, false);
        let cfg = PanelConfig::default(); // Auto -> LeftOfRightIsland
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
        };
        let res_dead_pid = resolve_panel_placement(
            Some(&dock_away),
            |_| false, // dead PID
            &sys_tb,
            &cfg,
            &TaskbarConfig::default(),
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
}
