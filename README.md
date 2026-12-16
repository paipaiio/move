<div align="center">

# Move

**告别换电脑重配环境的噩梦——面向 Windows / Linux / macOS 的跨平台开发环境迁移引擎**

*不拷贝臃肿的二进制目录，只提取最纯净的「顶层依赖清单」，跨系统翻译包名后在新机上一键干净重建。*

<p>
  <a href="https://github.com/paipaiio/move/actions/workflows/ci.yml"><img src="https://github.com/paipaiio/move/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/paipaiio/move/actions/workflows/release.yml"><img src="https://github.com/paipaiio/move/actions/workflows/release.yml/badge.svg" alt="Release" /></a>
  <a href="https://github.com/paipaiio/move/releases/latest"><img src="https://img.shields.io/github/v/release/paipaiio/move?color=00bcd4&label=release" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey" alt="Platforms" />
  <img src="https://img.shields.io/badge/rust-single%20binary%20~1.2MB-orange" alt="Single Binary" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
</p>

[一键安装](#-一键安装) · [为什么选 Move](#-为什么选-move) · [快速上手](#-30-秒快速上手) · [TUI 交互指南](#-三栏交互式-tui) · [生态支持](#-支持生态矩阵) · [参与贡献](#-为跨平台映射库做贡献)

</div>

---

## 为什么选 Move？

绝大多数环境管理工具（`Nix`、`chezmoi`、`mise`、`Brewfile`）都假设你**几个月前就自律地写好了声明式配置**。但 90% 的程序员直到换新电脑那一天，面对的都是一台用了两三年的“脏环境”：

- 随手装了几十个 `pip` / `conda` / `npm -g` / `brew` 包，**根本记不清自己主动装过哪些**；
- 粗暴 `pip freeze` 会把上百个传递依赖和系统专属包（如 `pyobjc`、`pywin32`）全倒出来，跨平台必炸；
- 从 macOS 换到 Windows 或 Linux，同一个工具在不同包管理器里名字完全不同（如 `ripgrep` → `BurntSushi.ripgrep.MSVC`、`fd` → `fd-find`）；
- 自己写的一键安装脚本跑到一半断网或编译报错就中断全场，既没预览也不能断点续传。

**Move 专为“零前置准备、事后无痛搬家”而生：**

| 维度 | 手动重装 / Shell 脚本 | `pip freeze` + 整机拷贝 | `Nix` / `chezmoi` | **Move** |
| :--- | :---: | :---: | :---: | :---: |
| **无需事前维护配置，旧机即扫即走** | ✗ | △ | ✗（强依赖事前声明） | **✓ 一键深度体检** |
| **零运行时依赖（裸机免装 Python/Node）** | ✓ | ✗ | ✓ | **✓ Rust 单文件 (~1.2MB)** |
| **Python / Brew 顶层依赖去噪** | ✗ | ✗（污染严重） | ✓ | **✓ 依赖图分析 + 收据直读** |
| **Win / Mac / Linux 跨系统包名翻译** | ✗ | ✗ | △（原生 Win 弱） | **✓ 规范映射库 + 个人覆盖** |
| **可视化瘦身 & 跨平台实时预览** | ✗ | ✗ | ✗ | **✓ 三栏 TUI（支持鼠键）** |
| **单包失败隔离 + 断点续传** | ✗ | ✗ | △ | **✓ DAG 分层 + `--resume`** |

---

## 一键安装

### macOS / Linux

```sh
curl -fsSL https://raw.githubusercontent.com/paipaiio/move/main/install.sh | sh
```

Ubuntu 22.04 的 x86_64 和 ARM64 机器都可以直接安装。如果旧版因缺少 `GLIBC` 而无法启动，请重新运行上面的安装命令。

> 安装前会列出计划并请你确认。可以用 `MOVE_INSTALL_DIR` 自定义目录、`MOVE_VERSION=v0.1.5` 指定版本、`MOVE_YES=1` 跳过确认。脚本会核对下载文件的 SHA256，并在新程序能启动后才替换旧版。

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/paipaiio/move/main/install.ps1 | iex
```

> **Windows 命令提示**：安装脚本会自动把 Move 加入 `PATH`，并安全解除 PowerShell 里 `move -> Move-Item` 的默认别名冲突（`Move-Item` 与 `mv` 照常可用），**装完在当前窗口直接输入 `move` 即可运行**！（传统 CMD 窗口请使用 `move-env` 或 `move.exe`。）

### 其他安装方式

<details>
<summary>使用 Cargo 从源码编译安装 / 手动下载预编译压缩包</summary>

**通过 Cargo 安装：**
```sh
cargo install --git https://github.com/paipaiio/move move-cli
```

**手动下载二进制：**
前往 [Releases 页面](https://github.com/paipaiio/move/releases/latest) 下载对应架构包（提供 `SHA256SUMS.txt` 校验）：
- macOS：`aarch64-apple-darwin` (Apple Silicon) / `x86_64-apple-darwin` (Intel)
- Linux：`x86_64-unknown-linux-gnu` / `aarch64-unknown-linux-gnu`
- Windows：`x86_64-pc-windows-msvc` / `aarch64-pc-windows-msvc`

</details>

---

## 30 秒快速上手

### 第一步：在旧电脑上扫描与瘦身

```sh
# 1. 查看当前机器探测到的包管理器、运行时与编译链
move doctor

# 2. 扫描最小顶层清单，并打开三栏 TUI 勾选瘦身
#    默认保存到 ~/.move/move-manifest.toml，也可以用 -o 指定文件或文件夹路径
move scan --tui
move scan --tui -o ~/Desktop/backup     # 传入文件夹会自动存为 ~/Desktop/backup/move-manifest.toml

# 可选：顺便巡检代码目录，换机前高亮提醒未 commit / 未 push 的 Git 仓库
move scan --tui --workspace ~/Projects
```

Git 巡检提示仅显示在终端，不写入清单。未配置上游或 Git 检查失败时，未推送状态会标为无法确认；重装前仍应核对远端或备份本地分支。

生成的 `move-manifest.toml` 是完全人类可读的纯文本 TOML，你可以随时放进 Git 仓库备份，或用 `move review move-manifest.toml` 重新打开 TUI 微调：

```toml
schema_version = "1.0"

[source]
os = "macos"
arch = "aarch64"

[[items]]
name = "ripgrep"
canonical_id = "ripgrep"
provider = "brew"
category = "system-package"
version = "15.1.0"
selected = true

[[items]]
name = "pandas"
provider = "pip-top"
category = "python-package"
version = "3.0.1"
selected = true
note = "依赖图顶层包（已自动过滤 58 个依赖、基础包或由 conda 等其他工具管理的包）"
```

### 第二步：把清单带到新电脑，预览并处理跨系统差异

```sh
# 模拟或预览面向目标系统的迁移计划（支持 --modern 开启 uv / fnm 现代工具链升级）
move plan move-manifest.toml --target-os windows
move plan move-manifest.toml --target-os linux --linux-distro debian --modern
move plan move-manifest.toml --target-os linux --linux-distro ubuntu

# 如果有未收录的冷门软件，在新机上自动调用原生包管理器搜索候选包并确认
move resolve move-manifest.toml
```

从其他系统预览 Ubuntu 时，按装有 APT 和 Snap 的 Ubuntu 24.04 桌面版估算。实际恢复会检查本机工具。没有 Snap 时，请先装好 VS Code 并确保终端能运行 `code`。

Ubuntu 上会核对当前软件源是否提供 rustup、git-delta 和 .NET。已安装 Homebrew 时，仍可直接用它安装 fnm 等工具。缺少 uv 时先用 APT 安装 pipx，再由 pipx 安装 uv。npm 可单独安装。Move 会沿用 npm 的全局安装目录。只有系统默认目录不可写时，才会改用当前用户的 `~/.local`。你指定的目录会保留。扫描和预览只读取本地 Rust 工具链和 Cargo 安装记录，不会因为项目指定了 Rust 版本就下载工具链。正式恢复时，优先用可用的 rustup 安装稳定版工具链。没有 rustup 时，可直接安装系统软件源中的 Cargo。安装 .NET 时默认使用软件源中的 `dotnet-sdk-10.0`，具体可用版本取决于发行版和软件源。没有 Homebrew 时，Move 会给出 [nvm](https://github.com/nvm-sh/nvm#installing-and-updating) 和 [Ollama](https://docs.ollama.com/linux) 的官方安装说明，安装后重新运行即可识别。

### 第三步：在新机上恢复环境

```sh
# 先演练。只列计划，不执行安装，也不改写恢复进度。默认读取 ~/.move/move-manifest.toml
move restore --dry-run

# 正式重建：先做本机体检；自动跳过已安装软件和已存在的 conda 环境（执行前会再向 conda 确认一次，绝不覆盖已有环境）；
# 后续步骤要用的 fnm / uv / conda / VS Code 等工具若新机没有，会排在最前面先装好；
# 缺少 Homebrew / Scoop 这类包管理器时，相关项目会标出「缺少工具」并给出安装办法，不会硬跑失败；
# 清单里的自定义命令会在确认前完整列出（输出被重定向或在 CI 里时只列条目名，避免把命令里的令牌写进日志）。安装前打印摘要并要求 [y/N] 确认（加 -y 跳过确认，-v 看实时日志）
move restore
move restore D:\backup -v               # 传入文件夹自动识别其中的 move-manifest.toml

# 解决问题后继续恢复。上次已成功且安装命令未变的项目会跳过
move restore --resume
```

**在脚本中使用时**，正式恢复会继续执行其余步骤。只要有安装失败、缺少工具或待手动映射的项目，结束时就会返回非零退出码。已安装和系统不兼容的跳过项不算失败。演练只报告计划安装数。

在自动化环境或输出重定向时，预览和恢复会隐藏自定义命令和含私有源地址的 Conda 安装命令，详细模式也不转发这类命令的输出。要查看原文，请在交互式终端运行 `move plan`。

如果自定义命令要从管道或文件接收配置，请只勾选这一项，用 `move plan` 确认只会执行这一条命令。假设命令要写入 `app.conf`，请从独立备份读取，例如 `move restore -y < backup/app.conf`。**输入文件和写入目标必须是不同的文件**，否则命令可能先清空原文件。输入里只放配置，别在开头加一行 `y`。省略 `-y` 或有多项安装共用输入时，恢复和续传都会在执行前停止。

清单为顶层 Python 包、Node 全局包或 mise 运行时指定了版本时，Move 会按这个版本安装和核对。只装了其他版本时，仍会执行安装。

---

## 三栏交互式 TUI

在交互式终端运行 `move scan --tui` 或 `move review move-manifest.toml` 后，Move 会根据终端宽度自动启用**三栏主从视图**（窄终端自动降级为两栏 + 底部详情）：

```text
┌─ 跨平台开发环境迁移清单审查 ─────────────────────────────────────────────────────────────────────┐
│ Move  macos (aarch64) -> [ windows (t/点击切换) ]   已选: 92/98   |   待手动映射: 4              │
└──────────────────────────────────────────────────────────────────────────────────────────────────┘
┌─ 资产分类 ─────────┐┌─ ● 全部项目 (98 项) ─────────────────────────┐┌─ 选中项详情 & 三平台映射 ────┐
│ ▸ 全部项目 (92/98) ││ 选  软件包 / 版本      来源       目标       ││ 软件: ripgrep                │
│   系统软件 (60/66) ││ [✓] ripgrep@15.1.0    brew      winget:...  ││ 版本: 15.1.0                 │
│   语言运行时 (2/2)  ││ [✓] fd@10.3.0         brew      winget:...  ││ 来源: brew (系统软件 / CLI)   │
│   Python 包 (6/6)  ││ [✓] pandas@3.0.1      pip-top   pip:pandas  ││                              │
│   Node 全局 (13/13)││ [✓] cocoapods         brew      跳过(不兼容) ││ 【三平台映射一览】            │
│   Rust / Go (5/5)  ││ [✓] my-tool           brew      待手动映射[e]││  macos   brew:ripgrep        │
│   IDE 插件 (3/3)   ││ ...                                         ││ ▸windows winget:BurntSushi.. │
│   Conda 环境 (3/3) ││                                             ││  linux   apt:ripgrep         │
└────────────────────┘└─────────────────────────────────────────────┘└──────────────────────────────┘
 状态  就绪：↑↓ 移动，←→/Tab/鼠标右键 切换区域，点击顶部平台标签或按 t 切换目标系统
 ↑↓ 移动  ←→/Tab/右键 切区  空格 勾选  t/点顶栏 切平台  e 手动映射  f 仅看待映射  m 现代链  s 保存  q 退出
```

软件包和 Conda 环境都计入已选数量。可以在「Conda 环境」分类里单独勾选，也可以在「全部项目」中清空搜索和筛选，按 `n` 全部取消，再按 `s` 保存。这样恢复时也不会创建任何 Conda 环境。

### 键鼠操作速查

| 操作 | 快捷键 / 鼠标 |
| :--- | :--- |
| 上下移动选项 | `↑` / `↓`、`j` / `k` 或 **鼠标滚轮** |
| 切换焦点区域（左侧分类 ↔ 中间列表） | `←` / `→`、`h` / `l`、`Tab` 或 **鼠标右键** |
| 勾选 / 取消勾选 | `空格` 或 **鼠标左键点击复选框 / 再次点击行** |
| 搜索包名、Conda 环境名或来源 | `/`（输入关键字，`Enter` 锁定，`Esc` 清空） |
| 实时切换目标系统（`macos` / `windows` / `linux`） | `t` 或 **鼠标左键点击顶部黄色平台标签**（Linux 下按 `d` 切发行版） |
| 打开「手动映射」弹窗（指定包管理器/包名/本机 `Ctrl+S` 搜候选） | `e`（或在待手动映射项上按 `Enter`） |
| 一键只看待手动映射项（集中清理黄标） | `f` |
| 切换「现代工具链优先」（`pyenv`/`pipx` → `uv`，`nvm` → `fnm`） | `m` |
| 当前视图全选 / 全不选 | `a` / `n` |
| 弹出完整快捷键帮助窗口 | `?` |
| 保存清单并退出 / 退出（有未保存改动自动防误退提醒） | `s` / `q` 或 `Esc` |

> **提示**：在「手动映射」弹窗中默认勾选了 `Ctrl+G 记住到个人映射库`，确认后会自动写入 `~/.config/move/registry.toml`，以后每次换机自动生效；不想迁的软件按 `Ctrl+X` 即可一键跳过。

---

## 核心技术亮点

1. **Python 依赖图去噪（告别 `pip freeze` 垃圾树）**
   直接读取本地 `site-packages/*.dist-info/METADATA`（完整兼容 RFC 822 多行头与 PEP 503 名称归一化），在内存中构建依赖有向图，**仅保留入度为 0 的顶层手动安装包**，并自动过滤 `extra == ...` 可选依赖、跨系统必炸的平台绑定包（`pywin32`、`pyobjc-*`、`dbus-python`、`uvloop` 等），以及由 conda、系统包管理器装进来的包（按 `INSTALLER` 标记识别，它们随 conda 环境或系统包一起还原）。Python 运行时只记录 uv 自己管理的版本，Homebrew / conda 自带的 Python 不会重复安装。
2. **Homebrew 毫秒级离线扫描**
   不依赖慢速且联网的 Ruby `brew leaves` API 刷新，直接扫描 `Cellar/*/INSTALL_RECEIPT.json` 提取 `installed_on_request == true` 的显式顶层 Formula 及版本号，断网也能毫秒级完成。
3. **Go 二进制反查安装路径**
   扫描 `$GOPATH/bin` 下的已编译工具并调用 `go version -m` 提取真实模块路径，还原时直接生成精准的 `go install <module>@latest`。
4. **三层跨平台包名翻译**
   优先读取用户显式覆盖（`target_overrides`）与个人映射库（`~/.config/move/registry.toml`）→ 同系统直接按原包名还原（`python@3.15`、`postgresql@15` 等固定版本原样保留）→ 内置规范映射库（`registry/packages.toml`）→ 跨平台语言原语降级（`uv tool` / `npm -g` / `cargo`）→ 本机包管理器实时搜索候选（`move resolve`）。指定版本的 Python 跨系统也保持版本：macOS `python@3.15` → Windows `Python.Python.3.15` → Linux `uv python install 3.15`。
5. **缺什么先装什么**
   计划生成时检查每一步要用的工具（`fnm`、`uv`、`conda`、`npm`、`code` 等）：新机没有、清单里也没装它的，就从映射库找到安装方式排到最前面（Stage 0）先装；实在装不了的，标为「缺少工具」并写明原因和解决办法。恢复过程中每装好一个工具都会刷新 `PATH`，后面的步骤立刻能用，Windows 上不必重开终端。

---

## 支持生态矩阵

| 分类 | 支持工具 / 生态 | 顶层去噪与提取策略 |
| :--- | :--- | :--- |
| **系统软件 / CLI** | Homebrew (`brew` / `brew-cask`), WinGet, Scoop, APT, DNF, Pacman | `INSTALL_RECEIPT.json` / `apt-mark showmanual` / `dnf --userinstalled` / `pacman -Qqe` |
| **Python 生态** | `pip`, `uv tool`, `uv python`, `pipx`, `pyenv`, `conda` / `mamba` | `dist-info/METADATA` 依赖图提取顶层包；Conda 导出 `--from-history` |
| **Node.js 生态** | `fnm`, `nvm`, `volta`, `npm`, `pnpm`, `yarn`, `bun` | 运行时版本 + `--depth=0` 全局 CLI 包 |
| **多语言 / Rust / Go** | `mise`, `cargo install`, `$GOPATH/bin` | 读取 `mise ls`，按 `CARGO_INSTALL_ROOT` 或 Cargo 配置查找 `.crates.toml` 安装记录，用 `go version -m` 反查模块路径 |
| **IDE & 仓库巡检** | VS Code, Cursor, Windsurf, Git 工作区 | `--list-extensions` + 巡检本地未提交 / 未推送的脏仓库 |

---

## CLI 全命令速查

| 命令 | 说明 |
| :--- | :--- |
| `move doctor` | 检测本机 OS/架构、默认 `~/.move/` 路径、前置编译链与可用 Provider |
| `move scan [-o FILE\|DIR] [--tui] [--only a,b] [--workspace DIR]` | 并行扫描最小顶层清单（默认保存到 `~/.move/move-manifest.toml`，支持传目录） |
| `move review [MANIFEST\|DIR]` | 用三栏 TUI 打开已有清单（默认 `~/.move/move-manifest.toml`） |
| `move plan [MANIFEST\|DIR] [--target-os OS] [--linux-distro D] [--modern]` | 预览目标系统的 Preflight 体检、需要先装的工具与分层安装命令 |
| `move resolve [MANIFEST\|DIR] [--target-os OS]` | 交互式逐个处理「待手动映射」项（同系统自动搜索候选） |
| `move restore [MANIFEST\|DIR] [-y] [-v] [--dry-run] [--resume] [--modern]` | 本机体检 + 幂等跳过已安装包 + 先装缺少的工具 + 列出自定义命令后 `[y/N]` 确认 + DAG 重建 + 断点续传 |
| `move map <PKG> [--set provider:pkg]` | 查询或写入跨平台包名映射 |
| `move update [--check] [--version TAG] [-y]` | 检查并原地自更新到最新 Release（必须通过 SHA256 校验才会替换，含 Windows `.exe` 热替换） |

---

## 常见问题（FAQ）

<details>
<summary><b>1. Move 会打包我的 <code>node_modules</code>、<code>venv</code> 或私钥密码吗？</b></summary>

**不会。** Move 坚持只导出纯净的文本依赖清单，在新机上用原生包管理器干净重建，彻底避免跨 CPU 架构（x86 ↔ ARM）和跨操作系统拷贝二进制导致的崩溃。当前 `v0.1.x` 也不采集任何私钥或密码文件；敏感凭证的端到端加密迁移将在 Phase 2 作为显式可选功能提供。

</details>

<details>
<summary><b>2. 在 Windows 上输入 <code>move</code> 提示“命令语法不正确”或触发了文件移动？</b></summary>

Windows 的 CMD 和 PowerShell 内置了 `move` 命令。使用 `install.ps1` 安装时会自动额外生成一个 **`move-env.exe`**，在 Windows 上直接运行 `move-env doctor` / `move-env scan --tui` 即可（或在 PowerShell 中运行 `Remove-Item Alias:move -Force`）。

</details>

<details>
<summary><b>3. 新机恢复到一半断网或某个包安装失败怎么办？</b></summary>

Move 会继续执行其余步骤，默认把进度保存在 `~/.move/state.json`。修好网络或代理后，运行 `move restore move-manifest.toml --resume`。续传时会核对清单路径和每一步的实际安装命令，版本或参数变化导致命令改变时会重新执行。使用过 `--state` 或 `--modern` 时，续传也请带上相同选项。

每一步开始前，Move 都会先保存进度。写入失败时，这一步不会执行。如果进度文件损坏，或上次中断时没能记下执行结果，续传会暂停。请先核对最后一项是否已完成，避免重复修改配置。

</details>

<details>
<summary><b>4. 别人发给我的清单可以直接用吗？</b></summary>

清单里的自定义命令（`custom` 映射）会原样在本机执行。请先在交互式终端里运行 `move plan <清单>` 核对命令，确认来源可信后再输入 `y` 或使用 `-y`。输出被重定向或在 CI 里运行时只列条目名，以免命令里的令牌进入日志。

</details>

---

## 为跨平台映射库做贡献

Move 的跨平台包名映射全部维护在声明式的 [`registry/packages.toml`](registry/packages.toml) 中。如果你想补充常用开发工具，只需提一个 5 行 TOML 的 PR：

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

提交前在本地运行 `cargo test --workspace` 即可自动校验格式与解析正确性。

---

## 路线图

- **v0.1（已发布）**：零依赖跨平台单文件 CLI + 三栏自适应 TUI + Python 依赖图去噪 + 跨 OS 映射引擎 + DAG 断点续传 + 全平台 GitHub Actions 自动发布
- **v0.1.1 – v0.1.3（已发布）**：并行扫描、`restore` 幂等跳过已安装包、`-v` 实时日志、TUI `/` 搜索与弹窗内搜索本地候选包、Linux 发行版预览切换、`move update` 自更新；恢复前体检、自动先装缺少的工具、固定版本 Python 跨系统保版本、conda 包去噪、自定义命令执行前完整列出、安装与更新强制 SHA256 校验
- **v0.1.4** 续传会核对版本和安装命令，恢复未完成会返回非零退出码，演练单独统计。可在清单里勾选 Conda 环境，Ubuntu 会优先补装依赖工具。
- **v0.1.5** 支持 Ubuntu 22.04 直接安装。修复了管道传入的配置被确认提示读走、从其他目录扫描时漏掉 Cargo 工具的问题。
- **v0.2（规划中）**：
  - Dotfiles、国内镜像源（`pip`/`npm`/`cargo`/`go`）与 AI 工具配置（MCP / Skills / Ollama）扫描迁移
  - `age` 端到端加密敏感凭证（`.ssh` / `.env`）与局域网 P2P 配对码直传（`move send` / `move receive`）

## License

本项目基于 [MIT License](LICENSE) 开源。
