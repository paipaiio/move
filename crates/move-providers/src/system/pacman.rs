use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;

pub struct PacmanProvider;

impl Provider for PacmanProvider {
    fn id(&self) -> &'static str {
        "pacman"
    }

    fn display_name(&self) -> &'static str {
        "Pacman (显式安装包)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "linux") && which::which("pacman").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("pacman", &["-Qqe"])?;
        if !res.success {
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
