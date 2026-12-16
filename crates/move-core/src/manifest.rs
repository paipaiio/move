use crate::platform::{HostInfo, TargetOs};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemCategory {
    SystemPackage,
    Runtime,
    PythonPackage,
    NodePackage,
    LangTool,
    IdeExtension,
    ConfigAsset,
}

impl ItemCategory {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::SystemPackage => "系统软件 / CLI",
            Self::Runtime => "语言运行时",
            Self::PythonPackage => "Python 包与工具",
            Self::NodePackage => "Node.js 全局包",
            Self::LangTool => "其他语言工具 (Rust/Go)",
            Self::IdeExtension => "IDE 插件",
            Self::ConfigAsset => "配置与环境资产",
        }
    }

    /// Execution stage in the restore DAG (lower runs earlier).
    pub fn dag_stage(&self) -> u8 {
        match self {
            Self::SystemPackage => 1,
            Self::Runtime => 2,
            Self::PythonPackage | Self::NodePackage | Self::LangTool => 3,
            Self::IdeExtension => 4,
            Self::ConfigAsset => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetOverride {
    /// Target package manager id (e.g. "winget", "scoop", "brew", "apt", "cargo", "custom")
    pub provider: String,
    /// Target package name (or description when provider == "custom")
    pub package: String,
    /// Optional explicit install command (auto-generated if omitted)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageItem {
    /// Original package name reported by the source provider.
    pub name: String,
    /// Cross-OS canonical identifier if recognized by Move Registry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical_id: Option<String>,
    /// Source provider id (e.g. "brew", "brew-cask", "pip-top", "uv-tool", "npm-global", "vscode").
    pub provider: String,
    pub category: ItemCategory,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Optional metadata (e.g. conda env name, node runtime version, pip dependency count).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, String>,
    /// Per-target-OS manual mapping overrides configured by the user.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub target_overrides: BTreeMap<TargetOs, TargetOverride>,
    /// Whether this item is selected for migration (toggled in TUI).
    #[serde(default = "default_true")]
    pub selected: bool,
    /// Human-readable note or warning (e.g. OS-specific package).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn default_true() -> bool {
    true
}

impl PackageItem {
    /// Keep the package spec in the installed index identical to the one we install.
    pub fn install_spec(&self) -> String {
        match (
            self.provider.as_str(),
            self.version.as_deref().filter(|v| !v.is_empty()),
        ) {
            ("pip-top", Some(v)) => format!("{}=={v}", self.name),
            ("mise" | "npm-global" | "pnpm-global" | "yarn-global" | "bun-global", Some(v)) => {
                format!("{}@{v}", self.name)
            }
            _ => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CondaEnvSpec {
    pub name: String,
    #[serde(default)]
    pub channels: Vec<String>,
    /// Explicit top-level specs extracted via `--from-history`.
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default = "default_true")]
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRepoWarning {
    pub path: String,
    pub remote_url: Option<String>,
    pub branch: Option<String>,
    pub dirty_files: usize,
    pub unpushed_commits: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveManifest {
    pub schema_version: String,
    pub generated_at: DateTime<Utc>,
    pub source: HostInfo,
    #[serde(default)]
    pub items: Vec<PackageItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conda_envs: Vec<CondaEnvSpec>,
    // Accept legacy manifests, but do not re-export their local Git metadata.
    #[serde(default, skip_serializing)]
    pub git_warnings: Vec<GitRepoWarning>,
}

impl MoveManifest {
    pub fn new(source: HostInfo) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            generated_at: Utc::now(),
            source,
            items: Vec::new(),
            conda_envs: Vec::new(),
            git_warnings: Vec::new(),
        }
    }

    pub fn save_toml(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create directory {}", parent.display()))?;
            }
        }
        let serialized = toml::to_string_pretty(self).context("failed to serialize manifest")?;
        let header = "# Move Developer Environment Manifest\n# Review before sharing. Run `move plan <file>` on your new machine.\n\n";
        std::fs::write(path, format!("{header}{serialized}"))
            .with_context(|| format!("failed to write manifest to {}", path.display()))?;
        Ok(())
    }

    pub fn load_toml(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read manifest {}", path.display()))?;
        let manifest: Self = toml::from_str(&content)
            .with_context(|| format!("failed to parse TOML manifest {}", path.display()))?;
        Ok(manifest)
    }

    pub fn total_count(&self) -> usize {
        self.items.len() + self.conda_envs.len()
    }

    pub fn selected_count(&self) -> usize {
        self.items.iter().filter(|i| i.selected).count()
            + self.conda_envs.iter().filter(|env| env.selected).count()
    }
}

#[cfg(test)]
mod tests {
    use super::MoveManifest;

    #[test]
    fn legacy_git_warnings_are_read_but_not_saved_again() {
        let dir =
            std::env::temp_dir().join(format!("move-legacy-manifest-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("legacy.toml");
        let resaved = dir.join("resaved.toml");
        std::fs::write(
            &legacy,
            r#"schema_version = "1.0"
generated_at = "2026-01-01T00:00:00Z"

[source]
os = "macos"
arch = "aarch64"

[[items]]
name = "ripgrep"
provider = "brew"
category = "system-package"

[[git_warnings]]
path = "/home/someone/private-repo"
remote_url = "https://example.invalid/private.git"
branch = "private-branch"
dirty_files = 1
unpushed_commits = 2
"#,
        )
        .unwrap();

        let manifest = MoveManifest::load_toml(&legacy).unwrap();
        assert_eq!(manifest.git_warnings.len(), 1);
        assert_eq!(manifest.items.len(), 1);

        manifest.save_toml(&resaved).unwrap();
        let saved = std::fs::read_to_string(&resaved).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        for value in [
            "git_warnings",
            "private-repo",
            "private-branch",
            "example.invalid",
        ] {
            assert!(
                !saved.contains(value),
                "legacy Git metadata re-saved: {value}"
            );
        }
        assert!(saved.contains("ripgrep"));
    }

    #[test]
    fn ubuntu_manifests_keep_the_schema_one_distribution_name() {
        use crate::platform::{HostInfo, LinuxDistro, TargetOs};
        let mut source = HostInfo::current();
        source.os = TargetOs::Linux;
        source.linux_distro = Some(LinuxDistro::Ubuntu);
        let manifest = MoveManifest::new(source);
        let text = toml::to_string(&manifest).unwrap();
        assert!(text.contains("linux_distro = \"debianubuntu\""));
        assert_eq!(manifest.source.linux_distro, Some(LinuxDistro::Ubuntu));
    }
}
