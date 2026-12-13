use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct GoBinProvider;

impl Provider for GoBinProvider {
    fn id(&self) -> &'static str {
        "go-bin"
    }

    fn display_name(&self) -> &'static str {
        "Go 全局工具 ($GOPATH/bin)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::LangTool
    }

    fn is_available(&self) -> bool {
        which::which("go").is_ok() && go_bin_dir().map(|d| d.is_dir()).unwrap_or(false)
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let Some(bin_dir) = go_bin_dir() else {
            return Ok(out);
        };
        let Ok(entries) = std::fs::read_dir(bin_dir) else {
            return Ok(out);
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let bin_name = entry.file_name().to_string_lossy().to_string();
            let path_str = path.to_string_lossy().to_string();
            // Extract true Go module path via `go version -m <binary>`
            if let Ok(res) = run_capture("go", &["version", "-m", &path_str]) {
                if !res.success {
                    continue;
                }
                let mut module_path = None;
                let mut version = None;
                for line in res.stdout.lines() {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("path\t") {
                        module_path = Some(rest.trim().to_string());
                    } else if let Some(rest) = trimmed.strip_prefix("mod\t") {
                        let parts: Vec<_> = rest.split('\t').collect();
                        if parts.len() >= 2 {
                            version = Some(parts[1].trim().to_string());
                        }
                    }
                }
                if let Some(mod_path) = module_path {
                    let mut meta = BTreeMap::new();
                    meta.insert("module_path".into(), mod_path);
                    out.items.push(PackageItem {
                        name: bin_name,
                        canonical_id: None,
                        provider: self.id().into(),
                        category: self.category(),
                        version,
                        meta,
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

fn go_bin_dir() -> Option<PathBuf> {
    if let Ok(gobin) = std::env::var("GOBIN") {
        if !gobin.is_empty() {
            return Some(PathBuf::from(gobin));
        }
    }
    if let Ok(gopath) = std::env::var("GOPATH") {
        if !gopath.is_empty() {
            return Some(PathBuf::from(gopath).join("bin"));
        }
    }
    dirs::home_dir().map(|h| h.join("go").join("bin"))
}
