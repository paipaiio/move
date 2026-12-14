pub mod assets;
pub mod lang;
pub mod node;
pub mod python;
pub mod system;

use move_core::manifest::{MoveManifest, PackageItem};
use move_core::platform::HostInfo;
use move_core::provider::Provider;
use move_registry::CanonicalRegistry;
use std::path::Path;

pub fn all_providers() -> Vec<Box<dyn Provider>> {
    vec![
        // Layer 1: System packages
        Box::new(system::homebrew::HomebrewFormulaProvider),
        Box::new(system::homebrew::HomebrewCaskProvider),
        Box::new(system::winget::WingetProvider),
        Box::new(system::scoop::ScoopProvider),
        Box::new(system::apt::AptProvider),
        Box::new(system::dnf::DnfProvider),
        Box::new(system::pacman::PacmanProvider),
        // Layer 2 & 3: Python
        Box::new(python::pipx_uv::PyenvProvider),
        Box::new(python::pipx_uv::UvPythonProvider),
        Box::new(python::pipx_uv::UvToolProvider),
        Box::new(python::pipx_uv::PipxProvider),
        Box::new(python::pip_graph::PipTopLevelProvider),
        Box::new(python::conda::CondaEnvProvider),
        // Layer 2 & 3: Node.js
        Box::new(node::runtimes::NodeRuntimeProvider),
        Box::new(node::globals::NpmGlobalProvider),
        Box::new(node::globals::PnpmGlobalProvider),
        Box::new(node::globals::BunGlobalProvider),
        // Layer 3: Rust & Go
        Box::new(lang::cargo::CargoGlobalProvider),
        Box::new(lang::go::GoBinProvider),
        // Layer 4: IDE Extensions
        Box::new(assets::vscode::IdeExtensionProvider::vscode()),
        Box::new(assets::vscode::IdeExtensionProvider::cursor()),
        Box::new(assets::vscode::IdeExtensionProvider::windsurf()),
    ]
}

#[derive(Debug, Default)]
pub struct FullScanReport {
    pub scanned_providers: Vec<(String, usize)>,
    pub warnings: Vec<String>,
    pub git_warnings: Vec<assets::git_audit::WorkspaceGitWarning>,
}

/// Scans all available providers on the current machine and enriches every item
/// with Canonical IDs from `registry`.
pub fn scan_machine(
    registry: &CanonicalRegistry,
    only_providers: Option<&[String]>,
    workspace_dir: Option<&Path>,
) -> (MoveManifest, FullScanReport) {
    let mut manifest = MoveManifest::new(HostInfo::current());
    let mut report = FullScanReport::default();

    for provider in all_providers() {
        if let Some(filter) = only_providers {
            if !filter.iter().any(|f| f.eq_ignore_ascii_case(provider.id())) {
                continue;
            }
        }

        if !provider.is_available() {
            continue;
        }

        match provider.scan() {
            Ok(mut out) => {
                let count = out.items.len() + out.conda_envs.len();
                for item in &mut out.items {
                    enrich_canonical(item, registry);
                }
                manifest.items.extend(out.items);
                manifest.conda_envs.extend(out.conda_envs);
                report.warnings.extend(out.warnings);
                report
                    .scanned_providers
                    .push((provider.display_name().to_string(), count));
            }
            Err(err) => {
                report
                    .warnings
                    .push(format!("{} 扫描失败: {err}", provider.display_name()));
            }
        }
    }

    if let Some(ws) = workspace_dir {
        report.git_warnings = assets::git_audit::audit_workspace_git_repos(ws);
    }

    (manifest, report)
}

fn enrich_canonical(item: &mut PackageItem, registry: &CanonicalRegistry) {
    if item.canonical_id.is_none() {
        item.canonical_id = registry.resolve_canonical_id(&item.name);
    }
}
