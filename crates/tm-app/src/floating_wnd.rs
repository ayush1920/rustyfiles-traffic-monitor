//! Compatibility re-export after unifying the legacy Floating Window into the Standalone HUD
//! (`panel_wnd.rs`) and extracting custom TrafficMonitor skin support into `skin_render.rs`.

pub use crate::skin_render::{SkinPluginHit as FloatingPluginHit, list_available_skins};
