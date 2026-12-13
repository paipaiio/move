use crate::planner::{MigrationPlan, StepAction};
use crate::runner::run_shell_command;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Pending,
    Succeeded,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRecord {
    pub id: String,
    pub status: StepStatus,
    pub command: Option<String>,
    pub error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreState {
    pub manifest_path: String,
    pub updated_at: DateTime<Utc>,
    pub records: BTreeMap<String, StepRecord>,
}

impl RestoreState {
    pub fn new(manifest_path: &str) -> Self {
        Self {
            manifest_path: manifest_path.to_string(),
            updated_at: Utc::now(),
            records: BTreeMap::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read restore state {}", path.display()))?;
        let state: Self = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse restore state {}", path.display()))?;
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let raw = serde_json::to_string_pretty(self)?;
        std::fs::write(path, raw)?;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct ExecutionSummary {
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    pub resumed_skipped: usize,
    pub failures: Vec<(String, String)>,
}

pub fn execute_plan<F>(
    plan: &MigrationPlan,
    manifest_path: &str,
    state_path: &Path,
    dry_run: bool,
    resume: bool,
    mut on_progress: F,
) -> Result<ExecutionSummary>
where
    F: FnMut(usize, usize, &str, StepStatus, Option<&str>),
{
    let mut state = if resume && state_path.exists() {
        RestoreState::load(state_path)?
    } else {
        RestoreState::new(manifest_path)
    };

    let mut summary = ExecutionSummary::default();
    let total = plan.steps.len();

    for (idx, step) in plan.steps.iter().enumerate() {
        // Resume support: skip already succeeded steps.
        if resume {
            if let Some(prev) = state.records.get(&step.id) {
                if prev.status == StepStatus::Succeeded {
                    summary.resumed_skipped += 1;
                    on_progress(
                        idx + 1,
                        total,
                        &step.source_name,
                        StepStatus::Skipped,
                        Some("已完成（断点续传跳过）"),
                    );
                    continue;
                }
            }
        }

        if step.action != StepAction::Install {
            summary.skipped += 1;
            state.records.insert(
                step.id.clone(),
                StepRecord {
                    id: step.id.clone(),
                    status: StepStatus::Skipped,
                    command: step.command.clone(),
                    error: Some(step.reason.clone()),
                    updated_at: Utc::now(),
                },
            );
            on_progress(
                idx + 1,
                total,
                &step.source_name,
                StepStatus::Skipped,
                Some(&step.reason),
            );
            continue;
        }

        let Some(cmd) = step.command.as_deref() else {
            summary.skipped += 1;
            continue;
        };

        if dry_run {
            summary.succeeded += 1;
            on_progress(
                idx + 1,
                total,
                &step.source_name,
                StepStatus::Succeeded,
                Some(&format!("[DRY-RUN] {cmd}")),
            );
            continue;
        }

        match run_shell_command(cmd) {
            Ok(res) if res.success => {
                summary.succeeded += 1;
                state.records.insert(
                    step.id.clone(),
                    StepRecord {
                        id: step.id.clone(),
                        status: StepStatus::Succeeded,
                        command: Some(cmd.to_string()),
                        error: None,
                        updated_at: Utc::now(),
                    },
                );
                on_progress(
                    idx + 1,
                    total,
                    &step.source_name,
                    StepStatus::Succeeded,
                    None,
                );
            }
            Ok(res) => {
                let err_msg = res
                    .stderr
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("command exited with non-zero status")
                    .to_string();
                summary.failed += 1;
                summary
                    .failures
                    .push((step.source_name.clone(), err_msg.clone()));
                state.records.insert(
                    step.id.clone(),
                    StepRecord {
                        id: step.id.clone(),
                        status: StepStatus::Failed,
                        command: Some(cmd.to_string()),
                        error: Some(err_msg.clone()),
                        updated_at: Utc::now(),
                    },
                );
                on_progress(
                    idx + 1,
                    total,
                    &step.source_name,
                    StepStatus::Failed,
                    Some(&err_msg),
                );
            }
            Err(err) => {
                let err_msg = err.to_string();
                summary.failed += 1;
                summary
                    .failures
                    .push((step.source_name.clone(), err_msg.clone()));
                state.records.insert(
                    step.id.clone(),
                    StepRecord {
                        id: step.id.clone(),
                        status: StepStatus::Failed,
                        command: Some(cmd.to_string()),
                        error: Some(err_msg.clone()),
                        updated_at: Utc::now(),
                    },
                );
                on_progress(
                    idx + 1,
                    total,
                    &step.source_name,
                    StepStatus::Failed,
                    Some(&err_msg),
                );
            }
        }

        state.updated_at = Utc::now();
        if !dry_run {
            let _ = state.save(state_path);
        }
    }

    Ok(summary)
}
