use anyhow::{Context, Result};
use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};

#[derive(Debug, Clone)]
pub struct CmdResult {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Captures stdout/stderr of a structured program + args invocation (no shell injection).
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

/// Runs a structured program + args directly (bypassing shell/PowerShell parsing pitfalls like `@`).
/// When `verbose` is true, streams stdout/stderr directly to the terminal in real time.
pub fn run_structured(program: &str, args: &[String], verbose: bool) -> Result<CmdResult> {
    // On Windows, `.cmd` / `.bat` shims (npm, pnpm, yarn, scoop, code) need cmd /C if not an .exe.
    let (actual_prog, actual_args): (String, Vec<String>) = resolve_program_for_os(program, args);

    if verbose {
        let status = Command::new(&actual_prog)
            .args(&actual_args)
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .with_context(|| {
                format!(
                    "failed to execute `{actual_prog} {}`",
                    actual_args.join(" ")
                )
            })?;
        return Ok(CmdResult {
            success: status.success(),
            code: status.code(),
            stdout: String::new(),
            stderr: String::new(),
        });
    }

    let mut child = Command::new(&actual_prog)
        .args(&actual_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            format!(
                "failed to execute `{actual_prog} {}`",
                actual_args.join(" ")
            )
        })?;

    let stderr_handle = child.stderr.take().map(|err_pipe| {
        std::thread::spawn(move || {
            let reader = BufReader::new(err_pipe);
            let mut lines = Vec::new();
            for line in reader.lines().map_while(Result::ok) {
                lines.push(line);
            }
            lines.join("\n")
        })
    });

    let mut stdout_lines = Vec::new();
    if let Some(out_pipe) = child.stdout.take() {
        let reader = BufReader::new(out_pipe);
        for line in reader.lines().map_while(Result::ok) {
            stdout_lines.push(line);
        }
    }

    let status = child.wait()?;
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    Ok(CmdResult {
        success: status.success(),
        code: status.code(),
        stdout: stdout_lines.join("\n"),
        stderr,
    })
}

/// Runs an explicit custom shell command string (used ONLY for `provider == "custom"`).
pub fn run_shell_command(cmd_line: &str, verbose: bool) -> Result<CmdResult> {
    let (shell, flag) = if cfg!(target_os = "windows") {
        ("powershell", "-NoProfile")
    } else {
        ("sh", "-c")
    };

    let mut cmd = Command::new(shell);
    if cfg!(target_os = "windows") {
        cmd.args([flag, "-Command", cmd_line]);
    } else {
        cmd.args([flag, cmd_line]);
    }

    if verbose {
        let status = cmd
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .with_context(|| format!("failed to invoke custom shell command: {cmd_line}"))?;
        return Ok(CmdResult {
            success: status.success(),
            code: status.code(),
            stdout: String::new(),
            stderr: String::new(),
        });
    }

    let output = cmd
        .output()
        .with_context(|| format!("failed to invoke custom shell command: {cmd_line}"))?;

    Ok(CmdResult {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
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
