use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use move_core::executor::{execute_plan, StepStatus};
use move_core::manifest::{ItemCategory, MoveManifest, TargetOverride};
use move_core::planner::{build_plan, PackageTranslator, StepAction};
use move_core::platform::{run_preflight, HostInfo, LinuxDistro, TargetOs};
use move_providers::{all_providers, scan_machine};
use move_registry::{search_local_candidates, CanonicalRegistry};
use move_tui::{run_scan_tui, TuiOutcome};
use owo_colors::OwoColorize;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "move",
    version,
    about = "Move — 跨平台（Windows / Linux / macOS）开发环境清单扫描与重建工具"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 检测当前机器环境、可用包管理器、运行时与前置编译链
    Doctor,

    /// 扫描当前机器的最小顶层依赖清单（Python 依赖图去噪 / Node 全局包 / 系统包 / IDE 插件）
    Scan {
        /// 输出清单文件路径
        #[arg(short, long, default_value = "move-manifest.toml")]
        output: PathBuf,

        /// 扫描后启动交互式 TUI 进行勾选瘦身与跨系统映射预览
        #[arg(long)]
        tui: bool,

        /// 仅扫描指定的 provider（逗号分隔，例如 brew,pip-top,npm-global,vscode）
        #[arg(long, value_delimiter = ',')]
        only: Option<Vec<String>>,

        /// 可选：巡检代码工作区目录，Git 提示仅显示在终端
        #[arg(long)]
        workspace: Option<PathBuf>,
    },

    /// 在 TUI 中打开已有清单进行勾选瘦身、鼠标右键切区与手动映射处理
    Review {
        /// 清单文件路径
        manifest: PathBuf,
    },

    /// 逐个处理清单中的「待手动映射」项（支持调用本机包管理器自动搜索候选包）
    Resolve {
        /// 清单文件路径
        manifest: PathBuf,

        /// 目标操作系统：macos / windows / linux（默认当前系统）
        #[arg(long)]
        target_os: Option<TargetOs>,
    },

    /// 基于清单生成面向目标操作系统的跨平台迁移计划（支持模拟跨系统迁移）
    Plan {
        /// 清单文件路径
        manifest: PathBuf,

        /// 目标操作系统：macos / windows / linux（默认当前系统）
        #[arg(long)]
        target_os: Option<TargetOs>,

        /// 当目标系统为 linux 时指定发行版：debian / fedora / arch
        #[arg(long)]
        linux_distro: Option<String>,

        /// 开启「现代化工具链优先」模式（例如 pyenv/pipx -> uv, nvm -> fnm）
        #[arg(long)]
        modern: bool,
    },

    /// 在新机器上按 DAG 阶段重建环境（支持 --dry-run 与 --resume 断点续传）
    Restore {
        /// 清单文件路径
        manifest: PathBuf,

        /// 仅演练打印命令，不实际执行安装
        #[arg(long)]
        dry_run: bool,

        /// 断点续传：跳过上次已成功的安装步骤，仅重试失败或未执行项
        #[arg(long)]
        resume: bool,

        /// 开启「现代化工具链优先」模式
        #[arg(long)]
        modern: bool,

        /// 执行状态记录文件路径
        #[arg(long, default_value = ".move-state.json")]
        state: PathBuf,
    },

    /// 查询或写入某软件在 Move 跨平台映射库中的包名（支持 --set provider:pkg）
    Map {
        /// 包名或别名（例如 ripgrep, fd, vscode, uv, python）
        package: String,

        /// 写入个人映射库，格式为 provider:package（例如 --set winget:aria2.aria2）
        #[arg(long)]
        set: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut registry = CanonicalRegistry::load_with_user_overrides()?;

    match cli.command {
        Commands::Doctor => cmd_doctor(&registry),
        Commands::Scan {
            output,
            tui,
            only,
            workspace,
        } => cmd_scan(&mut registry, output, tui, only, workspace),
        Commands::Review { manifest } => cmd_review(&mut registry, manifest),
        Commands::Resolve {
            manifest,
            target_os,
        } => cmd_resolve(&mut registry, manifest, target_os),
        Commands::Plan {
            manifest,
            target_os,
            linux_distro,
            modern,
        } => cmd_plan(&registry, manifest, target_os, linux_distro, modern),
        Commands::Restore {
            manifest,
            dry_run,
            resume,
            modern,
            state,
        } => cmd_restore(&registry, manifest, dry_run, resume, modern, state),
        Commands::Map { package, set } => cmd_map(&mut registry, &package, set),
    }
}

