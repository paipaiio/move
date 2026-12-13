use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct HomebrewFormulaProvider;

#[derive(Debug, Deserialize)]
struct BrewReceipt {
    #[serde(default)]
    installed_on_request: bool,
}

impl Provider for HomebrewFormulaProvider {
    fn id(&self) -> &'static str {
        "brew"
    }

    fn display_name(&self) -> &'static str {
        "Homebrew Formulae (用户显式安装顶层包)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        find_cellar_dir().is_some() || which::which("brew").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();

        // Fast, offline-safe path: read Homebrew Cellar INSTALL_RECEIPT.json directly.
        if let Some(cellar) = find_cellar_dir() {
            let mut found = scan_cellar_on_request(&cellar);
            found.sort_by(|a, b| a.0.cmp(&b.0));
            for (name, version) in found {
                out.items.push(PackageItem {
                    name,
                    canonical_id: None,
                    provider: self.id().into(),
                    category: self.category(),
                    version,
                    meta: BTreeMap::new(),
                    target_overrides: BTreeMap::new(),
                    selected: true,
                    note: None,
                });
            }
            return Ok(out);
        }

        // Fallback to `brew leaves` if Cellar is in a custom non-standard prefix.
        let res = run_capture("brew", &["leaves"])?;
        if !res.success {
            out.warnings
                .push(format!("brew leaves 执行异常: {}", res.stderr.trim()));
            return Ok(out);
        }
        for line in res.stdout.lines() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            out.items.push(PackageItem {
                name: name.to_string(),
                canonical_id: None,
                provider: self.id().into(),
                category: self.category(),
                version: None,
                meta: BTreeMap::new(),
                target_overrides: BTreeMap::new(),
                selected: true,
                note: None,
            });
        }
        Ok(out)
    }
}

fn find_cellar_dir() -> Option<PathBuf> {
    if let Ok(prefix) = std::env::var("HOMEBREW_PREFIX") {
        let p = PathBuf::from(prefix).join("Cellar");
        if p.is_dir() {
            return Some(p);
        }
    }
    let candidates = [
        "/opt/homebrew/Cellar",
        "/usr/local/Cellar",
        "/home/linuxbrew/.linuxbrew/Cellar",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn scan_cellar_on_request(cellar: &Path) -> Vec<(String, Option<String>)> {
    let mut results = Vec::new();
    let Ok(formulae) = std::fs::read_dir(cellar) else {
        return results;
    };

    for entry in formulae.flatten() {
        let formula_dir = entry.path();
        if !formula_dir.is_dir() {
            continue;
        }
        let formula_name = entry.file_name().to_string_lossy().to_string();
        if formula_name.starts_with('.') {
            continue;
        }

        let Ok(versions) = std::fs::read_dir(&formula_dir) else {
            continue;
        };
        let mut requested_version: Option<String> = None;
        for ver_entry in versions.flatten() {
            let ver_dir = ver_entry.path();
            if !ver_dir.is_dir() {
                continue;
            }
            let receipt_path = ver_dir.join("INSTALL_RECEIPT.json");
            if let Ok(raw) = std::fs::read_to_string(&receipt_path) {
                if let Ok(receipt) = serde_json::from_str::<BrewReceipt>(&raw) {
                    if receipt.installed_on_request {
                        requested_version =
                            Some(ver_entry.file_name().to_string_lossy().to_string());
                        break;
                    }
                }
            }
        }

        if let Some(ver) = requested_version {
            results.push((formula_name, Some(ver)));
        }
    }

    results
}

pub struct HomebrewCaskProvider;

impl Provider for HomebrewCaskProvider {
    fn id(&self) -> &'static str {
        "brew-cask"
    }

    fn display_name(&self) -> &'static str {
        "Homebrew Casks (桌面应用)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "macos") && (find_caskroom_dir().is_some() || which::which("brew").is_ok())
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();

        // Fast, offline-safe path: read Caskroom directory directly.
        if let Some(caskroom) = find_caskroom_dir() {
            let mut names = Vec::new();
            if let Ok(entries) = std::fs::read_dir(caskroom) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !name.starts_with('.') {
                            names.push(name);
                        }
                    }
                }
            }
            names.sort();
            for name in names {
                out.items.push(PackageItem {
                    name,
                    canonical_id: None,
                    provider: self.id().into(),
                    category: self.category(),
                    version: None,
                    meta: BTreeMap::new(),
                    target_overrides: BTreeMap::new(),
                    selected: true,
                    note: None,
                });
            }
            return Ok(out);
        }

        let res = run_capture("brew", &["list", "--cask", "-1"])?;
        if !res.success {
            out.warnings
                .push(format!("brew list --cask 执行异常: {}", res.stderr.trim()));
            return Ok(out);
        }

        for line in res.stdout.lines() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            out.items.push(PackageItem {
                name: name.to_string(),
                canonical_id: None,
                provider: self.id().into(),
                category: self.category(),
                version: None,
                meta: BTreeMap::new(),
                target_overrides: BTreeMap::new(),
                selected: true,
                note: None,
            });
        }
        Ok(out)
    }
}

fn find_caskroom_dir() -> Option<PathBuf> {
    if let Ok(prefix) = std::env::var("HOMEBREW_PREFIX") {
        let p = PathBuf::from(prefix).join("Caskroom");
        if p.is_dir() {
            return Some(p);
        }
    }
    for c in ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"] {
        let p = PathBuf::from(c);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}
