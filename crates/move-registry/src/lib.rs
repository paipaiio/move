pub mod os_filters;

use anyhow::{Context, Result};
use move_core::manifest::{PackageItem, TargetOverride};
use move_core::planner::{ExecSpec, PackageTranslator, PlanStep, StepAction};
use move_core::platform::{LinuxDistro, TargetOs};
use move_core::runner::run_capture;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const EMBEDDED_REGISTRY_TOML: &str = include_str!("../../../registry/packages.toml");

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CanonicalPackage {
    pub id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub brew: Option<String>,
    pub brew_cask: Option<String>,
    pub winget: Option<String>,
    pub scoop: Option<String>,
    pub apt: Option<String>,
    pub ubuntu_apt: Option<String>,
    pub snap: Option<String>,
    pub dnf: Option<String>,
    pub pacman: Option<String>,
    pub cargo: Option<String>,
    pub uv: Option<String>,
    pub pipx: Option<String>,
    pub npm: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct RegistryFile {
    #[serde(default)]
    package: Vec<CanonicalPackage>,
}

#[derive(Debug, Clone)]
pub struct CanonicalRegistry {
    packages: Vec<CanonicalPackage>,
    by_id: HashMap<String, usize>,
    by_alias: HashMap<String, usize>,
    linuxbrew: bool,
    rustup_installed: bool,
}

impl CanonicalRegistry {
    pub fn load_embedded() -> Result<Self> {
        Self::from_packages(Self::parse_toml_packages(EMBEDDED_REGISTRY_TOML)?)
    }

    /// Loads embedded registry and merges user custom mappings from `~/.config/move/registry.toml`.
    pub fn load_with_user_overrides() -> Result<Self> {
        let mut pkgs = Self::parse_toml_packages(EMBEDDED_REGISTRY_TOML)?;
        if let Some(user_path) = Self::user_registry_path() {
            if user_path.exists() {
                if let Ok(raw) = std::fs::read_to_string(&user_path) {
                    if let Ok(user_pkgs) = Self::parse_toml_packages(&raw) {
                        for upkg in user_pkgs {
                            if let Some(existing) = pkgs
                                .iter_mut()
                                .find(|p| p.id.eq_ignore_ascii_case(&upkg.id))
                            {
                                merge_package(existing, upkg);
                            } else {
                                pkgs.push(upkg);
                            }
                        }
                    }
                }
            }
        }
        let mut registry = Self::from_packages(pkgs)?;
        if cfg!(target_os = "linux") {
            registry.linuxbrew = which::which("brew").is_ok();
            if LinuxDistro::detect() == Some(LinuxDistro::Ubuntu) {
                registry.rustup_installed = which::which("rustup").is_ok();
                registry.check_ubuntu_packages(apt_candidate);
            }
        }
        Ok(registry)
    }

    // Keep aliases for scanning, but never offer an unavailable Ubuntu installer.
    fn check_ubuntu_packages(&mut self, available: impl Fn(&str) -> bool) {
        for pkg in &mut self.packages {
            let candidate = if pkg.id == "cargo" {
                &mut pkg.apt
            } else {
                &mut pkg.ubuntu_apt
            };
            if candidate.as_deref().is_some_and(|name| !available(name)) {
                *candidate = None;
            }
        }
    }

    pub fn user_registry_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("move").join("registry.toml"))
    }

    pub fn upsert_user_mapping(
        &mut self,
        source_name: &str,
        target_provider: &str,
        target_package: &str,
    ) -> Result<PathBuf> {
        let path = Self::user_registry_path()
            .context("could not determine user config directory for Move registry")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut user_file: RegistryFile = if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            toml::from_str(&raw).unwrap_or_default()
        } else {
            RegistryFile::default()
        };

        let id = source_name.trim().to_ascii_lowercase();
        let entry = match user_file
            .package
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(&id))
        {
            Some(p) => p,
            None => {
                user_file.package.push(CanonicalPackage {
                    id: id.clone(),
                    description: "User custom mapping".into(),
                    aliases: vec![source_name.to_string()],
                    ..Default::default()
                });
                user_file.package.last_mut().unwrap()
            }
        };

        set_provider_field(entry, target_provider, target_package.to_string());
        let serialized = toml::to_string_pretty(&user_file)?;
        std::fs::write(
            &path,
            format!("# Move User Custom Package Registry\n# Automatically merged on top of built-in registry.\n\n{serialized}"),
        )?;

        *self = Self::load_with_user_overrides()?;
        Ok(path)
    }

    fn parse_toml_packages(raw: &str) -> Result<Vec<CanonicalPackage>> {
        let parsed: RegistryFile =
            toml::from_str(raw).context("failed to parse canonical packages.toml")?;
        Ok(parsed.package)
    }

    fn from_packages(packages: Vec<CanonicalPackage>) -> Result<Self> {
        let mut by_id = HashMap::new();
        let mut by_alias = HashMap::new();

        for (idx, pkg) in packages.iter().enumerate() {
            by_id.insert(pkg.id.to_ascii_lowercase(), idx);

            let candidates = [
                Some(pkg.id.as_str()),
                pkg.brew.as_deref(),
                pkg.brew_cask.as_deref(),
                pkg.winget.as_deref(),
                pkg.scoop.as_deref(),
                pkg.apt.as_deref(),
                pkg.ubuntu_apt.as_deref(),
                pkg.snap.as_deref(),
                pkg.dnf.as_deref(),
                pkg.pacman.as_deref(),
                pkg.cargo.as_deref(),
                pkg.uv.as_deref(),
                pkg.pipx.as_deref(),
                pkg.npm.as_deref(),
            ];
            for cand in candidates.into_iter().flatten() {
                by_alias.insert(cand.to_ascii_lowercase(), idx);
                if let Some(last) = cand.rsplit('/').next() {
                    by_alias.entry(last.to_ascii_lowercase()).or_insert(idx);
                }
            }
            for alias in &pkg.aliases {
                by_alias.insert(alias.to_ascii_lowercase(), idx);
            }
        }

        Ok(Self {
            packages,
            by_id,
            by_alias,
            linuxbrew: false,
            rustup_installed: false,
        })
    }

    pub fn len(&self) -> usize {
        self.packages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    pub fn lookup(&self, query: &str) -> Option<&CanonicalPackage> {
        let key = query.trim().to_ascii_lowercase();
        if let Some(&idx) = self.by_id.get(&key) {
            return Some(&self.packages[idx]);
        }
        if let Some(&idx) = self.by_alias.get(&key) {
            return Some(&self.packages[idx]);
        }
        if let Some((base, _)) = key.split_once('@') {
            if let Some(&idx) = self.by_id.get(base).or_else(|| self.by_alias.get(base)) {
                return Some(&self.packages[idx]);
            }
        }
        None
    }

    /// Canonical id for a scanned package name. Version-pinned Python interpreters keep their
    /// version (`python@3.15`) so that one installed Python never stands in for another.
    pub fn resolve_canonical_id(&self, name: &str) -> Option<String> {
        if let Some(ver) = versioned_python(name) {
            return Some(format!("python@{ver}"));
        }
        self.lookup(name).map(|p| p.id.clone())
    }

    pub fn resolve_for_target(
        &self,
        pkg: &CanonicalPackage,
        target_os: TargetOs,
        linux_distro: Option<LinuxDistro>,
        prefer_modern: bool,
    ) -> Option<(String, String, ExecSpec)> {
        let distro = linux_distro.unwrap_or(LinuxDistro::DebianUbuntu);
        let native: &[(&str, &Option<String>)] = match target_os {
            TargetOs::Macos => &[("brew", &pkg.brew), ("brew-cask", &pkg.brew_cask)],
            TargetOs::Windows => &[("winget", &pkg.winget), ("scoop", &pkg.scoop)],
            TargetOs::Linux => match distro {
                // Preserve the existing APT -> Linuxbrew order where both are available.
                _ if distro.uses_apt() && self.linuxbrew && pkg.brew.is_some() => {
                    &[("apt", &pkg.apt), ("brew", &pkg.brew)]
                }
                LinuxDistro::Ubuntu => &[
                    ("apt", &pkg.apt),
                    ("apt", &pkg.ubuntu_apt),
                    ("snap", &pkg.snap),
                    ("pipx", &pkg.pipx),
                ],
                LinuxDistro::DebianUbuntu | LinuxDistro::Unknown => {
                    &[("apt", &pkg.apt), ("pipx", &pkg.pipx)]
                }
                LinuxDistro::FedoraRhel => &[("dnf", &pkg.dnf), ("brew", &pkg.brew)],
                LinuxDistro::Arch => &[("pacman", &pkg.pacman), ("brew", &pkg.brew)],
            },
        };
        let language = [
            ("uv-tool", &pkg.uv),
            ("npm-global", &pkg.npm),
            ("cargo", &pkg.cargo),
        ];
        // APT-based systems can install language tools without requiring Linuxbrew.
        let (provider, name) = prefer_modern
            .then_some(("uv-tool", &pkg.uv))
            .into_iter()
            .chain(native.iter().copied())
            .chain(language)
            .chain((target_os == TargetOs::Linux).then_some(("brew", &pkg.brew)))
            .find_map(|(provider, package)| package.as_deref().map(|name| (provider, name)))?;
        let exec = match (provider, name) {
            ("apt", "rustup") => {
                apt_install(&["rustup", "build-essential", "pkg-config", "libssl-dev"])
            }
            ("cargo", _) if target_os == TargetOs::Linux && distro.uses_apt() => {
                ExecSpec::structured("cargo", ["install", "--locked", name])
            }
            _ => build_exec_spec(provider, name),
        };
        Some((provider.to_owned(), name.to_owned(), exec))
    }
}

