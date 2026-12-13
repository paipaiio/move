use move_core::platform::TargetOs;

/// Checks whether a package is strictly bound to an OS other than `target_os`.
pub fn check_os_incompatibility(
    provider: &str,
    package_name: &str,
    target_os: TargetOs,
) -> Option<&'static str> {
    let lower = package_name.to_ascii_lowercase();

    // Python OS-specific packages
    if provider.starts_with("pip") || provider == "uv-tool" || provider == "conda" {
        if target_os != TargetOs::Windows
            && matches!(
                lower.as_str(),
                "pywin32"
                    | "pypiwin32"
                    | "pywinpty"
                    | "wmi"
                    | "winshell"
                    | "win32-setctime"
                    | "windows-curses"
                    | "comtypes"
                    | "pywinauto"
                    | "msvc-runtime"
            )
        {
            return Some("Windows 专属 Python 包，非 Windows 系统自动跳过");
        }

        if target_os != TargetOs::Macos
            && (lower.starts_with("pyobjc")
                || matches!(
                    lower.as_str(),
                    "appscript" | "rubicon-objc" | "mac-alias" | "ds-store" | "mlx" | "mlx-lm"
                ))
        {
            return Some("macOS 专属 Python 包，非 macOS 系统自动跳过");
        }

        if target_os != TargetOs::Linux
            && matches!(
                lower.as_str(),
                "dbus-python" | "python-apt" | "systemd-python" | "pyinotify" | "evdev" | "uvloop"
            )
        {
            if target_os == TargetOs::Windows && lower == "uvloop" {
                return Some("uvloop 不支持原生 Windows，自动跳过");
            }
            if lower != "uvloop" {
                return Some("Linux 专属 Python 包，非 Linux 系统自动跳过");
            }
        }
    }

    // Node.js OS-specific packages
    if provider.starts_with("npm")
        || provider.starts_with("pnpm")
        || provider.starts_with("yarn")
        || provider.starts_with("bun")
    {
        if target_os != TargetOs::Macos && lower == "fsevents" {
            return Some("macOS 专属 Node 包 (fsevents)，自动跳过");
        }
        if target_os != TargetOs::Windows
            && matches!(lower.as_str(), "windows-build-tools" | "node-windows")
        {
            return Some("Windows 专属 Node 包，自动跳过");
        }
    }

    // macOS-only system tools & Xcode/Apple ecosystem
    if target_os != TargetOs::Macos {
        if provider == "mas" {
            return Some("Mac App Store 应用仅支持 macOS");
        }
        if matches!(
            lower.as_str(),
            "cocoapods"
                | "xcodegen"
                | "create-dmg"
                | "mactex"
                | "mactex-no-gui"
                | "orbstack"
                | "colima"
                | "raycast"
                | "iterm2"
                | "rectangle"
                | "alt-tab"
                | "stats"
                | "mos"
                | "iina"
                | "maccy"
                | "sketchybar"
                | "yabai"
                | "skhd"
        ) {
            return Some("macOS 专属工具/应用，非 macOS 系统自动跳过");
        }
    }

    // Unix-shell-only tools on native Windows
    if target_os == TargetOs::Windows
        && matches!(
            lower.as_str(),
            "zsh"
                | "zsh-autosuggestions"
                | "zsh-syntax-highlighting"
                | "zsh-completions"
                | "tmux"
                | "sshpass"
                | "watch"
        )
    {
        return Some("Unix Shell 专属工具，原生 Windows 自动跳过（如需请在 WSL2 中安装）");
    }

    None
}
