use crate::manifest::{ItemCategory, MoveManifest, PackageItem};
use crate::platform::{run_preflight, LinuxDistro, PreflightCheck, TargetOs};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepAction {
    Install,
    SkipIncompatible,
    NeedsManualReview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub stage: u8,
    pub category: ItemCategory,
    pub source_name: String,
    pub source_provider: String,
    pub canonical_id: Option<String>,
    pub target_provider: Option<String>,
    pub target_package: Option<String>,
    pub command: Option<String>,
    pub action: StepAction,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationPlan {
    pub source_os: TargetOs,
    pub target_os: TargetOs,
    pub target_linux_distro: Option<LinuxDistro>,
    pub preflight: Vec<PreflightCheck>,
    pub steps: Vec<PlanStep>,
}

impl MigrationPlan {
    pub fn count_by_action(&self, action: StepAction) -> usize {
        self.steps.iter().filter(|s| s.action == action).count()
    }
}

/// Strategy interface implemented by `move-registry` to translate a `PackageItem`
/// to the target OS.
pub trait PackageTranslator {
    fn translate(
        &self,
        item: &PackageItem,
        source_os: TargetOs,
        target_os: TargetOs,
        linux_distro: Option<LinuxDistro>,
        prefer_modern: bool,
    ) -> PlanStep;
}

pub fn build_plan<T: PackageTranslator>(
    manifest: &MoveManifest,
    target_os: TargetOs,
    linux_distro: Option<LinuxDistro>,
    prefer_modern: bool,
    translator: &T,
) -> MigrationPlan {
    let preflight = run_preflight(target_os);
    let mut steps = Vec::new();

    for item in manifest.items.iter().filter(|i| i.selected) {
        let step = translator.translate(
            item,
            manifest.source.os,
            target_os,
            linux_distro,
            prefer_modern,
        );
        steps.push(step);
    }

    // Add conda environment recreation steps at stage 3.
    for env in manifest.conda_envs.iter().filter(|e| e.selected) {
        if env.dependencies.is_empty() {
            continue;
        }
        let specs = env.dependencies.join(" ");
        let channels = env
            .channels
            .iter()
            .filter(|c| *c != "defaults")
            .map(|c| format!("-c {c}"))
            .collect::<Vec<_>>()
            .join(" ");
        let cmd = if channels.is_empty() {
            format!("conda create -y -n {} {}", env.name, specs)
        } else {
            format!("conda create -y -n {} {} {}", env.name, channels, specs)
        };
        steps.push(PlanStep {
            id: format!("conda-env:{}", env.name),
            stage: ItemCategory::PythonPackage.dag_stage(),
            category: ItemCategory::PythonPackage,
            source_name: format!("conda env: {}", env.name),
            source_provider: "conda-env".into(),
            canonical_id: None,
            target_provider: Some("conda".into()),
            target_package: Some(env.name.clone()),
            command: Some(cmd),
            action: StepAction::Install,
            reason: format!(
                "基于 --from-history 重建 Conda 环境（{} 个顶层依赖）",
                env.dependencies.len()
            ),
        });
    }

    // Sort by DAG stage, then provider, then name for deterministic execution.
    steps.sort_by(|a, b| {
        a.stage
            .cmp(&b.stage)
            .then_with(|| a.target_provider.cmp(&b.target_provider))
            .then_with(|| a.source_name.cmp(&b.source_name))
    });

    MigrationPlan {
        source_os: manifest.source.os,
        target_os,
        target_linux_distro: linux_distro,
        preflight,
        steps,
    }
}
