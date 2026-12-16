use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetOs {
    Macos,
    Windows,
    Linux,
}

impl TargetOs {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }
}

impl fmt::Display for TargetOs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TargetOs {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "macos" | "mac" | "darwin" | "osx" => Ok(Self::Macos),
            "windows" | "win" | "win32" | "win64" => Ok(Self::Windows),
            "linux" => Ok(Self::Linux),
            other => Err(format!(
                "unsupported target OS '{other}', expected one of: macos, windows, linux"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinuxDistro {
    // Schema 1.0 records the family, while planning distinguishes Ubuntu locally.
    #[serde(rename(serialize = "debianubuntu"))]
    Ubuntu,
    DebianUbuntu,
    FedoraRhel,
    Arch,
    Unknown,
}

impl LinuxDistro {
    pub fn uses_apt(self) -> bool {
        matches!(self, Self::Ubuntu | Self::DebianUbuntu | Self::Unknown)
    }

    pub fn detect() -> Option<Self> {
        if TargetOs::current() != TargetOs::Linux {
            return None;
        }
        let content = std::fs::read_to_string("/etc/os-release").ok()?;
        let lower = content.to_ascii_lowercase();
        if lower
            .lines()
            .any(|line| matches!(line, "id=ubuntu" | "id=\"ubuntu\""))
        {
            Some(Self::Ubuntu)
        } else if lower.contains("ubuntu") || lower.contains("debian") || lower.contains("pop") {
            Some(Self::DebianUbuntu)
        } else if lower.contains("fedora")
            || lower.contains("rhel")
            || lower.contains("centos")
            || lower.contains("rocky")
            || lower.contains("almalinux")
        {
            Some(Self::FedoraRhel)
        } else if lower.contains("arch") || lower.contains("manjaro") || lower.contains("endeavour")
        {
            Some(Self::Arch)
        } else {
            Some(Self::Unknown)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostInfo {
    pub os: TargetOs,
    pub arch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linux_distro: Option<LinuxDistro>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
}

impl HostInfo {
    pub fn current() -> Self {
        let hostname = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .ok();
        Self {
            os: TargetOs::current(),
            arch: std::env::consts::ARCH.to_string(),
            linux_distro: LinuxDistro::detect(),
            hostname,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    pub fix_hint: Option<String>,
}

pub fn run_preflight(target_os: TargetOs) -> Vec<PreflightCheck> {
    let mut checks = Vec::new();
    let is_local = target_os == TargetOs::current();

    match target_os {
        TargetOs::Macos => {
            let has_xcode = if is_local {
                std::path::Path::new("/Library/Developer/CommandLineTools").exists()
                    || which::which("clang").is_ok()
            } else {
                true
            };
            checks.push(PreflightCheck {
                name: "Xcode Command Line Tools".into(),
                ok: has_xcode,
                detail: if !is_local {
                    "模拟模式（目标机需具备 Xcode CLT 以编译原生扩展）".into()
                } else if has_xcode {
                    "已检测到 C/C++ 编译工具链".into()
                } else {
                    "未检测到 Xcode CLT，安装带 C 扩展的 Python/Node 包可能失败".into()
                },
                fix_hint: (!has_xcode).then(|| "xcode-select --install".into()),
            });

            let has_brew = if is_local {
                which::which("brew").is_ok()
            } else {
                true
            };
            checks.push(PreflightCheck {
                name: "Homebrew".into(),
                ok: has_brew,
                detail: if !is_local {
                    "模拟模式（目标机将通过 Homebrew 安装系统包）".into()
                } else if has_brew {
                    "Homebrew 可用".into()
                } else {
                    "未检测到 Homebrew".into()
                },
                fix_hint: (!has_brew).then(|| {
                    r#"/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)""#.into()
                }),
            });
        }
        TargetOs::Windows => {
            let has_winget = if is_local {
                which::which("winget").is_ok()
            } else {
                true
            };
            checks.push(PreflightCheck {
                name: "WinGet / Scoop".into(),
                ok: has_winget || (is_local && which::which("scoop").is_ok()),
                detail: if !is_local {
                    "模拟模式（Windows 目标机推荐使用 winget 或 scoop）".into()
                } else if has_winget {
                    "WinGet 可用".into()
                } else {
                    "未检测到 winget 或 scoop".into()
                },
                fix_hint: Some(
                    "从 Microsoft Store 安装 App Installer (winget) 或安装 Scoop".into(),
                ),
            });
            checks.push(PreflightCheck {
                name: "MSVC Build Tools".into(),
                ok: !is_local || which::which("cl").is_ok(),
                detail: "编译 Python/Node 原生扩展时建议安装 Visual Studio C++ Build Tools".into(),
                fix_hint: Some("winget install Microsoft.VisualStudio.2022.BuildTools".into()),
            });
        }
        TargetOs::Linux => {
            let has_pkg = if is_local {
                which::which("apt-get").is_ok()
                    || which::which("dnf").is_ok()
                    || which::which("pacman").is_ok()
            } else {
                true
            };
            checks.push(PreflightCheck {
                name: "Linux 系统包管理器".into(),
                ok: has_pkg,
                detail: if !is_local {
                    "模拟模式（Linux 目标机支持 apt / dnf / pacman）".into()
                } else if has_pkg {
                    "检测到原生系统包管理器".into()
                } else {
                    "未检测到 apt/dnf/pacman".into()
                },
                fix_hint: None,
            });
            let has_cc = !is_local || which::which("gcc").is_ok() || which::which("clang").is_ok();
            checks.push(PreflightCheck {
                name: "C/C++ 编译链 (build-essential)".into(),
                ok: has_cc,
                detail: if has_cc {
                    "编译链可用".into()
                } else {
                    "未检测到 gcc/clang".into()
                },
                fix_hint: (!has_cc).then(|| "sudo apt-get install -y build-essential".into()),
            });
        }
    }

    checks
}
