use crate::manifest::{ItemCategory, MoveManifest, PackageItem};
use crate::platform::{run_preflight, LinuxDistro, PreflightCheck, TargetOs};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepAction {
    Install,
    AlreadyInstalled,
    SkipIncompatible,
    NeedsManualReview,
    /// The tool this step runs is missing on the target and Move cannot install it first.
    MissingTool,
}

/// Structured command specification to avoid shell escaping bugs (e.g. PowerShell `@` splatting).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ExecSpec {
    Structured { program: String, args: Vec<String> },
    Shell { command: String },
}

impl ExecSpec {
    pub fn structured<I, S>(program: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::Structured {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    pub fn shell(command: impl Into<String>) -> Self {
        Self::Shell {
            command: command.into(),
        }
    }

    pub fn display_command(&self) -> String {
        match self {
            Self::Structured { program, args } => {
                if args.is_empty() {
                    program.clone()
                } else {
                    format!("{program} {}", args.join(" "))
                }
            }
            Self::Shell { command } => command.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub stage: u8,
    pub category: ItemCategory,
    pub source_name: String,
    pub source_provider: String,
    pub canonical_id: Option<String>,
    pub target_provider: Option<String>,
    pub target_package: Option<String>,
    pub exec: Option<ExecSpec>,
    pub action: StepAction,
    pub reason: String,
}

impl PlanStep {
    pub fn command_preview(&self) -> Option<String> {
        self.exec.as_ref().map(ExecSpec::display_command)
    }

    /// The program that must exist on the target for this step to run (`sudo apt-get` -> `apt-get`).
    /// Raw shell commands are opaque and return `None`.
    pub fn required_program(&self) -> Option<&str> {
        match self.exec.as_ref()? {
            ExecSpec::Structured { program, args } if program == "sudo" => {
                args.first().map(String::as_str)
            }
            ExecSpec::Structured { program, .. } => Some(program.as_str()),
            ExecSpec::Shell { .. } => None,
        }
    }
}

/// Canonical registry id of the tool that provides `program`, for tools Move can install itself.
pub fn tool_for_program(program: &str) -> Option<&'static str> {
    Some(match program {
        "fnm" => "fnm",
        "volta" => "volta",
        "uv" => "uv",
        "pipx" => "pipx",
        "pyenv" => "pyenv",
        "mise" => "mise",
        "cargo" => "rustup",
        "go" => "go",
        "npm" => "nodejs",
        "pnpm" => "pnpm",
        "yarn" => "yarn",
        "bun" => "bun",
        "conda" => "miniforge",
        "python" | "python3" => "python",
        "code" => "vscode",
        "cursor" => "cursor",
        _ => return None,
    })
}

/// The package manager a fresh install of the target OS ships with.
fn default_manager(target_os: TargetOs, linux_distro: Option<LinuxDistro>) -> &'static str {
    match target_os {
        TargetOs::Macos => "brew",
        TargetOs::Windows => "winget",
        TargetOs::Linux => match linux_distro.unwrap_or(LinuxDistro::DebianUbuntu) {
            LinuxDistro::FedoraRhel => "dnf",
            LinuxDistro::Arch => "pacman",
            LinuxDistro::DebianUbuntu | LinuxDistro::Unknown => "apt-get",
        },
    }
}

/// Package managers Move cannot bootstrap, with the full message telling the user what to do.
pub fn root_manager(program: &str) -> Option<&'static str> {
    Some(match program {
        "brew" => {
            r#"缺少 Homebrew，请先安装：/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)""#
        }
        "winget" => "缺少 WinGet，请先从 Microsoft Store 安装「应用安装程序」(App Installer)",
        "scoop" => "缺少 Scoop，请先在 PowerShell 中运行 irm get.scoop.sh | iex",
        "apt-get" => "本机没有 APT（不是 Debian / Ubuntu），请在 TUI 里改用本系统的包管理器",
        "dnf" => "本机没有 DNF（不是 Fedora / RHEL），请在 TUI 里改用本系统的包管理器",
        "pacman" => "本机没有 Pacman（不是 Arch），请在 TUI 里改用本系统的包管理器",
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationPlan {
    pub source_os: TargetOs,
    pub target_os: TargetOs,
    pub target_linux_distro: Option<LinuxDistro>,
    pub preflight: Vec<PreflightCheck>,
    pub steps: Vec<PlanStep>,
}

impl MigrationPlan {
    pub fn count_by_action(&self, action: StepAction) -> usize {
        self.steps.iter().filter(|s| s.action == action).count()
    }

    /// Marks any `Install` step as `AlreadyInstalled` when `(target_provider, target_package)`
    /// or `canonical_id` already exists in the local machine's installed index.
    pub fn mark_already_installed(&mut self, installed_keys: &HashSet<String>) {
        for step in &mut self.steps {
            if step.action != StepAction::Install {
                continue;
            }
            let mut hit = false;
            if let (Some(tp), Some(tpkg)) = (&step.target_provider, &step.target_package) {
                let k1 = format!("{}:{}", tp.to_ascii_lowercase(), tpkg.to_ascii_lowercase());
                let k2 = format!("pkg:{}", tpkg.to_ascii_lowercase());
                if installed_keys.contains(&k1) || installed_keys.contains(&k2) {
                    hit = true;
                }
            }
            // A version-pinned package (`node@20`) whose canonical id is version-less (`nodejs`)
            // must not count as installed just because some other version is present.
            let pinned_but_generic = is_version_pinned(&step.source_name)
                && step
                    .canonical_id
                    .as_deref()
                    .is_some_and(|c| !c.contains('@'));
            if let Some(cid) = step.canonical_id.as_ref().filter(|_| !pinned_but_generic) {
                let kc = format!("canonical:{}", cid.to_ascii_lowercase());
                if installed_keys.contains(&kc) {
                    hit = true;
                }
            }
            if hit {
                step.action = StepAction::AlreadyInstalled;
                step.reason = "本机已安装（幂等自动跳过）".into();
            }
        }
    }
}

/// Strategy interface implemented by `move-registry` to translate a `PackageItem`
/// to the target OS.
pub trait PackageTranslator {
    fn translate(
        &self,
        item: &PackageItem,
        source_os: TargetOs,
        target_os: TargetOs,
        linux_distro: Option<LinuxDistro>,
        prefer_modern: bool,
    ) -> PlanStep;

    /// An install step that puts the tool with canonical id `tool_id` on the target,
    /// used when later steps need it and nothing in the plan provides it.
    fn bootstrap_tool(
        &self,
        _tool_id: &str,
        _target_os: TargetOs,
        _linux_distro: Option<LinuxDistro>,
    ) -> Option<PlanStep> {
        None
    }
}

/// `name@1.2` style version-pinned package name (not an npm scope like `@openai/codex`).
pub fn is_version_pinned(name: &str) -> bool {
    name.split_once('@').is_some_and(|(base, ver)| {
        !base.is_empty() && ver.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// Makes sure every tool the plan runs exists on the target before it is used:
/// installs missing tools first (stage 0) and marks steps whose tool cannot be had
/// as `MissingTool` with the reason. `on_path` answers whether a program exists on the
/// target; with `assume_root_managers` the target is a fresh machine that has only its
/// OS's default package manager (Homebrew counts as the macOS default).
pub fn ensure_tools<T: PackageTranslator>(
    steps: &mut Vec<PlanStep>,
    translator: &T,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    on_path: &dyn Fn(&str) -> bool,
    assume_root_managers: bool,
) {
    let mut resolver = ToolResolver {
        translator,
        target_os,
        linux_distro,
        on_path,
        assume_root_managers,
        // tool id -> program the providing step itself needs (None: nothing / already checked)
        provided: steps
            .iter()
            .filter(|s| matches!(s.action, StepAction::Install | StepAction::AlreadyInstalled))
            .filter_map(|s| {
                let c = s.canonical_id.as_deref()?;
                let tool = c.split('@').next().unwrap_or(c).to_ascii_lowercase();
                let needs = (s.action == StepAction::Install)
                    .then(|| s.required_program().map(str::to_string))
                    .flatten();
                Some((tool, needs))
            })
            .collect(),
        failed: HashMap::new(),
        bootstrap: Vec::new(),
    };

    for step in steps.iter_mut() {
        if step.action != StepAction::Install {
            continue;
        }
        let Some(program) = step.required_program().map(str::to_string) else {
            continue;
        };
        if let Err(cause) = resolver.ensure(&program, 0) {
            step.action = StepAction::MissingTool;
            step.reason = format!("需要 {program}：{cause}");
        }
    }

    let mut bootstrap = std::mem::take(&mut resolver.bootstrap);
    bootstrap.append(steps);
    *steps = bootstrap;
}

struct ToolResolver<'a, T: PackageTranslator> {
    translator: &'a T,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    on_path: &'a dyn Fn(&str) -> bool,
    assume_root_managers: bool,
    provided: HashMap<String, Option<String>>,
    failed: HashMap<String, String>,
    bootstrap: Vec<PlanStep>,
}

impl<T: PackageTranslator> ToolResolver<'_, T> {
    /// `Err` carries the root cause (the first thing that cannot be had), not a chain.
    fn ensure(&mut self, program: &str, depth: u8) -> Result<(), String> {
        if (self.on_path)(program) {
            return Ok(());
        }
        if let Some(cause) = root_manager(program) {
            let native = default_manager(self.target_os, self.linux_distro);
            return if self.assume_root_managers && program == native {
                Ok(())
            } else {
                Err(cause.to_string())
            };
        }
        let Some(tool) = tool_for_program(program) else {
            return Ok(());
        };
        if let Some(err) = self.failed.get(tool) {
            return Err(err.clone());
        }
        if depth >= 4 {
            return Err(format!("{program} 依赖链过长，请先手动安装"));
        }

        // A step of the user's own manifest installs it; fine if that step itself can run.
        let mut cause = None;
        if let Some(needs) = self.provided.get(tool).cloned() {
            match needs.map_or(Ok(()), |dep| self.ensure(&dep, depth + 1)) {
                Ok(()) => return Ok(()),
                Err(e) => cause = Some(e),
            }
        }

        // Otherwise (or if that step is blocked) install it up front through the registry.
        let result = match self
            .translator
            .bootstrap_tool(tool, self.target_os, self.linux_distro)
        {
            None => Err(cause.unwrap_or_else(|| {
                format!(
                    "映射库暂无 {program} 的 {} 安装方式，请先手动安装",
                    self.target_os
                )
            })),
            Some(step) => {
                let dep = step.required_program().map(str::to_string);
                match dep.map_or(Ok(()), |d| self.ensure(&d, depth + 1)) {
                    Ok(()) => {
                        self.provided.insert(tool.to_string(), None);
                        self.bootstrap.push(step);
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        };
        if let Err(e) = &result {
            self.failed.insert(tool.to_string(), e.clone());
        }
        result
    }
}

pub fn build_plan<T: PackageTranslator>(
    manifest: &MoveManifest,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    prefer_modern: bool,
    translator: &T,
) -> MigrationPlan {
    // Planning for this machine checks the real PATH; for another OS the target is
    // assumed to be a fresh machine that already has its native package manager.
    let is_local = target_os == TargetOs::current();
    let on_path = move |prog: &str| is_local && which::which(prog).is_ok();
    build_plan_with(
        manifest,
        target_os,
        linux_distro,
        prefer_modern,
        translator,
        &on_path,
        !is_local,
    )
}

/// `build_plan` with the target machine's tool lookup injected (used by tests to model
/// a fresh machine independent of the host running them).
pub fn build_plan_with<T: PackageTranslator>(
    manifest: &MoveManifest,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    prefer_modern: bool,
    translator: &T,
    on_path: &dyn Fn(&str) -> bool,
    assume_root_managers: bool,
) -> MigrationPlan {
    let preflight = run_preflight(target_os);
    let mut steps = Vec::new();

    for item in manifest.items.iter().filter(|i| i.selected) {
        let step = translator.translate(
            item,
            manifest.source.os,
            target_os,
            linux_distro,
            prefer_modern,
        );
        steps.push(step);
    }

    // Add conda environment recreation steps at stage 3.
    for env in manifest.conda_envs.iter().filter(|e| e.selected) {
        if env.dependencies.is_empty() {
            continue;
        }
        let mut args = vec![
            "create".to_string(),
            "-y".to_string(),
            "-n".to_string(),
            env.name.clone(),
        ];
        for c in env.channels.iter().filter(|c| *c != "defaults") {
            args.push("-c".to_string());
            args.push(c.clone());
        }
        args.extend(env.dependencies.iter().cloned());

        steps.push(PlanStep {
            id: format!("conda-env:{}", env.name),
            stage: ItemCategory::PythonPackage.dag_stage(),
            category: ItemCategory::PythonPackage,
            source_name: format!("conda env: {}", env.name),
            source_provider: "conda-env".into(),
            canonical_id: None,
            target_provider: Some("conda".into()),
            target_package: Some(env.name.clone()),
            exec: Some(ExecSpec::structured("conda", args)),
            action: StepAction::Install,
            reason: format!(
                "基于 --from-history 重建 Conda 环境（{} 个顶层依赖）",
                env.dependencies.len()
            ),
        });
    }

    // Sort by DAG stage, then provider, then name for deterministic execution.
    steps.sort_by(|a, b| {
        a.stage
            .cmp(&b.stage)
            .then_with(|| a.target_provider.cmp(&b.target_provider))
            .then_with(|| a.source_name.cmp(&b.source_name))
    });

    ensure_tools(
        &mut steps,
        translator,
        target_os,
        linux_distro,
        on_path,
        assume_root_managers,
    );

    MigrationPlan {
        source_os: manifest.source.os,
        target_os,
        target_linux_distro: linux_distro,
        preflight,
        steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_already_installed_by_provider_and_canonical_id() {
        let mut plan = MigrationPlan {
            source_os: TargetOs::Macos,
            target_os: TargetOs::Windows,
            target_linux_distro: None,
            preflight: vec![],
            steps: vec![
                PlanStep {
                    id: "brew:ripgrep".into(),
                    stage: 1,
                    category: ItemCategory::SystemPackage,
                    source_name: "ripgrep".into(),
                    source_provider: "brew".into(),
                    canonical_id: Some("ripgrep".into()),
                    target_provider: Some("winget".into()),
                    target_package: Some("BurntSushi.ripgrep.MSVC".into()),
                    exec: Some(ExecSpec::structured("winget", ["install", "ripgrep"])),
                    action: StepAction::Install,
                    reason: String::new(),
                },
                PlanStep {
                    id: "npm-global:wrangler".into(),
                    stage: 3,
                    category: ItemCategory::NodePackage,
                    source_name: "wrangler".into(),
                    source_provider: "npm-global".into(),
                    canonical_id: None,
                    target_provider: Some("npm-global".into()),
                    target_package: Some("wrangler".into()),
                    exec: Some(ExecSpec::structured("npm", ["install", "-g", "wrangler"])),
                    action: StepAction::Install,
                    reason: String::new(),
                },
            ],
        };

        let mut installed = HashSet::new();
        installed.insert("canonical:ripgrep".to_string());
        plan.mark_already_installed(&installed);

        assert_eq!(plan.steps[0].action, StepAction::AlreadyInstalled);
        assert_eq!(plan.steps[1].action, StepAction::Install);
    }
}
