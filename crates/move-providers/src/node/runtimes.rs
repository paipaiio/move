use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::{BTreeMap, HashSet};

pub struct NodeRuntimeProvider;

impl Provider for NodeRuntimeProvider {
    fn id(&self) -> &'static str {
        "node-runtime"
    }

    fn display_name(&self) -> &'static str {
        "Node.js 运行时版本 (fnm / nvm / volta)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::Runtime
    }

    fn is_available(&self) -> bool {
        which::which("fnm").is_ok()
            || which::which("volta").is_ok()
            || nvm_versions_dir().map(|p| p.is_dir()).unwrap_or(false)
            || which::which("node").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let mut seen = HashSet::new();

        // 1. fnm
        if which::which("fnm").is_ok() {
            if let Ok(res) = run_capture("fnm", &["list"]) {
                for line in res.stdout.lines() {
                    if let Some(ver) = extract_semver_token(line) {
                        if seen.insert(ver.clone()) {
                            out.items.push(make_runtime_item("fnm", &ver));
                        }
                    }
                }
            }
        }

        // 2. nvm (~/.nvm/versions/node)
        if let Some(dir) = nvm_versions_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if let Some(ver) = extract_semver_token(&name) {
                        if seen.insert(ver.clone()) {
                            out.items.push(make_runtime_item("nvm", &ver));
                        }
                    }
                }
            }
        }

        // 3. volta
        if which::which("volta").is_ok() {
            if let Ok(res) = run_capture("volta", &["list", "node", "--format", "plain"]) {
                for line in res.stdout.lines() {
                    if let Some(ver) = extract_semver_token(line) {
                        if seen.insert(ver.clone()) {
                            out.items.push(make_runtime_item("volta-node", &ver));
                        }
                    }
                }
            }
        }

        // 4. Fallback to active `node -v` if no version manager detected
        if seen.is_empty() && which::which("node").is_ok() {
            if let Ok(res) = run_capture("node", &["-v"]) {
                if let Some(ver) = extract_semver_token(&res.stdout) {
                    out.items.push(make_runtime_item("fnm", &ver));
                }
            }
        }

        Ok(out)
    }
}

fn nvm_versions_dir() -> Option<std::path::PathBuf> {
    if let Ok(nvm_dir) = std::env::var("NVM_DIR") {
        let p = std::path::PathBuf::from(nvm_dir)
            .join("versions")
            .join("node");
        if p.is_dir() {
            return Some(p);
        }
    }
    dirs::home_dir().map(|h| h.join(".nvm").join("versions").join("node"))
}

fn extract_semver_token(s: &str) -> Option<String> {
    for tok in s.split(|c: char| c.is_whitespace() || c == '@' || c == '*') {
        let t = tok.trim().trim_start_matches('v');
        let parts: Vec<_> = t.split('.').collect();
        if parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(t.to_string());
        }
    }
    None
}

fn make_runtime_item(provider: &str, ver: &str) -> PackageItem {
    PackageItem {
        name: ver.to_string(),
        canonical_id: None,
        provider: provider.to_string(),
        category: ItemCategory::Runtime,
        version: Some(ver.to_string()),
        meta: BTreeMap::new(),
        target_overrides: BTreeMap::new(),
        selected: true,
        note: Some(format!("Node.js v{ver} ({provider})")),
    }
}
