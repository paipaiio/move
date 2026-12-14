# Move

<p align="left">
  <a href="https://github.com/paipaiio/move/actions/workflows/ci.yml"><img src="https://github.com/paipaiio/move/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/paipaiio/move/actions/workflows/release.yml"><img src="https://github.com/paipaiio/move/actions/workflows/release.yml/badge.svg" alt="Release" /></a>
  <a href="https://github.com/paipaiio/move/releases"><img src="https://img.shields.io/github/v/release/paipaiio/move?include_prereleases" alt="Latest Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
</p>

**Move** 是一款用 **Rust** 编写的跨平台（**Windows / Linux / macOS**）开发环境迁移工具（单文件 CLI + 交互式 TUI）。

> **核心理念：不拷贝臃肿的二进制目录，而是扫描并提取最纯净的「顶层依赖清单」，跨系统翻译包名后，在新电脑上一键干净重建。**

---

## 为什么做 Move？

换电脑时，程序员最头疼的往往不是重装一两个软件，而是面对一台用了一两年的“脏环境”：
- **没有提前写 Dotfiles / Nix**：90% 的工具要求你事前自律维护声明式配置，但大多数人直到换机那天才开始发愁。
- **Python 依赖一团乱麻**：直接 `pip freeze` 会吐出上百个传递依赖和系统专属包（如 macOS 的 `pyobjc`、Windows 的 `pywin32`），换个系统直接报错。
- **跨 OS 包名不互通**：macOS `brew` 里的 `ripgrep` / `fd` / `gcloud-cli`，到了 Windows `winget` 里叫 `BurntSushi.ripgrep.MSVC` / `sharkdp.fd` / `Google.CloudSDK`。
- **脆弱的一键脚本**：装到一半断网或单个包编译失败就中断全场，无法断点续传。

**Move 的解决方式**：
1. **单文件、零运行时依赖**：Rust 静态编译，新裸机无需预装 Python / Node 即可直接运行。
2. **Python 依赖图去噪**：直接解析 `site-packages/*.dist-info/METADATA` 构建有向依赖图，仅提取入度为 0 的顶层手动安装包，自动剔除传递依赖与平台不兼容包。
3. **跨 OS 规范映射引擎**：内置跨平台包映射库（`brew` / `brew-cask` / `winget` / `scoop` / `apt` / `dnf` / `pacman` / `uv` / `npm` / `cargo`），支持自定义映射并持久记住到个人映射库。
4. **自适应三栏交互式 TUI**：支持键盘与鼠标（左键点选、**右键切区**、滚轮滚动），左侧分类、中间表格、右侧实时预览 **macOS / Windows / Linux** 三平台映射结果。
5. **DAG 阶段重建 + 断点续传**：按 `系统包 → 语言运行时 → Python/Node/Rust/Go 全局包 → IDE 插件` 分层安装，单包失败不阻塞全场，`--resume` 断点续跑。

---

## 一键安装

### macOS / Linux

```sh
curl -fsSL https://raw.githubusercontent.com/paipaiio/move/main/install.sh | sh
```

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/paipaiio/move/main/install.ps1 | iex
```

> **Windows 提示**：由于 PowerShell / CMD 内置了 `move` 命令，安装脚本会同时安装 `move.exe` 和 `move-env.exe`。在 Windows 终端中推荐使用 `move-env`（或直接调用 `move.exe`）。

### 从源码安装（Cargo）

```sh
cargo install --git https://github.com/paipaiio/move move-cli
```

---

## 快速上手

### 1. 环境体检

查看当前系统的编译链、可用包管理器和已探测到的生态：

```sh
move doctor
```

### 2. 旧机扫描并进入 TUI 勾选瘦身

```sh
# 扫描生成清单并打开三栏交互式 TUI
move scan --tui -o move-manifest.toml

# 附带巡检代码目录，高亮提醒未提交 / 未推送的 Git 仓库
move scan --tui --workspace ~/Projects -o move-manifest.toml
```

Git 巡检提示仅显示在终端，不写入清单。未配置上游或 Git 检查失败时，未推送状态会标为无法确认；重装前仍应核对远端或备份本地分支。

也可以随时用 TUI 重新打开已有清单：

```sh
move review move-manifest.toml
```

### 3. 预览跨系统迁移计划

```sh
# 模拟迁移到 Windows
move plan move-manifest.toml --target-os windows

