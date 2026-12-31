//! DeskKeep-aligned DWM & WCA backdrop state tracker for the Standalone HUD window.
//!
//! Avoids redundant `DwmSetWindowAttribute` / `SetWindowCompositionAttribute` calls on
//! every 1-second metrics tick or smooth `Tint Opacity` slider drag — only re-applies
//! native Windows 11 backdrop attributes when `(dark, material, acrylic_blur, corner_radius)`
//! or window visibility / DWM composition state changes.

use crate::ui_theme::apply_window_appearance_with_corners;
use std::sync::atomic::{AtomicBool, Ordering};
use tm_config::{AcrylicBlur, AppearanceConfig, WindowMaterial};
use windows::Win32::Foundation::HWND;

static BACKDROP_NEEDS_REFRESH: AtomicBool = AtomicBool::new(false);

/// Marks the Standalone HUD backdrop dirty after `WM_DWMCOMPOSITIONCHANGED`,
/// `WM_THEMECHANGED`, or `WM_SETTINGCHANGE`.
pub fn mark_backdrop_needs_refresh() {
    BACKDROP_NEEDS_REFRESH.store(true, Ordering::Release);
}

#[derive(Debug)]
pub struct PanelBackdropState {
    last_dark: bool,
    last_material: WindowMaterial,
    last_blur: AcrylicBlur,
    last_radius: i32,
    needs_refresh: bool,
}

impl Default for PanelBackdropState {
    fn default() -> Self {
        Self {
            last_dark: true,
            last_material: WindowMaterial::Acrylic,
            last_blur: AcrylicBlur::Light,
            last_radius: -1,
            needs_refresh: true,
        }
    }
}

impl PanelBackdropState {
    pub fn force_refresh(&mut self) {
        self.needs_refresh = true;
    }

    /// Synchronizes Windows 11 DWM Mica / Acrylic (Off, Light, Full) / Plain Solid and
    /// corner preference on `hwnd` whenever appearance attributes or visibility change.
    ///
    /// Returns `true` if DWM/WCA attributes were re-applied.
    pub fn sync(
        &mut self,
        hwnd: HWND,
        dark: bool,
        appearance: &AppearanceConfig,
        corner_radius: i32,
        was_hidden: bool,
    ) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        if BACKDROP_NEEDS_REFRESH.swap(false, Ordering::AcqRel) {
            self.needs_refresh = true;
        }
        let radius = corner_radius.clamp(0, 24);
        let changed = self.needs_refresh
            || was_hidden
            || dark != self.last_dark
            || appearance.material != self.last_material
            || appearance.acrylic_blur != self.last_blur
            || radius != self.last_radius;
        if !changed {
            return false;
        }
        apply_window_appearance_with_corners(hwnd, dark, appearance, Some(radius));
        self.last_dark = dark;
        self.last_material = appearance.material;
        self.last_blur = appearance.acrylic_blur;
        self.last_radius = radius;
        self.needs_refresh = false;
        true
    }
}
