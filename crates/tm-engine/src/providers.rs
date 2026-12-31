//! Unified provider fetchers, parsers, and transparent credential discovery.
//! Only display fields & non-secret credential paths/metadata leave these adapters.

use crate::{Bucket, Quota};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use tm_config::{BucketPeriod, CredentialMode, Source};

type Result<T> = std::result::Result<T, &'static str>;
const LOGIN: &str = "Sign in required";
const MISSING: &str = "Unavailable";

/// Non-secret diagnostic summary of where a provider's credentials/snapshot come from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderCredentialInfo {
    pub mode: CredentialMode,
    pub resolved_source: String,
    pub detected: bool,
    pub detail: String,
    pub available_profiles: Vec<String>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn time(v: &Value) -> Option<i64> {
    v.as_f64()
        .map(|x| {
            if x > 1e12 {
                (x / 1000.) as i64
            } else {
                x as i64
            }
        })
        .or_else(|| {
            let s = v.as_str()?;
            chrono::DateTime::parse_from_rfc3339(s)
                .ok()
                .map(|t| t.timestamp())
                .or_else(|| {
                    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                        .ok()?
                        .and_hms_opt(0, 0, 0)
                        .map(|t| t.and_utc().timestamp())
                })
        })
}

fn path_home() -> Result<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(Into::into)
        .ok_or(MISSING)
}

fn read_json(p: &Path) -> Result<Value> {
    let f = std::fs::File::open(p).map_err(|_| MISSING)?;
    serde_json::from_reader(f.take(2_097_152)).map_err(|_| "Invalid snapshot")
}

fn bucket(
    key: &str,
    label: &str,
    period: BucketPeriod,
    f: Option<f64>,
    reset: Option<i64>,
) -> Bucket {
    Bucket {
        key: key.into(),
        label: label.into(),
        period,
        remaining: f.map(|x| x.clamp(0., 1.)),
        reset,
        ..Default::default()
    }
}

fn codex_default_auth_path() -> Option<PathBuf> {
    if let Some(ch) = std::env::var_os("CODEX_HOME")
        && !ch.is_empty()
    {
        return Some(PathBuf::from(ch).join("auth.json"));
    }
    path_home().ok().map(|h| h.join(".codex").join("auth.json"))
}

fn kiro_default_auth_path() -> Option<PathBuf> {
    let cache = path_home().ok()?.join(".aws").join("sso").join("cache");
    let primary = cache.join("kiro-auth-token.json");
    if primary.exists() {
        return Some(primary);
    }
    if let Ok(rd) = std::fs::read_dir(&cache) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e == "json")
                && let Ok(v) = read_json(&p)
                && v["accessToken"].is_string()
                && (v["profileArn"].is_string()
                    || p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().contains("kiro")))
            {
                return Some(p);
            }
        }
    }
    Some(primary)
}

fn gh_default_hosts_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("GH_CONFIG_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("hosts.yml"));
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GitHub CLI").join("hosts.yml"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| path_home().ok().map(|h| h.join(".config")))
            .map(|p| p.join("gh").join("hosts.yml"))
    }
}

