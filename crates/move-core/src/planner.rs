use crate::manifest::{ItemCategory, MoveManifest, PackageItem};
use crate::platform::{run_preflight, LinuxDistro, PreflightCheck, TargetOs};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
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

    pub(crate) fn private_label(&self) -> Option<&'static str> {
        match self {
            Self::Shell { .. } => Some("自定义命令"),
            Self::Structured { program, args }
                if program == "conda" && args.iter().any(|a| a == "-c" || a.contains("://")) =>
            {
                Some("Conda 环境安装命令")
            }
            _ => None,
        }
    }

    pub(crate) fn preview(&self) -> String {
        match self.private_label() {
            Some(label) if !crate::runner::interactive_output() => format!("{label}（内容已隐藏）"),
            _ => self.display_command(),
        }
    }

    pub(crate) fn npm_override(&self, prefix: &OnceCell<Option<String>>) -> Option<Self> {
        let Self::Structured { program, args } = self else {
            return None;
        };
        if program != "npm"
            || !args.iter().any(|a| a == "-g")
            || args
                .iter()
                .any(|a| a == "--prefix" || a.starts_with("--prefix="))
        {
            return None;
        }
        let dir = prefix.get_or_init(system_npm_user_prefix).as_ref()?;
        let mut args = args.clone();
        args.extend(["--prefix".into(), dir.clone()]);
        Some(Self::structured(program, args))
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
        self.exec.as_ref().map(ExecSpec::preview)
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

    // The upstream Linux installers leave no package-manager record.
    fn linux_brew_alternative(&self) -> Option<(&'static str, &'static str)> {
        if self.required_program() != Some("brew")
            || self.target_provider.as_deref() != Some("brew")
        {
            return None;
        }
        match self.target_package.as_deref()? {
            "nvm" => Some((
                "nvm",
                "https://github.com/nvm-sh/nvm#installing-and-updating",
            )),
            "ollama" => Some(("ollama", "https://docs.ollama.com/linux")),
            _ => None,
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
        "cargo" | "rustup" => "rustup",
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

/// Debian and Ubuntu package npm separately from node, and cargo separately from rustup.
pub fn tool_on_target(
    program: &str,
    os: TargetOs,
    distro: Option<LinuxDistro>,
) -> Option<&'static str> {
    if os == TargetOs::Linux && distro.unwrap_or(LinuxDistro::DebianUbuntu).uses_apt() {
        match program {
            "npm" => return Some("npm"),
            "cargo" => return Some("cargo"),
            _ => {}
        }
    }
    tool_for_program(program)
}

/// The package manager a fresh install of the target OS ships with.
fn default_manager(target_os: TargetOs, linux_distro: Option<LinuxDistro>) -> &'static str {
    match target_os {
        TargetOs::Macos => "brew",
        TargetOs::Windows => "winget",
        TargetOs::Linux => match linux_distro.unwrap_or(LinuxDistro::DebianUbuntu) {
            LinuxDistro::FedoraRhel => "dnf",
            LinuxDistro::Arch => "pacman",
            LinuxDistro::Ubuntu | LinuxDistro::DebianUbuntu | LinuxDistro::Unknown => "apt-get",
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
        "snap" => "本机没有 Snap，请先安装对应软件，再继续恢复。",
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

    pub fn mark_already_installed(&mut self, installed: &HashSet<String>) {
        for step in &mut self.steps {
            if step.is_installed(self.target_os, installed) {
                step.action = StepAction::AlreadyInstalled;
                step.reason = "本机已安装，自动跳过".into();
            }
        }
    }
}

impl PlanStep {
    fn is_installed(&self, os: TargetOs, keys: &HashSet<String>) -> bool {
        let (Some(provider), Some(package)) = (
            self.target_provider.as_deref(),
            self.target_package.as_deref(),
        ) else {
            return false;
        };
        if os == TargetOs::Linux
            && matches!(self.action, StepAction::Install | StepAction::MissingTool)
            && (self.linux_brew_alternative().is_some() || (provider, package) == ("snap", "code"))
            && keys.contains(&format!("native:{package}"))
        {
            return true;
        }
        if self.action != StepAction::Install {
            return false;
        }
        // In older manifests a custom target can contain only the literal script.
        if matches!(self.exec, Some(ExecSpec::Shell { .. }))
            && keys.contains(&format!("pkg:{}", self.source_name.to_ascii_lowercase()))
        {
            return true;
        }
        // A canonical name alone cannot satisfy a requested version.
        let lower = package.to_ascii_lowercase();
        match provider {
            "conda" => return keys.contains(&format!("conda:{lower}")),
            "pip" | "uv-pip" if package.contains("==") => {
                return keys.contains(&format!("pip-top:{lower}"))
            }
            "mise" | "npm-global" | "pnpm-global" | "yarn-global" | "bun-global"
                if package != self.source_name && package.contains('@') =>
            {
                return keys.contains(&format!("{provider}:{package}"))
            }
            _ => {}
        }
        keys.contains(&format!("{}:{lower}", provider.to_ascii_lowercase()))
            || keys.contains(&format!("pkg:{lower}"))
            || self.canonical_id.as_ref().is_some_and(|id| {
                (!is_version_pinned(&self.source_name) || id.contains('@'))
                    && keys.contains(&format!("canonical:{}", id.to_ascii_lowercase()))
            })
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
        // A tool already in the manifest can itself depend on another bootstrap step.
        provided: steps
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s.action, StepAction::Install | StepAction::AlreadyInstalled))
            .filter_map(|(i, s)| {
                let c = s.canonical_id.as_deref()?;
                let tool = c.split('@').next().unwrap_or(c).to_ascii_lowercase();
                Some((tool, (s.action == StepAction::Install).then_some(i)))
            })
            .collect(),
        promoted: HashSet::new(),
        failed: HashMap::new(),
        bootstrap: Vec::new(),
    };

    for i in 0..steps.len() {
        let step = &steps[i];
        if step.action != StepAction::Install {
            continue;
        }
        let Some(program) = step.required_program().map(str::to_string) else {
            continue;
        };
        if let Err(cause) = resolver.ensure(&program, 0, steps) {
            let step = &mut steps[i];
            step.action = StepAction::MissingTool;
            step.reason = match (target_os, step.linux_brew_alternative()) {
                (TargetOs::Linux, Some((tool, url))) => {
                    format!("未找到 Homebrew。也可按官方说明安装 {tool}，再继续恢复：{url}")
                }
                _ => format!("需要 {program}：{cause}"),
            };
        }
    }

    let mut ordered = resolver.bootstrap;
    for (i, step) in steps.drain(..).enumerate() {
        if !resolver.promoted.contains(&i) {
            ordered.push(step);
        }
    }
    *steps = ordered;
}

struct ToolResolver<'a, T: PackageTranslator> {
    translator: &'a T,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    on_path: &'a dyn Fn(&str) -> bool,
    assume_root_managers: bool,
    provided: HashMap<String, Option<usize>>,
    promoted: HashSet<usize>,
    failed: HashMap<String, String>,
    bootstrap: Vec<PlanStep>,
}