fn cmd_doctor(registry: &CanonicalRegistry) -> Result<()> {
    let host = HostInfo::current();
    println!(
        "{} {}",
        "Move Doctor".bold().cyan(),
        format!("— {} ({})", host.os, host.arch).dimmed()
    );
    println!(
        "跨平台规范映射库: {} 个工具（个人自定义库: {}）\n",
        registry.len().bold().green(),
        CanonicalRegistry::user_registry_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "不可用".into())
            .dimmed()
    );

    println!("{}", "【前置编译链与基础环境体检】".bold());
    for check in run_preflight(host.os) {
        let icon = if check.ok {
            "✓".green().to_string()
        } else {
            "✗".red().to_string()
        };
        println!("  {icon} {:<26} {}", check.name.bold(), check.detail);
        if let Some(hint) = check.fix_hint {
            println!("      建议修复: {}", hint.yellow());
        }
    }

    println!("\n{}", "【已探测到的生态 Provider】".bold());
    for p in all_providers() {
        let avail = p.is_available();
        let status = if avail {
            "可用".green().to_string()
        } else {
            "未安装".dimmed().to_string()
        };
        println!("  - {:<14} {:<36} [{}]", p.id(), p.display_name(), status);
    }

    Ok(())
}

fn cmd_scan(
    registry: &mut CanonicalRegistry,
    output: PathBuf,
    use_tui: bool,
    only: Option<Vec<String>>,
    workspace: Option<PathBuf>,
) -> Result<()> {
    println!("{}", "正在扫描当前机器的最小顶层依赖清单...".bold().cyan());
    let (mut manifest, report) = scan_machine(registry, only.as_deref(), workspace.as_deref());

    println!("\n{}", "【扫描汇总】".bold());
    for (name, count) in &report.scanned_providers {
        println!("  ✓ {:<38} {} 项", name, count.bold().green());
    }

    if !report.warnings.is_empty() {
        println!("\n{}", "【扫描提示】".yellow().bold());
        for w in &report.warnings {
            println!("  ! {w}");
        }
    }

    if !report.git_warnings.is_empty() {
        println!(
            "\n{}",
            "【Git 工作区风险预警（防止换机丢代码）】".red().bold()
        );
        for gw in &report.git_warnings {
            let dirty = gw
                .dirty_files
                .map_or_else(|| "无法确认".into(), |n| n.to_string());
            let unpushed = gw.unpushed_commits.map_or_else(
                || "无法确认（未设置上游或 Git 检查失败）".into(),
                |n| n.to_string(),
            );
            println!(
                "  ⚠ {} (未提交文件: {}, 未推送提交: {})",
                gw.path.display().to_string().yellow(),
                dirty,
                unpushed
            );
        }
    }

    if use_tui {
        match run_scan_tui(&mut manifest, registry)? {
            TuiOutcome::Save => {
                manifest.save_toml(&output)?;
                println!(
                    "\n{} 已保存精选清单至 {}（已选 {}/{} 项）",
                    "✓".green().bold(),
                    output.display().to_string().cyan(),
                    manifest.selected_count(),
                    manifest.items.len()
                );
            }
            TuiOutcome::Cancel => {
                println!("\n已取消保存（未写入清单文件）。");
            }
        }
        return Ok(());
    }

    let mut by_cat: BTreeMap<ItemCategory, usize> = BTreeMap::new();
    for item in &manifest.items {
        *by_cat.entry(item.category).or_default() += 1;
    }
    println!("\n{}", "【分类统计】".bold());
    for (cat, count) in by_cat {
        println!("  - {:<24} {} 项", cat.display_name(), count);
    }
    if !manifest.conda_envs.is_empty() {
        println!(
            "  - {:<24} {} 个环境",
            "Conda 环境 (--from-history)",
            manifest.conda_envs.len()
        );
    }

    manifest.save_toml(&output)?;
    println!(
        "\n{} 清单已生成: {}",
        "✓".green().bold(),
        output.display().to_string().cyan()
    );
    println!(
        "下一步: 运行 `{}` 在 TUI 中勾选/处理手动映射，或运行 `{}` 预览跨系统计划。",
        format!("move review {}", output.display()).yellow(),
        format!("move plan {} --target-os windows", output.display()).yellow()
    );

    Ok(())
}