fn apt_install(packages: &[&str]) -> ExecSpec {
    let mut args = vec!["apt-get", "install", "-y", "--no-remove"];
    args.extend_from_slice(packages);
    if cfg!(target_os = "linux") && which::which("sudo").is_err() {
        ExecSpec::structured("apt-get", args[1..].iter().copied())
    } else {
        ExecSpec::structured("sudo", args)
    }
}

fn apt_candidate(name: &str) -> bool {
    std::process::Command::new("apt-cache")
        .env("LC_ALL", "C")
        .args(["policy", "--", name])
        .output()
        .is_ok_and(|out| {
            out.status.success()
                && String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter_map(|line| line.trim().strip_prefix("Candidate: "))
                    .any(|version| version != "(none)")
        })
}

/// Builds a safe structured `ExecSpec` (no shell injection or PowerShell `@` splatting bugs).
pub fn build_exec_spec(provider: &str, pkg: &str) -> ExecSpec {
    match provider {
        "brew" => ExecSpec::structured("brew", ["install", pkg]),
        "brew-cask" => ExecSpec::structured("brew", ["install", "--cask", pkg]),
        "winget" => ExecSpec::structured(
            "winget",
            [
                "install",
                "--id",
                pkg,
                "--exact",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ],
        ),
        "scoop" => ExecSpec::structured("scoop", ["install", pkg]),
        "snap" => {
            let mut args = vec!["snap", "install", pkg];
            if pkg == "code" {
                args.push("--classic");
            }
            ExecSpec::structured("sudo", args)
        }
        "apt" => apt_install(&[pkg]),
        "dnf" => ExecSpec::structured("sudo", ["dnf", "install", "-y", pkg]),
        "pacman" => ExecSpec::structured("sudo", ["pacman", "-S", "--noconfirm", "--needed", pkg]),
        "uv-tool" => ExecSpec::structured("uv", ["tool", "install", pkg]),
        "uv-python" => ExecSpec::structured("uv", ["python", "install", pkg]),
        "uv-pip" => ExecSpec::structured("uv", ["pip", "install", "--system", pkg]),
        "pipx" => ExecSpec::structured("pipx", ["install", pkg]),
        "pip" => ExecSpec::structured("python3", ["-m", "pip", "install", pkg]),
        "pyenv" => ExecSpec::structured("pyenv", ["install", "-s", pkg]),
        "fnm" => ExecSpec::structured("fnm", ["install", pkg]),
        "volta" => ExecSpec::structured("volta", ["install", pkg]),
        "mise" => ExecSpec::structured("mise", ["use", "--global", pkg]),
        "npm-global" => ExecSpec::structured("npm", ["install", "-g", pkg]),
        "pnpm-global" => ExecSpec::structured("pnpm", ["add", "-g", pkg]),
        "yarn-global" => ExecSpec::structured("yarn", ["global", "add", pkg]),
        "bun-global" => ExecSpec::structured("bun", ["add", "-g", pkg]),
        "cargo" => ExecSpec::structured("cargo", ["install", pkg]),
        "go-bin" => ExecSpec::structured("go", ["install", pkg]),
        "vscode" => ExecSpec::structured("code", ["--install-extension", pkg]),
        "cursor" => ExecSpec::structured("cursor", ["--install-extension", pkg]),
        "windsurf" => ExecSpec::structured("windsurf", ["--install-extension", pkg]),
        "custom" => ExecSpec::shell(pkg),
        other => ExecSpec::structured(other, ["install", pkg]),
    }
}

