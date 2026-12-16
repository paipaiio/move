use std::fs;
use std::process::{Command, Output};

struct Fixture(std::path::PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("move-restore-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_move"));
        cmd.current_dir(&self.0);
        cmd
    }

    fn run(&self, commands: &[&str], args: &[&str]) -> (Output, String) {
        let mut body = r#"schema_version = "1.0"
generated_at = "2026-12-14T00:00:00Z"
[source]
os = "macos"
arch = "aarch64"
"#
        .to_owned();
        for (i, command) in commands.iter().enumerate() {
            let os = std::env::consts::OS;
            body.push_str(&format!(
                r#"
[[items]]
name = "test-{i}"
category = "system-package"
provider = "brew"
[items.target_overrides.{os}]
provider = "custom"
package = "{command}"
command = "{command}"
"#
            ));
        }
        self.restore(&body, args)
    }

    fn restore(&self, body: &str, args: &[&str]) -> (Output, String) {
        fs::write(self.0.join("test.toml"), body).unwrap();
        let out = self
            .command()
            .args([
                "restore",
                "test.toml",
                "--state",
                "state.json",
                "--no-skip-installed",
                "-y",
            ])
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout.clone()).unwrap();
        (out, text)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn dry_run_has_no_success_count_or_checkpoint() {
    let fixture = Fixture::new("dry");
    let (out, text) = fixture.run(&["exit 7"], &["--dry-run"]);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("计划安装: 1") && !text.contains("成功安装"),
        "{text}"
    );
    assert!(!fixture.0.join("state.json").exists());
    assert!(!text.contains("exit 7"));
}

#[test]
fn failure_returns_nonzero_after_finishing_and_resume_checks_command() {
    let fixture = Fixture::new("partial");
    let (out, text) = fixture.run(&["exit 7", "exit 0"], &[]);
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("成功安装: 1") && text.contains("安装失败: 1"),
        "{text}"
    );
    let (out, text) = fixture.run(&["exit 0", "exit 0"], &["--resume"]);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("断点续传跳过: 1") && text.contains("成功安装: 1"),
        "{text}"
    );
    let (out, text) = fixture.run(&["exit 0", "exit 7"], &["--resume", "-v"]);
    assert!(!out.status.success(), "{text}");
    assert!(!text.contains("exit 7"));
    assert!(
        text.contains("断点续传跳过: 1") && text.contains("安装失败: 1"),
        "{text}"
    );
}

#[test]
fn unresolved_only_is_incomplete_but_can_be_previewed() {
    let fixture = Fixture::new("review");
    let body = r#"schema_version = "1.0"
generated_at = "2026-12-14T00:00:00Z"
[source]
os = "windows"
arch = "x86_64"
[[items]]
name = "move-unknown-test-package"
provider = "unmapped"
category = "system-package"
"#;
    let (out, text) = fixture.restore(body, &[]);
    assert!(
        !out.status.success() && text.contains("待手动映射 1 项"),
        "{text}"
    );
    let (out, text) = fixture.restore(body, &["--dry-run"]);
    assert!(
        out.status.success() && text.contains("计划安装: 0"),
        "{text}"
    );
    assert!(!fixture.0.join("state.json").exists());
}

#[test]
fn redirected_preview_and_custom_output_do_not_reveal_credentials() {
    let fixture = Fixture::new("private");
    let command = if cfg!(windows) {
        "echo test-private-stdout; [Console]::Error.WriteLine('test-private-stderr'); exit 7"
    } else {
        "echo test-private-stdout; echo test-private-stderr >&2; exit 7"
    };
    let safe = |out: &Output| {
        for stream in [&out.stdout, &out.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains("test-private"));
        }
    };
    for args in [&["--dry-run"][..], &[], &["-v"]] {
        let (out, text) = fixture.run(&[command], args);
        safe(&out);
        if args.contains(&"--dry-run") {
            assert!(out.status.success());
        } else {
            assert!(!out.status.success() && text.contains("退出码 7"), "{text}");
            let checkpoint = fs::read_to_string(fixture.0.join("state.json")).unwrap();
            assert!(!checkpoint.contains("test-private"));
        }
    }
    let target = if cfg!(windows) { "macos" } else { "windows" };
    let path = fixture.0.join("test.toml");
    let manifest = fs::read_to_string(&path).unwrap().replace(
        &format!("items.target_overrides.{}", std::env::consts::OS),
        &format!("items.target_overrides.{target}"),
    );
    fs::write(&path, manifest).unwrap();
    let plan = fixture
        .command()
        .args(["plan", "test.toml", "--target-os", target])
        .output()
        .unwrap();
    safe(&plan);
    assert!(plan.status.success());
    assert!(String::from_utf8_lossy(&plan.stdout).contains("test-0"));
}