impl<T: PackageTranslator> ToolResolver<'_, T> {
    /// `Err` carries the root cause (the first thing that cannot be had), not a chain.
    fn ensure(&mut self, program: &str, depth: u8, steps: &[PlanStep]) -> Result<(), String> {
        if (self.on_path)(program) {
            return Ok(());
        }
        if let Some(cause) = root_manager(program) {
            let native = default_manager(self.target_os, self.linux_distro);
            let desktop_snap = self.target_os == TargetOs::Linux
                && self.linux_distro == Some(LinuxDistro::Ubuntu)
                && program == "snap";
            return if self.assume_root_managers && (program == native || desktop_snap) {
                Ok(())
            } else {
                Err(cause.to_string())
            };
        }
        let Some(tool) = tool_on_target(program, self.target_os, self.linux_distro) else {
            return Ok(());
        };
        if let Some(err) = self.failed.get(tool) {
            return Err(err.clone());
        }
        if depth >= 4 {
            return Err(format!("{program} 依赖链过长，请先手动安装"));
        }

        let mut cause = None;
        if let Some(&index) = self.provided.get(tool) {
            let Some(i) = index else { return Ok(()) };
            let step = &steps[i];
            match step
                .required_program()
                .map_or(Ok(()), |dep| self.ensure(dep, depth + 1, steps))
            {
                Ok(()) => {
                    // Preserve the selected package, its version and any explicit overrides.
                    // Move it ahead of the first consumer, including other stage-zero tools.
                    if self.promoted.insert(i) {
                        let mut provider = step.clone();
                        provider.stage = 0;
                        self.bootstrap.push(provider);
                    }
                    self.provided.insert(tool.into(), None);
                    return Ok(());
                }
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
                match dep.map_or(Ok(()), |d| self.ensure(&d, depth + 1, steps)) {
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
    let cargo_ready = std::cell::OnceCell::new();
    let on_path = |prog: &str| {
        if !is_local {
            return false;
        }
        let Ok(program) = which::which(prog) else {
            return false;
        };
        if prog == "cargo" && linux_distro == Some(LinuxDistro::Ubuntu) {
            return *cargo_ready.get_or_init(|| ubuntu_cargo_ready(&program));
        }
        true
    };
    let mut plan = build_plan_with(
        manifest,
        target_os,
        linux_distro,
        prefer_modern,
        translator,
        &on_path,
        !is_local,
    );
    if is_local && target_os == TargetOs::Linux {
        let prefix = OnceCell::new();
        for step in &mut plan.steps {
            if let Some(cmd) = step.exec.as_ref().and_then(|cmd| cmd.npm_override(&prefix)) {
                step.exec = Some(cmd);
            }
        }
    }
    plan
}

// Ubuntu's cargo may just be rustup. Even querying the active toolchain can
// install a project's pinned Rust version, so never run either binary here.
fn ubuntu_cargo_ready(cargo: &std::path::Path) -> bool {
    let Ok(rustup) = which::which("rustup") else {
        return true;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (cargo.metadata(), rustup.metadata()) {
            if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
                return true;
            }
        }
    }
    #[cfg(not(unix))]
    if cargo.canonicalize().ok() != rustup.canonicalize().ok() {
        return true;
    }
    let root = std::env::var_os("RUSTUP_HOME")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|dir| dir.join(".rustup")));
    root.is_some_and(|home| {
        std::fs::read_dir(home.join("toolchains")).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|t| t.path().join("bin/cargo").is_file())
        })
    })
}