pub fn build_install_command(provider: &str, pkg: &str) -> String {
    build_exec_spec(provider, pkg).display_command()
}

/// Extracts `X.Y` from a version-pinned Python interpreter package of any supported manager:
/// `python@3.15` (Homebrew), `Python.Python.3.15` (WinGet), `python3.15` (APT/DNF).
pub fn versioned_python(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    let ver = if let Some(v) = n.strip_prefix("python@") {
        v
    } else if let Some(v) = n.strip_prefix("python.python.") {
        v
    } else {
        n.strip_prefix("python").filter(|v| v.starts_with("3."))?
    };
    let parts: Vec<&str> = ver.split('.').collect();
    let valid = parts.len() == 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    valid.then(|| ver.to_string())
}

/// Install route for a specific Python `X.Y` on the target OS. Linux distros rarely ship
/// arbitrary versions, so Linux goes through `uv python install`.
fn versioned_python_target(ver: &str, target_os: TargetOs) -> (String, String) {
    match target_os {
        TargetOs::Macos => ("brew".into(), format!("python@{ver}")),
        TargetOs::Windows => ("winget".into(), format!("Python.Python.{ver}")),
        TargetOs::Linux => ("uv-python".into(), ver.to_string()),
    }
}

/// Whether a system package provider can run natively on the target OS / distro.
fn provider_native_to(provider: &str, target_os: TargetOs, distro: Option<LinuxDistro>) -> bool {
    let distro = distro.unwrap_or(LinuxDistro::DebianUbuntu);
    match provider {
        "brew" | "brew-cask" => target_os == TargetOs::Macos,
        "winget" | "scoop" => target_os == TargetOs::Windows,
        "apt" => target_os == TargetOs::Linux && distro.uses_apt(),
        "dnf" => target_os == TargetOs::Linux && distro == LinuxDistro::FedoraRhel,
        "pacman" => target_os == TargetOs::Linux && distro == LinuxDistro::Arch,
        _ => false,
    }
}

