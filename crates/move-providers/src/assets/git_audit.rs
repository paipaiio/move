use std::path::Path;
use std::process::Command;

#[derive(Debug)]
pub struct WorkspaceGitWarning {
    pub path: std::path::PathBuf,
    pub dirty_files: Option<usize>,
    pub unpushed: UnpushedStatus,
}

/// How many local commits the current branch has that its upstream does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnpushedStatus {
    Count(usize),
    /// The current branch has no upstream configured, or HEAD is detached.
    NoUpstream,
    /// Git failed, or the configured upstream no longer exists.
    Unknown,
}

/// Reports workspace risks locally. A failed Git check is unknown, not zero.
pub fn audit_workspace_git_repos(workspace_dir: &Path) -> Vec<WorkspaceGitWarning> {
    let mut repo_dirs = Vec::new();
    collect_git_repos(workspace_dir, 0, 2, &mut repo_dirs);

    repo_dirs
        .into_iter()
        .filter_map(|path| {
            let (dirty_files, unpushed) =
                match git_output(&path, &["status", "--porcelain=v2", "--branch"]) {
                    Some(out) => {
                        let status = parse_status_v2(&out);
                        (Some(status.0), status.1)
                    }
                    None => (None, UnpushedStatus::Unknown),
                };

            (dirty_files != Some(0) || unpushed != UnpushedStatus::Count(0)).then_some(
                WorkspaceGitWarning {
                    path,
                    dirty_files,
                    unpushed,
                },
            )
        })
        .collect()
}

/// Parses `git status --porcelain=v2 --branch` into (dirty entries, unpushed status).
fn parse_status_v2(out: &str) -> (usize, UnpushedStatus) {
    let mut dirty = 0;
    let mut detached = false;
    let mut has_upstream = false;
    let mut ahead = None;

    for line in out.lines() {
        if let Some(header) = line.strip_prefix("# ") {
            if header == "branch.head (detached)" {
                detached = true;
            } else if header.starts_with("branch.upstream ") {
                has_upstream = true;
            } else if let Some(ab) = header.strip_prefix("branch.ab +") {
                ahead = ab.split_whitespace().next().and_then(|n| n.parse().ok());
            }
        } else if !line.trim().is_empty() {
            dirty += 1;
        }
    }

    let unpushed = match (detached || !has_upstream, ahead) {
        (true, _) => UnpushedStatus::NoUpstream,
        (false, Some(n)) => UnpushedStatus::Count(n),
        (false, None) => UnpushedStatus::Unknown,
    };
    (dirty, unpushed)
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

#[cfg(test)]
mod tests {
    use super::{parse_status_v2, UnpushedStatus};

    #[test]
    fn status_without_upstream_is_reported_as_no_upstream() {
        let out = "# branch.oid abc\n# branch.head main\n? new.txt\n";
        assert_eq!(parse_status_v2(out), (1, UnpushedStatus::NoUpstream));
    }

    #[test]
    fn status_with_upstream_counts_ahead_commits() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n";
        assert_eq!(parse_status_v2(out), (0, UnpushedStatus::Count(2)));
    }

    #[test]
    fn status_with_missing_upstream_is_unknown() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/gone\n";
        assert_eq!(parse_status_v2(out), (0, UnpushedStatus::Unknown));
    }

    #[test]
    fn detached_head_is_reported_as_no_upstream() {
        let out = "# branch.oid abc\n# branch.head (detached)\n1 .M N... 100644 100644 100644 a b file.rs\n";
        assert_eq!(parse_status_v2(out), (1, UnpushedStatus::NoUpstream));
    }
}
