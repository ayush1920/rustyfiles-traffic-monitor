mod providers;
pub use providers::{
    BucketPeriod, BucketSpec, CredentialMode, Options, PLATFORMS, PROVIDER_CAPABILITIES,
    ProviderAuthSpec, ProviderCapability, ProviderFeatures, Providers, Source, provider_capabilities,
    provider_capability,
};
pub mod app_config;
pub mod dock_state;
pub mod ini_interop;
pub mod look;
pub mod watcher;

pub use app_config::{
    AcrylicBlur, AppConfig, AppearanceConfig, ConfigError, ConnectionConfig, DockAnchor,
    GeneralConfig, HistoryConfig, MainWndConfig, PanelConfig, PanelPlacementMode, PluginsConfig,
    SensorBackend, TaskbarConfig, ThemeMode, WindowLayer, WindowMaterial, default_config_dir,
    detect_legacy_ini_candidates, resolve_config_dir,
};
pub use dock_state::{DockMonitorState, DockRect, DockState, resolve_dock_state_path};
pub use ini_interop::{
    IniFile, decode_ini_bytes, import_traffic_monitor_ini, import_traffic_monitor_ini_str,
    sync_plugin_display_str_ini,
};
pub use look::{
    GlassLook, LookColors, LookConfig, LookMaterial, parse_hex_rgba, resolve_look_path,
};
pub use watcher::{ConfigFileWatcher, FileWatchEvent};
