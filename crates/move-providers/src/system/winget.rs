use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct WingetProvider;

#[derive(Debug, Deserialize)]
struct WingetExport {
    #[serde(rename = "Sources", default)]
    sources: Vec<WingetSource>,
}

#[derive(Debug, Deserialize)]
struct WingetSource {
    #[serde(rename = "Packages", default)]
    packages: Vec<WingetPkg>,
}

#[derive(Debug, Deserialize)]
struct WingetPkg {
    #[serde(rename = "PackageIdentifier")]
    id: String,
    #[serde(rename = "Version")]
    version: Option<String>,
}

impl Provider for WingetProvider {
    fn id(&self) -> &'static str {
        "winget"
    }

    fn display_name(&self) -> &'static str {
        "WinGet (Windows 包管理器)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::SystemPackage
    }

    fn is_available(&self) -> bool {
        cfg!(target_os = "windows") && which::which("winget").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let tmp = std::env::temp_dir().join("move-winget-export.json");
        let tmp_str = tmp.to_string_lossy().to_string();
        let res = run_capture(
            "winget",
            &[
                "export",
                "-o",
                &tmp_str,
                "--accept-source-agreements",
                "--include-versions",
            ],
        )?;
        if !res.success || !tmp.exists() {
            out.warnings
                .push(format!("winget export 执行失败: {}", res.stderr.trim()));
            return Ok(out);
        }

        if let Ok(raw) = std::fs::read_to_string(&tmp) {
            if let Ok(parsed) = serde_json::from_str::<WingetExport>(&raw) {
                for src in parsed.sources {
                    for pkg in src.packages {
                        if is_windows_noise_package(&pkg.id) {
                            continue;
                        }
                        out.items.push(PackageItem {
                            name: pkg.id,
                            canonical_id: None,
                            provider: self.id().into(),
                            category: self.category(),
                            version: pkg.version,
                            meta: BTreeMap::new(),
                            target_overrides: BTreeMap::new(),
                            selected: true,
                            note: None,
                        });
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&tmp);
        Ok(out)
    }
}

fn is_windows_noise_package(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with("arp\\")
        || lower.starts_with("msix\\")
        || lower.starts_with("microsoft.vclibs")
        || lower.starts_with("microsoft.ui.xaml")
        || lower.starts_with("microsoft.windowsappruntime")
        || lower.starts_with("microsoft.vcredist")
        || lower.starts_with("microsoft.directx")
        || lower.starts_with("microsoft.net.native")
}
