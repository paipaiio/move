use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

pub struct PyenvProvider;

impl Provider for PyenvProvider {
    fn id(&self) -> &'static str {
        "pyenv"
    }

    fn display_name(&self) -> &'static str {
        "pyenv (Python 版本)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::Runtime
    }

    fn is_available(&self) -> bool {
        which::which("pyenv").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("pyenv", &["versions", "--bare"])?;
        if !res.success {
            return Ok(out);
        }
        for line in res.stdout.lines() {
            let ver = line.trim();
            // Skip virtualenv aliases like "3.11.9/envs/myenv"
            if ver.is_empty() || ver.contains('/') {
                continue;
            }
            out.items.push(PackageItem {
                name: ver.to_string(),
                canonical_id: None,
                provider: self.id().into(),
                category: self.category(),
                version: Some(ver.to_string()),
                meta: BTreeMap::new(),
                target_overrides: BTreeMap::new(),
                selected: true,
                note: Some("pyenv Python 运行时".into()),
            });
        }
        Ok(out)
    }
}

pub struct UvPythonProvider;

impl Provider for UvPythonProvider {
    fn id(&self) -> &'static str {
        "uv-python"
    }

    fn display_name(&self) -> &'static str {
        "uv Python 运行时"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::Runtime
    }

    fn is_available(&self) -> bool {
        which::which("uv").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        // Only uv-managed interpreters: Homebrew / conda / OS Pythons are restored by their
        // own package manager and must not be duplicated as `uv python install` steps.
        let res = run_capture(
            "uv",
            &[
                "python",
                "list",
                "--only-installed",
                "--python-preference",
                "only-managed",
            ],
        )?;
        if !res.success {
            return Ok(out);
        }
        let mut seen = std::collections::HashSet::new();
        for line in res.stdout.lines() {
            let first = line.split_whitespace().next().unwrap_or("");
            // e.g. cpython-3.12.7-macos-aarch64-none -> extract 3.12.7
            if let Some(rest) = first.strip_prefix("cpython-") {
                if let Some(ver) = rest.split('-').next() {
                    if seen.insert(ver.to_string()) {
                        out.items.push(PackageItem {
                            name: ver.to_string(),
                            canonical_id: None,
                            provider: self.id().into(),
                            category: self.category(),
                            version: Some(ver.to_string()),
                            meta: BTreeMap::new(),
                            target_overrides: BTreeMap::new(),
                            selected: true,
                            note: Some("uv 管理的 Python 运行时".into()),
                        });
                    }
                }
            }
        }
        Ok(out)
    }
}

pub struct UvToolProvider;

impl Provider for UvToolProvider {
    fn id(&self) -> &'static str {
        "uv-tool"
    }

    fn display_name(&self) -> &'static str {
        "uv tool (Python CLI 工具)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::PythonPackage
    }

    fn is_available(&self) -> bool {
        which::which("uv").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("uv", &["tool", "list"])?;
        if !res.success {
            return Ok(out);
        }
        // Output lines look like:
        // ruff v0.9.1
        // - ruff
        for line in res.stdout.lines() {
            if line.starts_with('-') || line.starts_with(' ') || line.trim().is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let Some(name) = parts.next() else { continue };
            if name.eq_ignore_ascii_case("no") {
                // "No tools installed"
                continue;
            }
            let version = parts.next().map(|v| v.trim_start_matches('v').to_string());
            out.items.push(PackageItem {
                name: name.to_string(),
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
        Ok(out)
    }
}

pub struct PipxProvider;

#[derive(Debug, Deserialize)]
struct PipxList {
    #[serde(default)]
    venvs: HashMap<String, PipxVenv>,
}

#[derive(Debug, Deserialize)]
struct PipxVenv {
    metadata: Option<PipxMeta>,
}

#[derive(Debug, Deserialize)]
struct PipxMeta {
    main_package: Option<PipxPkg>,
}

#[derive(Debug, Deserialize)]
struct PipxPkg {
    package_version: Option<String>,
}

impl Provider for PipxProvider {
    fn id(&self) -> &'static str {
        "pipx"
    }

    fn display_name(&self) -> &'static str {
        "pipx (隔离 Python CLI)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::PythonPackage
    }

    fn is_available(&self) -> bool {
        which::which("pipx").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("pipx", &["list", "--json"])?;
        if !res.success {
            return Ok(out);
        }
        if let Ok(parsed) = serde_json::from_str::<PipxList>(&res.stdout) {
            let mut names: Vec<_> = parsed.venvs.into_iter().collect();
            names.sort_by(|a, b| a.0.cmp(&b.0));
            for (name, venv) in names {
                let version = venv
                    .metadata
                    .and_then(|m| m.main_package)
                    .and_then(|p| p.package_version);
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
        }
        Ok(out)
    }
}
