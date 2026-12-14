use crate::planner::{ExecSpec, MigrationPlan, StepAction};
use crate::runner::{run_shell_command, run_structured};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Pending,
    Running,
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
    pub already_installed: usize,
    pub resumed_skipped: usize,
    pub failures: Vec<(String, String)>,
}

pub struct ExecuteOptions {
    pub dry_run: bool,
    pub resume: bool,
    pub verbose: bool,
}

pub fn execute_plan<F>(
    plan: &MigrationPlan,
    manifest_path: &str,
    state_path: &Path,
    opts: ExecuteOptions,
    mut on_progress: F,
) -> Result<ExecutionSummary>
where
    F: FnMut(usize, usize, &str, StepStatus, Option<&str>),
{
    let mut state = if opts.resume && state_path.exists() {
        RestoreState::load(state_path)?
    } else {
        RestoreState::new(manifest_path)
    };

    let mut summary = ExecutionSummary::default();
    let total = plan.steps.len();

    for (idx, step) in plan.steps.iter().enumerate() {
        if opts.resume {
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

        if step.action == StepAction::AlreadyInstalled {
            summary.already_installed += 1;
            on_progress(
                idx + 1,
                total,
                &step.source_name,
                StepStatus::Skipped,
                Some("本机已安装，自动跳过"),
            );
            continue;
        }

        if step.action != StepAction::Install {
            summary.skipped += 1;
            state.records.insert(
                step.id.clone(),
                StepRecord {
                    id: step.id.clone(),
                    status: StepStatus::Skipped,
                    command: step.command_preview(),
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

        let Some(exec) = &step.exec else {
            summary.skipped += 1;
            continue;
        };
        let cmd_display = exec.display_command();

        if opts.dry_run {
            summary.succeeded += 1;
            on_progress(
                idx + 1,
                total,
                &step.source_name,
                StepStatus::Succeeded,
                Some(&format!("[DRY-RUN] {cmd_display}")),
            );
            continue;
        }

        on_progress(
            idx + 1,
            total,
            &step.source_name,
            StepStatus::Running,
            Some(&cmd_display),
        );

        let result = match exec {
            ExecSpec::Structured { program, args } => run_structured(program, args, opts.verbose),
            ExecSpec::Shell { command } => run_shell_command(command, opts.verbose),
        };

        match result {
            Ok(res) if res.success => {
                summary.succeeded += 1;
                state.records.insert(
                    step.id.clone(),
                    StepRecord {
                        id: step.id.clone(),
                        status: StepStatus::Succeeded,
                        command: Some(cmd_display),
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
                    .or_else(|| res.stdout.lines().rev().find(|l| !l.trim().is_empty()))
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
                        command: Some(cmd_display),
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
                        command: Some(cmd_display),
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
        if !opts.dry_run {
            let _ = state.save(state_path);
        }
    }

    Ok(summary)
}
