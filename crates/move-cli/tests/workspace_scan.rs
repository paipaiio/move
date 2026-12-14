use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "move-workspace-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create fixture: {e}"),
            }
        }
    }

    fn repo(&self) -> PathBuf {
        let repo = self.0.join("private-workspace-repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "private-local-branch"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Move Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-qm",
                "Initial",
                "--allow-empty",
            ],
        );
        repo
    }

    fn scan(&self) -> (String, String) {
        let manifest = self.0.join("manifest.toml");
        let out = Command::new(env!("CARGO_BIN_EXE_move"))
            .args(["scan", "--only", "unused-test-provider", "--workspace"])
            .arg(&self.0)
            .arg("-o")
            .arg(&manifest)
            .output()
            .unwrap();
        check(&out);
        (
            String::from_utf8(out.stdout).unwrap(),
            fs::read_to_string(manifest).unwrap(),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(repo: &Path, args: &[&str]) {
    check(
        &Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap(),
    );
}

fn check(out: &Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn workspace_git_metadata_stays_out_of_export() {
    let fixture = Fixture::new();
    let repo = fixture.repo();
    let origin = "https://synthetic-placeholder@example.invalid/private.git";
    git(&repo, &["remote", "add", "origin", origin]);
    fs::write(repo.join("dirty.txt"), "local work").unwrap();

    let (local, manifest) = fixture.scan();
    assert!(local.contains("private-workspace-repo"));
    assert!(!local.contains(origin));
    for value in [
        "git_warnings",
        "private-workspace-repo",
        "private-local-branch",
        origin,
    ] {
        assert!(
            !manifest.contains(value),
            "unexpected Git metadata: {value}"
        );
    }
}

#[test]
fn clean_branch_without_upstream_still_warns() {
    let fixture = Fixture::new();
    fixture.repo();

    let (local, _) = fixture.scan();
    assert!(local.contains("private-workspace-repo"));
    assert!(local.contains("未提交文件: 0"));
    assert!(local.contains("未推送提交: 无法确认（未设置上游）"));
}

#[test]
fn branch_with_upstream_reports_unpushed_count() {
    let fixture = Fixture::new();
    let repo = fixture.repo();
    let clone = fixture.0.join("tracking-clone");
    git(
        &fixture.0,
        &[
            "clone",
            "-q",
            repo.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );

    let (local, _) = fixture.scan();
    assert!(
        !local.contains("tracking-clone"),
        "in-sync clone should not warn"
    );

    git(
        &clone,
        &[
            "-c",
            "user.name=Move Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "Local only",
            "--allow-empty",
        ],
    );
    let (local, _) = fixture.scan();
    let line = local
        .lines()
        .find(|line| line.contains("tracking-clone"))
        .expect("ahead clone should warn");
    assert!(line.contains("未推送提交: 1"), "{line}");
}
