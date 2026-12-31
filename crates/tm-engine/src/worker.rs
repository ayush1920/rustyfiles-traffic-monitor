use crate::{
    Cell, Quota, Smart, project,
    providers::{ProviderCredentialInfo, fetch, inspect_credentials, local_ag},
};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tm_config::{PLATFORMS, Providers};

/// Live status snapshot of a single built-in AI provider for display in Settings.
#[derive(Clone, Debug, Default)]
pub struct ProviderLiveStatus {
    pub index: usize,
    pub enabled: bool,
    pub title: String,
    pub status: String,
    pub updated: i64,
    pub bucket_count: usize,
    pub credentials: ProviderCredentialInfo,
}

#[derive(Default)]
struct State {
    quota: Quota,
    smart: Smart,
}

pub struct Worker {
    cfg: Providers,
    active: Vec<(usize, Arc<Mutex<State>>, mpsc::SyncSender<()>)>,
    plugins: Vec<crate::plugins::Plugin>,
}

impl Worker {
    pub fn new(cfg: &Providers) -> Self {
        let mut w = Self {
            cfg: cfg.clone(),
            active: vec![],
            plugins: vec![],
        };
        for (i, src) in cfg.sources.iter().cloned().enumerate() {
            if !src.enabled {
                continue;
            }
            let state = Arc::new(Mutex::new(State::default()));
            state.lock().unwrap().quota.status = "Loading".into();
            let hub = cfg.hub_url.clone();
            let (tx, rx) = mpsc::sync_channel(1);
            w.active.push((i, state.clone(), tx));
            std::thread::spawn(move || {
                let local = if let Some(m) = src.effective_manual_path() {
                    Some(std::path::PathBuf::from(m))
                } else if i == 0 && hub.is_empty() {
                    local_ag(&src)
                } else {
                    None
                };
                let mut failures = 0;
                loop {
                    let modified = || {
                        local
                            .as_ref()
                            .and_then(|p| p.metadata().ok()?.modified().ok())
                    };
                    let stamp = modified();
                    let result = fetch(i, &src, &hub);
                    {
                        let mut s = state.lock().unwrap();
                        match result {
                            Ok(q) => {
                                failures = 0;
                                s.smart.observe(&q);
                                s.quota = q;
                            }
                            Err(e) => {
                                failures = (failures + 1).min(4);
                                s.quota = Quota {
                                    status: e.into(),
                                    ..Quota::default()
                                };
                            }
                        }
                    }
                    let wait = Duration::from_secs(
                        (u64::from(src.refresh_seconds.clamp(15, 86400)) << failures).min(86400),
                    );
                    let started = Instant::now();
                    loop {
                        let left = wait.saturating_sub(started.elapsed());
                        match rx.recv_timeout(if local.is_some() {
                            left.min(Duration::from_secs(1))
                        } else {
                            left
                        }) {
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            Ok(()) => break,
                            _ if started.elapsed() >= wait || modified() != stamp => break,
                            _ => continue,
                        }
                    }
                }
            });
        }
        for path in cfg.plugins.iter().take(12) {
            if let Some(p) = crate::plugins::start(path, cfg.plugin_options.get(path)) {
                w.plugins.push(p)
            }
        }
        w
    }

    pub fn reconfigure(&mut self, cfg: &Providers) {
        // Presentation edits must preserve Smart Mode's per-account baseline.
        let changed = self.cfg.sources.iter().zip(&cfg.sources).any(|(old, new)| {
            old.enabled != new.enabled
                || old.credential_mode != new.credential_mode
                || old.credentials_path != new.credentials_path
                || old.account != new.account
                || old.snapshot != new.snapshot
                || old.proxy != new.proxy
                || old.refresh_seconds != new.refresh_seconds
        });
        if changed
            || self.cfg.hub_url != cfg.hub_url
            || self.cfg.plugins != cfg.plugins
            || self.cfg.plugin_options != cfg.plugin_options
        {
            *self = Self::new(cfg);
        } else {
            self.cfg = cfg.clone();
        }
    }

    pub fn refresh(&self) {
        for (_, _, tx) in &self.active {
            let _ = tx.try_send(());
        }
    }

    pub fn cells(&self) -> Vec<(Vec<Cell>, String)> {
        let mut items = vec![];
        let mut seen = [false; 4];
        for i in self.cfg.order.iter().copied().chain(0..4) {
            if i >= 4 || std::mem::replace(&mut seen[i], true) {
                continue;
            }
            if let Some((_, state, _)) = self.active.iter().find(|x| x.0 == i) {
                let s = state.lock().unwrap();
                items.push(project(
                    i,
                    &s.quota,
                    &self.cfg.sources[i],
                    &self.cfg.options[i],
                    &s.smart,
                    chrono::Utc::now().timestamp(),
                ));
            }
        }
        items.extend(self.plugins.iter().filter_map(|p| p.cells()));
        items
    }

    pub fn live_statuses(&self) -> Vec<ProviderLiveStatus> {
        (0..PLATFORMS.len())
            .map(|i| {
                let src = &self.cfg.sources[i];
                let credentials = inspect_credentials(i, src, &self.cfg.hub_url);
                if let Some((_, state, _)) = self.active.iter().find(|x| x.0 == i) {
                    let s = state.lock().unwrap();
                    ProviderLiveStatus {
                        index: i,
                        enabled: src.enabled,
                        title: s.quota.title.clone(),
                        status: if s.quota.status.is_empty() && !s.quota.buckets.is_empty() {
                            "Connected".into()
                        } else {
                            s.quota.status.clone()
                        },
                        updated: s.quota.updated,
                        bucket_count: s.quota.buckets.len(),
                        credentials,
                    }
                } else {
                    ProviderLiveStatus {
                        index: i,
                        enabled: src.enabled,
                        title: String::new(),
                        status: if src.enabled {
                            "Loading".into()
                        } else if credentials.detected {
                            "Ready (Disabled)".into()
                        } else {
                            "Not Linked".into()
                        },
                        updated: 0,
                        bucket_count: 0,
                        credentials,
                    }
                }
            })
            .collect()
    }
}