# 模拟迁移到 Linux (Ubuntu/Debian)，并开启「现代工具链优先」(pyenv/pipx -> uv, nvm -> fnm)
move plan move-manifest.toml --target-os linux --linux-distro debian --modern
```

### 4. 处理「待手动映射」项

- **方式 A（推荐，TUI 内处理）**：在 `move review move-manifest.toml` 中按 `f` 仅看待手动映射项，按 `e` 弹出编辑框指定目标包管理器与包名（默认勾选 `Ctrl+G` 自动记住到 `~/.config/move/registry.toml`），或 `Ctrl+X` 直接跳过。
- **方式 B（新机自动搜索候选包）**：在新电脑上运行：
  ```sh
  move resolve move-manifest.toml
  ```
  会自动调用本机包管理器（`winget search` / `brew search` / `apt-cache search`）列出候选包，输入数字即可确认。
- **方式 C（命令行快速补充映射）**：
  ```sh
  move map ripgrep
  move map mytool --set winget:Vendor.MyTool
  ```

### 5. 新机重建（支持干跑与断点续传）

```sh
# 演练预览，不实际安装
move restore move-manifest.toml --dry-run

# 正式重建
move restore move-manifest.toml

# 如中途断网或部分失败，修复后仅重试失败项
move restore move-manifest.toml --resume
```

---

## TUI 交互快捷键

| 操作 | 快捷键 / 鼠标 |
| :--- | :--- |
| 上下移动选中项 | `↑` / `↓` 或 `j` / `k` / 鼠标滚轮 |
| 切换焦点区域（分类栏 ↔ 包列表） | `←` / `→`、`h` / `l`、`Tab` 或 **鼠标右键** |
| 勾选 / 取消勾选 | `空格` 或 鼠标左键点击复选框 |
| 切换目标平台预览（macOS / Windows / Linux） | `t` 或 **鼠标左键点击顶部黄色平台标签** |
| 编辑手动映射 / 自定义命令 | `e`（或对「待手动映射」项直接按 `Enter`） |
| 仅筛选「待手动映射」项 | `f` |
| 切换「现代工具链优先」（`uv` / `fnm`） | `m` |
| 当前视图全选 / 全不选 | `a` / `n` |
| 保存清单并退出 / 取消退出 | `s` / `q` 或 `Esc` |

---

## 当前支持的生态 Provider

| 层级 | 支持生态 | 最小清单提取策略 |
| :--- | :--- | :--- |
| **系统软件 / CLI** | Homebrew (`brew` / `brew-cask`), WinGet, Scoop, APT, DNF, Pacman | `brew` 直接读取 `INSTALL_RECEIPT.json` 仅取用户显式安装包；`apt-mark showmanual` / `pacman -Qqe` 去噪 |
| **Python** | `pip`, `uv tool`, `uv python`, `pipx`, `pyenv`, `conda` / `mamba` | 全局 `pip` 依赖图提取入度为 0 顶层包；Conda 使用 `--from-history` |
| **Node.js** | `fnm`, `nvm`, `volta`, `npm`, `pnpm`, `bun` | 运行时版本 + `--depth=0` 全局 CLI 包 |
| **Rust / Go** | `cargo install`, `$GOPATH/bin` | Go 工具通过 `go version -m` 反查真实 `go install` 模块路径 |
| **IDE & 代码巡检** | VS Code, Cursor, Windsurf, Git 工作区 | 导出插件清单 + 巡检未提交 / 未推送的本地 Git 仓库 |

---

## 项目结构

```text
move/
├── registry/packages.toml        # 内置跨平台规范包映射库（欢迎 PR 补充！）
├── install.sh                    # macOS / Linux 一键安装脚本
├── install.ps1                   # Windows PowerShell 一键安装脚本
└── crates/
    ├── move-core/                # Manifest 模型、Preflight 体检、DAG Planner、可续传 Executor
    ├── move-registry/            # 跨平台映射引擎、个人映射库合并、OS 独占包过滤、本地包搜索
    ├── move-providers/           # 各平台与语言生态扫描器（含 Python 依赖图去噪）
    ├── move-tui/                 # Ratatui 自适应三栏 TUI 与手动映射弹窗
    └── move-cli/                 # CLI 入口
```

---

## 路线图

- [x] Phase 1：单文件跨平台 CLI + 三栏交互式 TUI + Python 依赖图去噪 + 跨 OS 映射引擎 + 断点续传
- [ ] Phase 2：Dotfiles 与敏感凭证（`.ssh` / `.env`）`age` 端到端加密迁移 + 国内镜像源一键托管
- [ ] Phase 2：局域网 P2P 配对码直传（`move send` / `move receive <code>`）
- [ ] Phase 2：AI 工具生态配置迁移（MCP Servers / Agent Skills & Rules / Ollama 模型列表 / JetBrains）

## License

[MIT](LICENSE)