#[test]
fn corrupt_progress_is_preserved_and_resume_runs_nothing() {
    let fixture = Fixture::new("corrupt");
    let path = fixture.0.join("state.json");
    let partial = br#"{"manifest_path":"test.toml","#;
    fs::write(&path, partial).unwrap();
    let (out, _) = fixture.run(&["echo ran > should-not-exist"], &["--resume"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("无法读取恢复进度"));
    assert_eq!(fs::read(&path).unwrap(), partial);
    assert!(!fixture.0.join("should-not-exist").exists());
}

#[test]
fn checkpoint_cannot_replace_the_input_manifest() {
    let fixture = Fixture::new("same-file");
    let _ = fixture.run(&["echo ran > should-not-exist"], &["--dry-run"]);
    let manifest = fixture.0.join("test.toml");
    let before = fs::read(&manifest).unwrap();
    let out = fixture
        .command()
        .args([
            "restore",
            "test.toml",
            "-y",
            "--no-skip-installed",
            "--state",
            "./test.toml",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(fs::read(manifest).unwrap(), before);
    assert!(!fixture.0.join("should-not-exist").exists());
}

fn piped_restore(fixture: &Fixture, args: &[&str], data: &[u8]) -> Output {
    use std::io::Write;

    let (input, mut writer) = std::io::pipe().unwrap();
    writer.write_all(data).unwrap();
    drop(writer);
    restore_with_input(fixture, args, input)
}

fn restore_with_input(
    fixture: &Fixture,
    args: &[&str],
    input: impl Into<std::process::Stdio>,
) -> Output {
    fixture
        .command()
        .env("CI", "true")
        .args([
            "restore",
            "test.toml",
            "--no-skip-installed",
            "--state",
            "state.json",
        ])
        .args(args)
        .stdin(input)
        .output()
        .unwrap()
}

#[test]
fn redirected_configuration_must_have_a_single_destination() {
    let fixture = Fixture::new("shared-input");
    let source = fixture.0.join("backup.conf");
    let first = fixture.0.join("first.conf");
    let second = fixture.0.join("second.conf");
    let input = b"port=7301\n";
    fs::write(&source, input).unwrap();
    fs::write(&first, "first").unwrap();
    fs::write(&second, "second").unwrap();
    fixture.run(&["cat > first.conf", "cat > second.conf"], &["--dry-run"]);
    for out in [
        piped_restore(&fixture, &["-y"], input),
        restore_with_input(
            &fixture,
            &["-y", "--resume"],
            fs::File::open(&source).unwrap(),
        ),
    ] {
        assert_eq!(fs::read(&first).unwrap(), b"first");
        assert_eq!(fs::read(&second).unwrap(), b"second");
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("单独"));
        assert!(!fixture.0.join("state.json").exists());
    }
    #[cfg(unix)]
    {
        fixture.run(&["cat > first.conf"], &["--dry-run"]);
        let out = restore_with_input(&fixture, &["-y"], fs::File::open(&source).unwrap());
        assert!(out.status.success());
        assert_eq!(fs::read(&first).unwrap(), input);
        assert_eq!(fs::read(source).unwrap(), input);
    }
}

#[test]
fn piped_configuration_cannot_confirm_its_own_install() {
    let fixture = Fixture::new("piped-confirm");
    let path = fixture.0.join("app.conf");
    fs::write(&path, "old settings").unwrap();
    fixture.run(&["cat > app.conf"], &["--dry-run"]);
    for args in [&[][..], &["--resume"]] {
        let out = piped_restore(&fixture, args, b"y\nport=7301\n");
        assert_eq!(fs::read(&path).unwrap(), b"old settings");
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("-y"));
        assert!(!fixture.0.join("state.json").exists());
    }
}

#[cfg(unix)]
#[test]
fn verbose_redirects_keep_the_pipe_input_but_not_the_command_output() {
    let fixture = Fixture::new("piped-input");
    let path = fixture.0.join("app.conf");
    fs::write(&path, "old settings").unwrap();
    let command = "cat > app.conf; echo private-output; echo private-error >&2";
    let (out, _) = fixture.run(&[command], &["--dry-run"]);
    assert!(out.status.success());
    let input = b"port=7301\nmode=local\n";
    let output = piped_restore(&fixture, &["-y", "-v"], input);
    assert!(output.status.success());
    assert_eq!(fs::read(path).unwrap(), input);
    for stream in [
        output.stdout,
        output.stderr,
        fs::read(fixture.0.join("state.json")).unwrap(),
    ] {
        assert!(!String::from_utf8_lossy(&stream).contains("private-"));
    }
}

#[cfg(unix)]
#[test]
fn preview_and_cancellation_never_activate_a_rust_toolchain() {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let fixture = Fixture::new("rust-probe");
    let dir = &fixture.0;
    let bin = dir.join("bin");
    fs::create_dir(&bin).unwrap();
    {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(bin.join("rustup"))
            .unwrap()
            .write_all(b"#!/bin/sh\necho \"$0 $*\" >> unexpected-rust-call\nexit 1\n")
            .unwrap();
    }
    fs::hard_link(bin.join("rustup"), bin.join("cargo")).unwrap();
    fs::write(
        dir.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = '1.81.0'\n",
    )
    .unwrap();
    fs::write(
        dir.join("test.toml"),
        r#"schema_version = "1.0"
generated_at = "2026-12-14T00:00:00Z"
[source]
os = "macos"
arch = "aarch64"
[[items]]
name = "sample-rust-cli"
provider = "cargo"
category = "lang-tool"
"#,
    )
    .unwrap();
    for args in [
        &["restore", "test.toml", "--dry-run", "--no-skip-installed"][..],
        &["restore", "test.toml", "--dry-run"],
        &["plan", "test.toml"],
        &["restore", "test.toml"],
    ] {
        let out = fixture
            .command()
            .env("HOME", dir)
            .env("PATH", &bin)
            .env("CARGO_HOME", dir.join("cargo-home"))
            .env("RUSTUP_HOME", dir.join("rust-home"))
            .env_remove("CARGO_INSTALL_ROOT")
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        assert!(
            !dir.join("unexpected-rust-call").exists(),
            "{args:?} must not start cargo or rustup"
        );
        assert!(!dir.join("rust-home").exists());
        assert!(!dir.join(".move/state.json").exists());
    }
}

#[test]
fn cargo_scan_reads_package_versions_from_the_selected_install_root() {
    let fixture = Fixture::new("cargo-root");
    let dir = &fixture.0;
    let project = dir.join("project");
    let home = dir.join("cargo-home");
    for (name, root) in [
        ("default", home.clone()),
        ("configured", dir.join("tools")),
        ("cwd", project.join("tools")),
    ] {
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(".crates.toml"),
            format!("[v1]\n\"{name} 2.3.4 (registry+https://example.invalid)\" = [\"a\", \"b\"]\n"),
        )
        .unwrap();
    }
    let absolute = dir.join("tools");
    let absolute = absolute.to_str().unwrap();
    for (cwd, config, env, name) in [
        (&project, "", None, "default"),
        (&project, "./tools", None, "configured"),
        (&project, "tools/", None, "configured"),
        (&project, "tools", None, "cwd"),
        (&project, absolute, None, "configured"),
        (&project, "./tools", Some("./tools"), "cwd"),
        (&project, "tools", Some(absolute), "configured"),
        (&home, "./tools", None, "configured"),
    ] {
        if !config.is_empty() {
            fs::write(
                home.join("config.toml"),
                format!("[install]\nroot = '{config}'\n"),
            )
            .unwrap();
        }
        let cargo_home = if cwd == &home {
            "."
        } else {
            home.to_str().unwrap()
        };
        let mut command = fixture.command();
        command
            .current_dir(cwd)
            .env("CARGO_HOME", cargo_home)
            .env_remove("CARGO_INSTALL_ROOT")
            .args(["scan", "--only", "cargo", "-o", "out.toml"]);
        if let Some(root) = env {
            command.env("CARGO_INSTALL_ROOT", root);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let manifest = move_core::manifest::MoveManifest::load_toml(&cwd.join("out.toml")).unwrap();
        assert_eq!(manifest.items.len(), 1);
        assert_eq!(manifest.items[0].name, name);
        assert_eq!(manifest.items[0].version.as_deref(), Some("2.3.4"));
    }
}

#[test]
fn review_refuses_to_draw_into_a_log() {
    let fixture = Fixture::new("review-log");
    fixture.run(&["echo private-command"], &["--dry-run"]);
    let out = fixture
        .command()
        .args(["review", "test.toml"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("交互式终端"));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("private-command"));
    assert!(!out.stdout.contains(&0x1b));
}

#[test]
fn interrupted_install_is_not_repeated_on_resume() {
    let fixture = Fixture::new("interrupted");
    let args = ["echo once >> calls"];
    let (out, _) = fixture.run(&args, &[]);
    assert!(out.status.success());
    let calls = fixture.0.join("calls");
    let first = fs::read(&calls).unwrap();
    assert!(!first.is_empty());
    let path = fixture.0.join("state.json");
    let progress = fs::read_to_string(&path)
        .unwrap()
        .replace("\"succeeded\"", "\"running\"");
    fs::write(&path, &progress).unwrap();
    fs::create_dir(fixture.0.join("sub")).unwrap();
    for input in ["test.toml", "./test.toml", "sub/../test.toml"] {
        let out = fixture
            .command()
            .args([
                "restore",
                input,
                "-y",
                "--resume",
                "--state",
                "state.json",
                "--no-skip-installed",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("上次执行"));
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), progress);
    assert_eq!(fs::read(calls).unwrap(), first);
}

#[cfg(unix)]
#[test]
fn private_conda_channels_stay_out_of_previews_and_failed_install_logs() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new("conda-channel");
    let bin = fixture.0.join("conda");
    fs::write(
        &bin,
        r#"#!/bin/sh
case "$1" in
    info) echo '{"envs":[]}' ;;
    create) echo "$@" >&2; exit 7 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        fixture.0.join("test.toml"),
        r#"schema_version = "1.0"
