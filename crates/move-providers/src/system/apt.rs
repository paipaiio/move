use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;

pub struct AptProvider;

impl Provider for AptProvider {
    fn id(&self) -> &'static str {
        "apt"
    }

    fn display_name(&self) -> &'static str {
        "APT (手动安装包)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "linux") && which::which("apt-mark").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("apt-mark", &["showmanual"])?;
        if !res.success {
            return Ok(out);
        }
        for line in res.stdout.lines() {
            let name = line.trim();
            if name.is_empty()
                || name.starts_with("linux-")
                || name.starts_with("lib")
                || name.starts_with("ubuntu-")
            {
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
