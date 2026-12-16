//! Plans a real-world old-Mac manifest for a *fresh* target machine and checks what would
//! actually run there: right versions, every tool installed before it is used, and nothing
//! silently assumed to exist.

use move_core::manifest::MoveManifest;
use move_core::planner::{build_plan_with, ExecSpec, MigrationPlan, PlanStep, StepAction};
use move_core::platform::{LinuxDistro, TargetOs};
use move_registry::CanonicalRegistry;
use std::path::Path;

fn fixture() -> MoveManifest {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mac-old-machine.toml");
    MoveManifest::load_toml(&path).expect("fixture manifest parses")
}

/// A fresh machine: nothing on PATH except the OS's default package manager.
fn fresh_plan(target: TargetOs, distro: Option<LinuxDistro>) -> MigrationPlan {
    let reg = CanonicalRegistry::load_embedded().expect("embedded registry");
    build_plan_with(&fixture(), target, distro, false, &reg, &|_| false, true)
}

fn step<'a>(plan: &'a MigrationPlan, source_name: &str) -> &'a PlanStep {
    plan.steps
        .iter()
        .find(|s| s.source_name == source_name)
        .unwrap_or_else(|| panic!("no step for {source_name}"))
}

fn position(plan: &MigrationPlan, id: &str) -> usize {
    plan.steps
        .iter()
        .position(|s| s.id == id)
        .unwrap_or_else(|| panic!("no step with id {id}: {:#?}", ids(plan)))
}

fn ids(plan: &MigrationPlan) -> Vec<&str> {
    plan.steps.iter().map(|s| s.id.as_str()).collect()
}

/// Every installable step's tool is either the target's default manager or installed by an
/// earlier step.
fn assert_tools_installed_before_use(plan: &MigrationPlan, default_manager: &str) {
    for (i, s) in plan.steps.iter().enumerate() {
        if s.action != StepAction::Install {
            continue;
        }
        let Some(prog) = s.required_program() else {
            continue;
        };
        if prog == default_manager {
            continue;
        }
        let Some(tool) =
            move_core::planner::tool_on_target(prog, plan.target_os, plan.target_linux_distro)
        else {
            continue;
        };
        let provided_earlier = plan.steps[..i].iter().any(|p| {
            p.action == StepAction::Install
                && p.canonical_id
                    .as_deref()
                    .is_some_and(|c| c.split('@').next() == Some(tool))
        });
        assert!(
            provided_earlier,
            "step {} runs `{prog}` but nothing before it installs {tool}; plan: {:#?}",
            s.id,
            ids(plan)
        );
    }
}

#[test]
fn windows_keeps_python_version_and_installs_tools_first() {
    let plan = fresh_plan(TargetOs::Windows, None);

    let py = step(&plan, "python@3.15");
    assert_eq!(py.target_provider.as_deref(), Some("winget"));
    assert_eq!(py.target_package.as_deref(), Some("Python.Python.3.15"));

    // fnm, conda and VS Code are not in the manifest but later steps need them.
    assert!(position(&plan, "bootstrap:fnm") < position(&plan, "fnm:22.11.0"));
    assert!(position(&plan, "bootstrap:miniforge") < position(&plan, "conda-env:ml"));
    assert!(position(&plan, "bootstrap:vscode") < position(&plan, "vscode:ms-python.python"));
    assert_eq!(
        step(&plan, "miniforge").target_package.as_deref(),
        Some("CondaForge.Miniforge3")
    );

    // uv, node and python come from the user's own brew items: no duplicate bootstrap.
    for dup in ["bootstrap:uv", "bootstrap:nodejs", "bootstrap:python"] {
        assert!(!ids(&plan).contains(&dup), "unexpected {dup}");
    }

    // Scoop is not on a fresh Windows: iperf3 is blocked with a fix, not left to fail.
    let iperf = step(&plan, "iperf3");
    assert_eq!(iperf.action, StepAction::MissingTool);
    assert!(iperf.reason.contains("Scoop"), "{}", iperf.reason);

    assert_tools_installed_before_use(&plan, "winget");
}

