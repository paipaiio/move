use anyhow::{Context, Result};
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct CmdResult {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Captures stdout/stderr of a structured program + args invocation (no shell injection).
pub fn run_capture(program: &str, args: &[&str]) -> Result<CmdResult> {
    capture(Command::new(program).args(args))
        .with_context(|| format!("failed to execute `{program}`"))
}

fn capture(cmd: &mut Command) -> Result<CmdResult> {
    let output = cmd.output()?;
    Ok(CmdResult {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

/// Runs a structured program + args directly (bypassing shell/PowerShell parsing pitfalls like `@`).
/// When `verbose` is true, streams stdout/stderr directly to the terminal in real time.
pub fn run_structured(program: &str, args: &[String], verbose: bool) -> Result<CmdResult> {
    let (exe, args) = resolve_program_for_os(program, args);
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::inherit());
    if verbose {
        run_status(&mut cmd)
    } else {
        capture(&mut cmd)
    }
    .with_context(|| format!("无法启动 {program}"))
}

/// Custom commands and private Conda channels can contain credentials.
pub fn interactive_output() -> bool {
    std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal()
        && std::env::var_os("CI").is_none()
}

/// Never forward the user's command, stdout or stderr to a log or a saved diagnostic.
pub fn run_shell_command(cmd_line: &str, verbose: bool) -> Result<CmdResult> {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", cmd_line]);
        cmd
    } else {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", cmd_line]);
        cmd
    };
    // A redirected log must not discard a configuration piped to the installer.
    if !verbose || !interactive_output() {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    run_status(&mut cmd).context("无法启动自定义命令")
}

fn run_status(cmd: &mut Command) -> Result<CmdResult> {
    let status = cmd.status()?;
    Ok(CmdResult {
        success: status.success(),
        code: status.code(),
        stdout: String::new(),
        stderr: String::new(),
    })
}

fn resolve_program_for_os(program: &str, args: &[String]) -> (String, Vec<String>) {
    if cfg!(target_os = "windows") {
        // Resolve via `which` so `.cmd` / `.bat` shims like `npm.cmd`, `pnpm.cmd`, `code.cmd`, `scoop.cmd`
        // execute reliably without PowerShell `@` splatting issues!
        if let Ok(resolved) = which::which(program) {
            let ext = resolved
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "cmd" || ext == "bat" {
                let mut cmd_args = Vec::with_capacity(args.len() + 2);
                cmd_args.push("/C".to_string());
                cmd_args.push(resolved.to_string_lossy().to_string());
                cmd_args.extend(args.iter().cloned());
                return ("cmd".to_string(), cmd_args);
            }
            return (resolved.to_string_lossy().to_string(), args.to_vec());
        }
    }
    (program.to_string(), args.to_vec())
}

/// Makes tools installed earlier in this run visible to later steps of the same run.
/// Package managers add their bin dirs to the *persisted* PATH (Windows registry, shell
/// profiles), which a running process never sees: without this, `winget install uv` followed
/// by `uv python install` fails with "program not found" until a new terminal is opened.
pub fn refresh_path() {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut extra: Vec<PathBuf> = persisted_path_entries();
    if let Some(home) = dirs::home_dir() {
        for rel in [".cargo/bin", ".local/bin", "go/bin", ".volta/bin"] {
            extra.push(home.join(rel));
        }
    }
    if let Some(gopath) = std::env::var_os("GOPATH") {
        extra.push(PathBuf::from(gopath).join("bin"));
    }
    if cfg!(target_os = "macos") {
        extra.push(PathBuf::from("/opt/homebrew/bin"));
        extra.push(PathBuf::from("/usr/local/bin"));
    }
    if cfg!(target_os = "linux") {
        extra.push(PathBuf::from("/home/linuxbrew/.linuxbrew/bin"));
        extra.push(PathBuf::from("/snap/bin"));
    }
    let existing: Vec<PathBuf> = extra.into_iter().filter(|p| p.is_dir()).collect();
    if let Some(merged) = merge_path(&current, &existing) {
        std::env::set_var("PATH", merged);
    }
}

/// Appends `extra` dirs that are not already in `current`; `None` when nothing changes.
pub fn merge_path(current: &std::ffi::OsStr, extra: &[PathBuf]) -> Option<OsString> {
    let mut entries: Vec<PathBuf> = std::env::split_paths(current).collect();
    let same = |a: &PathBuf, b: &PathBuf| {
        if cfg!(target_os = "windows") {
            a.to_string_lossy().to_ascii_lowercase() == b.to_string_lossy().to_ascii_lowercase()
        } else {
            a == b
        }
    };
    let before = entries.len();
    for p in extra {
        if !p.as_os_str().is_empty() && !entries.iter().any(|e| same(e, p)) {
            entries.push(p.clone());
        }
    }
    if entries.len() == before {
        return None;
    }
    std::env::join_paths(entries).ok()
}

/// Machine + user PATH as stored in the Windows registry (empty elsewhere).
fn persisted_path_entries() -> Vec<PathBuf> {
    if !cfg!(target_os = "windows") {
        return Vec::new();
    }
    let script = "[Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')";
    match run_capture("powershell", &["-NoProfile", "-Command", script]) {
        Ok(res) if res.success => res
            .stdout
            .trim()
            .split(';')
            .filter(|s| !s.trim().is_empty())
            .map(|s| PathBuf::from(s.trim()))
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_path_appends_only_new_dirs() {
        let a = std::env::temp_dir().join("move-path-a");
        let b = std::env::temp_dir().join("move-path-b");
        let current = std::env::join_paths([&a]).unwrap();
        assert!(merge_path(&current, std::slice::from_ref(&a)).is_none());
        let merged = merge_path(&current, &[a.clone(), b.clone()]).unwrap();
        let parts: Vec<PathBuf> = std::env::split_paths(&merged).collect();
        assert_eq!(parts, vec![a, b]);
    }
}
