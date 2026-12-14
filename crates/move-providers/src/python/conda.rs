use anyhow::Result;
use move_core::manifest::{CondaEnvSpec, ItemCategory};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use serde::Deserialize;
use std::path::Path;

pub struct CondaEnvProvider;

#[derive(Debug, Deserialize)]
struct CondaEnvsJson {
    #[serde(default)]
    envs: Vec<String>,
}

impl Provider for CondaEnvProvider {
    fn id(&self) -> &'static str {
        "conda-env"
    }

    fn display_name(&self) -> &'static str {
        "Conda / Mamba 环境 (--from-history)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::PythonPackage
    }

    fn is_available(&self) -> bool {
        which::which("conda").is_ok()
            || which::which("mamba").is_ok()
            || which::which("micromamba").is_ok()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let exe = if which::which("conda").is_ok() {
            "conda"
        } else if which::which("mamba").is_ok() {
            "mamba"
        } else {
            "micromamba"
        };

        let res = run_capture(exe, &["info", "--envs", "--json"])?;
        if !res.success {
            return Ok(out);
        }
        let parsed: CondaEnvsJson = match serde_json::from_str(&res.stdout) {
            Ok(v) => v,
            Err(_) => return Ok(out),
        };

        for env_path in parsed.envs {
            let path = Path::new(&env_path);
            let env_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("base")
                .to_string();
            // Skip base if it's the root miniconda/anaconda folder
            if matches!(
                env_name.as_str(),
                "miniconda3" | "anaconda3" | "miniforge3" | "mambaforge" | "base"
            ) {
                continue;
            }

            let exp = run_capture(exe, &["env", "export", "-p", &env_path, "--from-history"])?;
            if !exp.success {
                continue;
            }
            let (channels, deps) = parse_conda_yaml(&exp.stdout);
            if !deps.is_empty() {
                out.conda_envs.push(CondaEnvSpec {
                    name: env_name,
                    channels,
                    dependencies: deps,
                    selected: true,
                });
            }
        }

        Ok(out)
    }
}

fn parse_conda_yaml(yaml: &str) -> (Vec<String>, Vec<String>) {
    let mut channels = Vec::new();
    let mut deps = Vec::new();
    let mut section = "";

    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "channels:" {
            section = "channels";
            continue;
        }
        if trimmed == "dependencies:" {
            section = "dependencies";
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('-') {
            section = "";
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("- ") {
            let val = val.trim().trim_matches('"').trim_matches('\'');
            match section {
                "channels" => channels.push(val.to_string()),
                "dependencies" => deps.push(val.to_string()),
                _ => {}
            }
        }
    }

    (channels, deps)
}
