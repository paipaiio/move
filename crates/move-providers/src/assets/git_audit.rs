use std::path::Path;
use std::process::Command;

#[derive(Debug)]
pub struct WorkspaceGitWarning {
    pub path: std::path::PathBuf,
    pub dirty_files: Option<usize>,
    pub unpushed_commits: Option<usize>,
}

/// Reports workspace risks locally. A failed Git check is unknown, not zero.
pub fn audit_workspace_git_repos(workspace_dir: &Path) -> Vec<WorkspaceGitWarning> {
    let mut repo_dirs = Vec::new();
    collect_git_repos(workspace_dir, 0, 2, &mut repo_dirs);

    repo_dirs
        .into_iter()
        .filter_map(|path| {
            let dirty_files = git_output(&path, &["status", "--porcelain"])
                .map(|out| out.lines().filter(|line| !line.trim().is_empty()).count());
            let unpushed_commits = git_output(&path, &["rev-list", "@{u}..HEAD", "--count"])
                .and_then(|out| out.trim().parse().ok());

            (dirty_files != Some(0) || unpushed_commits != Some(0)).then_some(WorkspaceGitWarning {
                path,
                dirty_files,
                unpushed_commits,
            })
        })
        .collect()
}

fn git_output(repo: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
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
