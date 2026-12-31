#![cfg(windows)]
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tm_core::{ColorRef, MonitorSnapshot};
use tm_plugin_host::{
    DpiType, ExtendedInfoIndex, ExtendedInfoSettings, IPluginDrawerRaw, IPluginItemRaw,
    IPluginItemVTable, ITMPluginRaw, ITMPluginVTable, ITrafficMonitorRaw, KeyboardEventFlag,
    MAX_PLUGIN_WIDE_LEN, MonitorInfoRaw, MonitorItem, MouseEventFlag, MouseEventType, OptionReturn,
    PluginHostConfig, PluginManager, PluginState, read_wide_ptr, recover_dual_pass_bgra,
    to_wide_null,
};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FF_DONTCARE, FW_NORMAL, HDC,
    HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
};

#[test]
fn abi_layout_and_offsets_match_msvc_x64() {
    assert_eq!(std::mem::size_of::<MonitorInfoRaw>(), 56);
    assert_eq!(std::mem::align_of::<MonitorInfoRaw>(), 8);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, up_speed), 0);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, down_speed), 8);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, cpu_usage), 16);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, memory_usage), 20);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, gpu_usage), 24);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, hdd_usage), 28);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, cpu_temperature), 32);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, gpu_temperature), 36);
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, hdd_temperature), 40);
    assert_eq!(
        std::mem::offset_of!(MonitorInfoRaw, main_board_temperature),
        44
    );
    assert_eq!(std::mem::offset_of!(MonitorInfoRaw, cpu_freq), 48);

    let ptr_sz = std::mem::size_of::<usize>();
    assert_eq!(
        std::mem::size_of::<tm_plugin_host::IPluginItemVTable>(),
        16 * ptr_sz
    );
    assert_eq!(
        std::mem::size_of::<tm_plugin_host::ITMPluginVTable>(),
        15 * ptr_sz
    );
    assert_eq!(
        std::mem::size_of::<tm_plugin_host::ITrafficMonitorVTable>(),
        12 * ptr_sz
    );
    assert_eq!(
        std::mem::size_of::<tm_plugin_host::IPluginDrawerVTable>(),
        10 * ptr_sz
    );

    let snap = MonitorSnapshot {
        up_speed_bps: 1234,
        down_speed_bps: 5678,
        cpu_usage: 42,
        memory_usage: 65,
        gpu_usage: 12,
        hdd_usage: 5,
        cpu_temperature: 61.9,
        gpu_temperature: -1.0,
        hdd_temperature: 38.2,
        main_board_temperature: 0.0,
        cpu_freq_ghz: 3.89,
        ..Default::default()
    };
    let raw = MonitorInfoRaw::from(&snap);
    assert_eq!(raw.up_speed, 1234);
    assert_eq!(raw.down_speed, 5678);
    assert_eq!(raw.cpu_temperature, 61);
    assert_eq!(raw.gpu_temperature, -1);
    assert_eq!(raw.main_board_temperature, -1);
    // Exact truncation matching TrafficMonitorDlg.cpp
    assert_eq!(raw.cpu_freq, 3);
}

#[test]
fn dual_pass_alpha_recovery_handles_gdi_and_gdiplus_and_clamps_halos() {
    // Pixel 0: untouched background (black=0,0,0,0; white=255,255,255,0) -> alpha 0
    // Pixel 1: GDI+ premultiplied pixel with alpha=100, and bogus overflowed R=150 -> clamped to 100
    // Pixel 2: Legacy GDI opaque white text (black=255,255,255,0; white=255,255,255,0) -> alpha 255
    // Pixel 3: Legacy GDI anti-aliased ClearType pixel with R_blk=200 > recovered alpha=128 -> clamped to 128
    let black = vec![
        0, 0, 0, 0, // p0
        80, 90, 150, 100, // p1 (a_blk > 0)
        255, 255, 255, 0, // p2
        60, 60, 200, 0, // p3
    ];
    let white = vec![
        255, 255, 255, 0, // p0
        255, 255, 255, 0, // p1 (ignored when a_blk > 0)
        255, 255, 255, 0, // p2
        187, 187, 255, 0, // p3: diff=(55+127+127)/3=103 => alpha=152, r_blk=200 clamped to 152
    ];

    let mut out = Vec::new();
    recover_dual_pass_bgra(&black, &white, &mut out);
    assert_eq!(out.len(), 16);

    // Pixel 0: transparent
    assert_eq!(&out[0..4], &[0, 0, 0, 0]);
    // Pixel 1: GDI+ preserved alpha=100, R clamped from 150 -> 100
    assert_eq!(&out[4..8], &[80, 90, 100, 100]);
    // Pixel 2: opaque white GDI
    assert_eq!(&out[8..12], &[255, 255, 255, 255]);
    // Pixel 3: ClearType R=200 clamped to alpha=152
    assert_eq!(out[15], 152);
    assert!(out[12] <= out[15] && out[13] <= out[15] && out[14] <= out[15]);
}

