pub mod assets;
pub mod lang;
pub mod node;
pub mod python;
pub mod system;

use move_core::manifest::{MoveManifest, PackageItem};
use move_core::platform::HostInfo;
use move_core::provider::{Provider, ScanOutput};
use move_registry::CanonicalRegistry;
use std::collections::HashSet;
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
        Box::new(node::globals::YarnGlobalProvider),
        Box::new(node::globals::BunGlobalProvider),
        // Layer 2 & 3: Polyglot / Rust / Go
        Box::new(lang::mise::MiseProvider),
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

/// Scans all available providers in parallel using scoped OS threads,
/// preserving deterministic provider order in the output manifest.
pub fn scan_machine(
    registry: &CanonicalRegistry,
    only_providers: Option<&[String]>,
    workspace_dir: Option<&Path>,
) -> (MoveManifest, FullScanReport) {
    let mut manifest = MoveManifest::new(HostInfo::current());
    let mut report = FullScanReport::default();

    let providers: Vec<Box<dyn Provider>> = all_providers()
        .into_iter()
        .filter(|p| {
            if let Some(filter) = only_providers {
                if !filter.iter().any(|f| f.eq_ignore_ascii_case(p.id())) {
                    return false;
                }
            }
            p.is_available()
        })
        .collect();

    let results: Vec<(String, Result<ScanOutput, String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = providers
            .iter()
            .map(|p| {
                scope.spawn(move || {
                    let name = p.display_name().to_string();
                    let res = p.scan().map_err(|e| e.to_string());
                    (name, res)
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| ("unknown".into(), Err("provider thread panicked".into())))
            })
            .collect()
    });

    for (display_name, res) in results {
        match res {
            Ok(mut out) => {
                let count = out.items.len() + out.conda_envs.len();
                for item in &mut out.items {
                    enrich_canonical(item, registry);
                }
                manifest.items.extend(out.items);
                manifest.conda_envs.extend(out.conda_envs);
                report.warnings.extend(out.warnings);
                report.scanned_providers.push((display_name, count));
            }
            Err(err) => {
                report
                    .warnings
                    .push(format!("{display_name} 扫描失败: {err}"));
            }
        }
    }

    if let Some(ws) = workspace_dir {
        report.git_warnings = assets::git_audit::audit_workspace_git_repos(ws);
    }

    (manifest, report)
}

/// Scans the local machine in parallel to build an index of already-installed packages
/// for idempotent auto-skip during `move restore`.
pub fn collect_local_installed_keys(registry: &CanonicalRegistry) -> HashSet<String> {
    let (local_manifest, _) = scan_machine(registry, None, None);
    let mut keys = HashSet::new();
    for item in local_manifest.items {
        let p = item.provider.to_ascii_lowercase();
        let n = item.name.to_ascii_lowercase();
        let spec = item.install_spec();
        let spec = if p == "pip-top" {
            spec.to_ascii_lowercase()
        } else {
            spec
        };
        keys.insert(format!("{p}:{spec}"));
        keys.insert(format!("{p}:{n}"));
        keys.insert(format!("pkg:{n}"));
        if let Some(cid) = item.canonical_id {
            keys.insert(format!("canonical:{}", cid.to_ascii_lowercase()));
        }
    }
    // Existing conda envs must be skipped: `conda create -y` on an existing name deletes
    // and rebuilds it, losing whatever was installed into it since.
    for env in local_manifest.conda_envs {
        keys.insert(format!("conda:{}", env.name.to_ascii_lowercase()));
    }
    if cfg!(target_os = "linux") {
        for tool in ["ollama", "code"] {
            if which::which(tool).is_ok() {
                keys.insert(format!("native:{tool}"));
            }
        }
        if node::runtimes::nvm_dirs().any(|dir| dir.join("nvm.sh").is_file()) {
            keys.insert("native:nvm".into());
        }
    }
    keys
}

fn enrich_canonical(item: &mut PackageItem, registry: &CanonicalRegistry) {
    if item.canonical_id.is_none() {
        item.canonical_id = registry.resolve_canonical_id(&item.name);
    }
}
