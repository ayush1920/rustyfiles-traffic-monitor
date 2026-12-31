//! Typed, portable display projection shared by standalone and host frontends.
mod display;
pub mod icons;
pub use display::*;
pub mod plugins;
pub mod providers;
pub use providers::{ProviderCredentialInfo, inspect_credentials};
pub mod worker;
pub use worker::{ProviderLiveStatus, Worker};
