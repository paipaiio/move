use move_core::manifest::GitRepoWarning;
use std::path::Path;
use std::process::Command;

/// Audits immediate (and 2-level nested) git repositories inside `workspace_dir`
/// to warn about uncommitted changes or unpushed commits before wiping an old machine.
pub fn audit_workspace_git_repos(workspace_dir: &Path) -> Vec<GitRepoWarning> {
    let mut warnings = Vec::new();
    let mut repo_dirs = Vec::new();
    collect_git_repos(workspace_dir, 0, 2, &mut repo_dirs);

    for repo in repo_dirs {
        let status_out = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&repo)
            .output();
        let dirty_files = status_out
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            })
            .unwrap_or(0);

        let unpushed_out = Command::new("git")
            .args(["rev-list", "@{u}..HEAD", "--count"])
            .current_dir(&repo)
            .output();
        let unpushed_commits = unpushed_out
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<usize>()
                    .ok()
            })
            .unwrap_or(0);

        if dirty_files > 0 || unpushed_commits > 0 {
            let remote_url = Command::new("git")
                .args(["config", "--get", "remote.origin.url"])
                .current_dir(&repo)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());

            let branch = Command::new("git")
                .args(["branch", "--show-current"])
                .current_dir(&repo)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());

            warnings.push(GitRepoWarning {
                path: repo.to_string_lossy().to_string(),
                remote_url,
                branch,
                dirty_files,
                unpushed_commits,
            });
        }
    }

    warnings
}

fn collect_git_repos(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<std::path::PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    if dir.join(".git").exists() {
        out.push(dir.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(name.as_str(), "node_modules" | "target" | "venv" | ".venv")
        {
            continue;
        }
        collect_git_repos(&p, depth + 1, max_depth, out);
    }
}
