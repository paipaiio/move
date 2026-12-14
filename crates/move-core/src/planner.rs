use crate::manifest::{ItemCategory, MoveManifest, PackageItem};
use crate::platform::{run_preflight, LinuxDistro, PreflightCheck, TargetOs};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepAction {
    Install,
    AlreadyInstalled,
    SkipIncompatible,
    NeedsManualReview,
}

/// Structured command specification to avoid shell escaping bugs (e.g. PowerShell `@` splatting).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ExecSpec {
    Structured { program: String, args: Vec<String> },
    Shell { command: String },
}

impl ExecSpec {
    pub fn structured<I, S>(program: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::Structured {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    pub fn shell(command: impl Into<String>) -> Self {
        Self::Shell {
            command: command.into(),
        }
    }

    pub fn display_command(&self) -> String {
        match self {
            Self::Structured { program, args } => {
                if args.is_empty() {
                    program.clone()
                } else {
                    format!("{program} {}", args.join(" "))
                }
            }
            Self::Shell { command } => command.clone(),
        }
    }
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
    pub exec: Option<ExecSpec>,
    pub action: StepAction,
    pub reason: String,
}

impl PlanStep {
    pub fn command_preview(&self) -> Option<String> {
        self.exec.as_ref().map(ExecSpec::display_command)
    }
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

    /// Marks any `Install` step as `AlreadyInstalled` when `(target_provider, target_package)`
    /// or `canonical_id` already exists in the local machine's installed index.
    pub fn mark_already_installed(&mut self, installed_keys: &HashSet<String>) {
        for step in &mut self.steps {
            if step.action != StepAction::Install {
                continue;
            }
            let mut hit = false;
            if let (Some(tp), Some(tpkg)) = (&step.target_provider, &step.target_package) {
                let k1 = format!("{}:{}", tp.to_ascii_lowercase(), tpkg.to_ascii_lowercase());
                let k2 = format!("pkg:{}", tpkg.to_ascii_lowercase());
                if installed_keys.contains(&k1) || installed_keys.contains(&k2) {
                    hit = true;
                }
            }
            if let Some(cid) = &step.canonical_id {
                let kc = format!("canonical:{}", cid.to_ascii_lowercase());
                if installed_keys.contains(&kc) {
                    hit = true;
                }
            }
            if hit {
                step.action = StepAction::AlreadyInstalled;
                step.reason = "本机已安装（幂等自动跳过）".into();
            }
        }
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
        let mut args = vec![
            "create".to_string(),
            "-y".to_string(),
            "-n".to_string(),
            env.name.clone(),
        ];
        for c in env.channels.iter().filter(|c| *c != "defaults") {
            args.push("-c".to_string());
            args.push(c.clone());
        }
        args.extend(env.dependencies.iter().cloned());

        steps.push(PlanStep {
            id: format!("conda-env:{}", env.name),
            stage: ItemCategory::PythonPackage.dag_stage(),
            category: ItemCategory::PythonPackage,
            source_name: format!("conda env: {}", env.name),
            source_provider: "conda-env".into(),
            canonical_id: None,
            target_provider: Some("conda".into()),
            target_package: Some(env.name.clone()),
            exec: Some(ExecSpec::structured("conda", args)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_already_installed_by_provider_and_canonical_id() {
        let mut plan = MigrationPlan {
            source_os: TargetOs::Macos,
            target_os: TargetOs::Windows,
            target_linux_distro: None,
            preflight: vec![],
            steps: vec![
                PlanStep {
                    id: "brew:ripgrep".into(),
                    stage: 1,
                    category: ItemCategory::SystemPackage,
                    source_name: "ripgrep".into(),
                    source_provider: "brew".into(),
                    canonical_id: Some("ripgrep".into()),
                    target_provider: Some("winget".into()),
                    target_package: Some("BurntSushi.ripgrep.MSVC".into()),
                    exec: Some(ExecSpec::structured("winget", ["install", "ripgrep"])),
                    action: StepAction::Install,
                    reason: String::new(),
                },
                PlanStep {
                    id: "npm-global:wrangler".into(),
                    stage: 3,
                    category: ItemCategory::NodePackage,
                    source_name: "wrangler".into(),
                    source_provider: "npm-global".into(),
                    canonical_id: None,
                    target_provider: Some("npm-global".into()),
                    target_package: Some("wrangler".into()),
                    exec: Some(ExecSpec::structured("npm", ["install", "-g", "wrangler"])),
                    action: StepAction::Install,
                    reason: String::new(),
                },
            ],
        };

        let mut installed = HashSet::new();
        installed.insert("canonical:ripgrep".to_string());
        plan.mark_already_installed(&installed);

        assert_eq!(plan.steps[0].action, StepAction::AlreadyInstalled);
        assert_eq!(plan.steps[1].action, StepAction::Install);
    }
}
