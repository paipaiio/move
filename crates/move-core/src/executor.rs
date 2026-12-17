use crate::planner::{ExecSpec, MigrationPlan, PlanStep, StepAction};
use crate::runner::{interactive_output, refresh_path, run_install_command, run_shell_command};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Pending,
    Planned,
    Running,
    Succeeded,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRecord {
    pub id: String,
    pub status: StepStatus,
    /// A tagged digest for new records. Older versions stored the display string.
    pub command: Option<String>,
    pub updated_at: DateTime<Utc>,
}

fn exec_digest(exec: &ExecSpec) -> Result<String> {
    let bytes = serde_json::to_vec(exec)?;
    Ok(format!("sha256:{:x}", Sha256::digest(bytes)))
}

fn legacy_digest(command: &str) -> String {
    format!("legacy-sha256:{:x}", Sha256::digest(command.as_bytes()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreState {
    pub manifest_path: String,
    pub updated_at: DateTime<Utc>,
    pub records: BTreeMap<String, StepRecord>,
    // Deferring a changed script must not erase the last command that actually ran.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    deferred_commands: BTreeSet<String>,
}

impl RestoreState {
    pub fn new(manifest_path: &str) -> Self {
        Self {
            manifest_path: manifest_path.to_string(),
            updated_at: Utc::now(),
            records: BTreeMap::new(),
            deferred_commands: BTreeSet::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read restore state {}", path.display()))?;
        let mut state: Self = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse restore state {}", path.display()))?;
        // Convert old commands on read, including entries deselected in this batch.
        for command in state
            .records
            .values_mut()
            .filter_map(|r| r.command.as_mut())
        {
            let signed = command.split_once(':').is_some_and(|(kind, hex)| {
                matches!(kind, "sha256" | "legacy-sha256")
                    && hex.len() == 64
                    && hex.bytes().all(|c| c.is_ascii_hexdigit())
            });
            if !signed && !command.is_empty() {
                *command = legacy_digest(command);
            }
        }
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        // Replace only after the complete checkpoint is on disk. A failed write or
        // interrupted restore must leave the last usable checkpoint intact.
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    fn open(path: &Path, manifest: &str, resume: bool, plan: &MigrationPlan) -> Result<Self> {
        if !resume || !path.try_exists()? {
            return Ok(Self::new(manifest));
        }
        let mut state = Self::load(path).with_context(|| {
            format!(
                "无法读取恢复进度 {}，已停止续传。请先检查进度文件。",
                path.display()
            )
        })?;
        let original = Path::new(&state.manifest_path);
        let current = Path::new(manifest);
        if original != current
            && !matches!(
                (original.canonicalize(), current.canonicalize()),
                (Ok(a), Ok(b)) if a == b
            )
        {
            return Ok(Self::new(manifest));
        }
        state.match_legacy_mise(&plan.steps)?;
        for step in plan
            .steps
            .iter()
            .filter(|s| s.action == StepAction::Install)
        {
            if state
                .records
                .get(&step.id)
                .is_some_and(|r| r.status == StepStatus::Running)
            {
                anyhow::bail!("上次执行“{}”时中断，结果未知，已停止续传。请先核对结果，完成的项目请取消勾选，未完成的请单独恢复。", step.source_name);
            }
        }
        Ok(state)
    }

    // v0.1.3 stored one key per mise tool. Only the original command can
    // identify which version finished. Never replay an ambiguous script.
    fn match_legacy_mise(&mut self, steps: &[crate::planner::PlanStep]) -> Result<()> {
        let mut matches = BTreeMap::new();
        for step in steps.iter().filter(|s| s.source_provider == "mise") {
            let old_id = format!("mise:{}", step.source_name);
            let (Some(record), Some(exec)) = (self.records.get(&old_id), &step.exec) else {
                continue;
            };
            if record.id != old_id
                || record.status != StepStatus::Succeeded
                || record.command.as_ref() != Some(&legacy_digest(&exec.display_command()))
            {
                continue;
            }
            anyhow::ensure!(
                matches.insert(old_id, &step.id).is_none(),
                "旧进度中的 {} 对应多个版本，已停止续传。请核对后只勾选要恢复的版本。",
                step.source_name
            );
        }
        for (old_id, id) in matches {
            if let Some(mut record) = self.records.remove(&old_id) {
                record.id = id.clone();
                self.records.entry(id.clone()).or_insert(record);
            }
        }
        Ok(())
    }

    fn record(&mut self, path: &Path, id: &str, status: StepStatus, digest: &str) -> Result<()> {
        self.updated_at = Utc::now();
        self.records.insert(
            id.to_owned(),
            StepRecord {
                id: id.to_owned(),
                status,
                command: Some(digest.to_owned()),
                updated_at: self.updated_at,
            },
        );
        self.save(path).with_context(|| {
            format!(
                "无法保存恢复进度 {}，已停止。请检查磁盘空间和目录写入权限。",
                path.display()
            )
        })
    }
}

#[derive(Debug, Default)]
pub struct ExecutionSummary {
    pub planned: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    pub already_installed: usize,
    pub resumed_skipped: usize,
    pub failures: Vec<(String, String)>,
    pub deferred: Vec<(String, &'static str)>,
}

pub struct ExecuteOptions {
    pub dry_run: bool,
    pub resume: bool,
    pub unattended: bool,
    pub has_backup_input: bool,
    pub verbose: bool,
}

// Ask Homebrew to download adjacent packages in parallel. Always install them
// one by one so a link error and an explicitly requested dependency keep their
// original meaning. A failed fetch is only a cache miss, never an install result.
fn brew_downloads(steps: &[PlanStep], previous: &BTreeMap<String, StepRecord>) -> Vec<String> {
    let kind = match steps[0].target_provider.as_deref() {
        Some("brew") => "--formula",
        Some("brew-cask") => "--cask",
        _ => return Vec::new(),
    };
    let mut names = Vec::new();
    for step in steps.iter().take(8) {
        if step.stage != 1 || step.action != StepAction::Install || previous.contains_key(&step.id)
        {
            break;
        }
        let Some(ExecSpec::Structured { program, args }) = &step.exec else {
            break;
        };
        let name = match args.as_slice() {
            [verb, pkg] if kind == "--formula" && verb == "install" => pkg,
            [verb, flag, pkg] if kind == "--cask" && verb == "install" && flag == "--cask" => pkg,
            _ => break,
        };
        if program != "brew"
            || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"@+._-".contains(&c))
        {
            break;
        }
        names.push(name.clone());
    }
    if names.len() < 2 {
        return Vec::new();
    }
    let mut args = vec!["fetch".into(), kind.into()];
    args.extend(names);
    args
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
    let mut state = RestoreState::open(state_path, manifest_path, opts.resume, plan)?;
    let previous = state.records.clone();
    let npm_prefix = std::cell::OnceCell::new();
    let mut summary = ExecutionSummary::default();
    if !opts.dry_run {
        refresh_path();
    }
    let mut fetched_until = 0;
    for (i, step) in plan.steps.iter().enumerate() {
        let mut report = |status, detail: &str| {
            on_progress(
                i + 1,
                plan.steps.len(),
                &step.source_name,
                status,
                Some(detail),
            );
        };
        let (StepAction::Install, Some(exec)) = (step.action, &step.exec) else {
            if step.action == StepAction::AlreadyInstalled {
                summary.already_installed += 1;
            } else {
                summary.skipped += 1;
            }
            report(StepStatus::Skipped, &step.reason);
            continue;
        };
        // npm may have been installed by an earlier step, after planning.
        let resolved = exec.npm_override(&npm_prefix);
        let exec = resolved.as_ref().unwrap_or(exec);
        let digest = exec_digest(exec)?;
        if step.source_provider != "bootstrap"
            && previous.get(&step.id).is_some_and(|record| {
                record.id == step.id
                    && record.status == StepStatus::Succeeded
                    && record.command.as_deref().is_some_and(|value| {
                        value == digest || value == legacy_digest(&exec.display_command())
                    })
            })
        {
            summary.resumed_skipped += 1;
            report(StepStatus::Skipped, "已完成（断点续传跳过）");
            continue;
        }
        // A generic resume for administrator approval must not also run a
        // deferred script with a missing backup on stdin.
        if matches!(exec, ExecSpec::Shell { .. })
            && (opts.unattended
                || (state.deferred_commands.contains(&step.id) && !opts.has_backup_input))
        {
            let reason = "自定义命令，本次未执行";
            if !opts.dry_run && state.deferred_commands.insert(step.id.clone()) {
                state.save(state_path)?;
            }
            summary.deferred.push((step.source_name.clone(), reason));
            report(StepStatus::Skipped, reason);
            continue;
        }
        if opts.dry_run {
            summary.planned += 1;
            report(
                StepStatus::Planned,
                &format!("[DRY-RUN] {}", exec.preview()),
            );
            continue;
        }
        let check = conda_already_exists(exec, opts.unattended);
        if matches!(check, Ok(true)) {
            summary.already_installed += 1;
            report(StepStatus::Skipped, "Conda 环境已存在，未改动");
            continue;
        }

        if i >= fetched_until {
            let args = brew_downloads(&plan.steps[i..], &previous);
            if !args.is_empty() {
                let count = args.len() - 2;
                fetched_until = i + count;
                report(
                    StepStatus::Planned,
                    &format!("正在用 Homebrew 并行下载 {count} 项"),
                );
                let _ = run_install_command("brew", &args, false, opts.unattended);
            }
        }
        // The durable running record must exist before a command can change anything.
        state.record(state_path, &step.id, StepStatus::Running, &digest)?;
        report(StepStatus::Running, &exec.preview());
        let result = check.and_then(|_| run_install(exec, &opts));
        let (status, detail) = match result {
            Ok(InstallOutcome::Installed) => {
                state.deferred_commands.remove(&step.id);
                refresh_path();
                summary.succeeded += 1;
                (StepStatus::Succeeded, String::new())
            }
            Ok(InstallOutcome::NeedsAuthorization) => {
                let reason = "需要管理员授权";
                summary.deferred.push((step.source_name.clone(), reason));
                (StepStatus::Skipped, "需要管理员授权，已留待补装".to_owned())
            }
            Err(error) => {
                let message = error.to_string();
                summary.failed += 1;
                summary
                    .failures
                    .push((step.source_name.clone(), message.clone()));
                (StepStatus::Failed, message)
            }
        };
        state.record(state_path, &step.id, status, &digest)?;
        report(status, &detail);
    }
    Ok(summary)
}

// A conda create -y can overwrite an existing environment. Recheck just before execution.
fn conda_already_exists(exec: &ExecSpec, unattended: bool) -> Result<bool> {
    let ExecSpec::Structured { program, args } = exec else {
        return Ok(false);
    };
    let Some(name) = conda_create_target(program, args) else {
        return Ok(false);
    };
    conda_env_exists(program, &name, unattended)
        .with_context(|| format!("无法确认 conda 环境 {name} 是否已存在，为避免覆盖已跳过"))
}

enum InstallOutcome {
    Installed,
    NeedsAuthorization,
}

fn run_install(exec: &ExecSpec, opts: &ExecuteOptions) -> Result<InstallOutcome> {
    let private = exec.private_label();
    let result = match exec {
        ExecSpec::Structured { program, args } => run_install_command(
            program,
            args,
            opts.verbose && (private.is_none() || interactive_output()),
            opts.unattended,
        )?,
        ExecSpec::Shell { command } => run_shell_command(command, opts.verbose)?,
    };
    if result.success {
        return Ok(InstallOutcome::Installed);
    }
    if let Some(label) = private {
        match result.code {
            Some(code) => anyhow::bail!("{label}失败，退出码 {code}"),
            None => anyhow::bail!("{label}意外终止"),
        }
    }
    if opts.unattended
        && (result.stderr.contains("HOMEBREW_NO_SUDO")
            || result.stderr.contains("sudo: a password is required")
            || result.stderr.contains("sudo: a terminal is required"))
    {
        return Ok(InstallOutcome::NeedsAuthorization);
    }
    let detail = result
        .stderr
        .lines()
        .rev()
        .chain(result.stdout.lines().rev())
        .find(|line| !line.trim().is_empty())
        .unwrap_or("安装命令返回非零退出码");
    if result.stderr.contains("externally-managed-environment") {
        anyhow::bail!("{detail}（系统管理的 Python 环境，请在虚拟环境中安装）");
    }
    anyhow::bail!("{detail}")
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

fn conda_env_exists(program: &str, name: &str, unattended: bool) -> Result<bool> {
    let args = ["info", "--json"].map(String::from);
    let res = run_install_command(program, &args, false, unattended)?;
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
    use std::fs;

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

    const MANIFEST: &str = "/old/manifest.toml";

    fn state_path(test: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("move-{test}-{}.json", std::process::id()))
    }

    fn install(id: &str, exec: ExecSpec) -> PlanStep {
        PlanStep {
            id: id.into(),
            stage: 1,
            category: ItemCategory::SystemPackage,
            source_name: id.into(),
            source_provider: "brew".into(),
            canonical_id: None,
            target_provider: None,
            target_package: None,
            exec: Some(exec),
            action: StepAction::Install,
            reason: String::new(),
        }
    }

    fn run(
        path: &Path,
        manifest: &str,
        steps: Vec<PlanStep>,
        dry_run: bool,
    ) -> (ExecutionSummary, Vec<StepStatus>) {
        let plan = MigrationPlan {
            source_os: TargetOs::Macos,
            target_os: TargetOs::Macos,
            target_linux_distro: None,
            preflight: vec![],
            steps,
        };
        let mut events = vec![];
        let summary = execute_plan(
            &plan,
            manifest,
            path,
            ExecuteOptions {
                dry_run,
                resume: true,
                unattended: false,
                has_backup_input: false,
                verbose: false,
            },
            |_, _, _, status, _| events.push(status),
        )
        .unwrap();
        (summary, events)
    }

    fn succeeded(id: &str, command: Option<String>) -> StepRecord {
        StepRecord {
            id: id.into(),
            status: StepStatus::Succeeded,
            command,
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn dry_run_only_plans_and_never_executes_or_writes() {
        let path = state_path("dry-run");
        let marker = path.with_extension("marker");
        let command = format!("echo unexpected > \"{}\"", marker.display());
        let mut skip = install("manual", ExecSpec::shell(&command));
        skip.action = StepAction::NeedsManualReview;
        let mut missing = skip.clone();
        missing.id = "missing".into();
        missing.action = StepAction::Install;
        missing.exec = None;
        let steps = vec![install("custom", ExecSpec::shell(command)), skip, missing];
        let (summary, events) = run(&path, MANIFEST, steps, true);
        assert_eq!(summary.planned, 1);
        assert_eq!(summary.succeeded, 0);
        assert_eq!(summary.skipped, 2);
        assert_eq!(
            events,
            [
                StepStatus::Planned,
                StepStatus::Skipped,
                StepStatus::Skipped
            ]
        );
        assert!(!path.exists());
        assert!(!marker.exists());
    }

    #[test]
    fn resume_requires_same_manifest_id_and_structured_execution() {
        let path = state_path("resume");
        let id = "brew:node";
        let exec = ExecSpec::structured("brew", ["install", "node@20"]);
        let mut state = RestoreState::new(MANIFEST);
        let digest = "sha256:59f2e89742dfe1f74dc59bf76eca57c48c4d76f3a4dd3fcfda334c204699f7f0";
        state
            .records
            .insert(id.into(), succeeded(id, Some(digest.into())));
        state.save(&path).unwrap();
        let before = fs::read(&path).unwrap();

        let original = install(id, exec);
        let (same, events) = run(&path, MANIFEST, vec![original.clone()], true);
        assert_eq!(
            (same.resumed_skipped, same.planned, same.succeeded),
            (1, 0, 0)
        );
        assert_eq!(events, [StepStatus::Skipped]);

        for (manifest, step) in [
            ("/new/manifest.toml", original.clone()),
            (MANIFEST, install("other", original.exec.clone().unwrap())),
            (
                MANIFEST,
                install(id, ExecSpec::structured("brew", ["install", "node@22"])),
            ),
            (
                MANIFEST,
                install(id, ExecSpec::structured("mise", ["install", "node@20"])),
            ),
            (
                MANIFEST,
                install(id, ExecSpec::structured("brew", ["install node@20"])),
            ),
            (
                MANIFEST,
                install(id, ExecSpec::shell("brew install node@20")),
            ),
            (MANIFEST, install(id, ExecSpec::shell(digest))),
        ] {
            let (s, events) = run(&path, manifest, vec![step], true);
            assert_eq!((s.resumed_skipped, s.planned, s.succeeded), (0, 1, 0));
            assert_eq!(events, [StepStatus::Planned]);
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_resume_requires_an_exact_nonempty_command_and_matching_record_id() {
        let path = state_path("legacy");
        let step = install("git", ExecSpec::structured("brew", ["install", "git"]));
        let mut state = RestoreState::new(MANIFEST);
        for (id, command, expected) in [
            ("git", Some("brew install git"), 1),
            ("other", Some("brew install git"), 0),
            ("git", Some("brew install git-old"), 0),
            ("git", Some(""), 0),
            ("git", None, 0),
        ] {
            state
                .records
                .insert(step.id.clone(), succeeded(id, command.map(str::to_owned)));
            state.save(&path).unwrap();
            let before = fs::read(&path).unwrap();
            let (s, _) = run(&path, MANIFEST, vec![step.clone()], true);
            assert_eq!(s.resumed_skipped, expected);
            assert_eq!(s.planned, 1 - expected);
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_mise_resume_requires_one_matching_command_across_versions() {
        let path = state_path("legacy-mise");
        let id = "mise:node";
        let command = "echo original > example.config";
        let mut state = RestoreState::new(MANIFEST);
        state
            .records
            .insert(id.into(), succeeded(id, Some(command.into())));
        state.save(&path).unwrap();
        let node = |version, script: &str| PlanStep {
            source_provider: "mise".into(),
            source_name: "node".into(),
            ..install(&format!("mise:node@{version}"), ExecSpec::shell(script))
        };
        let old = node("22.12.0", command);
        let changed = node("22.12.0", "echo changed");
        let (summary, _) = run(&path, MANIFEST, vec![changed], true);
        assert_eq!(summary.planned, 1);
        let other = node("20.0.0", "echo another");
        let (summary, _) = run(&path, MANIFEST, vec![old.clone(), other], true);
        assert_eq!((summary.resumed_skipped, summary.planned), (1, 1));
        let mut loaded = RestoreState::load(&path).unwrap();
        assert!(loaded
            .match_legacy_mise(&[old, node("20.0.0", command)])
            .is_err());
        assert!(loaded.records.contains_key(id));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn current_skip_actions_take_precedence_over_previous_success() {
        let path = state_path("actions");
        let mut state = RestoreState::new(MANIFEST);
        let mut steps = vec![];
        for action in [
            StepAction::AlreadyInstalled,
            StepAction::MissingTool,
            StepAction::SkipIncompatible,
            StepAction::NeedsManualReview,
        ] {
            let id = format!("{action:?}");
            let exec = ExecSpec::shell("exit 0");
            state.records.insert(
                id.clone(),
                succeeded(&id, Some(exec_digest(&exec).unwrap())),
            );
            let mut step = install(&id, exec);
            step.action = action;
            steps.push(step);
        }
        state.save(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let (s, _) = run(&path, MANIFEST, steps.clone(), false);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            (s.already_installed, s.skipped, s.resumed_skipped),
            (1, 3, 0)
        );
        for step in &mut steps {
            step.action = StepAction::Install;
        }
        let (s, _) = run(&path, MANIFEST, steps, true);
        assert_eq!((s.planned, s.resumed_skipped), (0, 4));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_commands_do_not_block_later_steps_or_leak_into_checkpoints() {
        let path = state_path("commands");
        let legacy = "echo legacy-secret";
        let mut state = RestoreState::new(MANIFEST);
        state
            .records
            .insert("old".into(), succeeded("old", Some(legacy.into())));
        state.records.insert(
            "removed".into(),
            succeeded("removed", Some("sha256:old-secret".into())),
        );
        state.save(&path).unwrap();

        let steps = vec![
            install("bad", ExecSpec::shell("echo failed-secret; exit 1")),
            install("ok", ExecSpec::shell("echo success-secret")),
            install("old", ExecSpec::shell(legacy)),
        ];
        let (s, events) = run(&path, MANIFEST, steps.clone(), false);
        assert_eq!(
            (s.failed, s.succeeded, s.resumed_skipped, s.planned),
            (1, 1, 1, 0)
        );
        assert_eq!(
            events,
            [
                StepStatus::Running,
                StepStatus::Failed,
                StepStatus::Running,
                StepStatus::Succeeded,
                StepStatus::Skipped,
            ]
        );
        assert!(!fs::read_to_string(&path).unwrap().contains("secret"));
        let saved = RestoreState::load(&path).unwrap();
        assert_eq!(saved.records["bad"].status, StepStatus::Failed);
        assert_eq!(saved.records["ok"].status, StepStatus::Succeeded);

        let (s, _) = run(&path, MANIFEST, steps, true);
        assert_eq!((s.planned, s.resumed_skipped), (1, 2));
        let changed = install("ok", ExecSpec::shell("echo changed-secret"));
        let (s, _) = run(&path, MANIFEST, vec![changed], false);
        assert_eq!((s.succeeded, s.resumed_skipped), (1, 0));
        assert!(!fs::read_to_string(&path).unwrap().contains("secret"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn conda_check_failures_do_not_stop_later_steps() {
        let path = state_path("conda-check");
        let conda = ExecSpec::structured(
            path.join("conda").to_string_lossy(),
            ["create", "-y", "-n", "ml"],
        );
        let next = install("next", ExecSpec::shell("exit 0"));
        let steps = vec![install("ml", conda), next.clone(), next];
        let (s, _) = run(&path, MANIFEST, steps, false);
        assert_eq!((s.failed, s.succeeded, s.resumed_skipped), (1, 2, 0));
        assert!(s.failures[0].1.contains("无法确认 conda 环境 ml"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_success_survives_deselect_save_and_reselect_without_plaintext() {
        let path = state_path("legacy-batches");
        let command = "echo private-marker";
        let mut state = RestoreState::new(MANIFEST);
        state
            .records
            .insert("old".into(), succeeded("old", Some(command.into())));
        state.save(&path).unwrap();
        let next = install("next", ExecSpec::shell("exit 0"));
        let (first, _) = run(&path, MANIFEST, vec![next.clone()], false);
        assert_eq!(first.succeeded, 1);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("private-marker"));
        assert!(saved.contains("legacy-sha256:"));
        let old = install("old", ExecSpec::shell(command));
        let (second, _) = run(&path, MANIFEST, vec![old, next], false);
        assert_eq!((second.resumed_skipped, second.succeeded), (2, 0));
        let changed = install("old", ExecSpec::shell("echo changed"));
        let (third, _) = run(&path, MANIFEST, vec![changed], true);
        assert_eq!(third.planned, 1);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_atomic_replace_leaves_destination_and_cleans_up_tempfile() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("state");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("marker"), b"original").unwrap();
        assert!(RestoreState::new(MANIFEST).save(&dest).is_err());
        assert_eq!(fs::read(dest.join("marker")).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn cannot_run_a_command_before_progress_is_writable() {
        use crate::platform::TargetOs;
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("ran");
        let state_path = temp.path().join("file").join("state.json");
        std::fs::write(temp.path().join("file"), b"regular file").unwrap();
        let step = install(
            "one",
            ExecSpec::shell(format!("echo ran > \"{}\"", marker.display())),
        );
        let plan = MigrationPlan {
            source_os: TargetOs::Macos,
            target_os: TargetOs::Macos,
            target_linux_distro: None,
            preflight: vec![],
            steps: vec![step],
        };
        let err = execute_plan(
            &plan,
            "test",
            &state_path,
            ExecuteOptions {
                dry_run: false,
                resume: false,
                unattended: false,
                has_backup_input: false,
                verbose: false,
            },
            |_, _, _, _, _| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("进度"));
        assert!(!marker.exists());
    }
}
