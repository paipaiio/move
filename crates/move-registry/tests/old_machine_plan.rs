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
        let Some(tool) = move_core::planner::tool_for_program(prog) else {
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
