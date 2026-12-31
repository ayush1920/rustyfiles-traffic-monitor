use serde::{Deserialize, Serialize};

pub const PLATFORMS: [&str; 4] = ["Antigravity", "Codex", "Kiro", "Copilot"];

/// How credentials / quota snapshot sources are located for a built-in AI provider.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialMode {
    /// Automatically discover CLI credentials, local cache/snapshot, or Hub configuration.
    #[default]
    Auto,
    /// Use a user-specified credential file, snapshot JSON, or profile override.
    Manual,
}

/// Time window / billing classification of an AI provider quota bucket.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BucketPeriod {
    /// Rolling session window (e.g. 5h rate limit).
    #[default]
    Session,
    /// Weekly limit window.
    Weekly,
    /// Monthly / billing-cycle limit window.
    Monthly,
    /// Free trial / bonus credit pool.
    Bonus,
    /// Pay-as-you-go overage cap.
    Overage,
}

/// Declarative feature bitmask describing what options and quota views a provider supports.
/// Allows unifying shared options (weekly/monthly/amounts/bars/resets) while preserving
/// provider-specific capabilities (such as Antigravity Smart Mode or Kiro Overage) and
/// making it trivial to register future providers.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderFeatures(pub u32);

impl ProviderFeatures {
    pub const SESSION_WINDOW: u32 = 1 << 0;
    pub const WEEKLY_WINDOW: u32 = 1 << 1;
    pub const MONTHLY_WINDOW: u32 = 1 << 2;
    pub const AMOUNTS: u32 = 1 << 3;
    pub const OVERAGE: u32 = 1 << 4;
    pub const DYNAMIC_SWITCHING: u32 = 1 << 5;
    pub const ACCOUNT_PICKER: u32 = 1 << 6;
    pub const HUB_URL: u32 = 1 << 7;
    pub const PROXY: u32 = 1 << 8;

    pub const fn has(self, flag: u32) -> bool {
        (self.0 & flag) != 0
    }
}

/// Static description of a known quota bucket exposed by a provider.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BucketSpec {
    pub key: &'static str,
    pub short_label: &'static str,
    pub display_name: &'static str,
    pub period: BucketPeriod,
}

/// Static credential & account discovery metadata shown in Settings -> Plugins.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ProviderAuthSpec {
    pub auto_summary: &'static str,
    pub manual_hint: &'static str,
    pub file_filter: &'static str,
    pub account_label: &'static str,
    pub account_placeholder: &'static str,
}

/// Extensible capability descriptor assigned to each built-in AI provider.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ProviderCapability {
    pub index: usize,
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_refresh_seconds: u32,
    pub features: ProviderFeatures,
    pub buckets: &'static [BucketSpec],
    pub auth: ProviderAuthSpec,
}

