use anyhow::{Context, Result};
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct CargoGlobalProvider;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

fn install_root(home: &Path) -> PathBuf {
    // Cargo prefers the extensionless config when both files exist.
    let config = ["config", "config.toml"]
        .into_iter()
        .map(|name| home.join(name))
        .find(|p| p.is_file());
    config
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.parse::<toml::Table>().ok())
        .and_then(|t| {
            let root = t.get("install")?.get("root")?.as_str()?;
            // Cargo resolves "./tools" from the parent of CARGO_HOME, but "tools" from cwd.
            Some(if root.contains(std::path::is_separator) {
                home.parent().unwrap_or(home).join(root)
            } else {
                PathBuf::from(root)
            })
        })
        .unwrap_or_else(|| home.to_owned())
}

// Running even `cargo install --list` through rustup can install the project's
// pinned toolchain before the user confirms a restore. Read Cargo's ledger directly.
fn installed(root: &Path) -> Result<ScanOutput> {
    let mut out = ScanOutput::default();
    let raw = match std::fs::read_to_string(root.join(".crates.toml")) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(err) => return Err(err).context("无法读取 Cargo 安装记录"),
    };
    let entries = raw
        .parse::<toml::Table>()
        .context("无法解析 Cargo 安装记录")?;
    if let Some(packages) = entries.get("v1").and_then(toml::Value::as_table) {
        for spec in packages.keys() {
            // e.g. "ripgrep 14.1.1 (registry+...)" or "my-app 1.0.0 (path+file://...)".
            let mut parts = spec.split_whitespace();
            let (Some(name), Some(version)) = (parts.next(), parts.next()) else {
                continue;
            };
            out.items.push(PackageItem {
                name: name.to_owned(),
                canonical_id: None,
                provider: CargoGlobalProvider.id().into(),
                category: CargoGlobalProvider.category(),
                version: Some(version.to_owned()),
                meta: BTreeMap::new(),
                target_overrides: BTreeMap::new(),
                selected: true,
                note: None,
            });
        }
    }
    Ok(out)
}

impl Provider for CargoGlobalProvider {
    fn id(&self) -> &'static str {
        "cargo"
    }

    fn display_name(&self) -> &'static str {
        "Cargo 全局 CLI 工具"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::LangTool
    }

    fn is_available(&self) -> bool {
        which::which("cargo").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let root = env_path("CARGO_INSTALL_ROOT").or_else(|| {
            let home =
                env_path("CARGO_HOME").or_else(|| dirs::home_dir().map(|h| h.join(".cargo")))?;
            Some(install_root(&std::path::absolute(home).ok()?))
        });
        match root {
            Some(path) => installed(&path),
            None => Ok(ScanOutput::default()),
        }
    }
}
