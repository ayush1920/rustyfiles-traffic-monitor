use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("unsupported plugin architecture on this host (x64 DLLs require x86_64 Windows)")]
    UnsupportedArchitecture,
    #[error("failed to load plugin DLL '{path}': {source}")]
    LoadLibraryFailed {
        path: PathBuf,
        #[source]
        source: windows::core::Error,
    },
    #[error("plugin DLL '{path}' does not export TMPluginGetInstance")]
    MissingEntrypoint { path: PathBuf },
    #[error("TMPluginGetInstance returned null for '{path}'")]
    NullPluginInstance { path: PathBuf },
    #[error("unsupported plugin API version {version} for '{path}'")]
    UnsupportedApiVersion { path: PathBuf, version: i32 },
    #[error("GDI rendering failed: {0}")]
    GdiFailure(&'static str),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