fn program_on_path(program: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        if dir.join(program).is_file() {
            return true;
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                if dir.join(format!("{program}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

/// Parses GitHub CLI `hosts.yml` to discover logged-in usernames (and optional oauth_token for `github.com`).
pub fn parse_gh_hosts_yml(content: &str) -> (Vec<String>, Option<String>) {
    let mut users = Vec::new();
    let mut default_token: Option<String> = None;
    let mut in_github = false;
    let mut in_users = false;
    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 {
            in_github = trimmed.starts_with("github.com:");
            in_users = false;
            continue;
        }
        if !in_github {
            continue;
        }
        if indent <= 4 && trimmed == "users:" {
            in_users = true;
            continue;
        }
        if indent <= 4 && trimmed.ends_with(':') {
            in_users = false;
        }
        if let Some(rest) = trimmed.strip_prefix("user:") {
            let u = rest.trim().trim_matches('"').trim_matches('\'');
            if !u.is_empty() && !users.iter().any(|x: &String| x == u) {
                users.push(u.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("oauth_token:") {
            let tok = rest.trim().trim_matches('"').trim_matches('\'');
            if !tok.is_empty() && default_token.is_none() {
                default_token = Some(tok.to_string());
            }
        } else if in_users && indent >= 4 && trimmed.ends_with(':') {
            let u = trimmed.trim_end_matches(':').trim().trim_matches('"');
            if !u.is_empty() && !users.iter().any(|x| x == u) {
                users.push(u.to_string());
            }
        }
    }
    (users, default_token)
}

/// Parses `[profiles.<name>]` headings from `~/.codex/config.toml`.
pub fn parse_codex_profiles_toml(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("[profiles.")
            && let Some(end) = rest.find(']')
        {
            let name = rest[..end].split('.').next().unwrap_or("").trim();
            if !name.is_empty() && !out.iter().any(|x: &String| x == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Inspects where a provider's credentials/snapshot resolve from, without exposing any secret values.
pub fn inspect_credentials(i: usize, s: &Source, hub: &str) -> ProviderCredentialInfo {
    let mode = if s.uses_manual_credentials() {
        CredentialMode::Manual
    } else {
        CredentialMode::Auto
    };

    if let Some(manual) = s.effective_manual_path() {
        let p = Path::new(manual);
        let exists = p.exists();
        let mut profiles = Vec::new();
        if exists && i == 0 && p.extension().is_some_and(|e| e == "json")
            && let Ok(v) = read_json(p)
            && let Some(arr) = v["accounts"].as_array()
        {
            for a in arr {
                if a["is_visible"] != false {
                    let id = text(&a["id"]);
                    if !id.is_empty() && !profiles.contains(&id) {
                        profiles.push(id);
                    }
                }
            }
        } else if exists && i == 3 && p.extension().is_some_and(|e| e == "yml" || e == "yaml")
            && let Ok(raw) = std::fs::read_to_string(p)
        {
            profiles = parse_gh_hosts_yml(&raw).0;
        } else if exists && i == 1 {
            let cfg_toml = if p.is_dir() {
                p.join("config.toml")
            } else {
                p.parent().unwrap_or(p).join("config.toml")
            };
            if let Ok(raw) = std::fs::read_to_string(cfg_toml) {
                profiles = parse_codex_profiles_toml(&raw);
            }
        }
        return ProviderCredentialInfo {
            mode: CredentialMode::Manual,
            resolved_source: manual.to_string(),
            detected: exists,
            detail: if exists {
                "Manual override file ready".to_string()
            } else {
                "Manual file not found — browse or switch to Auto".to_string()
            },
            available_profiles: profiles,
        };
    }

    match i {
        0 => {
            if !hub.trim().is_empty() {
                return ProviderCredentialInfo {
                    mode,
                    resolved_source: hub.trim().to_string(),
                    detected: hub.starts_with("https://"),
                    detail: "Connected via Antigravity Hub URL".to_string(),
                    available_profiles: Vec::new(),
                };
            }
            if let Some(p) = local_ag(s) {
                let exists = p.is_file();
                let mut profiles = Vec::new();
                if exists
                    && let Ok(v) = read_json(&p)
                    && let Some(arr) = v["accounts"].as_array()
                {
                    for a in arr {
                        if a["is_visible"] != false {
                            let id = text(&a["id"]);
                            if !id.is_empty() && !profiles.contains(&id) {
                                profiles.push(id);
                            }
                        }
                    }
                }
                ProviderCredentialInfo {
                    mode,
                    resolved_source: p.display().to_string(),
                    detected: exists,
                    detail: if exists {
                        format!(
                            "Auto-detected local snapshot ({} profile{})",
                            profiles.len().max(1),
                            if profiles.len() == 1 { "" } else { "s" }
                        )
                    } else {
                        "Snapshot not found — sign in to Antigravity or pick file manually".into()
                    },
                    available_profiles: profiles,
                }
            } else {
                ProviderCredentialInfo {
                    mode,
                    resolved_source: "Not configured".into(),
                    detected: false,
                    detail: "Set Hub URL or pick snapshot.json manually".into(),
                    available_profiles: Vec::new(),
                }
            }
        }
        1 => {
            let auth_path = codex_default_auth_path();
            let auth_exists = auth_path.as_ref().is_some_and(|p| p.is_file());
            let has_cli = program_on_path("codex");
            let mut profiles = Vec::new();
            if let Some(ref ap) = auth_path
                && let Some(parent) = ap.parent()
                && let Ok(raw) = std::fs::read_to_string(parent.join("config.toml"))
            {
                profiles = parse_codex_profiles_toml(&raw);
            }
            let source_str = auth_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.codex/auth.json".into());
            let detail = match (has_cli, auth_exists) {
                (true, true) => "codex CLI + auth.json detected".into(),
                (true, false) => "codex CLI found (run `codex login` or pick auth.json)".into(),
                (false, true) => "auth.json found (`codex` CLI not on PATH — install or pick snapshot)".into(),
                (false, false) => "Install `codex` CLI & sign in, or pick auth/snapshot manually".into(),
            };
            ProviderCredentialInfo {
                mode,
                resolved_source: source_str,
                detected: has_cli && auth_exists,
                detail,
                available_profiles: profiles,
            }
        }
        2 => {
            let p = kiro_default_auth_path();
            let exists = p.as_ref().is_some_and(|x| x.is_file());
            let mut profiles = Vec::new();
            if exists
                && let Some(ref fp) = p
                && let Ok(v) = read_json(fp)
            {
                let arn = text(&v["profileArn"]);
                if !arn.is_empty() {
                    profiles.push(arn);
                }
            }
            ProviderCredentialInfo {
                mode,
                resolved_source: p
                    .map(|x| x.display().to_string())
                    .unwrap_or_else(|| "~/.aws/sso/cache/kiro-auth-token.json".into()),
                detected: exists,
                detail: if exists {
                    "Kiro SSO token detected".into()
                } else {
                    "Token not found — sign in to Kiro IDE or browse token file".into()
                },
                available_profiles: profiles,
            }
        }
        3 => {
            let hosts = gh_default_hosts_path();
            let hosts_exists = hosts.as_ref().is_some_and(|p| p.is_file());
            let has_gh = program_on_path("gh");
            let mut users = Vec::new();
            if hosts_exists
                && let Some(ref hp) = hosts
                && let Ok(raw) = std::fs::read_to_string(hp)
            {
                users = parse_gh_hosts_yml(&raw).0;
            }
            let source_str = hosts
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "gh auth token".into());
            let detail = match (has_gh, hosts_exists) {
                (true, true) => {
                    if users.is_empty() {
                        "GitHub CLI (`gh`) ready".into()
                    } else {
                        format!("GitHub CLI ready ({})", users.join(", "))
                    }
                }
                (true, false) => "Run `gh auth login` or pick hosts.yml manually".into(),
                (false, true) => "hosts.yml found (`gh` CLI not on PATH; reading hosts.yml)".into(),
                (false, false) => "Install GitHub CLI (`gh auth login`) or pick hosts.yml".into(),
            };
            ProviderCredentialInfo {
                mode,
                resolved_source: source_str,
                detected: has_gh || hosts_exists,
                detail,
                available_profiles: users,
            }
        }
        _ => ProviderCredentialInfo::default(),
    }
}

pub fn parse(i: usize, v: &Value, s: &Source, now: i64) -> Result<Quota> {
    let mut q = Quota {
        updated: now,
        ..Default::default()
    };
    match i {
        0 => {
            if v["schema_version"] != 1 {
                return Err("Unknown snapshot version");
            }
            let accounts = v["accounts"].as_array().ok_or(MISSING)?;
            let hub = v["engine"].as_str().is_some();
            let list = if hub && !s.account.is_empty() {
                v["all_accounts"].as_array().unwrap_or(accounts)
            } else {
                accounts
            };
            let a = list
                .iter()
                .find(|a| {
                    a["is_visible"] != false
                        && if !s.account.is_empty() {
                            a["id"] == s.account || a["label"] == s.account
                        } else if hub {
                            list.len() == 1 || v["config"]["selected_account_id"] == a["id"]
                        } else {
                            a["is_active"] == true
                        }
                })
                .ok_or("Select a visible profile")?;
            if a["auth_failed"] == true {
                return Err(LOGIN);
            }
            q.id = format!("{}:{}", text(&a["id"]), a["auth_gen"]);
            q.title = text(&a["label"]);
            q.updated = time(&a["quota_updated_at"])
                .or_else(|| time(&v["generated_at"]))
                .unwrap_or(0);
            let stale_after = i64::from(s.refresh_seconds.max(360)) * 2;
            if now - q.updated > stale_after || q.updated > now + 60 {
                q.status = "Stale".into();
            }
            for (family, prefix, label) in [
                ("gemini", "g", "G"),
                ("claude", "c", "C"),
                ("argon", "a", "A"),
            ] {
                if a[format!("has_{family}")] == false {
                    continue;
                }
                let group = a["groups"]
                    .as_array()
                    .and_then(|groups| groups.iter().find(|g| g["group_key"] == family));
                for (win, period, alt_win) in [
                    ("5h", BucketPeriod::Session, "session"),
                    ("wk", BucketPeriod::Weekly, "weekly"),
                    ("mo", BucketPeriod::Monthly, "monthly"),
                ] {
                    if prefix == "a" && win == "5h" {
                        continue;
                    }
                    let key = format!("{prefix}_{win}");
                    let b = group.and_then(|g| {
                        g["buckets"]
                            .as_array()?
                            .iter()
                            .find(|b| b["window_key"] == win || b["window_key"] == alt_win)
                    });
                    let val =
                        b.map_or_else(|| a[&key].as_f64(), |b| b["remaining_fraction"].as_f64());
                    if let Some(n) = val.filter(|x| *x >= 0.) {
                        let reset = b
                            .and_then(|x| time(&x["reset_at"]))
                            .or_else(|| time(&a[format!("{key}_reset_at")]));
                        let short_lbl = match win {
                            "wk" if prefix != "a" => "Wk",
                            "mo" => "Mo",
                            _ => label,
                        };
                        q.buckets.push(bucket(&key, short_lbl, period, Some(n), reset));
                    }
                }
            }
        }
        1 => {
            let r = v.get("rateLimits").unwrap_or(v);
            q.title = text(&r["planType"]);
            for (k, fallback_lbl, default_period) in [
                ("primary", "5h", BucketPeriod::Session),
                ("secondary", "Wk", BucketPeriod::Weekly),
                ("monthly", "Mo", BucketPeriod::Monthly),
            ] {
                let b = &r[k];
                if let Some(used) = b["usedPercent"].as_f64() {
                    let minutes = b["windowDurationMins"].as_i64();
                    let (key, label, period): (String, String, BucketPeriod) = match minutes {
                        Some(m) if m >= 40_000 => ("codex_mo".into(), "Mo".into(), BucketPeriod::Monthly),
                        Some(10080) => ("codex_wk".into(), "Wk".into(), BucketPeriod::Weekly),
                        Some(m) if m % 60 == 0 => (k.into(), format!("{}h", m / 60), default_period),
                        Some(m) => (k.into(), format!("{m}m"), default_period),
                        _ => (
                            match k {
                                "secondary" => "codex_wk".into(),
                                "monthly" => "codex_mo".into(),
                                _ => k.into(),
                            },
                            fallback_lbl.into(),
                            default_period,
                        ),
                    };
                    q.buckets.push(bucket(
                        &key,
                        &label,
                        period,
                        Some(1. - used / 100.),
                        time(&b["resetsAt"]),
                    ));
                }
            }
            // Optional monthly/additional rate limits or credit balance if returned by Codex API.
            let credits = &r["credits"];
            if credits.is_object() {
                let bal = credits["balance"].as_f64();
                let limit = credits["limit"].as_f64().or_else(|| credits["total"].as_f64());
                if let (Some(rem), Some(tot)) = (bal, limit)
                    && tot > 0.
                {
                    let mut row = bucket(
                        "codex_credits",
                        "Cr",
                        BucketPeriod::Bonus,
                        Some(rem / tot),
                        time(&credits["resetsAt"]),
                    );
                    row.amounts = Some(((tot - rem).max(0.), tot));
                    q.buckets.push(row);
                }
            }
        }
        2 => {
            let b = &v["usageBreakdownList"][0];
            q.title = text(&v["subscriptionInfo"]["subscriptionTitle"]);
            let amount = |obj: &Value, key: &str| {
                obj[format!("{key}WithPrecision")]
                    .as_f64()
                    .or_else(|| obj[key].as_f64())
            };
            if let (Some(used), Some(total)) = (amount(b, "currentUsage"), amount(b, "usageLimit"))
                && total > 0.
            {
                let mut row = bucket(
                    "credits",
                    "Kiro",
                    BucketPeriod::Monthly,
                    Some(1. - used / total),
                    time(&v["nextDateReset"]),
                );
                row.amounts = Some((used, total));
                q.buckets.push(row);
            }
            // Free trial / bonus credit pool if present
            let trial = &b["freeTrialInfo"];
            if trial.is_object()
                && trial["freeTrialStatus"].as_str().unwrap_or("ACTIVE") != "EXPIRED"
                && let (Some(used), Some(total)) =
                    (amount(trial, "currentUsage"), amount(trial, "usageLimit"))
                && total > 0.
            {
                let mut row = bucket(
                    "bonus",
                    "Bonus",
                    BucketPeriod::Bonus,
                    Some(1. - used / total),
                    time(&trial["freeTrialExpiry"]),
                );
                row.amounts = Some((used, total));
                q.buckets.push(row);
            }
            // Optional weekly breakdown if present
            let weekly = &b["weeklyUsage"];
            if weekly.is_object()
                && let (Some(used), Some(total)) =
                    (amount(weekly, "currentUsage"), amount(weekly, "usageLimit"))
                && total > 0.
            {
                let mut row = bucket(
                    "kiro_wk",
                    "Wk",
                    BucketPeriod::Weekly,
                    Some(1. - used / total),
                    time(&weekly["nextDateReset"]),
                );
                row.amounts = Some((used, total));
                q.buckets.push(row);
            }
            if v["overageConfiguration"]["overageStatus"] == "ENABLED"
                && let (Some(used), Some(total)) =
                    (amount(b, "currentOverages"), amount(b, "overageCap"))
                && total > 0.
            {
                let mut row = bucket(
                    "overage",
                    "Ov",
                    BucketPeriod::Overage,
                    Some(1. - used / total),
                    time(&v["nextDateReset"]),
                );
                row.amounts = Some((used, total));
                q.buckets.push(row);
            }
        }
        3 => {
            q.title = text(&v["copilot_plan"]);
            let data = v.get("quota_snapshots").unwrap_or(v);
            for (k, name, period) in [
                ("premium_interactions", "Prem", BucketPeriod::Monthly),
                ("chat", "Chat", BucketPeriod::Monthly),
                ("completions", "Comp", BucketPeriod::Monthly),
                ("weekly", "Wk", BucketPeriod::Weekly),
            ] {
                let b = &data[k];
                if !b.is_object() {
                    continue;
                }
                let total = b["entitlement"].as_f64().filter(|x| *x > 0.);
                let remaining = b["remaining"]
                    .as_f64()
                    .or_else(|| b["quota_remaining"].as_f64());
                let pct = b["percent_remaining"]
                    .as_f64()
                    .map(|x| x / 100.)
                    .or_else(|| Some(remaining? / total?));
                let key = if k == "weekly" { "copilot_wk" } else { k };
                let mut row = bucket(key, name, period, pct, time(&v["quota_reset_date"]));
                row.unlimited = b["unlimited"] == true;
                row.amounts = remaining.zip(total).map(|(r, t)| ((t - r).max(0.), t));
                q.buckets.push(row);

                // Optional Copilot premium overage tracking if exposed
                if k == "premium_interactions"
                    && b["overage_permitted"] == true
                    && let Some(ov_used) = b["overage_count"].as_f64()
                    && ov_used > 0.
                {
                    let mut ov = bucket(
                        "overage",
                        "Ov",
                        BucketPeriod::Overage,
                        Some(0.),
                        time(&v["quota_reset_date"]),
                    );
                    ov.amounts = Some((ov_used, ov_used));
                    q.buckets.push(ov);
                }
            }
        }
        _ => return Err(MISSING),
    }
    if q.buckets.is_empty() {
        return Err("No quota data");
    }
    Ok(q)
}

pub(crate) fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stderr(Stdio::null())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    cmd
}

fn run(cmd: &mut Command, input: &str, rpc: bool) -> Result<Vec<u8>> {
    use std::io::{BufRead, BufReader};
    let mut child = cmd.spawn().map_err(|_| "Client not installed")?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout.take(2_097_152));
        if rpc {
            for ln in r.lines().map_while(|s| s.ok()) {
                if let Ok(v) = serde_json::from_str::<Value>(&ln)
                    && v["id"] == 2
                {
                    let _ = tx.send(v["result"].to_string().into_bytes());
                    return;
                }
            }
        } else {
            let mut out = Vec::new();
            if r.read_to_end(&mut out).is_ok() {
                let _ = tx.send(out);
            }
        }
    });
    let wrote = stdin.write_all(input.as_bytes()).is_ok();
    if !rpc {
        drop(stdin);
    }
    let output = rx.recv_timeout(Duration::from_secs(14));
    let _ = child.kill();
    let _ = child.wait();
    if !wrote {
        return Err(MISSING);
    }
    output.map_err(|_| "Refresh timed out")
}

fn http(url: &str, token: &str, kind: &str, post: bool, s: &Source) -> Result<Value> {
    if token.is_empty()
        || token
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\\'))
    {
        return Err(LOGIN);
    }
    let mut curl = command("curl");
    curl.args([
        "-q",
        "--silent",
        "--fail",
        "--max-time",
        "10",
        "--max-filesize",
        "2097152",
        "--proto",
        "=https",
        "--config",
        "-",
        "--url",
        url,
    ]);
    if post {
        curl.args(["-H", "Content-Type: application/json", "-d", "{}"]);
    }
    if !s.proxy.is_empty() {
        curl.args(["--proxy", &s.proxy]);
    }
    let header = format!("header = \"Authorization: Bearer {token}\"\n{kind}");
    serde_json::from_slice(&run(&mut curl, &header, false)?)
        .map_err(|_| "Check connection or sign in")
}

fn kiro_from_token_json(auth: &Value, s: &Source) -> Result<Value> {
    let token = auth["accessToken"].as_str().ok_or(LOGIN)?;
    let header = match auth["authMethod"].as_str() {
        Some("external_idp") => "header = \"TokenType: EXTERNAL_IDP\"\n",
        Some("IdC") => "header = \"TokenType: SSO_OIDC\"\n",
        _ => "",
    };
    let mut arn = if !s.account.trim().is_empty() {
        s.account.trim().to_string()
    } else {
        text(&auth["profileArn"])
    };
    if arn.is_empty() {
        for region in ["us-east-1", "eu-central-1"] {
            if let Ok(p) = http(
                &format!("https://management.{region}.kiro.dev/List-Available-Profiles"),
                token,
                header,
                true,
                s,
            ) {
                arn = text(&p["profiles"][0]["arn"]);
                if !arn.is_empty() {
                    break;
                }
            }
        }
    }
    let region = arn
        .split(':')
        .nth(3)
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .ok_or("Kiro profile missing")?;
    let encoded = arn.bytes().map(|b| format!("%{b:02X}")).collect::<String>();
    http(
        &format!(
            "https://management.{region}.kiro.dev/Get-Usage-Limits?origin=KIRO_CLI&resourceType=CREDIT&isEmailRequired=true&profileArn={encoded}"
        ),
        token,
        header,
        false,
        s,
    )
}

fn kiro(s: &Source, token_path_override: Option<&Path>) -> Result<Value> {
    let path = match token_path_override {
        Some(p) => p.to_path_buf(),
        None => kiro_default_auth_path().ok_or(LOGIN)?,
    };
    let auth = read_json(&path).map_err(|_| LOGIN)?;
    if auth["usageBreakdownList"].is_array() {
        return Ok(auth);
    }
    kiro_from_token_json(&auth, s)
}

fn run_codex_rpc(codex_home_override: Option<&Path>, profile: &str) -> Result<Value> {
    let mut client = command("codex");
    if let Some(dir) = codex_home_override {
        client.env("CODEX_HOME", dir);
    }
    if !profile.trim().is_empty() {
        client.args(["-p", profile.trim()]);
    }
    client.arg("app-server");
    let data = run(
        &mut client,
        concat!(
            "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"traffic-monitor\",\"version\":\"1\"}}}\n",
            "{\"method\":\"initialized\"}\n",
            "{\"id\":2,\"method\":\"account/rateLimits/read\",\"params\":null}\n"
        ),
        true,
    )?;
    serde_json::from_slice(&data).map_err(|_| LOGIN)
}

fn hub_token() -> Result<String> {
    if let Ok(t) = std::env::var("AGHUB_QUOTA_TOKEN") {
        return Ok(t);
    }
    #[cfg(target_os = "linux")]
    {
        let data = run(
            command("secret-tool").args([
                "lookup",
                "service",
                "traffic-monitor",
                "provider",
                "antigravity-hub",
            ]),
            "",
            false,
        )?;
        return String::from_utf8(data)
            .map(|s| s.trim().into())
            .map_err(|_| LOGIN);
    }
    #[cfg(not(target_os = "linux"))]
    Err("Set AGHUB_QUOTA_TOKEN for this session")
}

pub fn local_ag(s: &Source) -> Option<PathBuf> {
    if let Some(p) = s.effective_manual_path() {
        return Some(PathBuf::from(p));
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("AntigravityQuota/snapshot.json"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| path_home().ok().map(|h| h.join(".config")))
            .map(|p| p.join("AntigravityQuota/snapshot.json"))
            .filter(|p| p.exists())
    }
}

pub fn fetch(i: usize, s: &Source, hub: &str) -> Result<Quota> {
    let v = if let Some(manual) = s.effective_manual_path() {
        let path = Path::new(manual);
        match i {
            0 => {
                #[cfg(windows)]
                if path.file_name().is_some_and(|x| x == "vault.dat") {
                    return vault::read(path, s);
                }
                read_json(path)?
            }
            1 => {
                if path.is_dir() {
                    run_codex_rpc(Some(path), &s.account)?
                } else {
                    let parsed = read_json(path)?;
                    if parsed.get("rateLimits").is_some()
                        || parsed.get("primary").is_some()
                        || parsed.get("secondary").is_some()
                    {
                        parsed
                    } else {
                        // User picked a Codex `auth.json` file — point CODEX_HOME at its folder.
                        run_codex_rpc(path.parent(), &s.account)?
                    }
                }
            }
            2 => kiro(s, Some(path))?,
            3 => {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "yml" || ext == "yaml" {
                    let raw = std::fs::read_to_string(path).map_err(|_| MISSING)?;
                    let (_, tok_opt) = parse_gh_hosts_yml(&raw);
                    if let Some(tok) = tok_opt {
                        http(
                            "https://api.github.com/copilot_internal/user",
                            &tok,
                            "",
                            false,
                            s,
                        )?
                    } else {
                        let mut gh = command("gh");
                        if let Some(dir) = path.parent() {
                            gh.env("GH_CONFIG_DIR", dir);
                        }
                        gh.args(["auth", "token", "--hostname", "github.com"]);
                        if !s.account.is_empty() {
                            gh.args(["--user", &s.account]);
                        }
                        let data = run(&mut gh, "", false)?;
                        http(
                            "https://api.github.com/copilot_internal/user",
                            std::str::from_utf8(&data).map_err(|_| LOGIN)?.trim(),
                            "",
                            false,
                            s,
                        )?
                    }
                } else {
                    let parsed = read_json(path)?;
                    if parsed.get("quota_snapshots").is_some() || parsed.get("copilot_plan").is_some() {
                        parsed
                    } else if let Some(tok) = parsed["oauth_token"]
                        .as_str()
                        .or_else(|| parsed["github.com"]["oauth_token"].as_str())
                    {
                        http(
                            "https://api.github.com/copilot_internal/user",
                            tok,
                            "",
                            false,
                            s,
                        )?
                    } else {
                        parsed
                    }
                }
            }
            _ => return Err(MISSING),
        }
    } else {
        match i {
            0 if !hub.is_empty() => {
                if !hub.starts_with("https://") || hub.contains(['?', '#', '@']) {
                    return Err("Invalid Hub URL");
                }
                http(
                    &format!("{}/api/antigravity/widget/v1", hub.trim_end_matches('/')),
                    &hub_token()?,
                    "",
                    false,
                    s,
                )?
            }
            0 => read_json(&local_ag(s).ok_or("Choose Hub or snapshot")?)?,
            1 => run_codex_rpc(None, &s.account)?,
            2 => kiro(s, None)?,
            3 => {
                let mut gh = command("gh");
                gh.args(["auth", "token", "--hostname", "github.com"]);
                if !s.account.is_empty() {
                    gh.args(["--user", &s.account]);
                }
                let data = run(&mut gh, "", false)?;
                http(
                    "https://api.github.com/copilot_internal/user",
                    std::str::from_utf8(&data).map_err(|_| LOGIN)?.trim(),
                    "",
                    false,
                    s,
                )?
            }
            _ => return Err(MISSING),
        }
    };
    parse(i, &v, s, chrono::Utc::now().timestamp())
}

#[cfg(windows)]
mod vault;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_units_periods_and_unlimited() {
        let s = Source::default();
        // Codex: 5h session, weekly, monthly, and credits
        let q = parse(
            1,
            &json!({
                "rateLimits": {
                    "planType": "plus",
                    "primary": { "usedPercent": 18, "windowDurationMins": 300 },
                    "secondary": { "usedPercent": 42, "windowDurationMins": 10080 },
                    "monthly": { "usedPercent": 25, "windowDurationMins": 43200 },
                    "credits": { "balance": 150.0, "limit": 200.0 }
                }
            }),
            &s,
            1,
        )
        .unwrap();
        assert_eq!(q.buckets.len(), 4);
        assert_eq!(q.buckets[0].period, BucketPeriod::Session);
        assert_eq!(q.buckets[0].remaining.map(|x| (100. * x).round()), Some(82.));
        assert_eq!(q.buckets[1].period, BucketPeriod::Weekly);
        assert_eq!(q.buckets[1].key, "codex_wk");
        assert_eq!(q.buckets[2].period, BucketPeriod::Monthly);
        assert_eq!(q.buckets[2].key, "codex_mo");
        assert_eq!(q.buckets[3].period, BucketPeriod::Bonus);
        assert_eq!(q.buckets[3].amounts, Some((50., 200.)));

        // Kiro: monthly credits + bonus trial + overage
        let q = parse(
            2,
            &json!({
                "usageBreakdownList": [{
                    "usageLimit": 2000,
                    "currentUsageWithPrecision": 135.1,
                    "freeTrialInfo": { "usageLimit": 500, "currentUsage": 100, "freeTrialStatus": "ACTIVE" },
                    "currentOverages": 12.0,
                    "overageCap": 100.0
                }],
                "overageConfiguration": { "overageStatus": "ENABLED" }
            }),
            &s,
            1,
        )
        .unwrap();
        assert_eq!(q.buckets.len(), 3);
        assert_eq!(q.buckets[0].period, BucketPeriod::Monthly);
        assert_eq!(q.buckets[0].amounts, Some((135.1, 2000.)));
        assert_eq!(q.buckets[1].period, BucketPeriod::Bonus);
        assert_eq!(q.buckets[2].period, BucketPeriod::Overage);

        // Copilot: monthly + unlimited + weekly
        let q = parse(
            3,
            &json!({
                "quota_snapshots": {
                    "chat": { "unlimited": true },
                    "completions": { "remaining": 0, "entitlement": 5 },
                    "weekly": { "remaining": 40, "entitlement": 100 }
                }
            }),
            &s,
            1,
        )
        .unwrap();
        assert!(q.buckets[0].unlimited);
        assert_eq!(q.buckets[1].period, BucketPeriod::Monthly);
        assert_eq!(q.buckets[1].remaining, Some(0.));
        assert_eq!(q.buckets[2].period, BucketPeriod::Weekly);
    }

    #[test]
    fn ag_selects_active_and_parses_monthly_too() {
        let v = json!({
            "schema_version": 1,
            "accounts": [
                { "id": "wrong", "g_5h": 1 },
                { "is_active": true, "id": "chosen", "g_5h": 0.3, "g_wk": 0.7, "g_mo": 0.85, "has_claude": false, "c_5h": 0.9 }
            ]
        });
        let q = parse(0, &v, &Source::default(), 800).unwrap();
        assert!(q.id.starts_with("chosen"));
        assert_eq!(q.buckets.len(), 3);
        assert_eq!(q.buckets[2].key, "g_mo");
        assert_eq!(q.buckets[2].period, BucketPeriod::Monthly);
        assert_eq!(q.status, "Stale");
    }

    #[test]
    fn credential_parsers_extract_users_and_profiles() {
        let hosts = "\
github.com:
    git_protocol: https
    users:
        ayush1920:
        work-user:
    user: ayush1920
";
        let (users, tok) = parse_gh_hosts_yml(hosts);
        assert_eq!(users, vec!["ayush1920", "work-user"]);
        assert!(tok.is_none());

        let codex_cfg = "\
model = \"o3\"
[profiles.work]
model = \"gpt-5\"
[profiles.personal]
model = \"gpt-5\"
";
        let profs = parse_codex_profiles_toml(codex_cfg);
        assert_eq!(profs, vec!["work", "personal"]);
    }
}
