mod style;
mod update;

use crate::style::{printable, Paint};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use move_core::executor::{execute_plan, ExecuteOptions, StepStatus};
use move_core::manifest::{ItemCategory, MoveManifest, TargetOverride};
use move_core::paths::{
    default_manifest_path, default_move_dir, default_state_path, resolve_input_manifest_path,
    resolve_output_manifest_path,
};
use move_core::planner::{build_plan, ExecSpec, MigrationPlan, PackageTranslator, StepAction};
use move_core::platform::{run_preflight, HostInfo, LinuxDistro, TargetOs};
use move_core::runner::interactive_output;
use move_providers::assets::git_audit::{UnpushedStatus, WorkspaceGitWarning};
use move_providers::{all_providers, collect_local_installed_keys, scan_machine};
use move_registry::{search_local_candidates, CanonicalRegistry};
use move_tui::{run_scan_tui, TuiOutcome};
use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Write};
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
    /// 检测当前机器环境、默认清单目录、可用包管理器、运行时与前置编译链
    Doctor,

    /// 扫描当前机器的最小顶层依赖清单（默认保存到 ~/.move/move-manifest.toml）
    Scan {
        /// 输出文件或文件夹路径（留空默认保存到 ~/.move/move-manifest.toml；传入文件夹会自动存为 <dir>/move-manifest.toml）
        #[arg(short, long)]
        output: Option<PathBuf>,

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

    /// 在 TUI 中打开已有清单进行勾选瘦身与手动映射（留空默认打开 ~/.move/move-manifest.toml，也支持传入文件夹）
    Review {
        /// 清单文件或文件夹路径（可选，默认 ~/.move/move-manifest.toml）
        manifest: Option<PathBuf>,
    },

    /// 逐个处理清单中的「待手动映射」项（支持调用本机包管理器自动搜索候选包）
    Resolve {
        /// 清单文件或文件夹路径（可选，默认 ~/.move/move-manifest.toml）
        manifest: Option<PathBuf>,

        /// 目标操作系统：macos / windows / linux（默认当前系统）
        #[arg(long)]
        target_os: Option<TargetOs>,
    },

    /// 基于清单生成面向目标操作系统的跨平台迁移计划（支持模拟跨系统迁移）
    Plan {
        /// 清单文件或文件夹路径（可选，默认 ~/.move/move-manifest.toml）
        manifest: Option<PathBuf>,

        /// 目标操作系统：macos / windows / linux（默认当前系统）
        #[arg(long)]
        target_os: Option<TargetOs>,

        /// 当目标系统为 linux 时指定发行版：ubuntu / debian / fedora / arch
        #[arg(long)]
        linux_distro: Option<String>,

        /// 开启「现代化工具链优先」模式（例如 pyenv/pipx -> uv, nvm -> fnm）
        #[arg(long)]
        modern: bool,
    },

    /// 在新机器上恢复环境，安装前会请你确认
    Restore {
        /// 清单文件或文件夹路径（可选，默认 ~/.move/move-manifest.toml）
        manifest: Option<PathBuf>,

        /// 跳过安装确认。通过管道或备份文件传入配置时，请加此项并单独恢复对应的自定义命令
        #[arg(short = 'y', long)]
        yes: bool,

        /// 仅演练打印命令，不实际执行安装
        #[arg(long)]
        dry_run: bool,

        /// 断点续传：只跳过上次成功且安装内容未变的步骤
        #[arg(long)]
        resume: bool,

        /// 无人值守。需授权的安装可用 --resume 补装，自定义命令请单独恢复
        #[arg(long)]
        unattended: bool,

        /// 显示详细安装信息
        #[arg(short, long)]
        verbose: bool,

        /// 不跳过本机已检测到的已安装包（强制全部重跑）
        #[arg(long)]
        no_skip_installed: bool,

        /// 开启「现代化工具链优先」模式
        #[arg(long)]
        modern: bool,

        /// 执行状态记录文件路径（默认 ~/.move/state.json）
        #[arg(long)]
        state: Option<PathBuf>,
    },

    /// 查询或写入某软件在 Move 跨平台映射库中的包名（支持 --set provider:pkg）
    Map {
        /// 包名或别名（例如 ripgrep, fd, vscode, uv, python）
        package: String,

        /// 写入个人映射库，格式为 provider:package（例如 --set winget:aria2.aria2）
        #[arg(long)]
        set: Option<String>,
    },

    /// 检查并原地自更新 Move 到最新 GitHub Release（含 SHA256 完整性校验）
    Update {
        /// 仅检查是否有新版本，不下载替换
        #[arg(long)]
        check: bool,

        /// 指定更新到某个版本标签（例如 v0.1.6）
        #[arg(long)]
        version: Option<String>,

        /// 跳过更新前的 [y/N] 确认提示
        #[arg(short = 'y', long)]
        yes: bool,
    },
}