#[test]
fn custom_override_stays_a_visible_shell_command() {
    let plan = fresh_plan(TargetOs::Windows, None);
    let custom = step(&plan, "my-internal-cli");
    assert_eq!(custom.action, StepAction::Install);
    assert!(matches!(custom.exec, Some(ExecSpec::Shell { .. })));
}

#[test]
fn linux_uses_uv_for_pinned_python_and_blocks_tools_it_cannot_install() {
    let plan = fresh_plan(TargetOs::Linux, Some(LinuxDistro::DebianUbuntu));

    let py = step(&plan, "python@3.15");
    assert_eq!(py.target_provider.as_deref(), Some("uv-python"));
    assert_eq!(py.target_package.as_deref(), Some("3.15"));

    // No Linux package for Miniforge in the registry: say so instead of running `conda`.
    let conda = step(&plan, "conda env: ml");
    assert_eq!(conda.action, StepAction::MissingTool);
    assert!(conda.reason.contains("conda"), "{}", conda.reason);

    assert_tools_installed_before_use(&plan, "apt-get");
}

#[test]
fn same_os_restores_the_exact_pinned_formula() {
    let plan = fresh_plan(TargetOs::Macos, None);
    let py = step(&plan, "python@3.15");
    assert_eq!(py.target_provider.as_deref(), Some("brew"));
    assert_eq!(py.target_package.as_deref(), Some("python@3.15"));
    assert!(!ids(&plan)
        .iter()
        .any(|id| id.starts_with("bootstrap:python")));
    assert_tools_installed_before_use(&plan, "brew");
}

#[test]
fn a_different_python_on_the_target_does_not_count_as_installed() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut plan = build_plan_with(
        &fixture(),
        TargetOs::Macos,
        None,
        false,
        &reg,
        &|_| false,
        true,
    );
    let installed = [
        "brew:python@3.12",
        "pkg:python@3.12",
        "canonical:python@3.12",
        "canonical:python",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    plan.mark_already_installed(&installed);
    assert_eq!(step(&plan, "python@3.15").action, StepAction::Install);
}

#[test]
fn missing_homebrew_on_this_mac_blocks_brew_steps_with_the_install_hint() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    // Planning for "this machine" (no fresh-machine assumptions) where nothing exists.
    let plan = build_plan_with(
        &fixture(),
        TargetOs::Macos,
        None,
        false,
        &reg,
        &|_| false,
        false,
    );
    let git = step(&plan, "git");
    assert_eq!(git.action, StepAction::MissingTool);
    assert!(git.reason.contains("Homebrew"), "{}", git.reason);
    assert!(git.reason.contains("install.sh"), "{}", git.reason);
}

#[test]
fn exact_version_must_be_installed_even_when_the_name_matches() {
    for modern in [false, true] {
        let mut plan = build_plan_with(
            &fixture(),
            TargetOs::Macos,
            None,
            modern,
            &CanonicalRegistry::load_embedded().unwrap(),
            &|_| true,
            false,
        );
        let mut installed = ["pip-top:pandas", "pkg:pandas", "pip-top:pandas==3.1.0"]
            .into_iter()
            .map(str::to_string)
            .collect();
        plan.mark_already_installed(&installed);
        assert_eq!(step(&plan, "pandas").action, StepAction::Install);
        installed.insert("pip-top:pandas==3.1.1".into());
        plan.mark_already_installed(&installed);
        assert_eq!(step(&plan, "pandas").action, StepAction::AlreadyInstalled);
    }
}