#[test]
fn wide_string_read_is_bounded_and_null_safe() {
    assert_eq!(unsafe { read_wide_ptr(std::ptr::null()) }, "");
    let long_buf = vec![b'A' as u16; MAX_PLUGIN_WIDE_LEN + 512];
    let s = unsafe { read_wide_ptr(long_buf.as_ptr()) };
    assert_eq!(s.len(), MAX_PLUGIN_WIDE_LEN);
}

// ============================================================================
// Mock C++ Plugin & Items (exercising ITMPlugin, IPluginItem, ITrafficMonitor, IPluginDrawer)
// ============================================================================

#[repr(C)]
struct MockItem {
    vptr: *const IPluginItemVTable,
    id_w: Vec<u16>,
    name_w: Vec<u16>,
    lbl_w: Vec<u16>,
    val_w: Vec<u16>,
    sample_w: Vec<u16>,
    use_drawer: bool,
    width_ex_override: i32,
    double_line_exclusive: i32,
    draw_graph: i32,
    graph_val: f32,
    mouse_calls: AtomicI32,
    key_calls: AtomicI32,
}

#[repr(C)]
struct MockPlugin {
    vptr: *const ITMPluginVTable,
    api_version: i32,
    item_gdi: Box<MockItem>,
    item_drawer: Box<MockItem>,
    plugins_dir_existed_at_init: AtomicBool,
    init_config_dir: Mutex<String>,
    today_up_value: Mutex<f64>,
    today_up_str: Mutex<String>,
    extended_infos: Mutex<Vec<(i32, String)>>,
    last_monitor_info: Mutex<Option<MonitorInfoRaw>>,
    data_required_count: AtomicUsize,
    cmd_checked: AtomicBool,
    tooltip_w: Vec<u16>,
    info_name_w: Vec<u16>,
    info_desc_w: Vec<u16>,
    info_ver_w: Vec<u16>,
    cmd0_w: Vec<u16>,
    cmd1_w: Vec<u16>,
}

