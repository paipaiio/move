use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct ScoopProvider;

#[derive(Debug, Deserialize)]
struct ScoopExport {
    #[serde(default)]
    apps: Vec<ScoopApp>,
}

#[derive(Debug, Deserialize)]
struct ScoopApp {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Version")]
    version: Option<String>,
    #[serde(rename = "Source")]
    source: Option<String>,
}

impl Provider for ScoopProvider {
    fn id(&self) -> &'static str {
        "scoop"
    }

    fn display_name(&self) -> &'static str {
        "Scoop (Windows CLI 包管理器)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "windows") && which::which("scoop").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture("scoop", &["export"])?;
        if !res.success {
            return Ok(out);
        }
        if let Ok(parsed) = serde_json::from_str::<ScoopExport>(&res.stdout) {
            for app in parsed.apps {
                let mut meta = BTreeMap::new();
                if let Some(bucket) = app.source {
                    meta.insert("bucket".into(), bucket);
                }
                out.items.push(PackageItem {
                    name: app.name,
                    canonical_id: None,
                    provider: self.id().into(),
                    category: self.category(),
                    version: app.version,
                    meta,
                    target_overrides: BTreeMap::new(),
                    selected: true,
                    note: None,
                });
            }
        }
        Ok(out)
    }
}
