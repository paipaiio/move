use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::BTreeMap;

pub struct IdeExtensionProvider {
    id: &'static str,
    display_name: &'static str,
    exe: &'static str,
}

impl IdeExtensionProvider {
    pub fn vscode() -> Self {
        Self {
            id: "vscode",
            display_name: "VS Code 插件",
            exe: "code",
        }
    }

    pub fn cursor() -> Self {
        Self {
            id: "cursor",
            display_name: "Cursor 插件",
            exe: "cursor",
        }
    }

    pub fn windsurf() -> Self {
        Self {
            id: "windsurf",
            display_name: "Windsurf 插件",
            exe: "windsurf",
        }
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
        which::which(self.exe).is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let res = run_capture(self.exe, &["--list-extensions", "--show-versions"])?;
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
