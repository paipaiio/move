use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;

pub struct CargoGlobalProvider;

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
        let mut out = ScanOutput::default();
        let res = run_capture("cargo", &["install", "--list"])?;
        if !res.success {
            return Ok(out);
        }
        // Top lines look like: "ripgrep v14.1.1:" (indented lines are binary names)
        for line in res.stdout.lines() {
            if line.starts_with(' ') || line.trim().is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let Some(name) = parts.next() else { continue };
            let version = parts
                .next()
                .map(|v| v.trim_end_matches(':').trim_start_matches('v').to_string());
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
