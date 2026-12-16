use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct NpmGlobalProvider;

#[derive(Debug, Deserialize)]
struct NpmListJson {
    #[serde(default)]
    dependencies: BTreeMap<String, NpmDep>,
}

#[derive(Debug, Deserialize)]
struct NpmDep {
    version: Option<String>,
}

impl Provider for NpmGlobalProvider {
    fn id(&self) -> &'static str {
        "npm-global"
    }

    fn display_name(&self) -> &'static str {
        "npm 全局包"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::NodePackage
    }

    fn is_available(&self) -> bool {
        which::which("npm").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("npm", &["ls", "-g", "--depth=0", "--json"])?;
        let mut packages = serde_json::from_str::<NpmListJson>(&res.stdout)
            .map(|list| list.dependencies)
            .unwrap_or_default();
        if cfg!(target_os = "linux") {
            if let Some(prefix) = move_core::planner::system_npm_user_prefix() {
                if std::path::Path::new(&prefix)
                    .join("lib/node_modules")
                    .is_dir()
                {
                    let local = run_capture(
                        "npm",
                        &["ls", "-g", "--depth=0", "--json", "--prefix", &prefix],
                    )?;
                    if let Ok(list) = serde_json::from_str::<NpmListJson>(&local.stdout) {
                        packages.extend(list.dependencies);
                    }
                }
            }
        }
        for (name, dep) in packages {
            if matches!(name.as_str(), "npm" | "corepack") {
                continue;
            }
            out.items.push(PackageItem {
                name,
                canonical_id: None,
                provider: self.id().into(),
                category: self.category(),
                version: dep.version,
                meta: BTreeMap::new(),
                target_overrides: BTreeMap::new(),
                selected: true,
                note: None,
            });
        }

        Ok(out)
    }
}

pub struct PnpmGlobalProvider;

#[derive(Debug, Deserialize)]
struct PnpmListEntry {
    #[serde(default)]
    dependencies: BTreeMap<String, NpmDep>,
}

impl Provider for PnpmGlobalProvider {
    fn id(&self) -> &'static str {
        "pnpm-global"
    }

    fn display_name(&self) -> &'static str {
        "pnpm 全局包"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::NodePackage
    }

    fn is_available(&self) -> bool {
        which::which("pnpm").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("pnpm", &["list", "-g", "--depth=0", "--json"])?;
        if !res.success {
            return Ok(out);
        }
        if let Ok(entries) = serde_json::from_str::<Vec<PnpmListEntry>>(&res.stdout) {
            for entry in entries {
                for (name, dep) in entry.dependencies {
                    out.items.push(PackageItem {
                        name,
                        canonical_id: None,
                        provider: self.id().into(),
                        category: self.category(),
                        version: dep.version,
                        meta: BTreeMap::new(),
                        target_overrides: BTreeMap::new(),
                        selected: true,
                        note: None,
                    });
                }
            }
        }
        Ok(out)
    }
}

pub struct YarnGlobalProvider;

impl Provider for YarnGlobalProvider {
    fn id(&self) -> &'static str {
        "yarn-global"
    }

    fn display_name(&self) -> &'static str {
        "Yarn 全局包"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::NodePackage
    }

    fn is_available(&self) -> bool {
        which::which("yarn").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("yarn", &["global", "list", "--depth=0"])?;
        if !res.success {
            return Ok(out);
        }
        // Lines look like: info "typescript@5.7.2" has binaries:
        for line in res.stdout.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("info \"") {
                if let Some((quoted, _)) = rest.split_once('"') {
                    if let Some((pkg, ver)) = quoted.rsplit_once('@') {
                        if !pkg.is_empty() && !ver.is_empty() {
                            out.items.push(PackageItem {
                                name: pkg.to_string(),
                                canonical_id: None,
                                provider: self.id().into(),
                                category: self.category(),
                                version: Some(ver.to_string()),
                                meta: BTreeMap::new(),
                                target_overrides: BTreeMap::new(),
                                selected: true,
                                note: None,
                            });
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

pub struct BunGlobalProvider;

impl Provider for BunGlobalProvider {
    fn id(&self) -> &'static str {
        "bun-global"
    }

    fn display_name(&self) -> &'static str {
        "Bun 全局包"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::NodePackage
    }

    fn is_available(&self) -> bool {
        which::which("bun").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("bun", &["pm", "ls", "-g"])?;
        if !res.success {
            return Ok(out);
        }
        // Lines look like: "├── typescript@5.7.2" or "└── wrangler@3.90.0"
        for line in res.stdout.lines() {
            let cleaned = line
                .trim()
                .trim_start_matches("├──")
                .trim_start_matches("└──")
                .trim();
            if cleaned.is_empty() || cleaned.contains("node_modules") || cleaned.starts_with('/') {
                continue;
            }
            if let Some((pkg, ver)) = cleaned.rsplit_once('@') {
                if !pkg.is_empty() && !ver.is_empty() {
                    out.items.push(PackageItem {
                        name: pkg.to_string(),
                        canonical_id: None,
                        provider: self.id().into(),
                        category: self.category(),
                        version: Some(ver.to_string()),
                        meta: BTreeMap::new(),
                        target_overrides: BTreeMap::new(),
                        selected: true,
                        note: None,
                    });
                }
            }
        }
        Ok(out)
    }
}
