use crate::manifest::{CondaEnvSpec, ItemCategory, PackageItem};
use anyhow::Result;

#[derive(Debug, Default)]
pub struct ScanOutput {
    pub items: Vec<PackageItem>,
    pub conda_envs: Vec<CondaEnvSpec>,
    pub warnings: Vec<String>,
}

pub trait Provider: Send + Sync {
    /// Unique identifier, e.g. "brew", "pip-top", "npm-global", "vscode".
    fn id(&self) -> &'static str;

    /// Display label for UI & reports.
    fn display_name(&self) -> &'static str;

    /// Primary category of items produced by this provider.
    fn category(&self) -> ItemCategory;

    /// Returns true if this provider is present and usable on the current machine.
    fn is_available(&self) -> bool;

    /// Scans the current machine and returns minimal top-level items.
    fn scan(&self) -> Result<ScanOutput>;
}