const ANTIGRAVITY_BUCKETS: &[BucketSpec] = &[
    BucketSpec { key: "g_5h", short_label: "G", display_name: "Gemini 5h", period: BucketPeriod::Session },
    BucketSpec { key: "g_wk", short_label: "Wk", display_name: "Gemini Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "g_mo", short_label: "Mo", display_name: "Gemini Monthly", period: BucketPeriod::Monthly },
    BucketSpec { key: "c_5h", short_label: "C", display_name: "Claude 5h", period: BucketPeriod::Session },
    BucketSpec { key: "c_wk", short_label: "Wk", display_name: "Claude Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "c_mo", short_label: "Mo", display_name: "Claude Monthly", period: BucketPeriod::Monthly },
    BucketSpec { key: "a_wk", short_label: "A", display_name: "Argon Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "a_mo", short_label: "A Mo", display_name: "Argon Monthly", period: BucketPeriod::Monthly },
];

const CODEX_BUCKETS: &[BucketSpec] = &[
    BucketSpec { key: "primary", short_label: "5h", display_name: "Codex 5h", period: BucketPeriod::Session },
    BucketSpec { key: "codex_wk", short_label: "Wk", display_name: "Codex Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "codex_mo", short_label: "Mo", display_name: "Codex Monthly", period: BucketPeriod::Monthly },
    BucketSpec { key: "codex_credits", short_label: "Cr", display_name: "Codex Credits", period: BucketPeriod::Bonus },
];

const KIRO_BUCKETS: &[BucketSpec] = &[
    BucketSpec { key: "credits", short_label: "Kiro", display_name: "Kiro Monthly Credits", period: BucketPeriod::Monthly },
    BucketSpec { key: "bonus", short_label: "Bonus", display_name: "Kiro Bonus / Trial", period: BucketPeriod::Bonus },
    BucketSpec { key: "kiro_wk", short_label: "Wk", display_name: "Kiro Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "overage", short_label: "Ov", display_name: "Kiro Overage", period: BucketPeriod::Overage },
];

const COPILOT_BUCKETS: &[BucketSpec] = &[
    BucketSpec { key: "premium_interactions", short_label: "Prem", display_name: "Premium Monthly", period: BucketPeriod::Monthly },
    BucketSpec { key: "chat", short_label: "Chat", display_name: "Copilot Chat", period: BucketPeriod::Monthly },
    BucketSpec { key: "completions", short_label: "Comp", display_name: "Completions", period: BucketPeriod::Monthly },
    BucketSpec { key: "copilot_wk", short_label: "Wk", display_name: "Copilot Weekly", period: BucketPeriod::Weekly },
    BucketSpec { key: "overage", short_label: "Ov", display_name: "Copilot Overage", period: BucketPeriod::Overage },
];

/// Unified provider registry mapping every built-in provider to its exact supported features.
pub const PROVIDER_CAPABILITIES: [ProviderCapability; 4] = [
    ProviderCapability {
        index: 0,
        id: "antigravity",
        name: "Antigravity",
        description: "Gemini, Claude & Argon session, weekly, and monthly quota tracking with dynamic switching",
        default_refresh_seconds: 300,
        features: ProviderFeatures(
            ProviderFeatures::SESSION_WINDOW
                | ProviderFeatures::WEEKLY_WINDOW
                | ProviderFeatures::MONTHLY_WINDOW
                | ProviderFeatures::DYNAMIC_SWITCHING
                | ProviderFeatures::ACCOUNT_PICKER
                | ProviderFeatures::HUB_URL
                | ProviderFeatures::PROXY,
        ),
        buckets: ANTIGRAVITY_BUCKETS,
        auth: ProviderAuthSpec {
            auto_summary: "Auto: %LOCALAPPDATA%\\AntigravityQuota\\snapshot.json (or Hub URL)",
            manual_hint: "Pick snapshot.json or vault.dat",
            file_filter: "Snapshot / Vault (*.json;*.dat)",
            account_label: "Profile",
            account_placeholder: "Auto active profile (or choose profile ID)",
        },
    },
    ProviderCapability {
        index: 1,
        id: "codex",
        name: "Codex",
        description: "OpenAI Codex CLI 5h session, weekly, monthly, and credit limits",
        default_refresh_seconds: 60,
        features: ProviderFeatures(
            ProviderFeatures::SESSION_WINDOW
                | ProviderFeatures::WEEKLY_WINDOW
                | ProviderFeatures::MONTHLY_WINDOW
                | ProviderFeatures::AMOUNTS
                | ProviderFeatures::ACCOUNT_PICKER,
        ),
        buckets: CODEX_BUCKETS,
        auth: ProviderAuthSpec {
            auto_summary: "Auto: codex CLI using ~/.codex/auth.json",
            manual_hint: "Pick ~/.codex/auth.json, custom CODEX_HOME auth.json, or snapshot JSON",
            file_filter: "Codex Auth / Snapshot (*.json)",
            account_label: "Codex Profile",
            account_placeholder: "Optional profile from ~/.codex/config.toml",
        },
    },
    ProviderCapability {
        index: 2,
        id: "kiro",
        name: "Kiro",
        description: "Kiro IDE monthly credit balance, bonus trial, weekly & overage cap tracking",
        default_refresh_seconds: 60,
        features: ProviderFeatures(
            ProviderFeatures::MONTHLY_WINDOW
                | ProviderFeatures::WEEKLY_WINDOW
                | ProviderFeatures::AMOUNTS
                | ProviderFeatures::OVERAGE
                | ProviderFeatures::ACCOUNT_PICKER
                | ProviderFeatures::PROXY,
        ),
        buckets: KIRO_BUCKETS,
        auth: ProviderAuthSpec {
            auto_summary: "Auto: ~/.aws/sso/cache/kiro-auth-token.json",
            manual_hint: "Pick kiro-auth-token.json or Kiro usage snapshot JSON",
            file_filter: "Kiro Auth / Snapshot (*.json)",
            account_label: "Profile ARN",
            account_placeholder: "Optional Kiro profile ARN override",
        },
    },
    ProviderCapability {
        index: 3,
        id: "copilot",
        name: "Copilot",
        description: "GitHub Copilot monthly Premium, Chat, Completions & overage quotas",
        default_refresh_seconds: 60,
        features: ProviderFeatures(
            ProviderFeatures::MONTHLY_WINDOW
                | ProviderFeatures::WEEKLY_WINDOW
                | ProviderFeatures::AMOUNTS
                | ProviderFeatures::OVERAGE
                | ProviderFeatures::ACCOUNT_PICKER
                | ProviderFeatures::PROXY,
        ),
        buckets: COPILOT_BUCKETS,
        auth: ProviderAuthSpec {
            auto_summary: "Auto: GitHub CLI (`gh auth token`) & hosts.yml",
            manual_hint: "Pick gh hosts.yml, apps.json, or Copilot snapshot JSON",
            file_filter: "Copilot Auth / Snapshot (*.yml;*.yaml;*.json)",
            account_label: "GitHub Account",
            account_placeholder: "Optional GitHub username (from `gh auth status`)",
        },
    },
];

pub fn provider_capabilities() -> &'static [ProviderCapability] {
    &PROVIDER_CAPABILITIES
}

pub fn provider_capability(index: usize) -> Option<&'static ProviderCapability> {
    PROVIDER_CAPABILITIES.get(index)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub enabled: bool,
    pub show_icon: bool,
    pub credential_mode: CredentialMode,
    /// Optional explicit credential or token file path when `credential_mode == Manual`
    /// (e.g. custom `auth.json`, `kiro-auth-token.json`, `hosts.yml`, `vault.dat`, or `snapshot.json`).
    pub credentials_path: String,
    pub account: String,
    pub snapshot: String,
    pub proxy: String,
    pub refresh_seconds: u32,
    pub hidden: Vec<String>,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            enabled: false,
            show_icon: true,
            credential_mode: CredentialMode::Auto,
            credentials_path: String::new(),
            account: String::new(),
            snapshot: String::new(),
            proxy: String::new(),
            refresh_seconds: 60,
            hidden: Vec::new(),
        }
    }
}

impl Source {
    /// Returns the active manual override file path (`credentials_path` or legacy `snapshot`) when set.
    pub fn effective_manual_path(&self) -> Option<&str> {
        let primary = self.credentials_path.trim();
        if !primary.is_empty() {
            return Some(primary);
        }
        let legacy = self.snapshot.trim();
        if !legacy.is_empty() {
            return Some(legacy);
        }
        None
    }

    pub fn uses_manual_credentials(&self) -> bool {
        self.credential_mode == CredentialMode::Manual || self.effective_manual_path().is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub style: u8,
    pub smart_mode: bool,
    pub hide_weekly: bool,
    pub hide_monthly: bool,
    pub hide_reset: bool,
    pub short_reset: bool,
    pub hide_labels: bool,
    pub align_columns: bool,
    pub tabular_digits: bool,
    pub dim_secondary: bool,
    pub hide_percent: bool,
    pub count_up: bool,
    pub show_amounts: bool,
    pub show_overage: bool,
    pub two_lines: bool,
    pub show_account: bool,
    pub labels: std::collections::BTreeMap<String, String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: 1,
            smart_mode: false,
            hide_weekly: false,
            hide_monthly: false,
            hide_reset: false,
            short_reset: false,
            hide_labels: false,
            align_columns: true,
            tabular_digits: true,
            dim_secondary: true,
            hide_percent: false,
            count_up: false,
            show_amounts: false,
            show_overage: true,
            two_lines: true,
            show_account: false,
            labels: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Providers {
    pub sources: [Source; 4],
    pub options: [Options; 4],
    pub order: Vec<usize>,
    pub hub_url: String,
    pub plugins: Vec<String>,
    pub plugin_options: std::collections::BTreeMap<String, String>,
}

impl Default for Providers {
    fn default() -> Self {
        Self {
            sources: std::array::from_fn(|i| Source {
                show_icon: true,
                refresh_seconds: PROVIDER_CAPABILITIES[i].default_refresh_seconds,
                ..Source::default()
            }),
            options: Default::default(),
            order: vec![0, 1, 2, 3],
            hub_url: String::new(),
            plugins: vec![],
            plugin_options: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_registry_covers_all_providers_with_expected_features() {
        let caps = provider_capabilities();
        assert_eq!(caps.len(), PLATFORMS.len());
        // Antigravity exclusively carries dynamic switching + Hub URL + session/weekly/monthly
        assert!(caps[0].features.has(ProviderFeatures::DYNAMIC_SWITCHING));
        assert!(caps[0].features.has(ProviderFeatures::WEEKLY_WINDOW));
        assert!(caps[0].features.has(ProviderFeatures::MONTHLY_WINDOW));
        assert!(caps[0].features.has(ProviderFeatures::HUB_URL));

        // Codex carries session + weekly + monthly + amounts, NOT dynamic switching
        assert!(!caps[1].features.has(ProviderFeatures::DYNAMIC_SWITCHING));
        assert!(caps[1].features.has(ProviderFeatures::SESSION_WINDOW));
        assert!(caps[1].features.has(ProviderFeatures::WEEKLY_WINDOW));
        assert!(caps[1].features.has(ProviderFeatures::MONTHLY_WINDOW));

        // Kiro & Copilot preserve amounts + overage + monthly/weekly
        assert!(caps[2].features.has(ProviderFeatures::OVERAGE));
        assert!(caps[2].features.has(ProviderFeatures::AMOUNTS));
        assert!(caps[2].features.has(ProviderFeatures::MONTHLY_WINDOW));
        assert!(caps[3].features.has(ProviderFeatures::AMOUNTS));
        assert!(caps[3].features.has(ProviderFeatures::MONTHLY_WINDOW));
        assert!(caps[3].features.has(ProviderFeatures::OVERAGE));
    }
}