#[test]
fn fresh_ubuntu_installs_uv_before_python_without_homebrew() {
    let plan = fresh_plan(TargetOs::Linux, Some(LinuxDistro::DebianUbuntu));
    assert_eq!(
        step(&plan, "uv").command_preview().as_deref(),
        Some("pipx install uv")
    );
    assert!(position(&plan, "bootstrap:pipx") < position(&plan, "brew:uv"));
    assert!(position(&plan, "brew:uv") < position(&plan, "brew:python@3.15"));
    assert_eq!(step(&plan, "python@3.15").action, StepAction::Install);
    assert_eq!(step(&plan, "3.11.13").action, StepAction::Install);
    assert!(plan
        .steps
        .iter()
        .all(|s| s.required_program() != Some("brew")));
}

#[test]
fn ubuntu_uses_native_installers_in_dependency_order_and_checks_real_tools() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut manifest = fixture();
    // Explicit pipx must be moved ahead of the automatic uv step, not installed twice.
    manifest.items.retain(|p| p.name != "uv");
    for name in [
        "pipx",
        "git-delta",
        "dotnet",
        "gemini-cli",
        "bun",
        "starship",
    ] {
        let mut item = manifest.items[0].clone();
        item.name = name.to_owned();
        item.canonical_id = reg.resolve_canonical_id(name);
        manifest.items.push(item);
    }
    let ubuntu = |fresh| {
        build_plan_with(
            &manifest,
            TargetOs::Linux,
            Some(LinuxDistro::Ubuntu),
            false,
            &reg,
            &|p| p == "apt-get",
            fresh,
        )
    };
    let plan = ubuntu(true);
    assert!(position(&plan, "brew:pipx") < position(&plan, "bootstrap:uv"));
    assert!(!ids(&plan).contains(&"bootstrap:pipx"));
    assert!(position(&plan, "bootstrap:uv") < position(&plan, "brew:python@3.15"));
    assert!(position(&plan, "bootstrap:npm") < position(&plan, "brew:bun"));
    assert!(position(&plan, "bootstrap:rustup") < position(&plan, "bootstrap:cargo"));
    assert!(position(&plan, "bootstrap:cargo") < position(&plan, "bootstrap:fnm"));
    assert!(position(&plan, "bootstrap:fnm") < position(&plan, "fnm:22.11.0"));
    assert_eq!(
        step(&plan, "git-delta").target_provider.as_deref(),
        Some("apt")
    );
    assert_eq!(
        step(&plan, "dotnet").target_package.as_deref(),
        Some("dotnet-sdk-10.0")
    );
    assert_eq!(step(&plan, "gemini-cli").required_program(), Some("npm"));
    assert_eq!(
        step(&plan, "vscode").command_preview().as_deref(),
        Some("sudo snap install code --classic")
    );
    assert_eq!(step(&plan, "ms-python.python").action, StepAction::Install);
    assert_tools_installed_before_use(&plan, "apt-get");
    let server = ubuntu(false);
    let ext = step(&server, "ms-python.python");
    assert_eq!(ext.action, StepAction::MissingTool);
    assert!(ext.reason.contains("Snap"));
    assert_eq!(step(&server, "3.11.13").action, StepAction::Install);
    let no_apt = build_plan_with(
        &manifest,
        TargetOs::Linux,
        Some(LinuxDistro::Ubuntu),
        false,
        &reg,
        &|_| false,
        false,
    );
    assert_eq!(step(&no_apt, "3.11.13").action, StepAction::MissingTool);
}

#[test]
fn linux_recognizes_upstream_installs_without_homebrew() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut manifest = fixture();
    manifest.conda_envs.clear();
    manifest.items.truncate(2);
    for (item, name) in manifest.items.iter_mut().zip(["nvm", "ollama-app"]) {
        item.name = name.into();
        item.canonical_id = reg.resolve_canonical_id(name);
    }
    let mut plan = build_plan_with(
        &manifest,
        TargetOs::Linux,
        Some(LinuxDistro::Ubuntu),
        false,
        &reg,
        &|_| false,
        true,
    );
    assert_eq!(plan.count_by_action(StepAction::MissingTool), 2);
    assert!(step(&plan, "nvm").reason.contains("github.com/nvm-sh/nvm"));
    assert!(step(&plan, "ollama-app")
        .reason
        .contains("docs.ollama.com/linux"));
    plan.mark_already_installed(&["native:nvm".to_owned(), "native:ollama".to_owned()].into());
    assert_eq!(plan.count_by_action(StepAction::AlreadyInstalled), 2);
}