/// Only override a built-in npm prefix when the current user cannot write there.
pub fn system_npm_user_prefix() -> Option<String> {
    if !cfg!(target_os = "linux")
        || which::which("npm").ok()? != std::path::Path::new("/usr/bin/npm")
    {
        return None;
    }
    let config =
        crate::runner::run_capture("npm", &["config", "list", "--long", "--global"]).ok()?;
    if !config.success || !needs_user_prefix(&config.stdout, unwritable) {
        return None;
    }
    dirs::home_dir()?.join(".local").to_str().map(str::to_owned)
}

// Only the active prefix in the default or built-in layer is ours to adjust.
fn needs_user_prefix(config: &str, blocked: impl Fn(&std::path::Path) -> bool) -> bool {
    let mut builtin = false;
    for line in config.lines() {
        if let Some(layer) = line.strip_prefix("; \"") {
            builtin = layer.starts_with("default\"") || layer.starts_with("builtin\"");
        } else if let Some(value) = line.strip_prefix("prefix = ") {
            let dir = value.trim().trim_matches('"');
            return builtin
                && matches!(dir, "/usr" | "/usr/local")
                && ["bin", "lib/node_modules"]
                    .iter()
                    .any(|path| blocked(&std::path::Path::new(dir).join(path)));
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn unwritable(dir: &std::path::Path) -> bool {
    use rustix::fs::{access, Access};
    use rustix::io::Errno;
    // If npm has never installed a package, it needs to create node_modules first.
    dir.ancestors().find(|p| p.is_dir()).is_some_and(|parent| {
        matches!(
            access(parent, Access::WRITE_OK | Access::EXEC_OK),
            Err(Errno::ACCESS | Errno::ROFS)
        )
    })
}

#[cfg(not(target_os = "linux"))]
fn unwritable(_: &std::path::Path) -> bool {
    false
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
    fn npm_keeps_writable_and_explicit_prefixes() {
        let system = "; \"builtin\" config from npmrc\nprefix = \"/usr/local\" ";
        assert!(!needs_user_prefix(system, |_| false));
        for dir in ["bin", "lib/node_modules"] {
            assert!(needs_user_prefix(system, |path| path.ends_with(dir)));
        }
        for source in ["user", "global", "env"] {
            let explicit = system.replace("builtin", source);
            assert!(!needs_user_prefix(&explicit, |_| true));
        }
        assert!(!needs_user_prefix(
            &system.replace("/usr/local", "/opt/node"),
            |_| true
        ));
        let npm = ExecSpec::structured("npm", ["install", "-g", "pm2"]);
        assert!(npm.npm_override(&OnceCell::from(None)).is_none());
        let fallback = OnceCell::from(Some("/home/test/.local".to_owned()));
        let adjusted = npm.npm_override(&fallback).unwrap();
        assert_eq!(
            adjusted.display_command(),
            "npm install -g pm2 --prefix /home/test/.local"
        );
        assert!(adjusted.npm_override(&fallback).is_none());
    }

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