fn cmd_review(registry: &mut CanonicalRegistry, manifest_path: PathBuf) -> Result<()> {
    let mut manifest = MoveManifest::load_toml(&manifest_path)?;
    match run_scan_tui(&mut manifest, registry)? {
        TuiOutcome::Save => {
            manifest.save_toml(&manifest_path)?;
            println!(
                "{} 已更新清单 {}（已选 {}/{} 项）",
                "✓".green().bold(),
                manifest_path.display().to_string().cyan(),
                manifest.selected_count(),
                manifest.items.len()
            );
        }
        TuiOutcome::Cancel => {
            println!("已取消修改。");
        }
    }
    Ok(())
}

fn cmd_resolve(
    registry: &mut CanonicalRegistry,
    manifest_path: PathBuf,
    target_os: Option<TargetOs>,
) -> Result<()> {
    let mut manifest = MoveManifest::load_toml(&manifest_path)?;
    let target_os = target_os.unwrap_or_else(TargetOs::current);
    let can_search_local = target_os == TargetOs::current();

    let review_indices: Vec<usize> = manifest
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.selected)
        .filter(|(_, item)| {
            registry
                .translate(
                    item,
                    manifest.source.os,
                    target_os,
                    LinuxDistro::detect(),
                    false,
                )
                .action
                == StepAction::NeedsManualReview
        })
        .map(|(idx, _)| idx)
        .collect();

    if review_indices.is_empty() {
        println!(
            "{} 当前清单面向 {} 没有「待手动映射」项！",
            "✓".green().bold(),
            target_os
        );
        return Ok(());
    }

    println!(
        "{} 发现 {} 个面向 {} 的「待手动映射」项（输入编号选择 / 输入 provider:pkg 指定 / s 跳过不迁 / Enter 暂时跳过 / q 保存退出）\n",
        "Move Resolve".bold().cyan(),
        review_indices.len().yellow().bold(),
        target_os.to_string().green()
    );

    let mut changed = 0usize;
    let stdin = io::stdin();

    for (pos, idx) in review_indices.iter().enumerate() {
        let name = manifest.items[*idx].name.clone();
        let src_provider = manifest.items[*idx].provider.clone();
        println!(
            "[{}/{}] {} {}",
            pos + 1,
            review_indices.len(),
            name.bold().yellow(),
            format!("(来自 {src_provider})").dimmed()
        );

        let candidates = if can_search_local {
            search_local_candidates(&name)
        } else {
            Vec::new()
        };

        if !candidates.is_empty() {
            println!("  本机包管理器搜索候选:");
            for (i, (prov, pkg)) in candidates.iter().enumerate() {
                println!("    [{}] {}:{}", i + 1, prov.cyan(), pkg.green());
            }
        } else {
            println!(
                "  {}",
                if can_search_local {
                    "未搜到自动候选，可直接输入如 winget:xxx / scoop:xxx / brew:xxx / custom:命令"
                } else {
                    "异机模拟模式：可直接输入如 winget:xxx / scoop:xxx / apt:xxx，或输入 s 取消迁移此包"
                }
                .dimmed()
            );
        }

        print!(
            "  请选择 [1-{} / provider:pkg / s(跳过此包) / Enter(保留待定) / q(保存退出)] > ",
            candidates.len()
        );
        io::stdout().flush()?;

        let mut line = String::new();
        stdin.read_line(&mut line)?;
        let choice = line.trim();

        if choice.eq_ignore_ascii_case("q") {
            break;
        }
        if choice.is_empty() {
            continue;
        }
        if choice.eq_ignore_ascii_case("s") {
            manifest.items[*idx].selected = false;
            changed += 1;
            println!("  -> 已取消迁移 {}\n", name.dimmed());
            continue;
        }

        if let Ok(num) = choice.parse::<usize>() {
            if num >= 1 && num <= candidates.len() {
                let (prov, pkg) = &candidates[num - 1];
                apply_manual_override(&mut manifest, registry, *idx, target_os, prov, pkg)?;
                changed += 1;
                println!("  -> 已映射 {} -> {}:{}\n", name, prov.cyan(), pkg.green());
                continue;
            }
        }

        if let Some((prov, pkg)) = choice.split_once(':') {
            let prov = prov.trim();
            let pkg = pkg.trim();
            if !prov.is_empty() && !pkg.is_empty() {
                apply_manual_override(&mut manifest, registry, *idx, target_os, prov, pkg)?;
                changed += 1;
                println!("  -> 已映射 {} -> {}:{}\n", name, prov.cyan(), pkg.green());
                continue;
            }
        }

        println!("  {} 未识别输入，已跳过该项。\n", "!".yellow());
    }

    if changed > 0 {
        manifest.save_toml(&manifest_path)?;
        println!(
            "{} 已保存 {} 项映射决策至 {}",
            "✓".green().bold(),
            changed,
            manifest_path.display().to_string().cyan()
        );
    }

    Ok(())
}

