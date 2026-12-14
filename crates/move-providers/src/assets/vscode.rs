use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct IdeExtensionProvider {
    id: &'static str,
    display_name: &'static str,
    exe: &'static str,
    macos_app_bin: &'static str,
}

impl IdeExtensionProvider {
    pub fn vscode() -> Self {
        Self {
            id: "vscode",
            display_name: "VS Code 插件",
            exe: "code",
            macos_app_bin: "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code",
        }
    }

    pub fn cursor() -> Self {
        Self {
            id: "cursor",
            display_name: "Cursor 插件",
            exe: "cursor",
            macos_app_bin: "/Applications/Cursor.app/Contents/Resources/app/bin/cursor",
        }
    }

    pub fn windsurf() -> Self {
        Self {
            id: "windsurf",
            display_name: "Windsurf 插件",
            exe: "windsurf",
            macos_app_bin: "/Applications/Windsurf.app/Contents/Resources/app/bin/windsurf",
        }
    }

    fn resolve_exe(&self) -> Option<String> {
        if let Ok(p) = which::which(self.exe) {
            return Some(p.to_string_lossy().to_string());
        }
        if cfg!(target_os = "macos") {
            let p = PathBuf::from(self.macos_app_bin);
            if p.is_file() {
                return Some(self.macos_app_bin.to_string());
            }
        }
        None
    }
}

impl Provider for IdeExtensionProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn display_name(&self) -> &'static str {
        self.display_name
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::IdeExtension
    }

    fn is_available(&self) -> bool {
        self.resolve_exe().is_some()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let Some(exe) = self.resolve_exe() else {
            return Ok(out);
        };
        let res = run_capture(&exe, &["--list-extensions", "--show-versions"])?;
        if !res.success {
            return Ok(out);
        }
        for line in res.stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (name, version) = match trimmed.split_once('@') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (trimmed.to_string(), None),
            };
            out.items.push(PackageItem {
                name,
                canonical_id: None,
                provider: self.id.into(),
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
