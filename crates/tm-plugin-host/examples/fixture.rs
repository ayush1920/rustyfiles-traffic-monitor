//! Local integration-test DLL with no network, credentials or account access.
#![cfg(windows)]
#[allow(dead_code, unused_imports)]
#[path = "../tests/plugin_host_tests.rs"]
mod fixture;

#[unsafe(no_mangle)]
pub extern "C" fn TMPluginGetInstance() -> *mut tm_plugin_host::ITMPluginRaw {
    fixture::fixture_plugin()
}