fn apply_manual_override(
    manifest: &mut MoveManifest,
    registry: &mut CanonicalRegistry,
    idx: usize,
    target_os: TargetOs,
    provider: &str,
    pkg: &str,
) -> Result<()> {
    let source_name = manifest.items[idx].name.clone();
    manifest.items[idx].target_overrides.insert(
        target_os,
        TargetOverride {
            provider: provider.to_string(),
            package: pkg.to_string(),
            command: (provider == "custom").then(|| pkg.to_string()),
        },
    );
    if provider != "custom" {
        let _ = registry.upsert_user_mapping(&source_name, provider, pkg);
    }
    Ok(())
}

fn cmd_plan(
    registry: &CanonicalRegistry,
    manifest_path: PathBuf,
    target_os: Option<TargetOs>,
    linux_distro: Option<String>,
    modern: bool,
) -> Result<()> {
    let manifest = MoveManifest::load_toml(&manifest_path)?;
    let target_os = target_os.unwrap_or_else(TargetOs::current);
    let distro = parse_linux_distro(linux_distro.as_deref(), target_os);
    let plan = build_plan(&manifest, target_os, distro, modern, registry);

    println!(
        "{} {} -> {}{}",
        "Move Plan".bold().cyan(),
        plan.source_os.to_string().yellow(),
        plan.target_os.to_string().green().bold(),
        if modern {
            "  [现代化工具链优先]"
        } else {
            ""
        }
    );

    println!("\n{}", "【目标机 Preflight 体检】".bold());
    for c in &plan.preflight {
        let icon = if c.ok {
            "✓".green().to_string()
        } else {
            "!".yellow().to_string()
        };
        println!("  {icon} {:<26} {}", c.name, c.detail);
    }

    let install_cnt = plan.count_by_action(StepAction::Install);
    let skip_cnt = plan.count_by_action(StepAction::SkipIncompatible);
    let manual_cnt = plan.count_by_action(StepAction::NeedsManualReview);
    println!(
        "\n【执行计划统计】 自动安装: {}  |  不兼容跳过: {}  |  待人工确认: {}",
        install_cnt.green().bold(),
        skip_cnt.dimmed(),
        manual_cnt.yellow().bold()
    );

    if manual_cnt > 0 {
        println!(
            "提示: 运行 `{}`（TUI 中按 f 筛选 + 按 e 编辑）或 `{}` 快速处理待手动映射项。",
            format!("move review {}", manifest_path.display()).yellow(),
            format!(
                "move resolve {} --target-os {}",
                manifest_path.display(),
                target_os
            )
            .yellow()
        );
    }

    let mut current_stage = 0;
    for step in &plan.steps {
        if step.stage != current_stage {
            current_stage = step.stage;
            println!(
                "\n{}",
                format!(
                    "--- Stage {current_stage}: {} ---",
                    stage_title(current_stage)
                )
                .bold()
                .cyan()
            );
        }
        match step.action {
            StepAction::Install => {
                let cmd = step.command.as_deref().unwrap_or("");
                println!(
                    "  {} {:<22} {}  {}",
                    "[INSTALL]".green(),
                    step.source_name.bold(),
                    cmd.cyan(),
                    format!("({})", step.reason).dimmed()
                );
            }
            StepAction::SkipIncompatible => {
                println!(
                    "  {} {:<22} {}",
                    "[SKIP]   ".dimmed(),
                    step.source_name.dimmed(),
                    step.reason.dimmed()
                );
            }
            StepAction::NeedsManualReview => {
                println!(
                    "  {} {:<22} {}",
                    "[REVIEW] ".yellow(),
                    step.source_name.yellow(),
                    step.reason.yellow()
                );
            }
        }
    }

    Ok(())
}

