#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    let code = tm_app::runtime::run();
    #[cfg(target_os = "linux")]
    let code = tm_app::linux::run();
    if code != 0 {
        std::process::exit(code);
    }
}
