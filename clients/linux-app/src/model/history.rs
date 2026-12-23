//! Task history model, persistence (`history.json`, cap 200, atomic write),
//! search filtering and log copy.

use crate::model::settings::atomic_write;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_HISTORY: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Done,
    Active,
    Waiting,
    #[default]
    Todo,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub line: String,
    pub text: String,
    pub status: StepStatus,
    pub ok: bool,
    #[serde(default)]
    pub via: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub see: Option<u64>,
    #[serde(default)]
    pub send: Option<u64>,
    #[serde(default)]
    pub think: Option<u64>,
    #[serde(default)]
    pub act: Option<u64>,
    #[serde(default)]
    pub app: Option<u64>,
    #[serde(default)]
    pub check: Option<u64>,
    #[serde(default, rename = "waitedMs")]
    pub waited_ms: Option<u64>,
}

impl Step {
    pub fn clocks(&self) -> [u64; 6] {
        [
            self.see.unwrap_or(0),
            self.send.unwrap_or(0),
            self.think.unwrap_or(0),
            self.act.unwrap_or(0),
            self.app.unwrap_or(0),
            self.check.unwrap_or(0),
        ]
    }

    pub fn total_ms(&self) -> u64 {
        self.clocks().iter().sum()
    }

    pub fn with_clocks(mut self, c: [u64; 6]) -> Self {
        self.see = Some(c[0]);
        self.send = Some(c[1]);
        self.think = Some(c[2]);
        self.act = Some(c[3]);
        self.app = Some(c[4]);
        self.check = Some(c[5]);
        self
    }

    pub fn clock_tooltip(&self) -> String {
        let names = ["See", "Send", "Think", "Act", "App", "Check"];
        let c = self.clocks();
        names
            .iter()
            .zip(c.iter())
            .map(|(n, v)| format!("{n} {v} ms"))
            .collect::<Vec<_>>()
            .join("  ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub title: String,
    /// `"active"`, `"queued"`, `"done"`, `"stopped"`.
    pub state: String,
    /// Unix timestamp in seconds.
    pub started: f64,
    #[serde(default)]
    pub ended: Option<f64>,
    pub mode: String,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl TaskRecord {
    pub fn is_active(&self) -> bool {
        self.state == "active"
    }

    pub fn is_done(&self) -> bool {
        self.state == "done"
    }

    pub fn duration_secs(&self, now_unix: f64) -> f64 {
        let end = self.ended.unwrap_or(now_unix);
        (end - self.started).max(0.0)
    }

    pub fn total_waited_ms(&self) -> u64 {
        self.steps.iter().filter_map(|s| s.waited_ms).sum()
    }

    pub fn copy_log(&self) -> String {
        self.steps
            .iter()
            .map(|s| match &s.error {
                Some(err) if !s.ok && !err.is_empty() => {
                    format!("{}\t{:.2} s\tERROR: {err}", s.line, s.total_ms() as f64 / 1000.0)
                }
                _ => format!("{}\t{:.2} s", s.line, s.total_ms() as f64 / 1000.0),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn load_history(path: &Path) -> Vec<TaskRecord> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<TaskRecord>>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_history(path: &Path, tasks: &[TaskRecord]) -> std::io::Result<()> {
    let capped = if tasks.len() > MAX_HISTORY {
        &tasks[..MAX_HISTORY]
    } else {
        tasks
    };
    let json = serde_json::to_string_pretty(capped)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write(path, json.as_bytes())
}

/// Filter tasks by case-insensitive title substring.
pub fn filter_tasks<'a>(tasks: &'a [TaskRecord], query: &str) -> Vec<&'a TaskRecord> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return tasks.iter().collect();
    }
    tasks
        .iter()
        .filter(|t| t.title.to_ascii_lowercase().contains(&q))
        .collect()
}

/// Resolve the active detail selection: keeps `selected_id` only if it is visible
/// in `filtered`, otherwise picks the first non-active visible task, else the first.
pub fn resolve_selection<'a>(
    filtered: &[&'a TaskRecord],
    selected_id: Option<&str>,
) -> Option<&'a TaskRecord> {
    if let Some(id) = selected_id
        && let Some(found) = filtered.iter().find(|t| t.id == id)
    {
        return Some(*found);
    }
    filtered
        .iter()
        .find(|t| !t.is_active())
        .or_else(|| filtered.first())
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_task(id: &str, title: &str, state: &str) -> TaskRecord {
        TaskRecord {
            id: id.into(),
            title: title.into(),
            state: state.into(),
            started: 1000.0,
            ended: Some(1010.0),
            mode: "background".into(),
            notes: vec![],
            steps: vec![],
        }
    }

    #[test]
    fn history_caps_at_200_and_saves_atomically() {
        let dir = std::env::temp_dir().join(format!("ff-hist-test-{}", std::process::id()));
        let path = dir.join("history.json");
        let tasks: Vec<TaskRecord> = (0..250)
            .map(|i| mk_task(&i.to_string(), &format!("Task {i}"), "done"))
            .collect();
        save_history(&path, &tasks).unwrap();
        let loaded = load_history(&path);
        assert_eq!(loaded.len(), 200);
        assert_eq!(loaded[0].id, "0");
        assert_eq!(loaded[199].id, "199");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_selection_ignores_selection_hidden_by_search() {
        let tasks = vec![
            mk_task("9", "Search for Jev", "active"),
            mk_task("8", "Search for Jev", "done"),
            mk_task("7", "Rename deck", "done"),
        ];
        let all = filter_tasks(&tasks, "");
        assert_eq!(resolve_selection(&all, None).unwrap().id, "8");
        let filtered = filter_tasks(&tasks, "deck");
        assert_eq!(resolve_selection(&filtered, Some("8")).unwrap().id, "7");
        assert!(resolve_selection(&filter_tasks(&tasks, "nomatch"), Some("8")).is_none());
    }
}
