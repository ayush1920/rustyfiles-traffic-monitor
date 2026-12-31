//! Single-instance GTK application with a read-only local display API.
use crate::cli::CliArgs;
use std::{
    fs,
    io::{Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tm_config::{AppConfig, resolve_config_dir};
use tm_core::{AlertEvaluator, HistoryTrafficFile};
use tm_engine::{Frame, Worker};
pub mod gtk;

pub fn runtime(dir: &Path) -> PathBuf {
    if dir == tm_config::default_config_dir()
        && let Some(base) = std::env::var_os("XDG_RUNTIME_DIR")
    {
        return PathBuf::from(base).join("traffic-monitor");
    }
    dir.join("run")
}
pub fn query(path: &Path, cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut out = String::new();
    s.take(32768).read_to_string(&mut out).ok()?;
    Some(out)
}
fn listen(listener: UnixListener, frame: Shared, tx: mpsc::Sender<String>) {
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
            let mut cmd = String::new();
            if (&mut stream).take(64).read_to_string(&mut cmd).is_err() {
                continue;
            }
            let out = match cmd.as_str() {
                "snapshot" => {
                    serde_json::to_string(&frame.lock().unwrap().frame).unwrap_or_default()
                }
                "panel" => {
                    let _ = tx.send(cmd);
                    serde_json::to_string(&frame.lock().unwrap().frame).unwrap_or_default()
                }
                "settings" | "quit" | "refresh" | "standalone" => {
                    let _ = tx.send(cmd);
                    "ok".into()
                }
                _ => continue,
            };
            let _ = stream.write_all(out.as_bytes());
        }
    });
}
pub struct State {
    frame: Frame,
    adapters: Vec<String>,
    cpu_sensors: Vec<String>,
    disks: Vec<String>,
    sensor_backend: String,
    history: Arc<Mutex<HistoryTrafficFile>>,
    cfg: AppConfig,
    settings: bool,
    detached: bool,
    done: bool,
    last_panel: Option<Instant>,
}
pub type Shared = Arc<Mutex<State>>;
pub fn run() -> i32 {
    match execute() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("TrafficMonitor: {e}");
            1
        }
    }
}
fn execute() -> std::io::Result<()> {
    let cli = CliArgs::parse_env();
    let flag = |f: &str| std::env::args_os().any(|a| a == f);
    let dir = resolve_config_dir(cli.config_dir.as_deref());
    let run = runtime(&dir);
    fs::create_dir_all(&run)?;
    fs::set_permissions(&run, fs::Permissions::from_mode(0o700))?;
    let socket = run.join("display.sock");
    let once = flag("--snapshot") || flag("--genmon");
    let panel = flag("--panel-service");
    let cmd = if cli.quit || cli.uninstall {
        "quit"
    } else if panel {
        "panel"
    } else if once || flag("--background") {
        "snapshot"
    } else if flag("--refresh") {
        "refresh"
    } else if flag("--standalone") {
        "standalone"
    } else {
        "settings"
    };
    if let Some(data) = query(&socket, cmd) {
        if once {
            if flag("--genmon") {
                let f: Frame = serde_json::from_str(&data)?;
                println!(
                    "<txt>{}</txt><tool>{}</tool><txtclick>traffic-monitor --settings</txtclick>",
                    gtk::escape(&f.text()),
                    gtk::escape(&f.tip)
                );
            } else {
                println!("{data}")
            }
        }
        return Ok(());
    }
    if cli.quit || cli.uninstall {
        return Ok(());
    }
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(run.join("lock"))?;
    lock.try_lock()
        .map_err(|_| std::io::Error::other("Another instance is starting"))?;
    if socket.exists() {
        fs::remove_file(&socket)?
    }
    let listener = UnixListener::bind(&socket)?;
    let path = dir.join("config.toml");
    let mut cfg = AppConfig::load_or_default(&path).map_err(std::io::Error::other)?;
    if !path.exists() {
        cfg.save_atomic(&path).map_err(std::io::Error::other)?;
    }
    let history_dir = if dir == tm_config::default_config_dir() {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
            })
            .join("traffic-monitor")
    } else {
        dir.clone()
    };
    fs::create_dir_all(&history_dir)?;
    let hist = history_dir.join("history_traffic.dat");
    let history = if hist.exists() {
        HistoryTrafficFile::load(&hist).map_err(std::io::Error::other)?
    } else {
        HistoryTrafficFile::new_now()
    };
    let log = Arc::new(Mutex::new(history));
    let shared: Shared = Arc::new(Mutex::new(State {
        frame: Frame::default(),
        adapters: Vec::new(),
        cpu_sensors: vec![tm_metrics::AVERAGE_TEMPERATURE_LABEL.to_string()],
        disks: Vec::new(),
        sensor_backend: String::new(),
        history: log.clone(),
        cfg: cfg.clone(),
        settings: cli.settings,
        detached: flag("--standalone"),
        done: false,
        last_panel: panel.then(Instant::now),
    }));
    let (tx, rx) = mpsc::channel();
    listen(listener, shared.clone(), tx.clone());
    let ui = once || cli.headless_smoke_ms.is_some() || flag("--background");
    let sample_state = shared.clone();
    let config_path = path.clone();
    let thread = std::thread::spawn(move || {
        let mut sampler = tm_metrics::linux::Sampler::default();
        let mut providers = Worker::new(&cfg.providers);
        let mut alerts = AlertEvaluator::new();
        let mut stamp = fs::metadata(&config_path).and_then(|m| m.modified()).ok();
        let start = Instant::now();
        let mut saved = start;
        let mut ticks = 0;
        let mut next = Instant::now();
        'running: loop {
            let changed = fs::metadata(&config_path).and_then(|m| m.modified()).ok();
            if changed != stamp
                && changed.is_some()
                && let Ok(c) = AppConfig::load_or_default(&config_path)
            {
                providers.reconfigure(&c.providers);
                cfg = c;
                stamp = changed;
            }
            let sample = sampler.poll(&cfg);
            let mut snap = sample.snapshot;
            let mut history = log.lock().unwrap();
            let day = history.add_today_traffic_bytes(
                sample.up,
                sample.down,
                chrono::Local::now().date_naive(),
            );
            snap.today_up_bytes = history.today_up_bytes();
            snap.today_down_bytes = history.today_down_bytes();
            drop(history);
            if day {
                alerts.reset_daily_traffic();
            }
            for a in alerts.evaluate(&cfg.alerts, &snap, start.elapsed().as_secs()) {
                if !ui {
                    let _ = std::process::Command::new("notify-send")
                        .args(["--", &a.title, &a.message])
                        .status();
                }
            }
            let frame = tm_engine::frame(&cfg, &snap, &providers.cells());
            ticks += 1;
            {
                let mut state = sample_state.lock().unwrap();
                state.frame = frame;
                state.adapters = snap.adapters.iter().map(|a| a.name.clone()).collect();
                state.cpu_sensors = sample.cpu_sensors;
                state.disks = sample.disks;
                state.sensor_backend = sample.sensor_backend;
                state.cfg = cfg.clone();
            }
            let mut history = log.lock().unwrap();
            if day
                || saved.elapsed() >= Duration::from_secs(30)
                    && history.should_autosave(1024 * 1024)
            {
                let _ = history.save(&hist);
                saved = Instant::now();
            }
            drop(history);
            if once && ticks >= 2
                || cli
                    .headless_smoke_ms
                    .is_some_and(|n| start.elapsed().as_millis() >= n as u128)
            {
                break;
            }
            next += Duration::from_millis(if once {
                400
            } else {
                cfg.general.monitor_time_span_ms.clamp(250, 60000) as u64
            });
            if next < Instant::now() {
                next = Instant::now();
            }
            loop {
                match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(_) => break 'running,
                    Ok(s) => match s.as_str() {
                        "quit" => break 'running,
                        "refresh" => providers.refresh(),
                        "settings" => sample_state.lock().unwrap().settings = true,
                        "standalone" => sample_state.lock().unwrap().detached = true,
                        "panel" => sample_state.lock().unwrap().last_panel = Some(Instant::now()),
                        "reload" => {
                            next = Instant::now();
                            break;
                        }
                        _ => {}
                    },
                }
            }
        }
        let _ = log.lock().unwrap().save(&hist);
        let mut s = sample_state.lock().unwrap();
        s.done = true;
        if once || cli.headless_smoke_ms.is_some() {
            if flag("--genmon") {
                println!(
                    "<txt>{}</txt><tool>{}</tool>",
                    gtk::escape(&s.frame.text()),
                    gtk::escape(&s.frame.tip)
                );
            } else {
                println!("{}", serde_json::to_string(&s.frame).unwrap());
            }
        }
    });
    let initialized = ui || gtk::run(shared, tx, path);
    if !initialized {
        return Err(std::io::Error::other(
            "No GTK display. Use --background for headless operation",
        ));
    }
    let result = thread.join();
    let _ = fs::remove_file(&socket);
    result.map_err(|_| std::io::Error::other("Sampling stopped"))
}
