use crate::style::Paint;
use anyhow::{bail, Context, Result};
use move_core::runner::run_capture;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const REPO: &str = "paipaiio/move";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Best-effort cleanup of leftover `.old` binaries from a prior Windows self-update.
pub fn cleanup_old_binaries() {
    if let Ok(exe) = std::env::current_exe() {
        let old = append_old_ext(&exe);
        let _ = std::fs::remove_file(old);
        if cfg!(target_os = "windows") {
            if let Some(dir) = exe.parent() {
                let _ = std::fs::remove_file(dir.join("move-env.exe.old"));
            }
        }
    }
}

pub fn run_self_update(
    check_only: bool,
    target_version: Option<String>,
    auto_yes: bool,
) -> Result<()> {
    let target = current_release_target()?;
    println!(
        "{} 当前版本: {} ({})",
        "Move Update".bold().cyan(),
        format!("v{CURRENT_VERSION}").yellow(),
        target.dimmed()
    );

    let desired_tag = match target_version {
        Some(v) => {
            if v.starts_with('v') {
                v
            } else {
                format!("v{v}")
            }
        }
        None => {
            println!("{}", "正在检查 GitHub 最新版本...".dimmed());
            fetch_latest_tag()?
        }
    };

    let cmp = compare_semver(CURRENT_VERSION, &desired_tag);
    if cmp == std::cmp::Ordering::Equal {
        println!(
            "{} 当前已是最新版本 {}，无需更新。",
            "✓".green().bold(),
            desired_tag.green()
        );
        return Ok(());
    }

    if cmp == std::cmp::Ordering::Greater && !check_only {
        println!(
            "{} 当前版本 v{} 高于目标版本 {}。",
            "!".yellow(),
            CURRENT_VERSION,
            desired_tag
        );
    } else {
        println!(
            "发现可用版本: {} -> {}",
            format!("v{CURRENT_VERSION}").dimmed(),
            desired_tag.green().bold()
        );
    }

    if check_only {
        println!("运行 `{}` 即可自动下载并原地更新。", "move update".yellow());
        return Ok(());
    }

    if !auto_yes && !confirm_update(&desired_tag)? {
        println!("已取消更新。");
        return Ok(());
    }

    let is_windows = cfg!(target_os = "windows");
    let archive_name = if is_windows {
        format!("move-{target}.zip")
    } else {
        format!("move-{target}.tar.gz")
    };
    let archive_url =
        format!("https://github.com/{REPO}/releases/download/{desired_tag}/{archive_name}");
    let sums_url =
        format!("https://github.com/{REPO}/releases/download/{desired_tag}/SHA256SUMS.txt");

    let tmp_dir = std::env::temp_dir().join(format!("move-self-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;

    let result = (|| -> Result<()> {
        let archive_path = tmp_dir.join(&archive_name);
        let sums_path = tmp_dir.join("SHA256SUMS.txt");

        // Fetch the small checksum file first: no point downloading the archive if the
        // release cannot be verified. Never replace the running binary unverified.
        download_file(&sums_url, &sums_path)
            .context("无法下载校验文件 SHA256SUMS.txt，已中止更新（当前版本未改动）")?;
        let sums_content = std::fs::read_to_string(&sums_path)
            .context("无法读取校验文件 SHA256SUMS.txt，已中止更新（当前版本未改动）")?;
        let expected = find_expected_sha256(&sums_content, &archive_name).with_context(|| {
            format!("校验文件里没有 {archive_name} 的记录，已中止更新（当前版本未改动）")
        })?;

        println!("正在下载 {} ...", archive_url.cyan());
        download_file(&archive_url, &archive_path)?;

        let actual = compute_file_sha256(&archive_path)
            .context("无法计算下载文件的 SHA256，已中止更新（当前版本未改动）")?;
        if !actual.eq_ignore_ascii_case(&expected) {
            bail!("SHA256 校验失败！预期 {expected}，实际 {actual}，已中止替换以保护系统安全。");
        }
        println!("  {} SHA256 完整性校验通过", "✓".green());

        let extract_dir = tmp_dir.join("extracted");
        std::fs::create_dir_all(&extract_dir)?;
        extract_archive(&archive_path, &extract_dir)?;

        let bin_name = if is_windows { "move.exe" } else { "move" };
        let new_bin = extract_dir.join(bin_name);
        if !new_bin.exists() {
            bail!("解压后的更新包中未找到 {bin_name}");
        }

        let current_exe = std::env::current_exe().context("无法确定当前可执行文件路径")?;
        replace_executable(&current_exe, &new_bin)?;

        println!(
            "\n{} Move 已成功更新至 {}！（位置: {}）",
            "✓".green().bold(),
            desired_tag.green().bold(),
            current_exe.display().to_string().cyan()
        );
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

fn current_release_target() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Ok("x86_64-pc-windows-msvc"),
        ("windows", "aarch64") => Ok("aarch64-pc-windows-msvc"),
        (os, arch) => bail!("当前平台 ({os}/{arch}) 暂不支持自动下载预编译二进制，请使用 `cargo install --git https://github.com/{REPO} move-cli`"),
    }
}

/// Resolves latest release tag from GitHub's `/releases/latest` redirect URL (no API rate limit!).
fn fetch_latest_tag() -> Result<String> {
    let latest_url = format!("https://github.com/{REPO}/releases/latest");

    if cfg!(target_os = "windows") {
        let script = format!(
            "$r = Invoke-WebRequest -Uri '{latest_url}' -MaximumRedirection 0 -UseBasicParsing -ErrorAction SilentlyContinue; if ($r.Headers.Location) {{ $r.Headers.Location }} else {{ (Invoke-RestMethod 'https://api.github.com/repos/{REPO}/releases/latest').tag_name }}"
        );
        let res = run_capture("powershell", &["-NoProfile", "-Command", &script])?;
        let raw = res.stdout.trim();
        if let Some(tag) = parse_tag_from_redirect_or_raw(raw) {
            return Ok(tag);
        }
        bail!("获取最新版本失败: {}", res.stderr.trim());
    }

    let res = run_capture(
        "curl",
        &[
            "-fsSLI",
            "-o",
            "/dev/null",
            "-w",
            "%{url_effective}",
            &latest_url,
        ],
    )?;
    if !res.success {
        bail!("无法连接 GitHub 检查更新: {}", res.stderr.trim());
    }
    parse_tag_from_redirect_or_raw(res.stdout.trim())
        .context("无法从 GitHub Release 重定向 URL 中解析版本号")
}

fn download_file(url: &str, dest: &Path) -> Result<()> {
    let dest_str = dest.to_string_lossy().to_string();
    if cfg!(target_os = "windows") {
        let script = format!(
            "Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
            url.replace('\'', "''"),
            dest_str.replace('\'', "''")
        );
        let res = run_capture("powershell", &["-NoProfile", "-Command", &script])?;
        if !res.success {
            bail!("下载失败 ({url}): {}", res.stderr.trim());
        }
        return Ok(());
    }

    let res = run_capture("curl", &["-fsSL", url, "-o", &dest_str])?;
    if !res.success {
        bail!("下载失败 ({url}): {}", res.stderr.trim());
    }
    Ok(())
}

fn compute_file_sha256(path: &Path) -> Result<String> {
    let path_str = path.to_string_lossy().to_string();
    if cfg!(target_os = "windows") {
        let script = format!(
            "(Get-FileHash -Path '{}' -Algorithm SHA256).Hash",
            path_str.replace('\'', "''")
        );
        let res = run_capture("powershell", &["-NoProfile", "-Command", &script])?;
        if res.success {
            return Ok(res.stdout.trim().to_ascii_lowercase());
        }
        bail!("计算 SHA256 失败: {}", res.stderr.trim());
    }

    if which::which("shasum").is_ok() {
        let res = run_capture("shasum", &["-a", "256", &path_str])?;
        if res.success {
            if let Some(hash) = res.stdout.split_whitespace().next() {
                return Ok(hash.to_ascii_lowercase());
            }
        }
    }
    if which::which("sha256sum").is_ok() {
        let res = run_capture("sha256sum", &[&path_str])?;
        if res.success {
            if let Some(hash) = res.stdout.split_whitespace().next() {
                return Ok(hash.to_ascii_lowercase());
            }
        }
    }
    bail!("系统未提供 shasum/sha256sum，无法校验 SHA256")
}

fn extract_archive(archive: &Path, dest_dir: &Path) -> Result<()> {
    let archive_str = archive.to_string_lossy().to_string();
    let dest_str = dest_dir.to_string_lossy().to_string();

    if cfg!(target_os = "windows") {
        let script = format!(
            "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
            archive_str.replace('\'', "''"),
            dest_str.replace('\'', "''")
        );
        let res = run_capture("powershell", &["-NoProfile", "-Command", &script])?;
        if !res.success {
            bail!("解压失败: {}", res.stderr.trim());
        }
        return Ok(());
    }

    let res = run_capture("tar", &["-xzf", &archive_str, "-C", &dest_str])?;
    if !res.success {
        bail!("解压失败: {}", res.stderr.trim());
    }
    Ok(())
}

fn replace_executable(current_exe: &Path, new_bin: &Path) -> Result<()> {
    let parent = current_exe.parent().context("可执行文件缺少父目录")?;

    if cfg!(target_os = "windows") {
        // Windows locks running .exe against overwrite/delete, but allows renaming it!
        let old_exe = append_old_ext(current_exe);
        let _ = std::fs::remove_file(&old_exe);
        std::fs::rename(current_exe, &old_exe).with_context(|| {
            format!(
                "无法重命名当前文件 {}（可能需要管理员权限或文件被占用）",
                current_exe.display()
            )
        })?;
        if let Err(err) = std::fs::copy(new_bin, current_exe) {
            // Rollback if copy fails
            let _ = std::fs::rename(&old_exe, current_exe);
            return Err(err.into());
        }
        // Keep sibling move-env.exe / move.exe in sync if present
        let sibling_name = if current_exe
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("move-env.exe"))
        {
            "move.exe"
        } else {
            "move-env.exe"
        };
        let sibling = parent.join(sibling_name);
        if sibling.exists() {
            let sibling_old = append_old_ext(&sibling);
            let _ = std::fs::remove_file(&sibling_old);
            if std::fs::rename(&sibling, &sibling_old).is_ok()
                && std::fs::copy(new_bin, &sibling).is_err()
            {
                let _ = std::fs::rename(&sibling_old, &sibling);
            }
        }
        return Ok(());
    }

    // Test on the destination filesystem, even when /tmp is mounted noexec.
    let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
    std::fs::copy(new_bin, &staged)
        .with_context(|| format!("无法写入更新目录 {}（请检查写权限）", parent.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&staged, perms)?;
    }

    let check = std::process::Command::new(&staged)
        .arg("--version")
        .output();
    if !check.is_ok_and(|output| output.status.success()) {
        bail!("下载的 Move 无法在当前系统运行，已保留原版本。");
    }
    staged
        .persist(current_exe)
        .with_context(|| format!("替换可执行文件 {} 失败", current_exe.display()))?;
    Ok(())
}

fn append_old_ext(p: &Path) -> PathBuf {
    let mut os = p.as_os_str().to_os_string();
    os.push(".old");
    PathBuf::from(os)
}

fn confirm_update(tag: &str) -> Result<bool> {
    print!(
        "{} {} ",
        format!("确认下载并原地更新至 {tag} 吗？").bold().yellow(),
        "[y/N]:".bold()
    );
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    let ans = buf.trim().to_ascii_lowercase();
    Ok(ans == "y" || ans == "yes")
}

pub fn parse_tag_from_redirect_or_raw(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if let Some((_, tag)) = trimmed.rsplit_once("/tag/") {
        if !tag.is_empty() {
            return Some(tag.to_string());
        }
    }
    if trimmed.starts_with('v') && trimmed.len() >= 2 {
        return Some(trimmed.to_string());
    }
    None
}

pub fn find_expected_sha256(sums_content: &str, archive_name: &str) -> Option<String> {
    for line in sums_content.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(file) = parts.next() else { continue };
        let clean_file = file.trim_start_matches('*');
        if clean_file == archive_name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> (u64, u64, u64) {
        let clean = s.trim().trim_start_matches('v');
        let main = clean.split('-').next().unwrap_or(clean);
        let mut nums = main.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            nums.next().unwrap_or(0),
            nums.next().unwrap_or(0),
            nums.next().unwrap_or(0),
        )
    };
    parse(a).cmp(&parse(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn incompatible_update_preserves_the_installed_binary() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("move");
        let new = dir.path().join("new");
        std::fs::write(&current, "installed").unwrap();
        std::fs::write(&new, "#!/bin/sh\nexit 1\n").unwrap();
        assert!(replace_executable(&current, &new).is_err());
        assert_eq!(std::fs::read(&current).unwrap(), b"installed");
    }

    #[test]
    fn parses_tag_from_github_redirect_url() {
        assert_eq!(
            parse_tag_from_redirect_or_raw("https://github.com/paipaiio/move/releases/tag/v0.1.2"),
            Some("v0.1.2".to_string())
        );
        assert_eq!(
            parse_tag_from_redirect_or_raw("v0.2.0"),
            Some("v0.2.0".to_string())
        );
    }

    #[test]
    fn compares_semver_correctly() {
        assert_eq!(compare_semver("0.1.1", "v0.1.2"), std::cmp::Ordering::Less);
        assert_eq!(compare_semver("0.1.2", "v0.1.2"), std::cmp::Ordering::Equal);
        assert_eq!(
            compare_semver("0.2.0", "v0.1.9"),
            std::cmp::Ordering::Greater
        );
    }

    #[test]
    fn parses_sha256sums_line() {
        let content = "abc123def456  move-aarch64-apple-darwin.tar.gz\n999888777666  *move-x86_64-pc-windows-msvc.zip\n";
        assert_eq!(
            find_expected_sha256(content, "move-x86_64-pc-windows-msvc.zip"),
            Some("999888777666".to_string())
        );
    }
}
