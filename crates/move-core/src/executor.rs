use crate::planner::{ExecSpec, MigrationPlan, StepAction};
use crate::runner::{refresh_path, run_shell_command, run_structured};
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
        match RestoreState::load(state_path) {
            Ok(prev) if prev.manifest_path == manifest_path => prev,
            _ => RestoreState::new(manifest_path),
        }
    } else {
        RestoreState::new(manifest_path)
    };

    let mut summary = ExecutionSummary::default();
    let total = plan.steps.len();

    // Tools installed earlier (e.g. in another terminal) can be counted as installed while
    // this process's PATH still misses them; pick up the persisted PATH before running.
    if !opts.dry_run {
        refresh_path();
    }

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

        // `conda create -y -n NAME` deletes an existing NAME before installing. Ask conda
        // itself right before running; never rely on the scan having seen the env.
        if let ExecSpec::Structured { program, args } = exec {
            if let Some(env) = conda_create_target(program, args) {
                match conda_env_exists(program, &env) {
                    Ok(false) => {}
                    Ok(true) => {
                        summary.already_installed += 1;
                        on_progress(
                            idx + 1,
                            total,
                            &step.source_name,
                            StepStatus::Skipped,
                            Some(&format!("conda 环境 {env} 已存在，未改动")),
                        );
                        continue;
                    }
                    Err(err) => {
                        let err_msg = format!(
                            "无法确认 conda 环境 {env} 是否已存在，为避免覆盖已跳过：{err}"
                        );
                        on_progress(
                            idx + 1,
                            total,
                            &step.source_name,
                            StepStatus::Running,
                            Some(&cmd_display),
                        );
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
                        state.updated_at = Utc::now();
                        let _ = state.save(state_path);
                        continue;
                    }
                }
            }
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
                // Tools just installed (uv, fnm, conda, ...) must be callable by later steps.
                refresh_path();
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
                let raw_err = res
                    .stderr
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .or_else(|| res.stdout.lines().rev().find(|l| !l.trim().is_empty()))
                    .unwrap_or("command exited with non-zero status");
                let err_msg = if res.stderr.contains("externally-managed-environment") {
                    format!(
                        "{raw_err}（PEP 668 限制：建议改用 `move restore --modern` 通过 uv 安装）"
                    )
                } else {
                    raw_err.to_string()
                };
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

/// `conda create ... -n NAME` -> `NAME`.
fn conda_create_target(program: &str, args: &[String]) -> Option<String> {
    // Accept both separators so a Windows path is recognized on any host.
    let file = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let stem = file.split('.').next().unwrap_or(file);
    if !stem.eq_ignore_ascii_case("conda") || args.first().map(String::as_str) != Some("create") {
        return None;
    }
    args.windows(2)
        .find(|w| w[0] == "-n" || w[0] == "--name")
        .map(|w| w[1].clone())
}

/// Whether `conda info --json` output shows an env called `name`: registered in `envs`,
/// or a directory of that name already sitting in one of `envs_dirs`.
pub fn conda_env_listed(info_json: &str, name: &str) -> Result<bool> {
    #[derive(Deserialize)]
    struct Info {
        envs: Vec<String>,
        #[serde(default)]
        envs_dirs: Vec<String>,
    }
    let info: Info = serde_json::from_str(info_json).context("无法解析 conda info 的输出")?;
    if name.eq_ignore_ascii_case("base") {
        return Ok(true);
    }
    let named = |p: &str| {
        Path::new(p)
            .file_name()
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.eq_ignore_ascii_case(name))
    };
    Ok(info.envs.iter().any(|p| named(p))
        || info
            .envs_dirs
            .iter()
            .any(|d| Path::new(d).join(name).exists()))
}

fn conda_env_exists(program: &str, name: &str) -> Result<bool> {
    let args = ["info", "--json"].map(String::from);
    let res = run_structured(program, &args, false)?;
    if !res.success {
        let last = res.stderr.lines().rev().find(|l| !l.trim().is_empty());
        anyhow::bail!("{}", last.unwrap_or("conda info 执行失败"));
    }
    conda_env_listed(&res.stdout, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::ItemCategory;
    use crate::planner::PlanStep;
    use crate::platform::TargetOs;

    #[test]
    fn finds_the_env_a_conda_create_would_overwrite() {
        let args: Vec<String> = ["create", "-y", "-n", "ml", "-c", "conda-forge", "numpy"]
            .map(String::from)
            .to_vec();
        assert_eq!(conda_create_target("conda", &args).as_deref(), Some("ml"));
        assert_eq!(
            conda_create_target(r"C:\Miniforge3\Scripts\conda.exe", &args).as_deref(),
            Some("ml")
        );
        assert_eq!(conda_create_target("pip", &args), None);

        let dir = std::env::temp_dir().join(format!("move-conda-envs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("unregistered")).unwrap();
        let json = serde_json::json!({
            "envs": ["/opt/miniforge3", "/opt/miniforge3/envs/ml"],
            "envs_dirs": [dir.to_string_lossy()],
        })
        .to_string();
        assert!(conda_env_listed(&json, "ml").unwrap());
        assert!(conda_env_listed(&json, "base").unwrap());
        // Not registered, but its directory exists: conda create would delete it too.
        assert!(conda_env_listed(&json, "unregistered").unwrap());
        assert!(!conda_env_listed(&json, "fresh").unwrap());
        assert!(conda_env_listed("not json", "ml").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_ignores_state_from_different_manifest() {
        let tmp = std::env::temp_dir().join(format!("move-state-test-{}.json", std::process::id()));
        let mut prev = RestoreState::new("/old/manifest.toml");
        prev.records.insert(
            "brew:git".into(),
            StepRecord {
                id: "brew:git".into(),
                status: StepStatus::Succeeded,
                command: None,
                error: None,
                updated_at: Utc::now(),
            },
        );
        prev.save(&tmp).unwrap();

        let plan = MigrationPlan {
            source_os: TargetOs::Macos,
            target_os: TargetOs::Macos,
            target_linux_distro: None,
            preflight: vec![],
            steps: vec![PlanStep {
                id: "brew:git".into(),
                stage: 1,
                category: ItemCategory::SystemPackage,
                source_name: "git".into(),
                source_provider: "brew".into(),
                canonical_id: Some("git".into()),
                target_provider: Some("brew".into()),
                target_package: Some("git".into()),
                exec: Some(ExecSpec::structured("brew", ["install", "git"])),
                action: StepAction::Install,
                reason: String::new(),
            }],
        };

        // Different manifest path -> should NOT skip via stale state
        let s1 = execute_plan(
            &plan,
            "/new/manifest.toml",
            &tmp,
            ExecuteOptions {
                dry_run: true,
                resume: true,
                verbose: false,
            },
            |_, _, _, _, _| {},
        )
        .unwrap();
        assert_eq!(s1.resumed_skipped, 0);
        assert_eq!(s1.succeeded, 1);

        // Same manifest path -> SHOULD skip via state
        let s2 = execute_plan(
            &plan,
            "/old/manifest.toml",
            &tmp,
            ExecuteOptions {
                dry_run: true,
                resume: true,
                verbose: false,
            },
            |_, _, _, _, _| {},
        )
        .unwrap();
        assert_eq!(s2.resumed_skipped, 1);
        assert_eq!(s2.succeeded, 0);

        let _ = std::fs::remove_file(&tmp);
    }
}