generated_at = "2026-12-14T00:00:00Z"
[source]
os = "macos"
arch = "aarch64"
[[conda_envs]]
name = "ml"
channels = ["https://example.invalid/test-private"]
"#,
    )
    .unwrap();
    for args in [
        &["plan", "test.toml"][..],
        &["restore", "test.toml", "--dry-run"],
        &["restore", "test.toml", "-y", "-v", "--state", "state.json"],
    ] {
        let out = fixture
            .command()
            .env("PATH", &fixture.0)
            .args(args)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            log.contains("内容已隐藏") && !log.contains("test-private"),
            "{log}"
        );
        if args.contains(&"-v") {
            assert!(!out.status.success() && log.contains("退出码 7"), "{log}");
        } else {
            assert!(out.status.success(), "{log}");
        }
    }
}

#[test]
fn installed_custom_mapping_respects_the_same_skip_option_as_other_packages() {
    let fixture = Fixture::new("installed-override");
    fs::write(
        fixture.0.join(".crates.toml"),
        "[v1]\n'git 2.0.0 (registry+https://example.invalid)' = ['git']\n",
    )
    .unwrap();
    let path = fixture.0.join("test.toml");
    fixture.run(&["echo custom >> calls"], &["--dry-run"]);
    let manifest = fs::read_to_string(&path)
        .unwrap()
        .replace("name = \"test-0\"", "name = 'git'\ncanonical_id = 'git'");
    for (force, contents) in [
        (false, manifest.clone()),
        (false, manifest.replace("canonical_id = 'git'", "")),
        (true, manifest),
    ] {
        fs::write(&path, contents).unwrap();
        let mut command = fixture.command();
        command.env("CARGO_INSTALL_ROOT", &fixture.0).args([
            "restore",
            "test.toml",
            "-y",
            "--state",
            "state.json",
        ]);
        if force {
            command.arg("--no-skip-installed");
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(fixture.0.join("calls").exists(), force, "{out:?}");
    }
}
