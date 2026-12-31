//! Xfce 4 external plugin. GTK widgets stay in the wrapper, all collection stays in the app.
#![cfg(target_os = "linux")]
#![allow(unsafe_op_in_unsafe_fn)]
use std::{
    ffi::c_char,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tm_app::linux::{gtk::*, query, runtime};
use tm_engine::Frame;
#[link(
    name = "libxfce4panel-2.0.so.4",
    kind = "dylib",
    modifiers = "+verbatim"
)]
unsafe extern "C" {
    fn xfce_panel_plugin_get_type() -> usize;
    fn xfce_panel_plugin_add_action_widget(plugin: Widget, w: Widget);
}
#[link(name = "libgobject-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_object_new(ty: usize, first: *const c_char, ...) -> Widget;
}
struct Panel {
    view: Display,
    frame: Arc<Mutex<Option<Frame>>>,
    command: mpsc::Sender<()>,
    source: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}
unsafe extern "C" fn tick(data: Widget) -> i32 {
    let panel = &mut *data.cast::<Panel>();
    if let Some(f) = panel.frame.lock().unwrap().take() {
        panel.view.render(&f);
    }
    1
}
unsafe extern "C" fn clicked(_: Widget, data: Widget) {
    let _ = (*data.cast::<Panel>()).command.send(());
}
unsafe extern "C" fn destroy(_: Widget, data: Widget) {
    let mut p = Box::from_raw(data.cast::<Panel>());
    g_source_remove(p.source);
    drop(p.command);
    if let Some(t) = p.thread.take() {
        let _ = t.join();
    }
}
/// # Safety
/// Called only by Xfce's module loader with a valid screen, strings and arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xfce_panel_module_construct(
    name: *const c_char,
    id: i32,
    display_name: *const c_char,
    comment: *const c_char,
    args: *mut *mut c_char,
    screen: Widget,
) -> Widget {
    if name.is_null() || screen.is_null() || id < 0 {
        return null_mut();
    }
    let plugin = g_object_new(
        xfce_panel_plugin_get_type(),
        c"name".as_ptr(),
        name,
        c"unique-id".as_ptr(),
        id,
        c"display-name".as_ptr(),
        display_name,
        c"comment".as_ptr(),
        comment,
        c"arguments".as_ptr(),
        args,
        null::<c_char>(),
    );
    if plugin.is_null() {
        return plugin;
    }
    let view = Display::new();
    gtk_container_add(plugin, view.button);
    xfce_panel_plugin_add_action_widget(plugin, view.button);
    let frame = Arc::new(Mutex::new(None));
    let output = frame.clone();
    let (command, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let socket = runtime(&tm_config::default_config_dir()).join("display.sock");
        let mut start = None;
        let mut child: Option<std::process::Child> = None;
        loop {
            if let Some(proc) = child.as_mut()
                && matches!(proc.try_wait(), Ok(Some(_)))
            {
                child = None;
            }
            if let Some(f) = query(&socket, "panel")
                .and_then(|s| serde_json::from_str::<Frame>(&s).ok())
                .filter(|f| f.v == 1)
            {
                *output.lock().unwrap() = Some(f);
            } else if child.is_none()
                && start.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(12))
            {
                start = Some(Instant::now());
                child = std::process::Command::new("traffic-monitor")
                    .arg("--panel-service")
                    .spawn()
                    .ok();
            }
            match rx.recv_timeout(Duration::from_millis(850)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(()) => {
                    let _ = query(&socket, "settings");
                }
                _ => {}
            }
        }
    });
    let p = Box::into_raw(Box::new(Panel {
        view,
        frame,
        command,
        source: 0,
        thread: Some(thread),
    }));
    (*p).source = g_timeout_add(400, tick, p.cast());
    g_signal_connect_data(
        (*p).view.button,
        c"clicked".as_ptr(),
        clicked as *const (),
        p.cast(),
        null_mut(),
        0,
    );
    g_signal_connect_data(
        plugin,
        c"destroy".as_ptr(),
        destroy as *const (),
        p.cast(),
        null_mut(),
        0,
    );
    gtk_widget_show_all((*p).view.button);
    plugin
}