fn cmd_restore(
    registry: &CanonicalRegistry,
    manifest_path: PathBuf,
    dry_run: bool,
    resume: bool,
    modern: bool,
    state_path: PathBuf,
) -> Result<()> {
    let manifest = MoveManifest::load_toml(&manifest_path)?;
    let target_os = TargetOs::current();
    let distro = LinuxDistro::detect();
    let plan = build_plan(&manifest, target_os, distro, modern, registry);

    println!(
        "{} 目标系统: {} | 待执行步骤: {}{}{}",
        "Move Restore".bold().cyan(),
        target_os.to_string().green(),
        plan.steps.len(),
        if dry_run { " [DRY-RUN]" } else { "" },
        if resume { " [RESUME]" } else { "" }
    );

    let manifest_str = manifest_path.to_string_lossy().to_string();
    let summary = execute_plan(
        &plan,
        &manifest_str,
        &state_path,
        dry_run,
        resume,
        |idx, total, name, status, detail| {
            let tag = match status {
                StepStatus::Succeeded => "✓".green().to_string(),
                StepStatus::Failed => "✗".red().to_string(),
                StepStatus::Skipped => "↷".dimmed().to_string(),
                StepStatus::Pending => "·".dimmed().to_string(),
            };
            match detail {
                Some(d) => println!("  [{idx}/{total}] {tag} {:<24} {d}", name),
                None => println!("  [{idx}/{total}] {tag} {name}"),
            }
        },
    )?;

    println!("\n{}", "【迁移验收报告】".bold());
    println!("  成功: {}", summary.succeeded.green().bold());
    println!("  跳过: {}", summary.skipped.dimmed());
    if summary.resumed_skipped > 0 {
        println!("  断点续传已跳过: {}", summary.resumed_skipped.cyan());
    }
    println!("  失败: {}", summary.failed.red().bold());

    if !summary.failures.is_empty() {
        println!("\n{}", "【失败项明细】".red().bold());
        for (name, err) in &summary.failures {
            println!("  ✗ {name}: {err}");
        }
        println!(
            "\n提示: 修复网络或编译环境后，可运行 `{}` 仅重试失败项。",
            format!("move restore {} --resume", manifest_path.display()).yellow()
        );
    }

    Ok(())
}

fn cmd_map(registry: &mut CanonicalRegistry, query: &str, set: Option<String>) -> Result<()> {
    if let Some(spec) = set {
        let (provider, pkg) = spec
            .split_once(':')
            .context("--set 参数格式应为 provider:package，例如 --set winget:aria2.aria2")?;
        let path = registry.upsert_user_mapping(query, provider.trim(), pkg.trim())?;
        println!(
            "{} 已写入个人映射库: {} -> {}:{}（文件: {}）",
            "✓".green().bold(),
            query.yellow(),
            provider.trim().cyan(),
            pkg.trim().green(),
            path.display()
        );
    }

    let Some(pkg) = registry.lookup(query) else {
        println!(
            "{} 未在映射库中找到 '{}'（共收录 {} 个工具）。可使用 `move map {} --set winget:<包名>` 补充。",
            "!".yellow(),
            query,
            registry.len(),
            query
        );
        return Ok(());
    };

    println!(
        "{} ({}) — {}",
        pkg.id.bold().cyan(),
        query,
        pkg.description.dimmed()
    );
    let rows: [(&str, &Option<String>); 10] = [
        ("macOS (brew)", &pkg.brew),
        ("macOS (brew-cask)", &pkg.brew_cask),
        ("Windows (winget)", &pkg.winget),
        ("Windows (scoop)", &pkg.scoop),
        ("Linux (apt)", &pkg.apt),
        ("Linux (dnf)", &pkg.dnf),
        ("Linux (pacman)", &pkg.pacman),
        ("Cross (uv tool)", &pkg.uv),
        ("Cross (npm -g)", &pkg.npm),
        ("Cross (cargo)", &pkg.cargo),
    ];
    for (label, val) in rows {
        if let Some(v) = val {
            println!("  {:<20} -> {}", label, v.green());
        }
    }
    Ok(())
}

fn parse_linux_distro(raw: Option<&str>, target_os: TargetOs) -> Option<LinuxDistro> {
    if target_os != TargetOs::Linux {
        return None;
    }
    match raw.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("debian" | "ubuntu") => Some(LinuxDistro::DebianUbuntu),
        Some("fedora" | "rhel" | "centos") => Some(LinuxDistro::FedoraRhel),
        Some("arch" | "manjaro") => Some(LinuxDistro::Arch),
        _ => LinuxDistro::detect().or(Some(LinuxDistro::DebianUbuntu)),
    }
}

fn stage_title(stage: u8) -> &'static str {
    match stage {
        1 => "系统包与基础 CLI",
        2 => "语言运行时版本",
        3 => "Python / Node / Rust / Go 全局包与环境",
        4 => "IDE 插件",
        _ => "配置与环境资产",
    }
}