unsafe extern "C" fn mock_item_name(this: *const IPluginItemRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockItem>())).name_w.as_ptr() }
}
unsafe extern "C" fn mock_item_id(this: *const IPluginItemRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockItem>())).id_w.as_ptr() }
}
unsafe extern "C" fn mock_item_lbl(this: *const IPluginItemRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockItem>())).lbl_w.as_ptr() }
}
unsafe extern "C" fn mock_item_val(this: *const IPluginItemRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockItem>())).val_w.as_ptr() }
}
unsafe extern "C" fn mock_item_sample(this: *const IPluginItemRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockItem>())).sample_w.as_ptr() }
}
unsafe extern "C" fn mock_item_is_custom(_this: *const IPluginItemRaw) -> u8 {
    1
}
unsafe extern "C" fn mock_item_width(_this: *const IPluginItemRaw) -> i32 {
    80
}
unsafe extern "C" fn mock_item_draw(
    _this: *mut IPluginItemRaw,
    hdc: *mut c_void,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _dark_mode: u8,
) {
    // Classic GDI DrawTextW (leaves alpha byte == 0 on DIB!)
    let dc = HDC(hdc);
    let mut text = to_wide_null("GDI 42%");
    let text_len = text.len() - 1;
    let mut rc = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    unsafe {
        let _ = DrawTextW(
            dc,
            &mut text[..text_len],
            &mut rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}
unsafe extern "C" fn mock_item_width_ex(this: *const IPluginItemRaw, _hdc: *mut c_void) -> i32 {
    unsafe { (&*(this.cast::<MockItem>())).width_ex_override }
}
unsafe extern "C" fn mock_item_mouse(
    this: *mut IPluginItemRaw,
    _event_type: i32,
    _x: i32,
    _y: i32,
    _hwnd: *mut c_void,
    _flag: i32,
) -> i32 {
    unsafe {
        (&*(this.cast::<MockItem>()))
            .mouse_calls
            .fetch_add(1, Ordering::Relaxed);
    }
    1
}
unsafe extern "C" fn mock_item_key(
    this: *mut IPluginItemRaw,
    _key: i32,
    _ctrl: u8,
    _shift: u8,
    _alt: u8,
    _hwnd: *mut c_void,
    _flag: i32,
) -> i32 {
    unsafe {
        (&*(this.cast::<MockItem>()))
            .key_calls
            .fetch_add(1, Ordering::Relaxed);
    }
    1
}
unsafe extern "C" fn mock_item_info(
    _this: *mut IPluginItemRaw,
    info_type: i32,
    _p1: *mut c_void,
    _p2: *mut c_void,
) -> *mut c_void {
    info_type as isize as *mut c_void
}
unsafe extern "C" fn mock_item_is_graph(this: *const IPluginItemRaw) -> i32 {
    unsafe { (&*(this.cast::<MockItem>())).draw_graph }
}
unsafe extern "C" fn mock_item_graph_val(this: *const IPluginItemRaw) -> f32 {
    unsafe { (&*(this.cast::<MockItem>())).graph_val }
}
unsafe extern "C" fn mock_item_draw_ex(
    this: *mut IPluginItemRaw,
    drawer: *mut IPluginDrawerRaw,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _dark_mode: u8,
) -> u8 {
    let item = unsafe { &*(this.cast::<MockItem>()) };
    if !item.use_drawer || drawer.is_null() {
        return 0;
    }
    unsafe {
        let vtbl = &*(*drawer).vptr;
        assert_eq!((vtbl.get_api_version)(drawer), 1);
        assert!(!(vtbl.get_hdc)(drawer).is_null());
        (vtbl.set_draw_rect)(drawer, x, y, w, h);
        (vtbl.fill_rect)(drawer, x, y, w, h, 0x0020_3040, 128);
        (vtbl.draw_rect_outline)(drawer, x, y, w, h, 0x00FF_FFFF, 1, 0, 255, 4);
        (vtbl.draw_line)(drawer, x, y + h - 1, x + w, y + h - 1, 0x0000_FF00, 1, 0, 255);
        let text = to_wide_null("Drawer");
        let mut tw = 0;
        let mut th = 0;
        (vtbl.get_text_extent)(drawer, text.as_ptr(), &mut tw, &mut th);
        assert!(tw > 0 && th > 0);
        (vtbl.draw_window_text)(drawer, x, y, w, h, text.as_ptr(), 0x00FF_FFFF, 2, 0, 255);
    }
    1
}
unsafe extern "C" fn mock_item_double_line(this: *const IPluginItemRaw) -> i32 {
    unsafe { (&*(this.cast::<MockItem>())).double_line_exclusive }
}

static MOCK_ITEM_VTBL: IPluginItemVTable = IPluginItemVTable {
    get_item_name: mock_item_name,
    get_item_id: mock_item_id,
    get_item_lable_text: mock_item_lbl,
    get_item_value_text: mock_item_val,
    get_item_value_sample_text: mock_item_sample,
    is_custom_draw: mock_item_is_custom,
    get_item_width: mock_item_width,
    draw_item: mock_item_draw,
    get_item_width_ex: mock_item_width_ex,
    on_mouse_event: mock_item_mouse,
    on_keyboard_event: mock_item_key,
    on_item_info: mock_item_info,
    is_draw_resource_usage_graph: mock_item_is_graph,
    get_resource_usage_graph_value: mock_item_graph_val,
    draw_item_ex: mock_item_draw_ex,
    is_double_line_exclusive: mock_item_double_line,
};

unsafe extern "C" fn mock_plugin_api_version(this: *const ITMPluginRaw) -> i32 {
    unsafe { (&*(this.cast::<MockPlugin>())).api_version }
}
unsafe extern "C" fn mock_plugin_get_item(
    this: *mut ITMPluginRaw,
    index: i32,
) -> *mut IPluginItemRaw {
    let p = unsafe { &mut *(this.cast::<MockPlugin>()) };
    match index {
        0 => (&mut *p.item_gdi as *mut MockItem).cast::<IPluginItemRaw>(),
        1 => (&mut *p.item_drawer as *mut MockItem).cast::<IPluginItemRaw>(),
        _ => std::ptr::null_mut(),
    }
}
unsafe extern "C" fn mock_plugin_data_required(this: *mut ITMPluginRaw) {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    p.data_required_count.fetch_add(1, Ordering::Relaxed);
}
unsafe extern "C" fn mock_plugin_show_options(_this: *mut ITMPluginRaw, h_parent: *mut c_void) -> i32 {
    if h_parent.is_null() {
        OptionReturn::OptionUnchanged as i32
    } else {
        OptionReturn::OptionChanged as i32
    }
}
unsafe extern "C" fn mock_plugin_get_info(this: *mut ITMPluginRaw, index: i32) -> *const u16 {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    match index {
        0 => p.info_name_w.as_ptr(),
        1 => p.info_desc_w.as_ptr(),
        4 => p.info_ver_w.as_ptr(),
        _ => std::ptr::null(),
    }
}
unsafe extern "C" fn mock_plugin_on_monitor_info(
    this: *mut ITMPluginRaw,
    info: *const MonitorInfoRaw,
) {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    if !info.is_null() {
        *p.last_monitor_info.lock().unwrap() = Some(unsafe { *info });
    }
}
unsafe extern "C" fn mock_plugin_tooltip(this: *mut ITMPluginRaw) -> *const u16 {
    unsafe { (&*(this.cast::<MockPlugin>())).tooltip_w.as_ptr() }
}
unsafe extern "C" fn mock_plugin_extended_info(
    this: *mut ITMPluginRaw,
    index: i32,
    data: *const u16,
) {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    let val = unsafe { read_wide_ptr(data) };
    p.extended_infos.lock().unwrap().push((index, val));
}
unsafe extern "C" fn mock_plugin_icon(_this: *mut ITMPluginRaw) -> *mut c_void {
    std::ptr::null_mut()
}
unsafe extern "C" fn mock_plugin_cmd_count(_this: *mut ITMPluginRaw) -> i32 {
    2
}
unsafe extern "C" fn mock_plugin_cmd_name(
    this: *mut ITMPluginRaw,
    command_index: i32,
) -> *const u16 {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    match command_index {
        0 => p.cmd0_w.as_ptr(),
        1 => p.cmd1_w.as_ptr(),
        _ => std::ptr::null(),
    }
}
unsafe extern "C" fn mock_plugin_cmd_icon(
    _this: *mut ITMPluginRaw,
    _command_index: i32,
) -> *mut c_void {
    std::ptr::null_mut()
}
unsafe extern "C" fn mock_plugin_on_cmd(
    this: *mut ITMPluginRaw,
    command_index: i32,
    _hwnd: *mut c_void,
    _para: *mut c_void,
) {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    if command_index == 1 {
        let prev = p.cmd_checked.load(Ordering::Relaxed);
        p.cmd_checked.store(!prev, Ordering::Relaxed);
    }
}
unsafe extern "C" fn mock_plugin_is_cmd_checked(
    this: *mut ITMPluginRaw,
    command_index: i32,
) -> i32 {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    if command_index == 1 && p.cmd_checked.load(Ordering::Relaxed) {
        1
    } else {
        0
    }
}
unsafe extern "C" fn mock_plugin_on_init(
    this: *mut ITMPluginRaw,
    app: *mut ITrafficMonitorRaw,
) {
    let p = unsafe { &*(this.cast::<MockPlugin>()) };
    let vtbl = unsafe { &*(*app).vptr };
    assert_eq!(unsafe { (vtbl.get_api_version)(app) }, 1);

    let cfg_dir = unsafe { read_wide_ptr((vtbl.get_plugin_config_dir)(app)) };
    p.plugins_dir_existed_at_init
        .store(Path::new(&cfg_dir).is_dir(), Ordering::SeqCst);
    *p.init_config_dir.lock().unwrap() = cfg_dir;

    let up_bytes = unsafe { (vtbl.get_monitor_value)(app, MonitorItem::TodayUpTraffic as i32) };
    *p.today_up_value.lock().unwrap() = up_bytes;

    let up_str = unsafe {
        read_wide_ptr((vtbl.get_monitor_value_string)(
            app,
            MonitorItem::TodayUpTraffic as i32,
            0,
        ))
    };
    *p.today_up_str.lock().unwrap() = up_str;

    assert_eq!(unsafe { (vtbl.get_dpi)(app, DpiType::Taskbar as i32) }, 144);
    assert_eq!(unsafe { (vtbl.get_theme_color)(app) }, 0x0011_2233);
    assert_eq!(unsafe { (vtbl.get_language_id)(app) }, 0x0409);

    let res_key = to_wide_null("HELLO_KEY");
    let res_sec = to_wide_null("SEC");
    let res = unsafe { read_wide_ptr((vtbl.get_string_res)(app, res_key.as_ptr(), res_sec.as_ptr())) };
    assert_eq!(res, "Hello Localized");

    let msg = to_wide_null("Plugin initialized!");
    unsafe { (vtbl.show_notify_message)(app, msg.as_ptr()) };

    // Test concurrent thread-local scratch buffers on ITrafficMonitor from worker threads
    let app_addr = app as usize;
    let t1 = std::thread::spawn(move || {
        let app_ptr = app_addr as *mut ITrafficMonitorRaw;
        let vt = unsafe { &*(*app_ptr).vptr };
        for _ in 0..20 {
            let s = unsafe { read_wide_ptr((vt.get_monitor_value_string)(app_ptr, 0, 0)) };
            assert!(!s.is_empty());
        }
    });
    let t2 = std::thread::spawn(move || {
        let app_ptr = app_addr as *mut ITrafficMonitorRaw;
        let vt = unsafe { &*(*app_ptr).vptr };
        let k = to_wide_null("HELLO_KEY");
        let sec = to_wide_null("SEC");
        for _ in 0..20 {
            let s = unsafe { read_wide_ptr((vt.get_string_res)(app_ptr, k.as_ptr(), sec.as_ptr())) };
            assert_eq!(s, "Hello Localized");
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
}

static MOCK_PLUGIN_VTBL: ITMPluginVTable = ITMPluginVTable {
    get_api_version: mock_plugin_api_version,
    get_item: mock_plugin_get_item,
    data_required: mock_plugin_data_required,
    show_options_dialog: mock_plugin_show_options,
    get_info: mock_plugin_get_info,
    on_monitor_info: mock_plugin_on_monitor_info,
    get_tooltip_info: mock_plugin_tooltip,
    on_extended_info: mock_plugin_extended_info,
    get_plugin_icon: mock_plugin_icon,
    get_command_count: mock_plugin_cmd_count,
    get_command_name: mock_plugin_cmd_name,
    get_command_icon: mock_plugin_cmd_icon,
    on_plugin_command: mock_plugin_on_cmd,
    is_command_checked: mock_plugin_is_cmd_checked,
    on_initialize: mock_plugin_on_init,
};

fn mock_plugin(api_version:i32)->Box<MockPlugin>{
    Box::new(MockPlugin {
        vptr: &MOCK_PLUGIN_VTBL,
        api_version,
        item_gdi: Box::new(MockItem {
            vptr: &MOCK_ITEM_VTBL,
            id_w: to_wide_null("mock_gdi"),
            name_w: to_wide_null("Mock GDI"),
            lbl_w: to_wide_null("L"),
            val_w: to_wide_null("42%"),
            sample_w: to_wide_null("100%"),
            use_drawer: false,
            width_ex_override: 0, // forces DPI-scaled GetItemWidth() fallback: 80 * 144 / 96 = 120
            double_line_exclusive: 1,
            draw_graph: 1,
            graph_val: 0.75,
            mouse_calls: AtomicI32::new(0),
            key_calls: AtomicI32::new(0),
        }),
        item_drawer: Box::new(MockItem {
            vptr: &MOCK_ITEM_VTBL,
            id_w: to_wide_null("mock_drawer"),
            name_w: to_wide_null("Mock Drawer"),
            lbl_w: to_wide_null("D"),
            val_w: to_wide_null("OK"),
            sample_w: to_wide_null("OK"),
            use_drawer: true,
            width_ex_override: 111,
            double_line_exclusive: 0,
            draw_graph: 0,
            graph_val: 0.0,
            mouse_calls: AtomicI32::new(0),
            key_calls: AtomicI32::new(0),
        }),
        plugins_dir_existed_at_init: AtomicBool::new(false),
        init_config_dir: Mutex::new(String::new()),
        today_up_value: Mutex::new(0.0),
        today_up_str: Mutex::new(String::new()),
        extended_infos: Mutex::new(Vec::new()),
        last_monitor_info: Mutex::new(None),
        data_required_count: AtomicUsize::new(0),
        cmd_checked: AtomicBool::new(false),
        tooltip_w: to_wide_null("Mock Tooltip"),
        info_name_w: to_wide_null("MockPlugin"),
        info_desc_w: to_wide_null("Mock Desc"),
        info_ver_w: to_wide_null("1.2.3"),
        cmd0_w: to_wide_null("Refresh"),
        cmd1_w: to_wide_null("Toggle"),
    })
}

#[allow(dead_code)]
pub fn fixture_plugin()->*mut ITMPluginRaw {
    // API 6 skips OnInitialize checks specific to the in-process harness.
    Box::into_raw(mock_plugin(6)).cast()
}

#[test]
fn mock_cpp_vtable_host_lifecycle_and_dual_pass_render() {
    let temp_dir = std::env::temp_dir().join(format!("tm_plugin_mock_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let notifications: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let notify_clone = Arc::clone(&notifications);

    let host_cfg = PluginHostConfig {
        config_dir: temp_dir.clone(),
        taskbar_dpi: 144,
        theme_color: 0x0011_2233,
        on_notify: Some(Arc::new(move |msg| {
            notify_clone.lock().unwrap().push(msg.to_string());
        })),
        on_string_res: Some(Arc::new(|key, _sec| {
            if key == "HELLO_KEY" {
                Some("Hello Localized".to_string())
            } else {
                None
            }
        })),
        ..Default::default()
    };

    let ext = ExtendedInfoSettings {
        label_text_color: ColorRef::from_rgb(10, 20, 30),
        value_text_color: ColorRef::from_rgb(200, 210, 220),
        taskbar_wnd_net_speed_width: 4,
        ..Default::default()
    };

    let mut mgr = PluginManager::new(host_cfg, ext);
    mgr.shared_state().update_snapshot(MonitorSnapshot {
        up_speed_bps: 2048,
        today_up_bytes: 5 * 1024 * 1024,
        today_down_bytes: 12 * 1024 * 1024,
        cpu_freq_ghz: 4.75,
        ..Default::default()
    });

    let mut mock = mock_plugin(8);

    let raw_ptr = (&mut *mock as *mut MockPlugin).cast::<ITMPluginRaw>();
    let idx = unsafe { mgr.register_mock_plugin("MockPlugin.dll", raw_ptr) }.unwrap();
    assert_eq!(idx, 0);

    // 1. Verify plugins dir existed BEFORE OnInitialize and ends with '\'
    assert!(mock.plugins_dir_existed_at_init.load(Ordering::SeqCst));
    assert!(mock.init_config_dir.lock().unwrap().ends_with("plugins\\"));

    // 2. Verify ITrafficMonitor callbacks
    assert_eq!(*mock.today_up_value.lock().unwrap(), (5 * 1024 * 1024) as f64);
    assert_eq!(*mock.today_up_str.lock().unwrap(), "5.00 MB");
    assert_eq!(
        notifications.lock().unwrap().as_slice(),
        &["Plugin initialized!"]
    );

    // 3. Verify OnExtenedInfo pushed EI_CONFIG_DIR + base-10 COLORREF + settings
    {
        let ext_calls = mock.extended_infos.lock().unwrap();
        assert!(ext_calls.iter().any(|(i, v)| {
            *i == ExtendedInfoIndex::ConfigDir as i32 && v.ends_with("plugins\\")
        }));
        let expected_label = ColorRef::from_rgb(10, 20, 30).0.to_string();
        assert!(ext_calls.iter().any(|(i, v)| {
            *i == ExtendedInfoIndex::LabelTextColor as i32 && v == &expected_label
        }));
        assert!(ext_calls.iter().any(|(i, v)| {
            *i == ExtendedInfoIndex::TaskbarWndNetSpeedWidth as i32 && v == "4"
        }));
    }

    // 4. Verify poll_all calls DataRequired and OnMonitorInfo
    mgr.poll_all(&MonitorSnapshot {
        up_speed_bps: 999,
        down_speed_bps: 888,
        cpu_freq_ghz: 4.9,
        ..Default::default()
    });
    assert_eq!(mock.data_required_count.load(Ordering::Relaxed), 1);
    let mon = mock.last_monitor_info.lock().unwrap().unwrap();
    assert_eq!(mon.up_speed, 999);
    assert_eq!(mon.cpu_freq, 4);

    // 5. Verify item properties, width fallback vs GetItemWidthEx, and both GDI + IPluginDrawer rendering
    let plugin = mgr.plugin(0).unwrap();
    assert_eq!(plugin.metadata.name, "MockPlugin");
    assert_eq!(plugin.tooltip_info(), "Mock Tooltip");
    assert_eq!(plugin.command_count(), 2);
    assert!(!plugin.is_command_checked(1));
    plugin.on_plugin_command(1, 0, 0);
    assert!(plugin.is_command_checked(1));
    assert_eq!(plugin.show_options_dialog(0), OptionReturn::OptionUnchanged);

    let gdi_item = plugin.item(0).unwrap();
    assert_eq!(gdi_item.id(), "mock_gdi");
    assert!(gdi_item.is_double_line_exclusive());
    assert!(gdi_item.is_draw_resource_usage_graph());
    assert_eq!(gdi_item.resource_usage_graph_value(), 0.75);
    // width_ex == 0 -> GetItemWidth() * 144 / 96 = 120
    assert_eq!(gdi_item.measure_width(None, None, ColorRef::WHITE, 144), 120);
    assert_eq!(
        gdi_item.on_mouse_event(MouseEventType::LeftClick, 1, 2, 0, MouseEventFlag::TaskbarWnd),
        1
    );
    assert_eq!(
        gdi_item.on_keyboard_event(0x41, true, false, false, 0, KeyboardEventFlag::TaskbarWnd),
        1
    );
    assert_eq!(gdi_item.on_item_info(7, 0, 0), 7);

    let font_name = to_wide_null("Segoe UI");
    let hfont: HFONT = unsafe {
        CreateFontW(
            -16,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
            windows::core::PCWSTR(font_name.as_ptr()),
        )
    };
    let font_opt = (!hfont.is_invalid()).then_some(hfont.0 as isize);

    let gdi_bmp = gdi_item
        .render_custom(120, 32, true, font_opt, ColorRef::WHITE)
        .unwrap();
    assert_eq!(gdi_bmp.bgra_premul.len(), 120 * 32 * 4);
    let gdi_nonzero_alpha = gdi_bmp
        .bgra_premul
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0)
        .count();
    assert!(
        gdi_nonzero_alpha > 10,
        "legacy GDI DrawTextW must recover non-zero alpha pixels"
    );
    assert!(gdi_bmp
        .bgra_premul
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));

    let drawer_item = plugin.item(1).unwrap();
    assert_eq!(
        drawer_item.measure_width(None, font_opt, ColorRef::WHITE, 144),
        111
    );
    let drawer_bmp = drawer_item
        .render_custom(111, 32, true, font_opt, ColorRef::WHITE)
        .unwrap();
    let drawer_nonzero_alpha = drawer_bmp
        .bgra_premul
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0)
        .count();
    assert!(
        drawer_nonzero_alpha > 100,
        "IPluginDrawer DrawItemEx must render non-zero alpha pixels"
    );
    assert!(drawer_bmp
        .bgra_premul
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));

    if !hfont.is_invalid() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hfont.0));
        }
    }

    mgr.unload_all();
    drop(mock);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn live_antigravity_plugin_integration() {
    let Some(dll_env) = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL") else {
        return;
    };
    let dll_path = std::path::PathBuf::from(dll_env);
    if !dll_path.exists() {
        eprintln!("Skipping live_antigravity_plugin_integration: DLL not found at {:?}", dll_path);
        return;
    }

    let temp_dir =
        std::env::temp_dir().join(format!("tm_plugin_host_live_ag_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let host_cfg = PluginHostConfig {
        config_dir: temp_dir.clone(),
        main_dpi: 96,
        taskbar_dpi: 144,
        ..Default::default()
    };
    let ext = ExtendedInfoSettings {
        label_text_color: ColorRef::WHITE,
        value_text_color: ColorRef::WHITE,
        taskbar_wnd_not_show_percent: false,
        ..Default::default()
    };

    let mut mgr = PluginManager::new(host_cfg, ext);
    let idx = mgr
        .load_plugin_file(&dll_path)
        .expect("AntigravityPlugin.dll should load cleanly");
    assert_eq!(idx, 0);
    assert!(temp_dir.join("plugins").is_dir());

    let snap = MonitorSnapshot {
        up_speed_bps: 4096,
        down_speed_bps: 16384,
        today_up_bytes: 1024 * 1024,
        today_down_bytes: 2 * 1024 * 1024,
        cpu_usage: 25,
        memory_usage: 55,
        cpu_freq_ghz: 3.6,
        ..Default::default()
    };
    mgr.poll_all(&snap);

    {
        let plugin = mgr.plugin(idx).expect("loaded plugin");
        assert_eq!(plugin.state, PluginState::Loaded);
        assert_eq!(plugin.api_version, 8);
        assert_eq!(plugin.metadata.name, "Antigravity Quota");
        assert_eq!(plugin.item_count(), 5);

        let ids: Vec<String> = plugin.items().map(|i| i.id().to_string()).collect();
        assert_eq!(
            ids,
            vec![
                "antigravity_quota",
                "antigravity_gemini",
                "antigravity_claude",
                "antigravity_account",
                "antigravity_argon",
            ]
        );

        let combined = plugin.item(0).unwrap();
        assert!(combined.is_custom_draw());

        let font_name = to_wide_null("Segoe UI");
        let hfont: HFONT = unsafe {
            CreateFontW(
                -18,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
                windows::core::PCWSTR(font_name.as_ptr()),
            )
        };
        let font_opt = (!hfont.is_invalid()).then_some(hfont.0 as isize);

        let w = combined.measure_width(None, font_opt, ColorRef::WHITE, 144);
        assert!(w > 0, "GetItemWidthEx should return positive width, got {w}");

        let bmp = combined
            .render_custom(w, 40, true, font_opt, ColorRef::WHITE)
            .expect("DrawItem render should succeed");
        assert_eq!(bmp.bgra_premul.len(), (w as usize) * 40 * 4);
        let nonzero = bmp
            .bgra_premul
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(
            nonzero > 0,
            "AntigravityPlugin DrawItem must produce non-empty pixels with alpha > 0"
        );
        assert!(bmp
            .bgra_premul
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));

        if !hfont.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hfont.0));
            }
        }

        let tooltip = plugin.tooltip_info();
        assert!(!tooltip.is_empty());

        let cmd_count = plugin.command_count();
        assert_eq!(cmd_count, 6);
        assert_eq!(
            plugin.command_name(1).as_deref(),
            Some("Smart Mode (Active Quotas Only)")
        );
        let before = plugin.is_command_checked(1);
        plugin.on_plugin_command(1, 0, 0);
        let after = plugin.is_command_checked(1);
        assert_ne!(before, after);
    }

    // Clean unload without crashing
    mgr.unload_all();
    drop(mgr);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn live_antigravity_unload_and_drop_keeps_worker_threads_safe() {
    let Some(dll_env) = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL") else {
        return;
    };
    let dll_path = std::path::PathBuf::from(dll_env);
    if !dll_path.exists() {
        eprintln!(
            "Skipping live_antigravity_unload_and_drop_keeps_worker_threads_safe: DLL not found at {:?}",
            dll_path
        );
        return;
    }

    let temp_dir = std::env::temp_dir().join(format!(
        "tm_plugin_host_unload_reg_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let snap = MonitorSnapshot {
        up_speed_bps: 4096,
        down_speed_bps: 16384,
        today_up_bytes: 1024 * 1024,
        today_down_bytes: 2 * 1024 * 1024,
        cpu_usage: 25,
        memory_usage: 55,
        cpu_freq_ghz: 3.6,
        ..Default::default()
    };

    let mut mgr = PluginManager::new(
        PluginHostConfig {
            config_dir: temp_dir.clone(),
            main_dpi: 96,
            taskbar_dpi: 144,
            ..Default::default()
        },
        ExtendedInfoSettings::default(),
    );
    let idx = mgr
        .load_plugin_file(&dll_path)
        .expect("AntigravityPlugin.dll should load cleanly");
    assert_eq!(mgr.plugin(idx).unwrap().state, PluginState::Loaded);
    mgr.poll_all(&snap);

    mgr.unload_all();
    drop(mgr);

    // Wait >1.5s so any background worker thread spawned during OnInitialize / DataRequired
    // wakes up or completes after PluginManager has been unloaded and dropped.
    std::thread::sleep(std::time::Duration::from_millis(2500));

    // Verify load_plugin_file can still load cleanly afterwards when invoked again.
    let mut mgr2 = PluginManager::new(
        PluginHostConfig {
            config_dir: temp_dir.clone(),
            main_dpi: 96,
            taskbar_dpi: 144,
            ..Default::default()
        },
        ExtendedInfoSettings::default(),
    );
    let idx2 = mgr2
        .load_plugin_file(&dll_path)
        .expect("AntigravityPlugin.dll should reload cleanly after unload/drop");
    mgr2.poll_all(&snap);
    let plugin2 = mgr2.plugin(idx2).expect("reloaded plugin");
    assert_eq!(plugin2.state, PluginState::Loaded);
    assert_eq!(plugin2.item_count(), 5);

    mgr2.unload_all();
    drop(mgr2);
    let _ = std::fs::remove_dir_all(&temp_dir);
}