fn main() -> Result<()> {
    update::cleanup_old_binaries();
    let cli = Cli::parse();
    if matches!(
        cli.command,
        Commands::Plan { .. } | Commands::Restore { .. }
    ) {
        move_core::runner::refresh_path();
    }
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
            yes,
            dry_run,
            resume,
            unattended,
            verbose,
            no_skip_installed,
            modern,
            state,
        } => cmd_restore(
            &registry,
            manifest,
            yes,
            dry_run,
            resume,
            unattended,
            verbose,
            no_skip_installed,
            modern,
            state,
        ),
        Commands::Map { package, set } => cmd_map(&mut registry, &package, set),
        Commands::Update {
            check,
            version,
            yes,
        } => update::run_self_update(check, version, yes),
    }
}

fn cmd_doctor(registry: &CanonicalRegistry) -> Result<()> {
    let host = HostInfo::current();
    let default_dir = default_move_dir();
    let default_manifest = default_manifest_path();

    println!(
        "{} {}",
        "Move Doctor".bold().cyan(),
        format!("— {} ({})", host.os, host.arch).dimmed()
    );
    println!(
        "默认数据目录: {}  (默认清单: {} [{}])",
        default_dir.display().to_string().cyan(),
        default_manifest.display(),
        if default_manifest.exists() {
            "已存在".green().to_string()
        } else {
            "尚未生成".dimmed().to_string()
        }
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

fn print_git_warnings(git_warnings: &[WorkspaceGitWarning]) {
    if git_warnings.is_empty() {
        return;
    }
    println!(
        "\n{}",
        "【Git 工作区风险预警（防止换机丢代码）】".red().bold()
    );
    for gw in git_warnings {
        let dirty = gw
            .dirty_files
            .map_or_else(|| "无法确认".into(), |n| n.to_string());
        let unpushed = match gw.unpushed {
            UnpushedStatus::Count(n) => n.to_string(),
            UnpushedStatus::NoUpstream => "无法确认（未设置上游）".into(),
            UnpushedStatus::Unknown => "无法确认（Git 检查失败或上游已不存在）".into(),
        };
        println!(
            "  ⚠ {} (未提交文件: {}, 未推送提交: {})",
            gw.path.display().to_string().yellow(),
            dirty,
            unpushed
        );
    }
}

fn cmd_scan(
    registry: &mut CanonicalRegistry,
    output: Option<PathBuf>,
    use_tui: bool,
    only: Option<Vec<String>>,
    workspace: Option<PathBuf>,
) -> Result<()> {
    let output_path = resolve_output_manifest_path(output.as_deref())?;
    println!(
        "{}",
        "正在并行扫描当前机器的最小顶层依赖清单...".bold().cyan()
    );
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

    // TUI 会占满屏幕，所以 TUI 模式下等退出后再打印 Git 提示。
    if !use_tui {
        print_git_warnings(&report.git_warnings);
    }

    if use_tui {
        match run_scan_tui(&mut manifest, registry)? {
            TuiOutcome::Save => {
                manifest.save_toml(&output_path)?;
                println!(
                    "\n{} 已保存精选清单至:\n  {} （已选 {}/{} 项）",
                    "✓".green().bold(),
                    output_path.display().to_string().cyan().bold(),
                    manifest.selected_count(),
                    manifest.total_count()
                );
                println!(
                    "\n提示: 把该文件拷贝到新电脑（或传入所在文件夹），运行 `{}` 即可重建环境。",
                    "move restore".yellow()
                );
            }
            TuiOutcome::Cancel => {
                println!("\n已取消保存（未写入清单文件）。");
            }
        }
        print_git_warnings(&report.git_warnings);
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

    manifest.save_toml(&output_path)?;
    println!(
        "\n{} 清单已保存至:\n  {}",
        "✓".green().bold(),
        output_path.display().to_string().cyan().bold()
    );
    println!(
        "下一步: 运行 `{}` 进入 TUI 勾选瘦身，或运行 `{}` 预览跨系统计划。",
        "move review".yellow(),
        "move plan --target-os windows".yellow()
    );

    Ok(())
}

fn cmd_review(registry: &mut CanonicalRegistry, manifest: Option<PathBuf>) -> Result<()> {
    let manifest_path = resolve_input_manifest_path(manifest.as_deref())?;
    let mut loaded = MoveManifest::load_toml(&manifest_path)?;
    match run_scan_tui(&mut loaded, registry)? {
        TuiOutcome::Save => {
            loaded.save_toml(&manifest_path)?;
            println!(
                "{} 已更新清单:\n  {} （已选 {}/{} 项）",
                "✓".green().bold(),
                manifest_path.display().to_string().cyan().bold(),
                loaded.selected_count(),
                loaded.total_count()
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
    manifest: Option<PathBuf>,
    target_os: Option<TargetOs>,
) -> Result<()> {
    let manifest_path = resolve_input_manifest_path(manifest.as_deref())?;
    let mut loaded = MoveManifest::load_toml(&manifest_path)?;
    let target_os = target_os.unwrap_or_else(TargetOs::current);
    let can_search_local = target_os == TargetOs::current();

    println!("加载清单: {}", manifest_path.display().to_string().dimmed());

    let review_indices: Vec<usize> = loaded
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.selected)
        .filter(|(_, item)| {
            registry
                .translate(
                    item,
                    loaded.source.os,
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
        let name = loaded.items[*idx].name.clone();
        let src_provider = loaded.items[*idx].provider.clone();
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
            loaded.items[*idx].selected = false;
            changed += 1;
            println!("  -> 已取消迁移 {}\n", name.dimmed());
            continue;
        }

        if let Ok(num) = choice.parse::<usize>() {
            if num >= 1 && num <= candidates.len() {
                let (prov, pkg) = &candidates[num - 1];
                apply_manual_override(&mut loaded, registry, *idx, target_os, prov, pkg)?;
                changed += 1;
                println!("  -> 已映射 {} -> {}:{}\n", name, prov.cyan(), pkg.green());
                continue;
            }
        }

        if let Some((prov, pkg)) = choice.split_once(':') {
            let prov = prov.trim();
            let pkg = pkg.trim();
            if !prov.is_empty() && !pkg.is_empty() {
                apply_manual_override(&mut loaded, registry, *idx, target_os, prov, pkg)?;
                changed += 1;
                if prov == "custom" && !interactive_output() {
                    println!("  -> 已为 {} 设置自定义命令，内容已隐藏。", name);
                } else {
                    println!(
                        "  -> 已映射 {} -> {}:{}\n",
                        name,
                        prov.cyan(),
                        printable(pkg).green()
                    );
                }
                continue;
            }
        }

        println!("  {} 未识别输入，已跳过该项。\n", "!".yellow());
    }

    if changed > 0 {
        loaded.save_toml(&manifest_path)?;
        println!(
            "{} 已保存 {} 项映射决策至:\n  {}",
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

fn prepare_plan(
    registry: &CanonicalRegistry,
    manifest: &MoveManifest,
    target: TargetOs,
    distro: Option<LinuxDistro>,
    modern: bool,
    skip_installed: bool,
) -> MigrationPlan {
    let mut plan = build_plan(manifest, target, distro, modern, registry);
    if target == TargetOs::current() && skip_installed {
        plan.mark_already_installed(&collect_local_installed_keys(registry));
    }
    plan
}

fn print_plan_summary(plan: &MigrationPlan) {
    println!(
        "\n  统计: 可安装 {} 项 | 本机已装跳过 {} 项 | 不兼容跳过 {} 项 | 待手动映射 {} 项 | 缺少工具 {} 项",
        plan.count_by_action(StepAction::Install).green().bold(),
        plan.count_by_action(StepAction::AlreadyInstalled).cyan(),
        plan.count_by_action(StepAction::SkipIncompatible).dimmed(),
        warn_count(plan.count_by_action(StepAction::NeedsManualReview), false),
        warn_count(plan.count_by_action(StepAction::MissingTool), true)
    );
}

fn cmd_plan(
    registry: &CanonicalRegistry,
    manifest: Option<PathBuf>,
    target_os: Option<TargetOs>,
    linux_distro: Option<String>,
    modern: bool,
) -> Result<()> {
    let manifest_path = resolve_input_manifest_path(manifest.as_deref())?;
    let loaded = MoveManifest::load_toml(&manifest_path)?;
    let target_os = target_os.unwrap_or_else(TargetOs::current);
    let distro = parse_linux_distro(linux_distro.as_deref(), target_os);
    let plan = prepare_plan(registry, &loaded, target_os, distro, modern, true);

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
    println!("清单路径: {}", manifest_path.display().to_string().dimmed());

    println!("\n{}", "【目标机 Preflight 体检】".bold());
    print_preflight(&plan);
    if plan.target_linux_distro == Some(LinuxDistro::Ubuntu)
        && TargetOs::current() != TargetOs::Linux
    {
        println!(
            "  按 Ubuntu 24.04 桌面版预览，假定已安装 APT 和 Snap。恢复时会检查本机工具和软件源。"
        );
    }

    print_plan_summary(&plan);
    print_custom_commands(&plan, false);

    if plan.count_by_action(StepAction::NeedsManualReview) > 0 {
        println!(
            "提示: 运行 `{}`（TUI 按 f 筛选 + e 编辑）或 `{}` 处理待手动映射项。",
            format!("move review {}", manifest_path.display()).yellow(),
            format!(
                "move resolve {} --target-os {}",
                manifest_path.display(),
                target_os
            )
            .yellow()
        );
    }

    let mut current_stage = None;
    for step in &plan.steps {
        if current_stage != Some(step.stage) {
            current_stage = Some(step.stage);
            let current_stage = step.stage;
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
                let cmd = match &step.exec {
                    Some(ExecSpec::Shell { .. }) => "自定义命令".to_owned(),
                    _ => printable(&step.command_preview().unwrap_or_default()),
                };
                println!(
                    "  {} {:<22} {}  {}",
                    "[INSTALL]".green(),
                    step.source_name.bold(),
                    cmd.cyan(),
                    format!("({})", step.reason).dimmed()
                );
            }
            StepAction::AlreadyInstalled => {
                println!(
                    "  {} {:<22} {}",
                    "[EXISTS] ".dimmed(),
                    step.source_name.dimmed(),
                    step.reason.dimmed()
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
            StepAction::MissingTool => {
                println!(
                    "  {} {:<22} {}",
                    "[NO TOOL]".red(),
                    step.source_name.red(),
                    step.reason.red()
                );
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_restore(
    registry: &CanonicalRegistry,
    manifest: Option<PathBuf>,
    yes: bool,
    dry_run: bool,
    resume: bool,
    unattended: bool,
    verbose: bool,
    no_skip_installed: bool,
    modern: bool,
    state: Option<PathBuf>,
) -> Result<()> {
    let manifest_path = resolve_input_manifest_path(manifest.as_deref())?;
    let mut retry = format!("move restore \"{}\" --resume", manifest_path.display());
    if modern {
        retry.push_str(" --modern");
    }
    if no_skip_installed {
        retry.push_str(" --no-skip-installed");
    }
    if let Some(path) = &state {
        retry.push_str(&format!(" --state \"{}\"", path.display()));
    }
    let state_path = state.unwrap_or_else(default_state_path);
    if !dry_run {
        // Atomic replacement must never replace the input manifest, a symlink or a device.
        match state_path.symlink_metadata() {
            Ok(meta) => {
                if !meta.is_file() || state_path.canonicalize()? == manifest_path.canonicalize()? {
                    anyhow::bail!("请用 --state 指定独立的普通文件，不能覆盖清单或特殊文件。");
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).context("无法检查恢复进度文件"),
        }
    }
    let loaded = MoveManifest::load_toml(&manifest_path)?;
    let target_os = TargetOs::current();
    if !no_skip_installed {
        println!("{}", "正在比对本机已安装的软件…".dimmed());
    }
    let plan = prepare_plan(
        registry,
        &loaded,
        target_os,
        LinuxDistro::detect(),
        modern,
        !no_skip_installed,
    );
    let to_install = plan.count_by_action(StepAction::Install);
    let manual_review = plan.count_by_action(StepAction::NeedsManualReview);
    let missing_tool = plan.count_by_action(StepAction::MissingTool);

    println!(
        "\n{} 目标系统: {}{}{}",
        "Move Restore".bold().cyan(),
        target_os.to_string().green().bold(),
        if dry_run { " [DRY-RUN]" } else { "" },
        if resume { " [RESUME]" } else { "" }
    );
    println!("  清单路径: {}", manifest_path.display().to_string().cyan());
    println!("  状态文件: {}", state_path.display().to_string().dimmed());
    println!("\n{}", "【本机环境体检】".bold());
    print_preflight(&plan);

    print_plan_summary(&plan);

    let custom_count = print_custom_commands(&plan, unattended);
    if missing_tool > 0 {
        println!("\n{}", "【缺少工具，本次跳过】".red().bold());
        let mut seen = std::collections::BTreeSet::new();
        for step in plan
            .steps
            .iter()
            .filter(|s| s.action == StepAction::MissingTool)
        {
            println!("  ✗ {}", step.source_name);
            seen.insert(step.reason.as_str());
        }
        println!("  {}", "原因与解决办法:".bold());
        for reason in seen {
            println!("    - {}", reason.yellow());
        }
        if custom_count == 0 {
            println!("  装好工具后，再次运行 `{}` 即可补装。", retry.yellow());
        }
    }

    if manual_review > 0 {
        println!(
            "\n有 {manual_review} 项待手动映射，请运行 `move resolve \"{}\"` 选择对应软件。",
            manifest_path.display()
        );
    }

    if unattended {
        println!("\n无人值守模式会跳过需要密码的 Homebrew 和 sudo 安装，也不会运行自定义命令。");
        println!("请保持电脑唤醒并联网。第三方安装程序仍可能弹窗。");
    }

    if to_install == 0 && !dry_run {
        if missing_tool > 0 || manual_review > 0 {
            return restore_result(0, missing_tool, manual_review, 0);
        } else {
            println!(
                "\n{} 所有可安装项目均已就绪，无需执行安装。",
                "✓".green().bold()
            );
        }
        return Ok(());
    }

    let bootstrap = bootstrap_names(&plan);
    if !bootstrap.is_empty() {
        println!(
            "\n将先自动补装后面要用的工具: {}",
            bootstrap.join(", ").cyan()
        );
    }

    if !dry_run && custom_count > 0 {
        println!("自定义命令如需读入备份，请先取消勾选，之后单独恢复并重新提供备份。");
    }
    let mut has_backup_input = false;
    if !dry_run && !unattended && custom_count > 0 && !io::stdin().is_terminal() {
        anyhow::ensure!(
            yes,
            "清单含自定义命令。请先用 move plan 核对内容，再用 move restore -y 单独恢复接收配置的命令。"
        );
        has_backup_input = has_redirected_input()?;
        anyhow::ensure!(
            to_install == 1 || !has_backup_input,
            "多项安装不能共用一份输入。请只勾选接收配置的自定义命令，单独恢复。"
        );
    }

    if !dry_run && !yes {
        println!();
        let question = if unattended {
            anyhow::ensure!(
                io::stdin().is_terminal(),
                "请先核对清单。在非交互终端进行无人值守恢复时，请加 -y 确认安装。"
            );
            if resume {
                "确认继续无人值守恢复？安装内容未变的成功项会跳过。".to_string()
            } else {
                "确认开始无人值守恢复？".to_string()
            }
        } else if resume {
            "确认继续恢复？安装内容未变的成功项会跳过。".to_string()
        } else if custom_count == 0 {
            format!("确认安装这 {to_install} 项？")
        } else {
            format!(
                "确认安装这 {to_install} 项（含 {} 条自定义命令）？",
                custom_count
            )
        };
        if !confirm_prompt(&question)? {
            println!("已取消安装（未对系统做任何改动）。");
            return Ok(());
        }
    }

    println!();
    let manifest_str = manifest_path.to_string_lossy().to_string();
    #[cfg(unix)]
    if unattended && !dry_run {
        move_core::runner::forward_install_interrupts()?;
    }
    let summary = execute_plan(
        &plan,
        &manifest_str,
        &state_path,
        ExecuteOptions {
            dry_run,
            resume,
            unattended,
            has_backup_input,
            verbose,
        },
        |idx, total, name, status, detail| match status {
            StepStatus::Running => {
                if verbose {
                    println!(
                        "  [{idx}/{total}] {} {} ({})",
                        "▶".cyan(),
                        name.bold(),
                        printable(detail.unwrap_or("")).dimmed()
                    );
                } else if unattended {
                    println!("  [{idx}/{total}] {} 正在安装 {name}", "⏳".cyan());
                } else {
                    print!(
                        "  [{idx}/{total}] {} 正在安装 {:<24} ... ",
                        "⏳".cyan(),
                        name
                    );
                    let _ = io::stdout().flush();
                }
            }
            StepStatus::Planned => {
                println!(
                    "  [{idx}/{total}] {} {:<24} {}",
                    "→".cyan(),
                    name,
                    printable(detail.unwrap_or("")).cyan()
                );
            }
            StepStatus::Succeeded => {
                if verbose || unattended {
                    println!("  [{idx}/{total}] {} {} 安装完成", "✓".green(), name);
                } else {
                    println!("{}", "成功 ✓".green());
                }
            }
            StepStatus::Failed => {
                if verbose || unattended {
                    println!(
                        "  [{idx}/{total}] {} {} 失败: {}",
                        "✗".red(),
                        name,
                        detail.unwrap_or("").red()
                    );
                } else {
                    println!("{} ({})", "失败 ✗".red(), detail.unwrap_or("").red());
                }
            }
            StepStatus::Skipped => {
                println!(
                    "  [{idx}/{total}] {} {:<24} {}",
                    "↷".dimmed(),
                    name.dimmed(),
                    detail.unwrap_or("").dimmed()
                );
            }
            StepStatus::Pending => {}
        },
    )?;

    if dry_run {
        println!("\n{}", "【演练结果】未执行安装".bold());
        println!("  计划安装: {}", summary.planned.cyan().bold());
    } else {
        println!("\n{}", "【迁移验收报告】".bold());
        println!("  成功安装: {}", summary.succeeded.green().bold());
        println!("  安装失败: {}", summary.failed.red().bold());
    }
    if summary.already_installed > 0 {
        println!("  本机已装跳过: {}", summary.already_installed.cyan());
    }
    if summary.resumed_skipped > 0 {
        println!("  断点续传跳过: {}", summary.resumed_skipped.cyan());
    }
    if summary.skipped > 0 {
        println!("  其他跳过: {}", summary.skipped.dimmed());
    }

    if !summary.failures.is_empty() {
        println!("\n{}", "【失败项明细】".red().bold());
        for (name, err) in &summary.failures {
            println!("  ✗ {name}: {err}");
        }
    }
    if !summary.deferred.is_empty() {
        println!(
            "\n{}",
            format!("【留待补装】共 {} 项", summary.deferred.len())
                .yellow()
                .bold()
        );
        for (name, reason) in &summary.deferred {
            println!("  ↷ {name}  {reason}");
        }
    }
    if !dry_run && (!summary.failures.is_empty() || !summary.deferred.is_empty()) {
        if custom_count > 0 {
            println!(
                "\n补装软件或授权前，请先用 move review 取消勾选自定义命令，再运行 `{}`。",
                retry.yellow()
            );
            println!("恢复自定义命令时，请单独勾选一条并核对内容。无需输入的命令请不加 --resume，另用 --state 指定新的进度文件。");
            println!(
                "如需读入配置，请检查备份有效后重新提供备份，例如 `{} -y < backup.conf`。",
                retry.yellow()
            );
        } else {
            println!("\n核对上述项目后，运行 `{}` 继续恢复。", retry.yellow());
        }
    }

    if dry_run {
        return Ok(());
    }
    restore_result(
        summary.failed,
        missing_tool,
        manual_review,
        summary.deferred.len(),
    )
}

fn restore_result(failed: usize, missing: usize, manual: usize, deferred: usize) -> Result<()> {
    let problems = [
        (failed, "安装失败"),
        (missing, "缺少工具"),
        (manual, "待手动映射"),
        (deferred, "留待补装"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, reason)| format!("{count} 项{reason}"))
    .collect::<Vec<_>>();
    if !problems.is_empty() {
        anyhow::bail!("恢复未完成，{}。", problems.join("，"));
    }
    Ok(())
}

/// Problem counters: highlighted only when non-zero, so a clean plan shows no red/yellow.
fn warn_count(n: usize, red: bool) -> String {
    match (n, red) {
        (0, _) => n.dimmed().to_string(),
        (_, true) => n.red().bold().to_string(),
        (_, false) => n.yellow().bold().to_string(),
    }
}

/// Tools Move installs first because later steps need them (stage 0).
fn bootstrap_names(plan: &MigrationPlan) -> Vec<&str> {
    plan.steps
        .iter()
        .filter(|s| s.source_provider == "bootstrap" && s.action == StepAction::Install)
        .map(|s| s.source_name.as_str())
        .collect()
}

fn print_preflight(plan: &MigrationPlan) {
    for c in &plan.preflight {
        let icon = if c.ok {
            "✓".green().to_string()
        } else {
            "!".yellow().to_string()
        };
        println!("  {icon} {:<26} {}", c.name, c.detail);
        if let (false, Some(hint)) = (c.ok, &c.fix_hint) {
            println!("    {} {}", "修复:".yellow(), hint.cyan());
        }
    }
}

fn print_custom_commands(plan: &MigrationPlan, unattended: bool) -> usize {
    let commands: Vec<_> = plan
        .steps
        .iter()
        .filter(|s| s.action == StepAction::Install)
        .filter_map(|s| match &s.exec {
            Some(ExecSpec::Shell { command }) => Some((&s.source_name, command)),
            _ => None,
        })
        .collect();
    if commands.is_empty() || unattended {
        return commands.len();
    }
    println!(
        "\n{}",
        format!(
            "【注意】以下 {} 项使用自定义命令，请确认来源可信。",
            commands.len()
        )
        .yellow()
        .bold()
    );
    let visible = interactive_output();
    for (name, command) in &commands {
        if visible {
            println!(
                "  {} {}  ({})",
                "$".yellow(),
                printable(command).yellow(),
                printable(name)
            );
        } else {
            println!("  - {}", printable(name));
        }
    }
    if !visible {
        println!("  命令内容已隐藏，可在交互式终端运行 `move plan` 查看。");
    }
    commands.len()
}

// Batch jobs can run several commands with no input (/dev/null). Never read
// from an open pipe to test for data, as its writer may be waiting for us.
#[cfg(unix)]
fn has_redirected_input() -> io::Result<bool> {
    use std::os::{fd::AsFd, unix::fs::FileTypeExt};
    let input = std::fs::File::from(io::stdin().as_fd().try_clone_to_owned()?);
    Ok(!input.metadata()?.file_type().is_char_device())
}

#[cfg(windows)]
fn has_redirected_input() -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_CHAR};
    let stdin = io::stdin();
    // SAFETY: GetFileType only inspects the borrowed handle. NUL is a character device.
    Ok(unsafe { GetFileType(stdin.as_raw_handle()) } != FILE_TYPE_CHAR)
}

fn confirm_prompt(question: &str) -> Result<bool> {
    print!("{} {} ", question.bold().yellow(), "[y/N]:".bold());
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let ans = input.trim().to_ascii_lowercase();
    Ok(ans == "y" || ans == "yes")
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
    let rows: [(&str, &Option<String>); 13] = [
        ("macOS (brew)", &pkg.brew),
        ("macOS (brew-cask)", &pkg.brew_cask),
        ("Windows (winget)", &pkg.winget),
        ("Windows (scoop)", &pkg.scoop),
        ("Linux (apt)", &pkg.apt),
        ("Ubuntu (apt)", &pkg.ubuntu_apt),
        ("Ubuntu (snap)", &pkg.snap),
        ("Linux (dnf)", &pkg.dnf),
        ("Linux (pacman)", &pkg.pacman),
        ("Cross (uv tool)", &pkg.uv),
        ("Linux (pipx)", &pkg.pipx),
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
        Some("ubuntu") => Some(LinuxDistro::Ubuntu),
        Some("debian") => Some(LinuxDistro::DebianUbuntu),
        Some("fedora" | "rhel" | "centos") => Some(LinuxDistro::FedoraRhel),
        Some("arch" | "manjaro") => Some(LinuxDistro::Arch),
        _ => LinuxDistro::detect().or(Some(LinuxDistro::DebianUbuntu)),
    }
}

fn stage_title(stage: u8) -> &'static str {
    match stage {
        0 => "前置工具",
        1 => "系统包与基础 CLI",
        2 => "语言运行时版本",
        3 => "Python / Node / Rust / Go 全局包与环境",
        4 => "IDE 插件",
        _ => "配置与环境资产",
    }
}
