<div align="center">

# Move

[简体中文](README.md) · **English**

**Reinstall your development tools on macOS, Windows, or Linux.**

<p>
  <a href="https://github.com/paipaiio/move/actions/workflows/ci.yml"><img src="https://github.com/paipaiio/move/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/paipaiio/move/actions/workflows/release.yml"><img src="https://github.com/paipaiio/move/actions/workflows/release.yml/badge.svg" alt="Release" /></a>
  <a href="https://github.com/paipaiio/move/releases/latest"><img src="https://img.shields.io/github/v/release/paipaiio/move?color=00bcd4&label=release" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey" alt="Platforms" />
  <img src="https://img.shields.io/badge/rust-single%20binary-orange" alt="Single Binary" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
</p>

[Install](#installation) · [Quick start](#quick-start) · [Keyboard and mouse](#keyboard-and-mouse) · [Supported tools](#supported-tools) · [Commands](#commands) · [FAQ](#faq) · [Contribute](#contribute-package-mappings)

</div>

Scan your old computer, pick the tools you want to keep, and save the list as a text file. Copy it to your new machine. Move looks up the package names for the new system and shows you the install commands before you run them. You can start on moving day, even if you never wrote a setup script.

**Back up your code, keys, and configuration files separately.** Move reinstalls the tools on your list. It does not copy these files.

For example, the Homebrew package `fd` goes by `fd-find` on Ubuntu. You can also preview the Windows install plan from the same file.

| macOS · Homebrew | Ubuntu · APT | Windows · WinGet |
| --- | --- | --- |
| `fd` | `fd-find` | `sharkdp.fd` |
| `ripgrep` | `ripgrep` | `BurntSushi.ripgrep.MSVC` |

## Installation

Install Move on both computers. Use the command for each machine's operating system.

### macOS / Linux

```sh
curl -fsSL https://raw.githubusercontent.com/paipaiio/move/main/install.sh | sh
```

The installer uses `~/.local/bin` by default. If your shell cannot find `move`, follow the installer's instructions to add that directory to `PATH`. The x86_64 and ARM64 builds both run on Ubuntu 22.04. If an older version fails to start with a `GLIBC` error, run the command above again.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/paipaiio/move/main/install.ps1 | iex
```

The script adds the install directory to your user `PATH` and updates your PowerShell profile to remove the `move` alias for `Move-Item`. You can still use `Move-Item` and `mv`. In Command Prompt, you can use `move-env` or `move.exe`.

Both installers show the plan, ask for confirmation, and check the download against `SHA256SUMS.txt`. On macOS and Linux, the installer also runs the new binary before replacing your current version. For future upgrades, run `move update`.

<details>
<summary>Choose a version or location, download an archive, or build from source</summary>

Set environment variables before running the installer. Use `MOVE_INSTALL_DIR` for a custom directory, `MOVE_VERSION=v0.1.6` for a specific release, or `MOVE_YES=1` to skip confirmation.

You can also download an archive from [GitHub Releases](https://github.com/paipaiio/move/releases/latest). Choose the build for your system and processor, verify the checksum, and extract the archive into a new directory. On Windows, add the folder containing `move.exe` to `PATH` or use the full path to the executable.

| System | x86_64 (Intel / AMD) | ARM64 |
| --- | --- | --- |
| macOS | `x86_64-apple-darwin` | `aarch64-apple-darwin` |
| Linux | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` |
| Windows | `x86_64-pc-windows-msvc` | `aarch64-pc-windows-msvc` |

If you have Rust and Cargo, you can build and install from source.

```sh
cargo install --git https://github.com/paipaiio/move move-cli
```

</details>

## Quick start

Move currently displays prompts and menus in Chinese.

**On Windows, replace `move` at the start of each example with `move.exe`**, as in `move.exe doctor`. Manual and Cargo installs leave the built-in file move command or alias in place. If the binary is outside `PATH`, use its full path or run `.\move.exe` from its directory.

### 1. Pick tools on your old machine

Open a terminal where you want to save the manifest. Check which tools Move can detect, then open the interactive list.

**`move scan -o` overwrites a file with the same name.** If `move-manifest.toml` exists, choose a new filename or back it up first. To keep your selections and mappings, edit the existing manifest with `move review move-manifest.toml`.

```sh
move doctor
move scan --tui -o move-manifest.toml
```

Use the up and down arrows in the item list, `Space` to toggle an item, and `s` to save.

### 2. Copy the manifest to your new machine

[Install Move](#installation) on the new machine and copy `move-manifest.toml` into a new directory. Check for custom commands and private package sources before sharing a manifest.

Open a terminal in the directory containing the manifest. Run the following command to check package names, install commands, and missing prerequisites on the new machine.

```sh
move plan move-manifest.toml
```

If any items need a mapping (待手动映射), run `move resolve move-manifest.toml` to choose a package, then check the plan again.

### 3. Preview and restore

An optional dry run shows which items Move would install or skip on this computer. It leaves installed software and restore progress untouched.

```sh
move restore move-manifest.toml --dry-run
```

Once you trust the manifest and have checked the commands, run the following and enter `y` to confirm.

```sh
move restore move-manifest.toml
```

If a package fails to install, Move continues with the other items. Fix the issue and run `move restore move-manifest.toml --resume` to skip successful steps whose install commands are unchanged.

Move asks Homebrew to download up to eight adjacent formulae or apps at once. Homebrew installs each item separately. Move saves progress after each install, even if other downloads failed. The speedup depends on your connection and what is already cached.

### Leave a restore running overnight

Review the manifest, run the command below and confirm once. Keep your computer awake and online. For automation, add `-y` to skip Move’s initial confirmation.

```sh
move restore move-manifest.toml --unattended
```

Move disables Homebrew administrator requests and runs `sudo` without waiting for a password. It lists items that need approval and custom commands separately from download failures. Move does not store passwords. Third-party installers can still open their own dialogs.

**To approve installations**, review the report and deselect any custom commands with `move review move-manifest.toml`. Resume without `--unattended` so you can approve the remaining items.

```sh
move restore move-manifest.toml --resume
```

**To run a deferred custom command**, select just that command and check what it does. If it reads configuration from standard input, verify your backup first and supply it again. Replace `backup.conf` with your actual backup.

```sh
move restore move-manifest.toml --resume -y < backup.conf
```

A plain resume leaves deferred custom commands untouched. For a command that needs no input, restore it separately without `--resume`. Use a separate `--state` file to keep your earlier progress.

### Preview another operating system

You can plan a move before the new computer arrives. Use `move plan` to preview other systems. The `move restore` command always runs on the current computer.

```sh
move plan move-manifest.toml --target-os windows
move plan move-manifest.toml --target-os linux --linux-distro ubuntu
move plan move-manifest.toml --target-os linux --linux-distro debian --modern
```

When previewing Ubuntu from macOS or Windows, Move assumes an Ubuntu 24.04 desktop with APT and Snap. On Linux, switching the preview distribution still checks tools installed on the current machine. Run `move plan move-manifest.toml` again on the destination, including Ubuntu 22.04, to check the tools and repositories actually available there.

<details>
<summary>Try a sample manifest without scanning your computer</summary>

Save the following as `move-manifest.toml` in a new directory and run the first two preview commands above. You'll see the Windows and Ubuntu package names for `fd` and `ripgrep` from the opening table. Neither command installs the packages.

```toml
schema_version = "1.0"
generated_at = "2026-12-16T00:00:00Z"

[source]
os = "macos"
arch = "aarch64"

[[items]]
name = "fd"
provider = "brew"
category = "system-package"

[[items]]
name = "ripgrep"
provider = "brew"
category = "system-package"
```

</details>

### Limit a scan or check Git repositories

**`-o` overwrites an existing file.** Choose a new filename or back up your manifest first. The first command writes `tools.toml` as soon as the scan finishes. The second writes `projects.toml` when you press `s`. A fresh scan discards selections and manual mappings saved only in that file.

```sh
move scan --only brew,pip-top,npm-global,vscode -o tools.toml
move scan --tui --workspace ~/Projects -o projects.toml
```

Run `move doctor` to see the available scan sources. The `--workspace` option flags repositories with uncommitted changes or unpushed commits. Without an upstream branch, or if a Git check fails, Move may be unable to tell what has been pushed. These warnings appear only in the terminal. Verify the remote or back up local branches separately.

## Keyboard and mouse

Open an existing manifest in an interactive terminal with `move review move-manifest.toml`. Categories are on the left, tools in the middle, and package names for each operating system on the right. In narrow terminals, the details move to the bottom.

<details>
<summary>See the sample manifest in the terminal (Chinese interface)</summary>

```text
┌ 跨平台开发环境迁移清单审查 ──────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ Move   macos (aarch64) ->  windows [t/点击切换]    已选: 2/2   |   映射已全部就绪 ✓                                              │
└──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
┌ 资产分类 ──────────────┐┌ ● 全部项目（2 项）───────────────────────────────────────────┐┌ 选中项详情 & 三平台映射 ───────────────┐
│▸ 全部项目 (2/2)        ││选   名称 / 版本               来源         目标 (windows)    ││软件: fd                                │
│  系统软件 / CLI (2/2)  ││[✓]  fd                        brew         winget:sharkdp.fd ││版本: 未指定                            │
│  语言运行时 (0/0)      ││[✓]  ripgrep                   brew         winget:BurntSushi.││来源: brew  (系统软件 / CLI)            │
│  Python 包与工具 (0/0) ││                                                              ││状态: ✓ 已勾选迁移                      │
│  Conda 环境 (0/0)      ││                                                              ││                                        │
│  Node.js 全局包 (0/0)  ││                                                              ││【三平台映射一览】                      │
│  其他语言工具 (Rust/Go)││                                                              ││  macos   brew:fd                       │
│  IDE 插件 (0/0)        ││                                                              ││▸ windows winget:sharkdp.fd             │
│                        ││                                                              ││  linux   apt:fd-find                   │
│                        ││                                                              ││                                        │
│                        ││                                                              ││【windows 执行命令】                    │
│                        ││                                                              ││winget install --id sharkdp.fd --exact  │
└────────────────────────┘└──────────────────────────────────────────────────────────────┘└────────────────────────────────────────┘
 状态  就绪：↑↓ 移动，←→/Tab/右键 切区，/ 搜索，t 切平台，? 查看完整帮助
 ↑↓ 移动  ←→/右键 切区  空格 勾选  / 搜索  t/点顶栏 切平台  e 映射  f 待映射  m 现代链  s 保存  ? 帮助  q 退出
```

</details>

| Action | Keys or mouse |
| --- | --- |
| Move up or down | `↑` / `↓`, `j` / `k`, or the scroll wheel |
| Switch between categories and items | `←` / `→`, `h` / `l`, `Tab`, or right-click |
| Toggle a selection | In the list, press `Space`, click a checkbox, or click the current row again. In the category pane, `Space` toggles all visible items in the category |
| Select or clear all visible items | `a` / `n` |
| Search by package, environment, or source | `/` to start, `Enter` to apply, `Esc` to clear |
| Change the target OS or Linux distribution | `t` or click the OS label at the top, then `d` to cycle through Linux distributions |
| Show only items that need a mapping | `f` |
| Edit a package mapping | `e` or, for an unmapped item, `Enter` |
| Prefer uv and fnm | `m` |
| Open help | `?` |
| Save or quit | `s` to save and exit, `q` to quit. Move prompts if you have unsaved changes |

**Package mappings.** In the dialog, `Ctrl+S` searches local package managers only when the target OS matches the current OS. For another system, enter a package name or run `move resolve move-manifest.toml` on the destination. Press `Ctrl+X` to skip the item.

By default, pressing `Enter` immediately saves regular package mappings to your personal registry, even if you later discard manifest edits. To keep a mapping in this manifest only, press `Ctrl+G` to turn off this setting before confirming. Run `move doctor` to find your personal registry.

**Conda environments.** Open the Conda category (Conda 环境) to select individual environments. To clear all software and environments, return to All items (全部项目), clear any search and filters, press `n`, then press `s` to save.

## Supported tools

| Category | Sources | What goes into the manifest |
| --- | --- | --- |
| System software | Homebrew, WinGet, Scoop, APT, DNF, Pacman | Packages and apps. Move reads Homebrew receipts and asks managers such as APT which packages were installed manually |
| Python | pip, uv tool, uv python, pipx, pyenv | Runtimes, command-line tools, and top-level packages inferred from dependency metadata |
| Conda | Conda, Mamba, Micromamba | Environment dependencies and channels exported with `--from-history` |
| Node.js | fnm, nvm, Volta, npm, pnpm, Yarn, Bun | Node.js versions and globally installed tools |
| Other language tools | mise, Cargo, Go | mise runtimes, Cargo installation records, and Go module paths when available |
| Editor extensions | VS Code, Cursor, Windsurf | Extensions reported by each editor's command-line tool |

### How Move chooses packages

- **Filtering dependencies.** Move reads Python package `METADATA` and `INSTALLER` files to infer which packages you requested. Check the results before saving, as dependency information may not reflect your installation history. For Homebrew, Move prefers the explicit install flag in `INSTALL_RECEIPT.json`.
- **Matching package names.** Use `target_overrides` in the manifest to choose a package for a particular OS. Move considers the original package manager, your personal mappings, and the [built-in registry](https://github.com/paipaiio/move/blob/main/registry/packages.toml). Use `move resolve` on the new machine to find candidates for unmatched items.
- **Checking versions.** Move installs and checks the specified versions of top-level pip packages, Node.js global packages, and mise runtimes. Other packages may use the version available from the destination repository. For example, Move reads Go module paths with `go version -m` and restores tools using `go install <module>@latest`.
- **Finding Cargo tools.** Move reads `.crates.toml` directly. It checks `CARGO_INSTALL_ROOT` first, then `install.root` in the main Cargo configuration. If a separate file sets the directory through `include`, set `CARGO_INSTALL_ROOT` to the absolute install path before scanning.
- **Installing prerequisites.** Move schedules tools such as fnm, uv, Conda, or VS Code before the steps that need them when it can install them automatically. If a package manager such as Homebrew or Scoop needs manual installation, the plan flags affected items.

<details>
<summary>Ubuntu packages and repositories</summary>

- Move checks the configured repositories for rustup, git-delta, and .NET. The default .NET package is `dotnet-sdk-10.0`. If uv is missing, Move tries to install pipx through APT, then uv through pipx.
- Scans and previews read local Rust toolchain and Cargo records. During a restore, Move prefers rustup for the stable toolchain. If rustup is unavailable, Move can install Cargo from the system repositories.
- Move can install npm separately. It respects your configured global directory and switches to `~/.local` only when the system default is not writable.
- If you need VS Code extensions and Snap is unavailable, install VS Code first and check that `code` runs in a terminal. Without Homebrew, see the installation guides for [nvm](https://github.com/nvm-sh/nvm#installing-and-updating) and [Ollama](https://docs.ollama.com/linux) if you use them.

</details>

## Commands

The default manifest is `~/.move/move-manifest.toml`. A fresh scan overwrites its output file, including the default manifest if you use that path. You can pass a file or the directory containing it. To write to a directory with `-o`, use an existing directory or end the path with `/`.

| Command | Purpose |
| --- | --- |
| `move doctor` | Check your environment, available scan sources, manifest path, and personal registry location |
| `move scan [-o PATH] [--tui] [--only a,b] [--workspace DIR]` | Scan and save a manifest, optionally limiting sources or checking Git repositories |
| `move review [PATH]` | Edit selections and package mappings in an existing manifest |
| `move plan [PATH] [--target-os OS] [--linux-distro DISTRO] [--modern]` | Preview prerequisites, install commands, and unresolved items for a target system |
| `move resolve [PATH] [--target-os OS]` | Resolve missing mappings one at a time. Search local candidates when targeting the current OS |
| `move restore [PATH] [-y] [-v] [--dry-run] [--resume] [--unattended] [--modern] [--state FILE] [--no-skip-installed]` | Restore locally. Use `--unattended` to defer password prompts and custom commands, `-v` for details, `-y` to skip confirmation, or `--no-skip-installed` to disable the installed package check |
| `move map <PKG> [--set provider:package]` | Look up or save a personal mapping. Try `move map fd` for the opening example |
| `move update [--check] [--version TAG] [-y]` | Check for updates or install a release. Move verifies the download before replacement |

`--target-os` accepts `macos`, `windows`, or `linux`. `--linux-distro` accepts `ubuntu`, `debian`, `fedora`, or `arch`. Use `--modern` to prefer uv and fnm. For example, Move can install pipx tools with uv tool. To apply that plan, pass `--modern` to `restore` as well.

## FAQ

<details>
<summary>Does a manifest contain my project files, passwords, or private keys?</summary>

Move does not bundle your source code, `node_modules`, `venv`, password files, or private keys. The plain-text manifest can contain custom commands, private package source URLs, and deselected entries. Deselecting an item only affects the restore. Read the file and remove sensitive information before sharing it publicly.

</details>

<details>
<summary>Why does typing move on Windows try to move a file?</summary>

Command Prompt has a built-in `move` command. PowerShell may also use `move` as an alias for `Move-Item`. If you used the installer, run `move-env doctor`. If you extracted the archive manually, run `.\move.exe doctor` from the extracted directory.

</details>

<details>
<summary>What if a restore stops or a package fails to install?</summary>

By default, Move skips tools that are already installed. Before creating a Conda environment, it checks again for an existing environment with the same name. A restore exits with a nonzero status if any installations failed, items were deferred, prerequisites were missing, or mappings remain unresolved. Skipping installed or incompatible items does not count as a failure.

Move saves progress in `~/.move/state.json` by default. After fixing the issue, run `move restore move-manifest.toml --resume`. Keep the same manifest path and options such as `--state` and `--modern`. Changing a command or requested version can cause Move to run the step again.

Move records each step before starting it. If that write fails, the step will not run. A damaged state file or a step with an unknown outcome blocks `--resume`. Trying again cannot resolve an unknown outcome. Check what actually finished. Select only unfinished items that are safe to retry, choose a new state file with `--state`, and restore those items without `--resume`.

</details>

<details>
<summary>How do I check custom commands or pass in a configuration file?</summary>

Move runs `custom` commands on your computer. Inspect them with `move plan move-manifest.toml` in an interactive terminal. When the `CI` environment variable is set or either standard output or standard error is redirected, Move hides custom commands and Conda install commands that specify channels. It also suppresses their output in verbose mode. Redirecting input alone does not hide commands.

**Select only the custom command that will read the configuration.** Check that the plan will run only that step. The input and destination must be different files. For example, if the command writes to `app.conf`, use a separate backup as input on macOS or Linux.

```sh
move restore move-manifest.toml -y < backup/app.conf
```

Pass only configuration data. Do not prepend a line containing `y`. When a custom command takes input from a pipe or file, Move stops before installation if you omit `-y` or multiple steps would share the input. If the step recorded a failure, select it on its own, add `--resume`, keep `-y`, and supply the backup again. If an interruption left the result unknown, follow the checks in the previous answer first.

</details>

## Contribute package mappings

Add package names you have verified to [registry/packages.toml](https://github.com/paipaiio/move/blob/main/registry/packages.toml). Extend an existing entry when possible. Here is the entry for `ripgrep`.

```toml
[[package]]
id = "ripgrep"
description = "Fast recursive line search (rg)"
brew = "ripgrep"
winget = "BurntSushi.ripgrep.MSVC"
scoop = "ripgrep"
apt = "ripgrep"
dnf = "ripgrep"
pacman = "ripgrep"
cargo = "ripgrep"
```

Run `cargo test --workspace` from the repository root before opening a pull request.

## Roadmap

- [v0.1.6](https://github.com/paipaiio/move/releases/tag/v0.1.6) downloads Homebrew packages in parallel and adds `--unattended` for overnight runs.
- [v0.1.5](https://github.com/paipaiio/move/releases/tag/v0.1.5) supports direct installation on Ubuntu 22.04. It fixes a confirmation prompt that consumed piped configuration data and a Cargo scan that missed tools when run from a different directory.
- [v0.1.4](https://github.com/paipaiio/move/releases/tag/v0.1.4) improved resume behavior, install summaries, Conda environment selection, and prerequisite installation on Ubuntu.
- [Earlier releases](https://github.com/paipaiio/move/releases) introduced cross-platform previews, interactive selection, dependency analysis, confirmation prompts, and self-updates.
- **Plans for v0.2** include migrating dotfiles, package mirror settings, and AI tool configurations, as well as optional credential encryption and local network transfers. These features have not shipped.

## License

Released under the [MIT License](LICENSE).
