#![cfg(windows)]
//! Milestone 3: `ITMPlugin` / `IPluginItem` / `ITrafficMonitor` / `IPluginDrawer` C++ ABI host
//! and dual-pass GDI/GDI+ DIB renderer.

pub mod abi;
pub mod drawer;
pub mod error;
pub mod host;
pub mod manager;
pub mod renderer;
pub mod wide;

pub use abi::{
    DpiType, DrawerAlignment, DrawerStretchMode, ExtendedInfoIndex, IPluginDrawerRaw,
    IPluginDrawerVTable, IPluginItemRaw, IPluginItemVTable, ITMPluginRaw, ITMPluginVTable,
    ITrafficMonitorRaw, ITrafficMonitorVTable, KeyboardEventFlag, MonitorInfoRaw, MonitorItem,
    MouseEventFlag, MouseEventType, OptionReturn, PluginInfoIndex, TMPluginGetInstanceFn,
};
pub use drawer::{PluginDrawerComObject, image_draw_area_convert};
pub use error::PluginError;
pub use host::{
    NotifyCallback, PluginHostConfig, PluginHostShared, StringResCallback, TrafficMonitorComObject,
    format_plugins_dir_with_trailing_sep, normalize_plugins_dir,
};
pub use manager::{
    ExtendedInfoSettings, LoadedPlugin, PluginCommandInfo, PluginItemRef, PluginManager,
    PluginMetadata, PluginState,
};
pub use renderer::{
    RenderedBitmap, measure_item_width, recover_dual_pass_bgra, render_custom_item, scale_dpi,
};
pub use wide::{MAX_PLUGIN_WIDE_LEN, read_wide_ptr, to_wide_null, write_wide_scratch};
