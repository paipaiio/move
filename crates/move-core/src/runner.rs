use anyhow::{Context, Result};
use std::process::{Command, Output};

#[derive(Debug, Clone)]
pub struct CmdResult {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub fn run_capture(program: &str, args: &[&str]) -> Result<CmdResult> {
    let output: Output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("failed to execute `{program} {}`", args.join(" ")))?;

    Ok(CmdResult {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

pub fn run_shell_command(cmd_line: &str) -> Result<CmdResult> {
    let output = if cfg!(target_os = "windows") {
        Command::new("powershell")
            .args(["-NoProfile", "-Command", cmd_line])
            .output()
    } else {
        Command::new("sh").args(["-c", cmd_line]).output()
    }
    .with_context(|| format!("failed to invoke shell command: {cmd_line}"))?;

    Ok(CmdResult {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}