/// `name@1.2` style version-pinned formula (not an npm scope like `@openai/codex`).
fn pinned_version(name: &str) -> Option<&str> {
    let (base, ver) = name.split_once('@')?;
    (!base.is_empty() && ver.starts_with(|c: char| c.is_ascii_digit())).then_some(ver)
}

pub fn suggested_providers_for_os(target_os: TargetOs) -> &'static [&'static str] {
    match target_os {
        TargetOs::Windows => &[
            "winget",
            "scoop",
            "uv-tool",
            "npm-global",
            "cargo",
            "custom",
        ],
        TargetOs::Macos => &[
            "brew",
            "brew-cask",
            "uv-tool",
            "npm-global",
            "cargo",
            "custom",
        ],
        TargetOs::Linux => &[
            "apt",
            "snap",
            "dnf",
            "pacman",
            "pipx",
            "brew",
            "uv-tool",
            "npm-global",
            "cargo",
            "custom",
        ],
    }
}

pub fn search_local_candidates(query: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let q = query.trim();
    if q.is_empty() {
        return results;
    }

    match TargetOs::current() {
        TargetOs::Windows => {
            if let Ok(res) = run_capture("winget", &["search", q, "--accept-source-agreements"]) {
                if res.success {
                    for line in res.stdout.lines().skip(2) {
                        let cols: Vec<_> = line.split_whitespace().collect();
                        if let Some(id) = cols.iter().find(|c| c.contains('.')) {
                            results.push(("winget".into(), (*id).to_string()));
                            if results.len() >= 6 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        TargetOs::Macos => {
            if let Ok(res) = run_capture("brew", &["search", "--formula", q]) {
                if res.success {
                    for line in res.stdout.lines() {
                        let name = line.trim();
                        if !name.is_empty() && !name.starts_with("==>") {
                            results.push(("brew".into(), name.to_string()));
                            if results.len() >= 6 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        TargetOs::Linux => {
            if let Ok(res) = run_capture("apt-cache", &["search", "--names-only", q]) {
                if res.success {
                    for line in res.stdout.lines() {
                        if let Some((pkg, _)) = line.split_once(" - ") {
                            results.push(("apt".into(), pkg.trim().to_string()));
                            if results.len() >= 6 {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    results
}

fn merge_package(dst: &mut CanonicalPackage, src: CanonicalPackage) {
    if !src.description.is_empty() && dst.description.is_empty() {
        dst.description = src.description;
    }
    for a in src.aliases {
        if !dst.aliases.contains(&a) {
            dst.aliases.push(a);
        }
    }
    if src.brew.is_some() {
        dst.brew = src.brew;
    }
    if src.brew_cask.is_some() {
        dst.brew_cask = src.brew_cask;
    }
    if src.winget.is_some() {
        dst.winget = src.winget;
    }
    if src.scoop.is_some() {
        dst.scoop = src.scoop;
    }
    if src.apt.is_some() {
        dst.apt = src.apt;
    }
    if src.ubuntu_apt.is_some() {
        dst.ubuntu_apt = src.ubuntu_apt;
    }
    if src.snap.is_some() {
        dst.snap = src.snap;
    }
    if src.dnf.is_some() {
        dst.dnf = src.dnf;
    }
    if src.pacman.is_some() {
        dst.pacman = src.pacman;
    }
    if src.cargo.is_some() {
        dst.cargo = src.cargo;
    }
    if src.uv.is_some() {
        dst.uv = src.uv;
    }
    if src.pipx.is_some() {
        dst.pipx = src.pipx;
    }
    if src.npm.is_some() {
        dst.npm = src.npm;
    }
}

fn set_provider_field(pkg: &mut CanonicalPackage, provider: &str, val: String) {
    match provider {
        "brew" => pkg.brew = Some(val),
        "brew-cask" => pkg.brew_cask = Some(val),
        "winget" => pkg.winget = Some(val),
        "scoop" => pkg.scoop = Some(val),
        "apt" => pkg.apt = Some(val),
        "snap" => pkg.snap = Some(val),
        "dnf" => pkg.dnf = Some(val),
        "pacman" => pkg.pacman = Some(val),
        "cargo" => pkg.cargo = Some(val),
        "uv" | "uv-tool" => pkg.uv = Some(val),
        "pipx" => pkg.pipx = Some(val),
        "npm" | "npm-global" => pkg.npm = Some(val),
        _ => {}
    }
}

impl PackageTranslator for CanonicalRegistry {
    fn translate(
        &self,
        item: &PackageItem,
        source_os: TargetOs,
        target_os: TargetOs,
        linux_distro: Option<LinuxDistro>,
        prefer_modern: bool,
    ) -> PlanStep {
        let step_id = if item.provider == "mise" {
            format!("mise:{}", item.install_spec())
        } else {
            format!("{}:{}", item.provider, item.name)
        };

        // 0. Explicit per-item user override takes highest priority
        if let Some(ov) = item.target_overrides.get(&target_os) {
            return build_override_step(item, ov, &step_id);
        }

        // 1. OS incompatibility filter
        if let Some(reason) =
            os_filters::check_os_incompatibility(&item.provider, &item.name, target_os)
        {
            return PlanStep {
                id: step_id,
                stage: item.category.dag_stage(),
                category: item.category,
                source_name: item.name.clone(),
                source_provider: item.provider.clone(),
                canonical_id: item.canonical_id.clone(),
                target_provider: None,
                target_package: None,
                exec: None,
                action: StepAction::SkipIncompatible,
                reason: reason.to_string(),
            };
        }

        // 2. Language-level cross-platform ecosystems
        if let Some(step) = translate_language_or_ide(item, target_os, prefer_modern, &step_id) {
            return step;
        }

        // 3. System packages: Canonical Registry
        let canonical = item
            .canonical_id
            .as_deref()
            .and_then(|id| self.lookup(id))
            .or_else(|| self.lookup(&item.name));

        // 3a. Same OS and the source package manager works here: reinstall exactly what was
        //     there (keeps pinned versions such as `python@3.15` / `postgresql@15`), unless the
        //     user asked for the modern toolchain and a uv route exists.
        let modern_upgrade = prefer_modern && canonical.is_some_and(|p| p.uv.is_some());
        if source_os == target_os
            && !modern_upgrade
            && provider_native_to(&item.provider, target_os, linux_distro)
        {
            if let Some(exec) = same_os_exec_spec(&item.provider, &item.name) {
                return PlanStep {
                    id: step_id,
                    stage: item.category.dag_stage(),
                    category: item.category,
                    source_name: item.name.clone(),
                    source_provider: item.provider.clone(),
                    canonical_id: self.resolve_canonical_id(&item.name),
                    target_provider: Some(item.provider.clone()),
                    target_package: Some(item.name.clone()),
                    exec: Some(exec),
                    action: StepAction::Install,
                    reason: format!("同系统原样还原 ({})", item.provider),
                };
            }
        }

        // 3b. Version-pinned Python interpreter: keep the exact X.Y across systems.
        if let Some(ver) = versioned_python(&item.name) {
            let (t_prov, t_pkg) = versioned_python_target(&ver, target_os);
            return PlanStep {
                id: step_id,
                stage: item.category.dag_stage(),
                category: item.category,
                source_name: item.name.clone(),
                source_provider: item.provider.clone(),
                canonical_id: Some(format!("python@{ver}")),
                target_provider: Some(t_prov.clone()),
                exec: Some(build_exec_spec(&t_prov, &t_pkg)),
                target_package: Some(t_pkg.clone()),
                action: StepAction::Install,
                reason: format!(
                    "跨平台映射: {} ({}) -> {} ({}), 保持 Python {ver}",
                    item.name, item.provider, t_pkg, t_prov
                ),
            };
        }

        if let Some(pkg) = canonical {
            if let Some((t_prov, t_pkg, exec)) =
                self.resolve_for_target(pkg, target_os, linux_distro, prefer_modern)
            {
                let mut cross_note = if source_os != target_os {
                    format!(
                        "跨平台映射: {} ({}) -> {} ({})",
                        item.name, item.provider, t_pkg, t_prov
                    )
                } else {
                    format!("规范映射安装 ({t_prov})")
                };
                if let Some(ver) = pinned_version(&item.name) {
                    if !t_pkg.contains(ver) {
                        cross_note.push_str(&format!("；原为 {ver} 版，将装默认版本"));
                    }
                }
                return PlanStep {
                    id: step_id,
                    stage: item.category.dag_stage(),
                    category: item.category,
                    source_name: item.name.clone(),
                    source_provider: item.provider.clone(),
                    canonical_id: Some(pkg.id.clone()),
                    target_provider: Some(t_prov),
                    target_package: Some(t_pkg),
                    exec: Some(exec),
                    action: StepAction::Install,
                    reason: cross_note,
                };
            }
        }

        // 4. Unmapped package -> needs manual review
        PlanStep {
            id: step_id,
            stage: item.category.dag_stage(),
            category: item.category,
            source_name: item.name.clone(),
            source_provider: item.provider.clone(),
            canonical_id: item.canonical_id.clone(),
            target_provider: None,
            target_package: None,
            exec: None,
            action: StepAction::NeedsManualReview,
            reason: format!(
                "跨系统 ({source_os} -> {target_os}) 未命中映射库（可在 TUI 按 e 指定映射，或运行 `move resolve`）"
            ),
        }
    }

    fn bootstrap_tool(
        &self,
        tool_id: &str,
        target_os: TargetOs,
        linux_distro: Option<LinuxDistro>,
    ) -> Option<PlanStep> {
        let pkg = self.lookup(tool_id)?;
        let (t_prov, t_pkg, exec) = if target_os == TargetOs::Linux
            && linux_distro == Some(LinuxDistro::Ubuntu)
            && tool_id == "cargo"
            && (self.rustup_installed
                || self
                    .lookup("rustup")
                    .is_some_and(|p| p.ubuntu_apt.is_some()))
        {
            (
                "rustup".into(),
                "stable".into(),
                ExecSpec::structured(
                    "rustup",
                    [
                        "toolchain",
                        "install",
                        "stable",
                        "--profile",
                        "minimal",
                        "--no-self-update",
                    ],
                ),
            )
        } else {
            self.resolve_for_target(pkg, target_os, linux_distro, false)?
        };
        Some(PlanStep {
            id: format!("bootstrap:{}", pkg.id),
            stage: 0,
            category: move_core::manifest::ItemCategory::SystemPackage,
            source_name: pkg.id.clone(),
            source_provider: "bootstrap".into(),
            canonical_id: Some(pkg.id.clone()),
            target_provider: Some(t_prov.clone()),
            target_package: Some(t_pkg),
            exec: Some(exec),
            action: StepAction::Install,
            reason: format!("新机缺少 {}，后续步骤要用，先装 ({t_prov})", pkg.id),
        })
    }
}

fn build_override_step(item: &PackageItem, ov: &TargetOverride, step_id: &str) -> PlanStep {
    let exec = match &ov.command {
        Some(c) => ExecSpec::shell(c.clone()),
        None => build_exec_spec(&ov.provider, &ov.package),
    };
    let reason = if matches!(exec, ExecSpec::Shell { .. }) {
        "由清单指定".into()
    } else {
        format!("用户手动映射 ({}:{})", ov.provider, ov.package)
    };
    PlanStep {
        id: step_id.to_string(),
        stage: item.category.dag_stage(),
        category: item.category,
        source_name: item.name.clone(),
        source_provider: item.provider.clone(),
        canonical_id: item.canonical_id.clone(),
        target_provider: Some(ov.provider.clone()),
        target_package: Some(ov.package.clone()),
        exec: Some(exec),
        action: StepAction::Install,
        reason,
    }
}

fn translate_language_or_ide(
    item: &PackageItem,
    target_os: TargetOs,
    prefer_modern: bool,
    step_id: &str,
) -> Option<PlanStep> {
    let spec = item.install_spec();
    let (target_provider, exec, reason) = match item.provider.as_str() {
        "pyenv" | "uv-python" => {
            if prefer_modern || item.provider == "uv-python" || target_os == TargetOs::Windows {
                (
                    "uv-python",
                    build_exec_spec("uv-python", &item.name),
                    "通过 uv 安装 Python 运行时".to_string(),
                )
            } else {
                (
                    "pyenv",
                    build_exec_spec("pyenv", &item.name),
                    "通过 pyenv 安装 Python 运行时".to_string(),
                )
            }
        }
        "uv-tool" => (
            "uv-tool",
            build_exec_spec("uv-tool", &item.name),
            "通过 uv tool 安装 Python CLI".to_string(),
        ),
        "pipx" => {
            if prefer_modern {
                (
                    "uv-tool",
                    build_exec_spec("uv-tool", &item.name),
                    "现代化升级: pipx -> uv tool".to_string(),
                )
            } else {
                (
                    "pipx",
                    build_exec_spec("pipx", &item.name),
                    "通过 pipx 隔离安装 Python CLI".to_string(),
                )
            }
        }
        "pip-top" => {
            if prefer_modern {
                (
                    "uv-pip",
                    build_exec_spec("uv-pip", &spec),
                    "基于依赖图去噪后的顶层 Python 包 (uv)".to_string(),
                )
            } else {
                let python_bin = if target_os == TargetOs::Windows {
                    "python"
                } else {
                    "python3"
                };
                (
                    "pip",
                    ExecSpec::structured(python_bin, ["-m", "pip", "install", &spec]),
                    "基于依赖图去噪后的顶层 Python 包 (pip)".to_string(),
                )
            }
        }
        "mise" => (
            "mise",
            build_exec_spec("mise", &spec),
            "通过 mise 安装多语言运行时".to_string(),
        ),
        "nvm" | "fnm" | "volta-node" | "mise-node" => {
            if prefer_modern {
                (
                    "fnm",
                    build_exec_spec("fnm", &item.name),
                    "现代化升级: 使用 fnm 安装 Node 版本".to_string(),
                )
            } else if item.provider == "fnm" {
                (
                    "fnm",
                    build_exec_spec("fnm", &item.name),
                    "通过 fnm 安装 Node 版本".to_string(),
                )
            } else if item.provider == "volta-node" {
                (
                    "volta",
                    build_exec_spec("volta", &format!("node@{}", item.name)),
                    "通过 volta 安装 Node 版本".to_string(),
                )
            } else {
                (
                    "fnm",
                    build_exec_spec("fnm", &item.name),
                    "跨平台安装 Node 版本 (nvm -> fnm 兼容)".to_string(),
                )
            }
        }
        "npm-global" => (
            "npm-global",
            build_exec_spec("npm-global", &spec),
            "安装全局 npm 包".to_string(),
        ),
        "pnpm-global" => (
            "pnpm-global",
            build_exec_spec("pnpm-global", &spec),
            "安装全局 pnpm 包".to_string(),
        ),
        "yarn-global" => (
            "yarn-global",
            build_exec_spec("yarn-global", &spec),
            "安装全局 yarn 包".to_string(),
        ),
        "bun-global" => (
            "bun-global",
            build_exec_spec("bun-global", &spec),
            "安装全局 bun 包".to_string(),
        ),
        "cargo" => (
            "cargo",
            build_exec_spec("cargo", &item.name),
            "通过 cargo 安装 Rust CLI 工具".to_string(),
        ),
        "go-bin" => {
            let spec = item
                .meta
                .get("module_path")
                .cloned()
                .unwrap_or_else(|| item.name.clone());
            (
                "go-bin",
                build_exec_spec("go-bin", &format!("{spec}@latest")),
                "通过 go install 重建 Go 工具".to_string(),
            )
        }
        "vscode" => (
            "vscode",
            build_exec_spec("vscode", &item.name),
            "安装 VS Code 插件".to_string(),
        ),
        "cursor" => (
            "cursor",
            build_exec_spec("cursor", &item.name),
            "安装 Cursor 插件".to_string(),
        ),
        "windsurf" => (
            "windsurf",
            build_exec_spec("windsurf", &item.name),
            "安装 Windsurf 插件".to_string(),
        ),
        _ => return None,
    };

    Some(PlanStep {
        id: step_id.to_owned(),
        stage: item.category.dag_stage(),
        category: item.category,
        source_name: item.name.clone(),
        source_provider: item.provider.clone(),
        canonical_id: item.canonical_id.clone(),
        target_provider: Some(target_provider.to_string()),
        target_package: Some(spec),
        exec: Some(exec),
        action: StepAction::Install,
        reason,
    })
}

fn same_os_exec_spec(provider: &str, name: &str) -> Option<ExecSpec> {
    match provider {
        "brew" | "brew-cask" | "winget" | "scoop" | "apt" | "dnf" | "pacman" => {
            Some(build_exec_spec(provider, name))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use move_core::manifest::ItemCategory;
    use std::collections::{BTreeMap, HashSet};

    #[test]
    fn ubuntu_only_adds_available_packages_and_preserves_linuxbrew() {
        let mut reg = CanonicalRegistry::load_embedded().unwrap();
        let ubuntu = Some(LinuxDistro::Ubuntu);
        let tool = |r: &CanonicalRegistry, name| {
            r.bootstrap_tool(name, TargetOs::Linux, ubuntu)
                .unwrap()
                .exec
                .unwrap()
                .display_command()
        };
        assert!(tool(&reg, "rustup").contains("apt-get install"));
        assert!(tool(&reg, "cargo").starts_with("rustup toolchain install"));
        reg.check_ubuntu_packages(|name| matches!(name, "git-delta" | "cargo"));
        assert!(tool(&reg, "cargo").contains("apt-get install -y --no-remove cargo"));
        reg.rustup_installed = true;
        assert!(tool(&reg, "cargo").starts_with("rustup toolchain install"));
        reg.rustup_installed = false;
        reg.check_ubuntu_packages(|name| name != "cargo");
        assert!(reg
            .bootstrap_tool("cargo", TargetOs::Linux, ubuntu)
            .is_none());
        assert!(tool(&reg, "delta").contains("apt-get install"));
        for id in ["rustup", "dotnet"] {
            assert!(!tool(&reg, id).contains("apt-get"));
        }
        reg.linuxbrew = true;
        assert_eq!(tool(&reg, "fnm"), "brew install fnm");
        assert_eq!(tool(&reg, "dotnet"), "brew install dotnet");
        assert!(tool(&reg, "git").contains("apt-get install"));
    }

    #[test]
    fn embedded_registry_has_unique_valid_ids() {
        let pkgs = CanonicalRegistry::parse_toml_packages(EMBEDDED_REGISTRY_TOML)
            .expect("packages.toml must parse cleanly");
        let mut seen = HashSet::new();
        for p in &pkgs {
            assert!(!p.id.trim().is_empty(), "package id cannot be empty");
            assert!(
                seen.insert(p.id.to_ascii_lowercase()),
                "duplicate canonical id in registry/packages.toml: {}",
                p.id
            );
        }
        assert!(pkgs.len() >= 100, "expected >= 100 canonical packages");
    }

    #[test]
    fn maps_brew_ripgrep_to_windows_winget() {
        let reg = CanonicalRegistry::load_embedded().expect("embedded registry");
        let item = PackageItem {
            name: "ripgrep".into(),
            canonical_id: reg.resolve_canonical_id("ripgrep"),
            provider: "brew".into(),
            category: ItemCategory::SystemPackage,
            version: Some("14.1.1".into()),
            meta: BTreeMap::new(),
            target_overrides: BTreeMap::new(),
            selected: true,
            note: None,
        };
        let step = reg.translate(&item, TargetOs::Macos, TargetOs::Windows, None, false);
        assert_eq!(step.action, StepAction::Install);
        assert_eq!(step.target_provider.as_deref(), Some("winget"));
        assert_eq!(
            step.target_package.as_deref(),
            Some("BurntSushi.ripgrep.MSVC")
        );
    }

    #[test]
    fn skips_pyobjc_and_cocoapods_on_windows() {
        let reg = CanonicalRegistry::load_embedded().expect("embedded registry");
        let item = PackageItem {
            name: "pyobjc-core".into(),
            canonical_id: None,
            provider: "pip-top".into(),
            category: ItemCategory::PythonPackage,
            version: Some("10.3".into()),
            meta: BTreeMap::new(),
            target_overrides: BTreeMap::new(),
            selected: true,
            note: None,
        };
        assert_eq!(
            reg.translate(&item, TargetOs::Macos, TargetOs::Windows, None, false)
                .action,
            StepAction::SkipIncompatible
        );

        let pods = PackageItem {
            name: "cocoapods".into(),
            canonical_id: None,
            provider: "brew".into(),
            category: ItemCategory::SystemPackage,
            version: None,
            meta: BTreeMap::new(),
            target_overrides: BTreeMap::new(),
            selected: true,
            note: None,
        };
        assert_eq!(
            reg.translate(&pods, TargetOs::Macos, TargetOs::Windows, None, false)
                .action,
            StepAction::SkipIncompatible
        );
    }

    #[test]
    fn user_override_takes_priority_over_manual_review() {
        let reg = CanonicalRegistry::load_embedded().expect("embedded registry");
        let mut overrides = BTreeMap::new();
        overrides.insert(
            TargetOs::Windows,
            TargetOverride {
                provider: "winget".into(),
                package: "CustomVendor.MyTool".into(),
                command: None,
            },
        );
        let item = PackageItem {
            name: "my-obscure-tool".into(),
            canonical_id: None,
            provider: "brew".into(),
            category: ItemCategory::SystemPackage,
            version: None,
            meta: BTreeMap::new(),
            target_overrides: overrides,
            selected: true,
            note: None,
        };
        let step = reg.translate(&item, TargetOs::Macos, TargetOs::Windows, None, false);
        assert_eq!(step.action, StepAction::Install);
        assert_eq!(step.target_package.as_deref(), Some("CustomVendor.MyTool"));
    }

    #[test]
    fn maps_fd_to_ubuntu_apt_fd_find() {
        let reg = CanonicalRegistry::load_embedded().expect("embedded registry");
        let item = PackageItem {
            name: "fd".into(),
            canonical_id: Some("fd".into()),
            provider: "brew".into(),
            category: ItemCategory::SystemPackage,
            version: None,
            meta: BTreeMap::new(),
            target_overrides: BTreeMap::new(),
            selected: true,
            note: None,
        };
        let step = reg.translate(
            &item,
            TargetOs::Macos,
            TargetOs::Linux,
            Some(LinuxDistro::DebianUbuntu),
            false,
        );
        assert_eq!(step.action, StepAction::Install);
        assert_eq!(step.target_provider.as_deref(), Some("apt"));
        assert_eq!(step.target_package.as_deref(), Some("fd-find"));
    }
}