#[test]
fn scoped_node_tools_and_mise_keep_the_requested_version() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut manifest = fixture();
    manifest.conda_envs.clear();
    manifest.items.retain(|p| p.name == "typescript");
    let item = &mut manifest.items[0];
    item.name = "@example/cli".into();
    item.canonical_id = Some("cli".into());
    let mut runtime = item.clone();
    runtime.name = "node".into();
    runtime.provider = "mise".into();
    runtime.version = Some("22.12.0".into());
    runtime.canonical_id = Some("nodejs".into());
    manifest.items.push(runtime);
    let mut plan = build_plan_with(
        &manifest,
        TargetOs::Windows,
        None,
        false,
        &reg,
        &|_| true,
        false,
    );
    let mut installed = [
        "npm-global:@example/cli@5.8.3",
        "pkg:@example/cli",
        "canonical:cli",
        "canonical:nodejs",
        "mise:node@20.0.0",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    plan.mark_already_installed(&installed);
    assert_eq!(plan.count_by_action(StepAction::Install), 2);
    assert_eq!(
        step(&plan, "@example/cli").command_preview().as_deref(),
        Some("npm install -g @example/cli@5.9.3")
    );
    installed.insert("npm-global:@example/cli@5.9.3".into());
    installed.insert("mise:node@22.12.0".into());
    plan.mark_already_installed(&installed);
    assert_eq!(plan.count_by_action(StepAction::AlreadyInstalled), 2);
}

#[test]
fn selected_empty_env_and_two_mise_versions_are_independent_steps() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut manifest = fixture();
    manifest.conda_envs[0].dependencies.clear();
    manifest.conda_envs[0].channels.clear();
    manifest.items.truncate(2);
    for (item, version) in manifest.items.iter_mut().zip(["20.0.0", "22.0.0"]) {
        item.name = "node".into();
        item.canonical_id = None;
        item.provider = "mise".into();
        item.version = Some(version.into());
    }
    let plan = build_plan_with(
        &manifest,
        TargetOs::Macos,
        None,
        false,
        &reg,
        &|_| true,
        false,
    );
    assert!(ids(&plan).contains(&"mise:node@20.0.0"));
    assert!(ids(&plan).contains(&"mise:node@22.0.0"));
    assert_eq!(
        step(&plan, "conda env: ml").command_preview().as_deref(),
        Some("conda create -y -n ml")
    );
}

#[test]
fn ubuntu_accepts_an_existing_code_install_without_snap() {
    let reg = CanonicalRegistry::load_embedded().unwrap();
    let mut manifest = fixture();
    manifest.conda_envs.clear();
    manifest.items.retain(|p| p.provider == "vscode");
    let mut editor = manifest.items[0].clone();
    editor.provider = "brew-cask".into();
    editor.name = "visual-studio-code".into();
    editor.canonical_id = Some("vscode".into());
    manifest.items.push(editor);
    let mut plan = build_plan_with(
        &manifest,
        TargetOs::Linux,
        Some(LinuxDistro::Ubuntu),
        false,
        &reg,
        &|p| p == "code" || p == "apt-get",
        false,
    );
    plan.mark_already_installed(&["native:code".into()].into());
    assert_eq!(
        step(&plan, "visual-studio-code").action,
        StepAction::AlreadyInstalled
    );
    assert_eq!(step(&plan, "ms-python.python").action, StepAction::Install);
    assert_eq!(plan.count_by_action(StepAction::MissingTool), 0);
}
