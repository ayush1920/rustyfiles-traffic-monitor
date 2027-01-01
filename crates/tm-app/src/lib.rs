#![allow(unsafe_op_in_unsafe_fn)]

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod backdrop;
pub mod cli;
#[cfg(windows)]
pub mod dcomp;
#[cfg(windows)]
pub mod events;
#[cfg(windows)]
pub mod floating_wnd;
#[cfg(windows)]
pub mod fluent_ui;
#[cfg(windows)]
pub mod gdi_util;
#[cfg(windows)]
pub mod ipc;
#[cfg(windows)]
pub mod menu;
#[cfg(windows)]
pub mod panel_layout;
#[cfg(windows)]
pub mod panel_wnd;
#[cfg(windows)]
pub mod positioning;
#[cfg(windows)]
pub mod runtime;
#[cfg(windows)]
pub mod taskbar_wnd;
#[cfg(windows)]
pub mod settings;
#[cfg(windows)]
pub mod skin_render;
#[cfg(windows)]
pub mod tooltip_wnd;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod ui_dialogs;
#[cfg(windows)]
pub mod ui_dialogs_sub;
#[cfg(windows)]
pub mod ui_theme;

#[cfg(windows)]
mod bridge;
#[cfg(target_os = "linux")]
pub mod linux;
