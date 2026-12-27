use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub theme: Option<String>,
    pub lang: Option<String>,
    pub settings: bool,
    pub uninstall: bool,
    pub quit: bool,
    pub config_dir: Option<PathBuf>,
    pub headless_smoke_ms: Option<u64>,
}

impl CliArgs {
    pub fn parse_env() -> Self {
        Self::parse(std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()))
    }

    /// Parses CLI arguments according to `rustyfiles/docs/addons.md`:
    /// - Known flags: `--theme <v>`, `--lang <v>`, `--settings`, `--uninstall`, `--quit`,
    ///   `--config-dir <path>`, `--headless-smoke <ms>` (plus `--flag=value` variants).
    /// - Unknown arguments are quietly ignored so future host flags never break launch.
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let tokens: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut out = Self::default();
        let mut i = 0usize;

        while i < tokens.len() {
            let tok = tokens[i].as_str();
            if tok == "--settings" {
                out.settings = true;
            } else if tok == "--uninstall" {
                out.uninstall = true;
            } else if tok == "--quit" {
                out.quit = true;
            } else if let Some(val) = tok.strip_prefix("--theme=") {
                if !val.is_empty() {
                    out.theme = Some(val.to_string());
                }
            } else if tok == "--theme" {
                if let Some(next) = tokens.get(i + 1)
                    && !next.starts_with("--")
                {
                    out.theme = Some(next.clone());
                    i += 1;
                }
            } else if let Some(val) = tok.strip_prefix("--lang=") {
                if !val.is_empty() {
                    out.lang = Some(val.to_string());
                }
            } else if tok == "--lang" {
                if let Some(next) = tokens.get(i + 1)
                    && !next.starts_with("--")
                {
                    out.lang = Some(next.clone());
                    i += 1;
                }
            } else if let Some(val) = tok.strip_prefix("--config-dir=") {
                if !val.is_empty() {
                    out.config_dir = Some(PathBuf::from(val));
                }
            } else if tok == "--config-dir" {
                if let Some(next) = tokens.get(i + 1)
                    && !next.starts_with("--")
                {
                    out.config_dir = Some(PathBuf::from(next));
                    i += 1;
                }
            } else if let Some(val) = tok.strip_prefix("--headless-smoke=") {
                if let Ok(ms) = val.parse::<u64>() {
                    out.headless_smoke_ms = Some(ms);
                }
            } else if tok == "--headless-smoke" {
                if let Some(next) = tokens.get(i + 1)
                    && let Ok(ms) = next.parse::<u64>()
                {
                    out.headless_smoke_ms = Some(ms);
                    i += 1;
                }
            }
            // Unknown flags / positional tokens are quietly ignored per addons.md.
            i += 1;
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_known_flags_and_ignores_unknown() {
        let args = CliArgs::parse([
            "--theme",
            "dark",
            "--unknown-flag",
            "ignored_val",
            "--lang=en-US",
            "--settings",
            "--config-dir",
            r"C:\Temp\tm_test",
            "--another-future-flag=123",
            "--headless-smoke",
            "500",
        ]);
        assert_eq!(args.theme.as_deref(), Some("dark"));
        assert_eq!(args.lang.as_deref(), Some("en-US"));
        assert!(args.settings);
        assert!(!args.quit);
        assert!(!args.uninstall);
        assert_eq!(args.config_dir, Some(PathBuf::from(r"C:\Temp\tm_test")));
        assert_eq!(args.headless_smoke_ms, Some(500));
    }

    #[test]
    fn cli_handles_quit_and_uninstall() {
        let quit = CliArgs::parse(["--quit"]);
        assert!(quit.quit);
        assert!(!quit.uninstall);

        let uninstall = CliArgs::parse(["--uninstall", "--theme=black"]);
        assert!(uninstall.uninstall);
        assert_eq!(uninstall.theme.as_deref(), Some("black"));
    }
}
