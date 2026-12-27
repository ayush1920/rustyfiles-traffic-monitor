use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::app_config::ConfigError;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl DockRect {
    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub const fn is_valid(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockMonitorState {
    pub is_home: bool,
    pub away: bool,
    pub dpi_scale: f32,
    pub work_area: DockRect,
    pub left_island: Option<DockRect>,
    pub middle_island: Option<DockRect>,
    pub right_island: Option<DockRect>,
}

/// Dock geometry & state exported by `rustyfiles` (`dock-state.json`) per SPEC §4.3.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockState {
    pub version: u32,
    pub pid: u32,
    pub running: bool,
    pub edge: String,
    pub away: bool,
    pub autohide: bool,
    pub unified: bool,
    pub merged: bool,
    pub dpi_scale: f32,
    pub work_area: DockRect,
    pub left_island: Option<DockRect>,
    pub middle_island: Option<DockRect>,
    pub right_island: Option<DockRect>,
    pub monitors: Vec<DockMonitorState>,
}

impl DockState {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn from_json_str(text: &str) -> Result<Self, ConfigError> {
        Ok(serde_json::from_str(text)?)
    }

    pub fn home_monitor(&self) -> Option<&DockMonitorState> {
        self.monitors
            .iter()
            .find(|m| m.is_home)
            .or_else(|| self.monitors.first())
    }
}

/// Resolves `dock-state.json` beside `look.json` (or `<exe_dir>/../../dock-state.json`).
pub fn resolve_dock_state_path(
    look_path: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(lp) = look_path
        && let Some(parent) = lp.parent()
    {
        return Some(parent.join("dock-state.json"));
    }
    let dir = exe_dir?;
    Some(dir.parent()?.parent()?.join("dock-state.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dock_state_with_nullable_islands_and_unified_flags() {
        let json = r#"{
            "version": 1,
            "pid": 12345,
            "running": true,
            "edge": "bottom",
            "away": false,
            "autohide": false,
            "unified": true,
            "merged": false,
            "dpi_scale": 1.25,
            "work_area": { "left": 0, "top": 0, "right": 1920, "bottom": 1080 },
            "left_island": { "left": 12, "top": 1020, "right": 260, "bottom": 1068 },
            "middle_island": null,
            "right_island": { "left": 1520, "top": 1020, "right": 1908, "bottom": 1068 },
            "monitors": [
                {
                    "is_home": true,
                    "away": false,
                    "dpi_scale": 1.25,
                    "work_area": { "left": 0, "top": 0, "right": 1920, "bottom": 1080 },
                    "left_island": { "left": 12, "top": 1020, "right": 260, "bottom": 1068 },
                    "middle_island": null,
                    "right_island": { "left": 1520, "top": 1020, "right": 1908, "bottom": 1068 }
                }
            ]
        }"#;
        let ds = DockState::from_json_str(json).unwrap();
        assert_eq!(ds.version, 1);
        assert_eq!(ds.pid, 12345);
        assert!(ds.running);
        assert!(ds.unified);
        assert!(!ds.merged);
        assert!(ds.middle_island.is_none());
        assert_eq!(ds.right_island.unwrap().left, 1520);
        assert!(ds.home_monitor().unwrap().is_home);
    }
}
