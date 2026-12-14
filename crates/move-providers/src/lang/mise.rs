use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct MiseProvider;

#[derive(Debug, Deserialize)]
struct MiseToolEntry {
    version: Option<String>,
    installed: Option<bool>,
}

impl Provider for MiseProvider {
    fn id(&self) -> &'static str {
        "mise"
    }

    fn display_name(&self) -> &'static str {
        "mise (多语言运行时)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::Runtime
    }

    fn is_available(&self) -> bool {
        which::which("mise").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("mise", &["ls", "--installed", "--json"])?;
        if !res.success {
            return Ok(out);
        }
        if let Ok(map) = serde_json::from_str::<BTreeMap<String, Vec<MiseToolEntry>>>(&res.stdout) {
            for (tool, entries) in map {
                for entry in entries {
                    if entry.installed == Some(false) {
                        continue;
                    }
                    out.items.push(PackageItem {
                        name: tool.clone(),
                        canonical_id: None,
                        provider: self.id().into(),
                        category: self.category(),
                        version: entry.version,
                        meta: BTreeMap::new(),
                        target_overrides: BTreeMap::new(),
                        selected: true,
                        note: Some("mise 管理的运行时".into()),
                    });
                }
            }
        }
        Ok(out)
    }
}
