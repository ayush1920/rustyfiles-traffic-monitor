pub mod app_config;
pub mod dock_state;
pub mod ini_interop;
pub mod look;
pub mod watcher;

pub use app_config::{
    AppConfig, ConfigError, ConnectionConfig, DockAnchor, GeneralConfig, HistoryConfig,
    MainWndConfig, PanelConfig, PluginsConfig, TaskbarConfig, default_config_dir,
    detect_legacy_ini_candidates, resolve_config_dir,
};
pub use dock_state::{DockMonitorState, DockRect, DockState, resolve_dock_state_path};
pub use ini_interop::{
    IniFile, decode_ini_bytes, import_traffic_monitor_ini, import_traffic_monitor_ini_str,
    sync_plugin_display_str_ini,
};
pub use look::{GlassLook, LookColors, LookConfig, LookMaterial, parse_hex_rgba, resolve_look_path};
pub use watcher::{ConfigFileWatcher, FileWatchEvent};
