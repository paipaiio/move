<div align="center">

# Move

**简体中文** · [English](README.en.md)

**换电脑时，按清单重装常用的开发工具。**

Reinstall your development tools on macOS, Windows, or Linux.

<p>
  <a href="https://github.com/paipaiio/move/actions/workflows/ci.yml"><img src="https://github.com/paipaiio/move/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/paipaiio/move/actions/workflows/release.yml"><img src="https://github.com/paipaiio/move/actions/workflows/release.yml/badge.svg" alt="Release" /></a>
  <a href="https://github.com/paipaiio/move/releases/latest"><img src="https://img.shields.io/github/v/release/paipaiio/move?color=00bcd4&label=release" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey" alt="Platforms" />
  <img src="https://img.shields.io/badge/rust-single%20binary-orange" alt="Single Binary" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
</p>

[安装](#一键安装) · [快速上手](#快速上手) · [交互指南](#交互指南) · [支持范围](#支持范围) · [命令速查](#命令速查) · [常见问题](#常见问题) · [贡献映射](#贡献映射)

</div>

在旧电脑上扫描已安装的工具，勾选还想用的，保存成一份文本清单。把清单带到新电脑，Move 会按目标系统匹配包名，让你先看安装命令，再决定是否执行。换机前不用维护安装脚本。

**请另外备份项目代码、密钥和配置文件。** Move 会按清单重新安装工具，不会复制这些文件。

比如从 Mac 换到 Ubuntu，Homebrew 里的 `fd` 在 APT 里叫 `fd-find`。同一份清单也能预览 Windows 上的安装计划。

| macOS · Homebrew | Ubuntu · APT | Windows · WinGet |
| --- | --- | --- |
| `fd` | `fd-find` | `sharkdp.fd` |
| `ripgrep` | `ripgrep` | `BurntSushi.ripgrep.MSVC` |

## 一键安装

在新旧两台电脑上都安装 Move，按各自的系统选择命令。

### macOS / Linux

```sh
curl -fsSL https://raw.githubusercontent.com/paipaiio/move/main/install.sh | sh
```

默认安装到 `~/.local/bin`。如果终端找不到 `move`，请按安装提示把该目录加入 `PATH`。Ubuntu 22.04 的 x86_64 和 ARM64 机器均可直接安装。旧版因缺少 `GLIBC` 无法启动时，重新运行上面的命令即可。

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/paipaiio/move/main/install.ps1 | iex
```

脚本会把安装目录加入用户 `PATH`，并在 PowerShell 配置中解除 `move` 与 `Move-Item` 的别名冲突。`Move-Item` 和 `mv` 仍可用。在 CMD 中可用 `move-env` 或 `move.exe`。

两个安装脚本都会先显示安装计划并请求确认，下载后根据 `SHA256SUMS.txt` 校验文件。macOS 和 Linux 还会在替换旧版前试运行新程序。以后运行 `move update` 即可更新。

<details>
<summary>指定版本或目录、手动下载、从源码安装</summary>

在运行脚本前设置环境变量。`MOVE_INSTALL_DIR` 指定安装目录，`MOVE_VERSION=v0.1.6` 指定版本，`MOVE_YES=1` 跳过安装确认。

也可以从 [GitHub Releases](https://github.com/paipaiio/move/releases/latest) 下载与你的系统和处理器匹配的压缩包，核对校验值后解压到新目录。Windows 手动解压时，请把 `move.exe` 所在目录加入 `PATH`，或使用可执行文件的完整路径。

| 系统 | x86_64（Intel / AMD） | ARM64 |
| --- | --- | --- |
| macOS | `x86_64-apple-darwin` | `aarch64-apple-darwin` |
| Linux | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` |
| Windows | `x86_64-pc-windows-msvc` | `aarch64-pc-windows-msvc` |

已安装 Rust 和 Cargo 时，可以从源码编译安装。

```sh
cargo install --git https://github.com/paipaiio/move move-cli
```

</details>

## 快速上手

**Windows 用户请用 `move.exe` 替换下文命令开头的 `move`**，例如 `move.exe doctor`。手动解压和源码安装不会处理系统的同名命令。若程序不在 `PATH` 中，请使用完整路径，在程序目录下也可以用 `.\move.exe`。

### 1. 在旧电脑上挑选工具

在准备存放清单的目录里打开终端。先检查本机环境，再打开工具列表。

**`move scan -o` 会覆盖同名清单。** 如果已有 `move-manifest.toml`，请换用新文件名或先备份。要保留原来的勾选和映射，请用 `move review move-manifest.toml` 编辑原清单。

```sh
move doctor
move scan --tui -o move-manifest.toml
```

在项目列表中用上下键选择工具，按空格勾选或取消，按 `s` 保存。

### 2. 把清单带到新电脑

在新电脑上[安装 Move](#一键安装)，把 `move-manifest.toml` 复制到一个新目录。分享清单前请检查自定义命令和私有软件源地址。

在清单所在目录打开终端，查看每个工具对应的包名、安装命令和缺少的依赖。

```sh
move plan move-manifest.toml
```

如果有「待手动映射」的项目，运行 `move resolve move-manifest.toml` 选择目标软件包，再检查一次计划。

### 3. 预演并恢复

可以先在新电脑上演练，查看哪些项目会安装、哪些会跳过。演练不会安装软件或写入恢复进度。

```sh
move restore move-manifest.toml --dry-run
```

确认清单来源可信、安装命令无误后，运行下面的命令，按提示输入 `y`。

```sh
move restore move-manifest.toml
```

某个包安装失败时，Move 会继续处理其余项目。解决问题后运行 `move restore move-manifest.toml --resume`，跳过上次成功且安装命令未变的项目。

相邻的 Homebrew 工具或桌面应用会分组并行下载，每组最多 8 项。安装和进度保存仍逐项进行。实际提速取决于网速和本机缓存。

### 睡前开始，第二天补装

核对清单后，运行下面的命令，按提示确认一次。请保持电脑唤醒并联网。自动运行时可以再加 `-y` 跳过开始确认。

```sh
move restore move-manifest.toml --unattended
```

无人值守时，Move 会禁止 Homebrew 请求管理员授权，调用 `sudo` 时也不会等待输入密码。需要授权的项目和自定义命令会留待补装，其他安装继续。结果里会把它们和下载失败的项目分开列出。Move 不保存密码，第三方安装程序仍可能自行弹窗。

**补装需要授权的软件时**，先核对报告。如果有自定义命令，请先用 `move review move-manifest.toml` 取消勾选，再运行下面的命令，按提示授权。

```sh
move restore move-manifest.toml --resume
```

**恢复自定义命令时**，单独勾选一条并核对内容。如果命令需要从标准输入读入配置，请先确认备份完整，再重新提供备份。把下面的 `backup.conf` 换成实际的备份文件。

```sh
move restore move-manifest.toml --resume -y < backup.conf
```

普通续传会继续跳过无人值守时留待处理的自定义命令。无需输入的命令请单独恢复，不加 `--resume`，并用 `--state` 指定另一个进度文件，保留之前的进度。

### 在换机前预览其他系统

还没拿到新电脑，也可以在旧电脑上试试。`move plan` 可以预览其他系统，`move restore` 只在当前系统上恢复。

```sh
move plan move-manifest.toml --target-os windows
move plan move-manifest.toml --target-os linux --linux-distro ubuntu
move plan move-manifest.toml --target-os linux --linux-distro debian --modern
```

从 macOS 或 Windows 预览 Ubuntu 时，Move 按装有 APT 和 Snap 的 Ubuntu 24.04 桌面版估算。在 Linux 上切换发行版时，Move 仍会检查本机已有的工具。在 Ubuntu 22.04 等实际目标机上，请重新运行 `move plan move-manifest.toml`，以本机工具和软件源为准。

<details>
<summary>不用扫描旧电脑也能试的示例清单</summary>

把下面的内容保存为新目录中的 `move-manifest.toml`，运行上面的前两条预览命令，就能看到首页表格里 `fd` 和 `ripgrep` 的包名变化。预览不会安装这两个工具。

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

### 只扫描部分工具或检查 Git 仓库

**`-o` 会覆盖同名文件。** 请使用新文件名或先备份已有清单。第一条命令扫描后直接写入 `tools.toml`，第二条在按 `s` 时写入 `projects.toml`。重新扫描不会保留旧清单的勾选和手动映射。

```sh
move scan --only brew,pip-top,npm-global,vscode -o tools.toml
move scan --tui --workspace ~/Projects -o projects.toml
```

用 `move doctor` 查看本机支持的扫描来源。`--workspace` 会在终端提示哪些仓库有未提交或未推送的改动。没有设置上游分支或检查失败时，未推送状态可能无法确认。提醒不会写入清单，换机前请单独核对远端或备份本地分支。

## 交互指南

在交互式终端运行 `move review move-manifest.toml` 打开已有清单。左边是分类，中间是工具列表，右边显示选中项在各系统上的包名。窗口较窄时，详情会移到底部。

<details>
<summary>查看示例清单的终端预览</summary>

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

| 操作 | 快捷键或鼠标 |
| --- | --- |
| 上下移动 | `↑` / `↓`、`j` / `k` 或滚轮 |
| 在分类和项目之间切换 | `←` / `→`、`h` / `l`、`Tab` 或右键 |
| 勾选或取消 | 在列表中按空格、点击复选框或再次点击当前行。在分类区按空格会批量切换当前分类中的可见项目 |
| 全选或取消当前视图中的项目 | `a` / `n` |
| 搜索包名、环境名或来源 | `/` 开始，`Enter` 确认，`Esc` 清空 |
| 切换预览系统或 Linux 发行版 | `t` 或点击顶部平台标签，`d` 切换发行版 |
| 只看待手动映射的项目 | `f` |
| 修改目标包名 | `e`，待映射项也可按 `Enter` |
| 优先使用 uv 和 fnm | `m` |
| 查看帮助 | `?` |
| 保存并退出，或放弃修改 | `s` 保存，`q` 退出。有未保存的修改时会再次确认 |

**手动映射。** 仅当预览系统与本机系统相同时，才能在弹窗里用 `Ctrl+S` 搜索候选包。跨系统时可直接输入包名，或在新电脑上运行 `move resolve move-manifest.toml`。按 `Ctrl+X` 跳过该项。

默认情况下，按 `Enter` 确认普通包名映射时就会写入个人映射库，退出清单时放弃修改也不会撤销。若只用于这份清单，请在确认前按 `Ctrl+G` 关闭记忆。用 `move doctor` 查看映射库位置。

**Conda 环境。** 在「Conda 环境」分类里逐个勾选。要取消所有软件和环境，回到「全部项目」，清空搜索和筛选后按 `n`，再按 `s` 保存。

## 支持范围

| 类别 | 扫描来源 | 清单会记录什么 |
| --- | --- | --- |
| 系统软件 | Homebrew、WinGet、Scoop、APT、DNF、Pacman | 软件包和应用。Homebrew 优先读取安装收据，APT 等会查询手动安装记录 |
| Python | pip、uv tool、uv python、pipx、pyenv | 运行时、命令行工具和按依赖关系推断的顶层包 |
| Conda | Conda、Mamba、Micromamba | 用 `--from-history` 导出的环境依赖和软件源 |
| Node.js | fnm、nvm、Volta、npm、pnpm、Yarn、Bun | Node.js 版本和全局安装的工具 |
| 其他语言工具 | mise、Cargo、Go | mise 运行时、Cargo 安装记录和可识别的 Go 模块路径 |
| 编辑器扩展 | VS Code、Cursor、Windsurf | 编辑器命令行列出的扩展 |

### 如何决定安装哪些包

- **减少重复依赖。** Move 读取 Python 包的 `METADATA` 和 `INSTALLER`，结合依赖关系和安装来源推断顶层包。结果可能与手动安装历史不同，请在保存时核对。Homebrew 优先读取 `INSTALL_RECEIPT.json` 中的主动安装标记。
- **匹配目标系统。** 你可以在清单中用 `target_overrides` 指定某个平台的包名。Move 会结合原安装来源、个人映射和[内置映射库](https://github.com/paipaiio/move/blob/main/registry/packages.toml)生成计划。没有匹配项时，可以在新电脑上用 `move resolve` 搜索候选包。
- **核对版本。** 清单为顶层 pip 包、Node.js 全局包或 mise 运行时指定版本时，Move 会按指定版本安装和检查。其他包可能安装软件源提供的版本。例如 Go 工具通过 `go version -m` 获取模块路径，恢复时使用 `go install <module>@latest`。
- **查找 Cargo 工具。** Move 直接读取 `.crates.toml`，优先使用 `CARGO_INSTALL_ROOT`，其次使用 Cargo 主配置里的 `install.root`。如果目录由 `include` 引入的其他配置文件指定，请在扫描前将 `CARGO_INSTALL_ROOT` 设为安装目录的绝对路径。
- **先安装依赖工具。** 如果某一步需要 fnm、uv、Conda 或 VS Code 等工具，Move 会将可自动安装的工具排在前面。缺少 Homebrew、Scoop 等需要手动安装的工具时，计划会标出受影响的项目。

<details>
<summary>Ubuntu 上的工具和软件源</summary>

- Move 会检查当前软件源是否提供 rustup、git-delta 和 .NET。安装 .NET 时默认查找 `dotnet-sdk-10.0`。缺少 uv 时，Move 会尝试先用 APT 安装 pipx，再通过 pipx 安装 uv。
- 扫描和预览只读取本地 Rust 工具链和 Cargo 安装记录。恢复时优先用可用的 rustup 安装稳定版工具链，缺少 rustup 时可从系统软件源安装 Cargo。
- npm 可以单独安装。Move 保留你指定的全局目录。只有系统默认目录不可写时，才改用 `~/.local`。
- 需要恢复 VS Code 扩展但没有 Snap 时，请先安装 VS Code 并确保终端能运行 `code`。没有 Homebrew 时，请按需参考 [nvm](https://github.com/nvm-sh/nvm#installing-and-updating) 和 [Ollama](https://docs.ollama.com/linux) 的安装说明。

</details>

## 命令速查

默认清单是 `~/.move/move-manifest.toml`。重新扫描会覆盖输出位置的同名文件，包括默认清单。也可以传入清单文件或它所在的目录。使用 `-o` 输出到目录时，请选择已有目录或在路径末尾加上 `/`。

| 命令 | 用途 |
| --- | --- |
| `move doctor` | 查看本机环境、扫描来源、清单和个人映射库的位置 |
| `move scan [-o PATH] [--tui] [--only a,b] [--workspace DIR]` | 扫描并保存清单，可选择扫描来源并检查 Git 仓库 |
| `move review [PATH]` | 打开已有清单，调整选择和包名映射 |
| `move plan [PATH] [--target-os OS] [--linux-distro DISTRO] [--modern]` | 预览目标系统的依赖、安装步骤和待处理项目 |
| `move resolve [PATH] [--target-os OS]` | 逐个处理缺失的映射，目标为本机系统时可搜索候选包 |
| `move restore [PATH] [-y] [-v] [--dry-run] [--resume] [--unattended] [--modern] [--state FILE] [--no-skip-installed]` | 在本机恢复。`--unattended` 将需授权的安装和自定义命令留待补装，`-v` 显示详情，`-y` 跳过确认，`--no-skip-installed` 关闭已安装检查 |
| `move map <PKG> [--set provider:package]` | 查询包名或写入个人映射。用 `move map fd` 试查首页的例子 |
| `move update [--check] [--version TAG] [-y]` | 检查更新或安装指定版本，替换前校验下载文件 |

`--target-os` 支持 `macos`、`windows` 和 `linux`。`--linux-distro` 支持 `ubuntu`、`debian`、`fedora` 和 `arch`。`--modern` 会优先使用 uv 和 fnm，例如将 pipx 工具改用 uv tool 安装。希望按该计划恢复时，`restore` 也要带上 `--modern`。

## 常见问题

<details>
<summary>清单里有项目文件、密码或私钥吗？</summary>

Move 不会打包源代码、`node_modules`、`venv`、密码文件或私钥。清单是纯文本，可能包含自定义命令、私有软件源地址和未勾选的条目。取消勾选只影响恢复。公开分享前，请直接检查文件内容并移除敏感信息。

</details>

<details>
<summary>Windows 上输入 move 为什么变成了移动文件？</summary>

CMD 内置了 `move`，PowerShell 也可能将它设为 `Move-Item` 的别名。使用脚本安装后可以运行 `move-env doctor`。手动解压时，请在解压目录中运行 `.\move.exe doctor`。

</details>

<details>
<summary>恢复中断或安装失败怎么办？</summary>

Move 默认跳过检测到的已安装软件，也会在创建 Conda 环境前再次检查同名环境。正式恢复结束时，如果仍有安装失败、留待补装、缺少工具或待手动映射的项目，程序会返回非零退出码。已安装和不兼容的跳过项不计为失败。

默认进度文件是 `~/.move/state.json`。解决问题后运行 `move restore move-manifest.toml --resume`。请沿用原来的清单路径和 `--state`、`--modern` 等选项。安装命令或指定版本发生变化时，相关步骤可能重新执行。

每一步执行前都会先保存进度。保存失败时，这一步不会执行。如果进度损坏或上次中断时执行结果未知，`--resume` 会停止。重复续传也无法判定结果。请先核实哪些项目已完成，只勾选确认未完成且可以安全重试的项目，用 `--state` 指定一个新进度文件，单独恢复这些项目，不加 `--resume`。

</details>

<details>
<summary>如何检查自定义命令，或从文件传入配置？</summary>

清单里的 `custom` 命令会在本机执行。请在交互式终端中运行 `move plan move-manifest.toml` 核对内容。设置了 `CI` 环境变量，或标准输出、错误输出任一被重定向时，Move 会隐藏自定义命令和指定软件源的 Conda 安装命令，详细模式也会隐藏这些命令的输出。仅重定向输入不会触发隐藏。

**只勾选一条接收配置的自定义命令。** 确认计划只执行这一项，输入文件和写入目标必须是不同的文件。假设目标是 `app.conf`，在 macOS 或 Linux 上可从独立备份读取。

```sh
move restore move-manifest.toml -y < backup/app.conf
```

输入中只放配置，开头不要加一行 `y`。从管道或文件传入配置时，省略 `-y` 或让多项安装共用输入都会导致恢复提前停止。如果该项明确安装失败，可以单独勾选后加 `--resume` 重试，保留 `-y` 并重新提供备份文件。若中断后结果未知，请先按上一问核实实际状态。

</details>

## 贡献映射

在 [registry/packages.toml](https://github.com/paipaiio/move/blob/main/registry/packages.toml) 中补充你已核对过的包名。优先完善现有条目。下面是 `ripgrep` 的示例。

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

提交拉取请求前，请在仓库根目录运行 `cargo test --workspace`。

## 路线图

- [v0.1.6](https://github.com/paipaiio/move/releases/tag/v0.1.6) 支持并行下载 Homebrew 软件包，支持用 `--unattended` 在无人值守时恢复环境。
- [v0.1.5](https://github.com/paipaiio/move/releases/tag/v0.1.5) 支持 Ubuntu 22.04 直接安装，修复了管道传入的配置被确认提示读走、从其他目录扫描时漏掉 Cargo 工具的问题。
- [v0.1.4](https://github.com/paipaiio/move/releases/tag/v0.1.4) 改进了断点续传、安装结果统计、Conda 环境选择和 Ubuntu 依赖安装。
- [早期版本](https://github.com/paipaiio/move/releases) 提供跨系统预览、交互式筛选、依赖分析、命令确认和自更新。
- **v0.2 计划支持**配置文件、软件源和 AI 工具配置迁移，以及可选的凭证加密和局域网传输。这些功能尚未发布。

## 许可证

采用 [MIT 许可证](LICENSE)。
