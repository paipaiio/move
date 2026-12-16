use anyhow::Result;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use move_core::manifest::{ItemCategory, MoveManifest, PackageItem, TargetOverride};
use move_core::planner::{PackageTranslator, PlanStep, StepAction};
use move_core::platform::{LinuxDistro, TargetOs};
use move_registry::{
    build_install_command, search_local_candidates, suggested_providers_for_os, CanonicalRegistry,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::{Frame, Terminal};
use std::io::{self, IsTerminal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiOutcome {
    Save,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivePane {
    Categories,
    Items,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CategoryFilter {
    All,
    Category(ItemCategory),
    Conda,
}

impl CategoryFilter {
    fn all_tabs() -> &'static [CategoryFilter] {
        &[
            Self::All,
            Self::Category(ItemCategory::SystemPackage),
            Self::Category(ItemCategory::Runtime),
            Self::Category(ItemCategory::PythonPackage),
            Self::Conda,
            Self::Category(ItemCategory::NodePackage),
            Self::Category(ItemCategory::LangTool),
            Self::Category(ItemCategory::IdeExtension),
        ]
    }

    fn label(&self) -> &'static str {
        match self {
            Self::All => "全部项目",
            Self::Conda => "Conda 环境",
            Self::Category(c) => c.display_name(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Package(usize),
    Conda(usize),
}

impl Entry {
    fn selected(self, manifest: &MoveManifest) -> bool {
        match self {
            Self::Package(i) => manifest.items[i].selected,
            Self::Conda(i) => manifest.conda_envs[i].selected,
        }
    }

    fn set_selected(self, manifest: &mut MoveManifest, value: bool) {
        match self {
            Self::Package(i) => manifest.items[i].selected = value,
            Self::Conda(i) => manifest.conda_envs[i].selected = value,
        }
    }
}

struct MappingModal {
    item_idx: usize,
    target_os: TargetOs,
    providers: Vec<String>,
    provider_idx: usize,
    input: String,
    save_to_user_registry: bool,
    candidates: Vec<(String, String)>,
    search_hint: Option<String>,
}

struct TuiState<'a> {
    manifest: &'a mut MoveManifest,
    registry: &'a mut CanonicalRegistry,
    active_pane: ActivePane,
    cat_state: ListState,
    table_state: TableState,
    preview_target_os: TargetOs,
    preview_linux_distro: LinuxDistro,
    prefer_modern: bool,
    only_manual_review: bool,
    search_active: bool,
    search_query: String,
    dirty: bool,
    show_help: bool,
    confirm_quit: bool,
    modal: Option<MappingModal>,
    status_msg: String,
    header_area: Rect,
    left_area: Rect,
    middle_area: Rect,
}

impl<'a> TuiState<'a> {
    fn new(manifest: &'a mut MoveManifest, registry: &'a mut CanonicalRegistry) -> Self {
        let mut cat_state = ListState::default();
        cat_state.select(Some(0));

        let mut table_state = TableState::default();
        if manifest.total_count() > 0 {
            table_state.select(Some(0));
        }

        let preview_target_os = match manifest.source.os {
            TargetOs::Macos => TargetOs::Windows,
            TargetOs::Windows => TargetOs::Macos,
            TargetOs::Linux => TargetOs::Macos,
        };

        Self {
            manifest,
            registry,
            active_pane: ActivePane::Items,
            cat_state,
            table_state,
            preview_target_os,
            preview_linux_distro: LinuxDistro::DebianUbuntu,
            prefer_modern: false,
            only_manual_review: false,
            search_active: false,
            search_query: String::new(),
            dirty: false,
            show_help: false,
            confirm_quit: false,
            modal: None,
            status_msg: "就绪：↑↓ 移动，←→/Tab/右键 切区，/ 搜索，t 切平台，? 查看完整帮助".into(),
            header_area: Rect::default(),
            left_area: Rect::default(),
            middle_area: Rect::default(),
        }
    }

    fn current_filter(&self) -> CategoryFilter {
        let idx = self.cat_state.selected().unwrap_or(0);
        CategoryFilter::all_tabs()
            .get(idx)
            .copied()
            .unwrap_or(CategoryFilter::All)
    }

    fn toggle_active_pane(&mut self) {
        self.active_pane = match self.active_pane {
            ActivePane::Categories => ActivePane::Items,
            ActivePane::Items => ActivePane::Categories,
        };
    }

    fn linux_distro_label(&self) -> &'static str {
        match self.preview_linux_distro {
            LinuxDistro::Ubuntu => "ubuntu",
            LinuxDistro::DebianUbuntu | LinuxDistro::Unknown => "debian/apt",
            LinuxDistro::FedoraRhel => "fedora/dnf",
            LinuxDistro::Arch => "arch/pacman",
        }
    }

    fn entries(&self, filter: CategoryFilter) -> impl Iterator<Item = Entry> + '_ {
        let packages = self
            .manifest
            .items
            .iter()
            .enumerate()
            .filter_map(move |(i, item)| {
                (filter == CategoryFilter::All || filter == CategoryFilter::Category(item.category))
                    .then_some(Entry::Package(i))
            });
        let envs = match filter {
            CategoryFilter::All | CategoryFilter::Conda => self.manifest.conda_envs.len(),
            _ => 0,
        };
        packages.chain((0..envs).map(Entry::Conda))
    }

    fn preview(&self, item: &PackageItem, os: TargetOs) -> PlanStep {
        self.registry.translate(
            item,
            self.manifest.source.os,
            os,
            Some(self.preview_linux_distro),
            self.prefer_modern,
        )
    }

    fn needs_mapping(&self, item: &PackageItem) -> bool {
        self.preview(item, self.preview_target_os).action == StepAction::NeedsManualReview
    }

    fn filtered_indices(&self) -> Vec<Entry> {
        let query = self.search_query.trim().to_ascii_lowercase();
        let matches = |s: &str| query.is_empty() || s.to_ascii_lowercase().contains(&query);
        self.entries(self.current_filter())
            .filter(|entry| match *entry {
                Entry::Conda(i) => {
                    !self.only_manual_review
                        && (matches(&self.manifest.conda_envs[i].name) || matches("conda-env"))
                }
                Entry::Package(i) => {
                    let item = &self.manifest.items[i];
                    (matches(&item.name) || matches(&item.provider))
                        && (!self.only_manual_review || self.needs_mapping(item))
                }
            })
            .collect()
    }

    fn count_for_filter(&self, filter: CategoryFilter) -> (usize, usize) {
        self.entries(filter).fold((0, 0), |(selected, total), e| {
            (selected + usize::from(e.selected(self.manifest)), total + 1)
        })
    }

    fn manual_review_count(&self) -> usize {
        self.manifest
            .items
            .iter()
            .filter(|item| item.selected && self.needs_mapping(item))
            .count()
    }

    fn clamp_item_selection(&mut self) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.table_state.select(None);
        } else {
            let cur = self.table_state.selected().unwrap_or(0);
            self.table_state.select(Some(cur.min(len - 1)));
        }
    }

    fn move_category(&mut self, delta: isize) {
        let len = CategoryFilter::all_tabs().len();
        let cur = self.cat_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.cat_state.select(Some(next));
        self.clamp_item_selection();
    }

    fn move_item(&mut self, delta: isize) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.table_state.select(None);
            return;
        }
        let cur = self.table_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.table_state.select(Some(next));
    }

    fn selected_entry(&self) -> Option<Entry> {
        let indices = self.filtered_indices();
        let pos = self.table_state.selected()?;
        indices.get(pos).copied()
    }

    fn toggle_current_item(&mut self) {
        if let Some(entry) = self.selected_entry() {
            entry.set_selected(self.manifest, !entry.selected(self.manifest));
            self.dirty = true;
        }
    }

    fn toggle_current_category_all(&mut self) {
        let indices = self.filtered_indices();
        if indices.is_empty() {
            return;
        }
        let all_selected = indices.iter().all(|entry| entry.selected(self.manifest));
        for idx in indices {
            idx.set_selected(self.manifest, !all_selected);
        }
        self.dirty = true;
    }

    fn set_all_in_view(&mut self, value: bool) {
        let indices = self.filtered_indices();
        if !indices.is_empty() {
            self.dirty = true;
        }
        for idx in indices {
            idx.set_selected(self.manifest, value);
        }
    }

    fn cycle_target_os(&mut self) {
        self.preview_target_os = match self.preview_target_os {
            TargetOs::Macos => TargetOs::Windows,
            TargetOs::Windows => TargetOs::Linux,
            TargetOs::Linux => TargetOs::Macos,
        };
        self.clamp_item_selection();
        let extra = if self.preview_target_os == TargetOs::Linux {
            format!(" ({}, 按 d 切换发行版)", self.linux_distro_label())
        } else {
            String::new()
        };
        self.status_msg = format!(
            "已切换目标平台 -> {}{extra}（待手动映射: {} 项）",
            self.preview_target_os,
            self.manual_review_count()
        );
    }

    fn cycle_linux_distro(&mut self) {
        if self.preview_target_os != TargetOs::Linux {
            self.preview_target_os = TargetOs::Linux;
        } else {
            self.preview_linux_distro = match self.preview_linux_distro {
                LinuxDistro::DebianUbuntu | LinuxDistro::Unknown => LinuxDistro::Ubuntu,
                LinuxDistro::Ubuntu => LinuxDistro::FedoraRhel,
                LinuxDistro::FedoraRhel => LinuxDistro::Arch,
                LinuxDistro::Arch => LinuxDistro::DebianUbuntu,
            };
        }
        self.clamp_item_selection();
        self.status_msg = format!(
            "Linux 发行版预览已切换 -> {}（待手动映射: {} 项）",
            self.linux_distro_label(),
            self.manual_review_count()
        );
    }

    fn open_mapping_modal(&mut self) {
        let real_idx = match self.selected_entry() {
            Some(Entry::Package(idx)) => idx,
            Some(Entry::Conda(_)) => {
                self.status_msg = "Conda 环境按原名恢复，无需手动映射。按空格选择是否迁移。".into();
                return;
            }
            None => return,
        };
        let providers: Vec<String> = suggested_providers_for_os(self.preview_target_os)
            .iter()
            .map(|s| (*s).to_string())
            .collect();

        let item = &self.manifest.items[real_idx];
        let (provider_idx, input) =
            if let Some(ov) = item.target_overrides.get(&self.preview_target_os) {
                let p_idx = providers
                    .iter()
                    .position(|p| p == &ov.provider)
                    .unwrap_or(0);
                let txt = ov.command.clone().unwrap_or_else(|| ov.package.clone());
                (p_idx, txt)
            } else {
                (0, item.name.clone())
            };

        self.modal = Some(MappingModal {
            item_idx: real_idx,
            target_os: self.preview_target_os,
            providers,
            provider_idx,
            input,
            save_to_user_registry: true,
            candidates: Vec::new(),
            search_hint: None,
        });
    }

    fn search_candidates_in_modal(&mut self) {
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        if modal.target_os != TargetOs::current() {
            modal.search_hint = Some(format!(
                "当前本机是 {}，本地搜包仅在目标系统为本机时可用（异机请直接输入包名或在新机运行 `move resolve`）",
                TargetOs::current()
            ));
            return;
        }
        let query = modal.input.trim().to_string();
        let found = search_local_candidates(&query);
        if found.is_empty() {
            modal.search_hint = Some(format!("未在本机包管理器中搜到 '{query}' 的候选包"));
            modal.candidates.clear();
        } else {
            modal.search_hint = Some(format!(
                "找到 {} 个候选，按数字 1-{} 直接填入",
                found.len(),
                found.len()
            ));
            modal.candidates = found;
        }
    }

    fn confirm_modal(&mut self) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        let value = modal.input.trim().to_string();
        if value.is_empty() {
            self.status_msg = "目标包名不能为空，已取消修改".into();
            return;
        }
        let provider = modal.providers[modal.provider_idx].clone();
        let command = if provider == "custom" {
            Some(value.clone())
        } else {
            None
        };

        let source_name = self.manifest.items[modal.item_idx].name.clone();
        self.manifest.items[modal.item_idx].selected = true;
        self.manifest.items[modal.item_idx].target_overrides.insert(
            modal.target_os,
            TargetOverride {
                provider: provider.clone(),
                package: value.clone(),
                command,
            },
        );

        let mut msg = format!("已设置映射: {source_name} -> {provider}:{value}");
        if modal.save_to_user_registry && provider != "custom" {
            match self
                .registry
                .upsert_user_mapping(&source_name, &provider, &value)
            {
                Ok(_) => msg.push_str("（已记住到个人映射库）"),
                Err(e) => msg.push_str(&format!("（写入个人映射库失败: {e}）")),
            }
        }
        self.status_msg = msg;
        self.dirty = true;
        self.clamp_item_selection();
    }
}

pub fn run_scan_tui(
    manifest: &mut MoveManifest,
    registry: &mut CanonicalRegistry,
) -> Result<TuiOutcome> {
    anyhow::ensure!(
        io::stdin().is_terminal() && move_core::runner::interactive_output(),
        "请在交互式终端中审阅清单。输出重定向或自动化运行时，请用 `move plan` 查看计划。"
    );
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut state = TuiState::new(manifest, registry);
    let result = event_loop(&mut terminal, &mut state);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;

    result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut TuiState<'_>,
) -> Result<TuiOutcome> {
    loop {
        terminal.draw(|f| draw_ui(f, state))?;

        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if state.confirm_quit {
                    match key.code {
                        KeyCode::Char('s') => return Ok(TuiOutcome::Save),
                        KeyCode::Char('q') => return Ok(TuiOutcome::Cancel),
                        KeyCode::Esc | KeyCode::Char('c') => state.confirm_quit = false,
                        _ => {}
                    }
                } else if state.show_help {
                    if matches!(
                        key.code,
                        KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter
                    ) {
                        state.show_help = false;
                    }
                } else if state.modal.is_some() {
                    handle_modal_key(state, key);
                } else if state.search_active {
                    handle_search_key(state, key);
                } else if let Some(outcome) = handle_main_key(state, key) {
                    return Ok(outcome);
                }
            }
            Event::Mouse(mouse)
                if state.modal.is_none() && !state.show_help && !state.confirm_quit =>
            {
                handle_mouse(state, mouse);
            }
            _ => {}
        }
    }
}

fn handle_search_key(state: &mut TuiState<'_>, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            state.search_active = false;
            state.search_query.clear();
            state.clamp_item_selection();
            state.status_msg = "已清空搜索过滤".into();
        }
        KeyCode::Enter => {
            state.search_active = false;
            state.active_pane = ActivePane::Items;
            state.clamp_item_selection();
            if state.search_query.trim().is_empty() {
                state.status_msg = "搜索已清空".into();
            } else {
                state.status_msg = format!(
                    "已锁定搜索 '{}'（按 / 修改，按 Esc 清除）",
                    state.search_query
                );
            }
        }
        KeyCode::Backspace => {
            state.search_query.pop();
            state.clamp_item_selection();
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.search_query.clear();
            state.clamp_item_selection();
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.search_query.push(c);
            state.clamp_item_selection();
        }
        _ => {}
    }
}

fn handle_main_key(state: &mut TuiState<'_>, key: KeyEvent) -> Option<TuiOutcome> {
    match key.code {
        KeyCode::Esc => {
            if !state.search_query.is_empty() {
                state.search_query.clear();
                state.clamp_item_selection();
                state.status_msg = "已清除搜索过滤".into();
                return None;
            }
            if state.dirty {
                state.confirm_quit = true;
                return None;
            }
            return Some(TuiOutcome::Cancel);
        }
        KeyCode::Char('q') => {
            if state.dirty {
                state.confirm_quit = true;
                return None;
            }
            return Some(TuiOutcome::Cancel);
        }
        KeyCode::Char('?') => {
            state.show_help = true;
        }
        KeyCode::Char('s') => return Some(TuiOutcome::Save),

        KeyCode::Char('/') => {
            state.search_active = true;
            state.active_pane = ActivePane::Items;
            state.status_msg = "搜索名称或来源，Enter 确认，Esc 清空".into();
        }

        // Horizontal keys / Tab switch focus between Left Categories and Middle Items
        KeyCode::Left | KeyCode::Char('h') => {
            state.active_pane = ActivePane::Categories;
        }
        KeyCode::Right | KeyCode::Char('l') => {
            state.active_pane = ActivePane::Items;
            state.clamp_item_selection();
        }
        KeyCode::Tab | KeyCode::BackTab => {
            state.toggle_active_pane();
            state.clamp_item_selection();
        }

        // Vertical keys ALWAYS move up/down inside the focused pane
        KeyCode::Up | KeyCode::Char('k') => match state.active_pane {
            ActivePane::Categories => state.move_category(-1),
            ActivePane::Items => state.move_item(-1),
        },
        KeyCode::Down | KeyCode::Char('j') => match state.active_pane {
            ActivePane::Categories => state.move_category(1),
            ActivePane::Items => state.move_item(1),
        },
        KeyCode::PageDown if state.active_pane == ActivePane::Items => {
            state.move_item(10);
        }
        KeyCode::PageUp if state.active_pane == ActivePane::Items => {
            state.move_item(-10);
        }

        KeyCode::Enter => match state.active_pane {
            ActivePane::Categories => {
                state.active_pane = ActivePane::Items;
                state.clamp_item_selection();
            }
            ActivePane::Items => match state.selected_entry() {
                Some(Entry::Package(i)) if state.needs_mapping(&state.manifest.items[i]) => {
                    state.open_mapping_modal()
                }
                _ => state.toggle_current_item(),
            },
        },

        KeyCode::Char(' ') => match state.active_pane {
            ActivePane::Categories => state.toggle_current_category_all(),
            ActivePane::Items => state.toggle_current_item(),
        },
        KeyCode::Char('e') => {
            state.active_pane = ActivePane::Items;
            state.open_mapping_modal();
        }
        KeyCode::Char('f') => {
            state.only_manual_review = !state.only_manual_review;
            state.clamp_item_selection();
            state.status_msg = if state.only_manual_review {
                "筛选模式: 仅显示「待手动映射」项（按 e 逐个处理，再按 f 恢复全部）".into()
            } else {
                "已恢复显示全部项目".into()
            };
        }
        KeyCode::Char('a') => state.set_all_in_view(true),
        KeyCode::Char('n') => state.set_all_in_view(false),
        KeyCode::Char('t') => state.cycle_target_os(),
        KeyCode::Char('d') => state.cycle_linux_distro(),
        KeyCode::Char('m') => {
            state.prefer_modern = !state.prefer_modern;
            state.status_msg = if state.prefer_modern {
                "已开启「现代工具链优先」(uv / fnm)".into()
            } else {
                "已切换回「原样优先」模式".into()
            };
        }
        _ => {}
    }
    None
}

fn handle_mouse(state: &mut TuiState<'_>, mouse: MouseEvent) {
    let col = mouse.column;
    let row = mouse.row;
    let in_left = rect_contains(state.left_area, col, row);
    let in_mid = rect_contains(state.middle_area, col, row);

    match mouse.kind {
        MouseEventKind::Down(MouseButton::Right) => {
            state.toggle_active_pane();
            state.status_msg = match state.active_pane {
                ActivePane::Categories => "鼠标右键已切换焦点 -> 左侧「资产分类」".into(),
                ActivePane::Items => "鼠标右键已切换焦点 -> 中间「项目列表」".into(),
            };
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if rect_contains(state.header_area, col, row) {
                state.cycle_target_os();
            } else if in_left {
                state.active_pane = ActivePane::Categories;
                let inner_row = row.saturating_sub(state.left_area.y + 1) as usize;
                let offset = state.cat_state.offset();
                let target = offset + inner_row;
                if target < CategoryFilter::all_tabs().len() {
                    state.cat_state.select(Some(target));
                    state.clamp_item_selection();
                }
            } else if in_mid {
                state.active_pane = ActivePane::Items;
                let table_data_y = state.middle_area.y + 2;
                if row >= table_data_y {
                    let inner_row = (row - table_data_y) as usize;
                    let offset = state.table_state.offset();
                    let target = offset + inner_row;
                    let len = state.filtered_indices().len();
                    if target < len {
                        let already_selected = state.table_state.selected() == Some(target);
                        let clicked_checkbox = col <= state.middle_area.x + 5;
                        state.table_state.select(Some(target));
                        if already_selected || clicked_checkbox {
                            state.toggle_current_item();
                        }
                    }
                }
            }
        }
        MouseEventKind::ScrollUp => {
            if in_left {
                state.active_pane = ActivePane::Categories;
                state.move_category(-1);
            } else if in_mid {
                state.active_pane = ActivePane::Items;
                state.move_item(-1);
            }
        }
        MouseEventKind::ScrollDown => {
            if in_left {
                state.active_pane = ActivePane::Categories;
                state.move_category(1);
            } else if in_mid {
                state.active_pane = ActivePane::Items;
                state.move_item(1);
            }
        }
        _ => {}
    }
}

fn handle_modal_key(state: &mut TuiState<'_>, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            state.modal = None;
            state.status_msg = "已取消手动映射编辑".into();
        }
        KeyCode::Enter => {
            state.confirm_modal();
        }
        KeyCode::Tab | KeyCode::Right | KeyCode::Down => {
            if let Some(m) = state.modal.as_mut() {
                m.provider_idx = (m.provider_idx + 1) % m.providers.len();
            }
        }
        KeyCode::BackTab | KeyCode::Left | KeyCode::Up => {
            if let Some(m) = state.modal.as_mut() {
                let n = m.providers.len();
                m.provider_idx = (m.provider_idx + n - 1) % n;
            }
        }
        KeyCode::Backspace => {
            if let Some(m) = state.modal.as_mut() {
                m.input.pop();
            }
        }
        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.search_candidates_in_modal();
        }
        KeyCode::Char('g') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(m) = state.modal.as_mut() {
                m.save_to_user_registry = !m.save_to_user_registry;
            }
        }
        KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(m) = state.modal.take() {
                let name = state.manifest.items[m.item_idx].name.clone();
                state.manifest.items[m.item_idx].selected = false;
                state.dirty = true;
                state.status_msg = format!("已跳过并不再迁移: {name}");
                state.clamp_item_selection();
            }
        }
        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(m) = state.modal.take() {
                let name = state.manifest.items[m.item_idx].name.clone();
                state.manifest.items[m.item_idx]
                    .target_overrides
                    .remove(&m.target_os);
                state.dirty = true;
                state.status_msg = format!("已清除 {name} 在 {} 上的自定义覆盖", m.target_os);
            }
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(m) = state.modal.as_mut() {
                m.input.clear();
            }
        }
        KeyCode::Char(c)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                && ('1'..='6').contains(&c)
                && state
                    .modal
                    .as_ref()
                    .is_some_and(|m| !m.candidates.is_empty()) =>
        {
            if let Some(m) = state.modal.as_mut() {
                let idx = (c as u8 - b'1') as usize;
                if let Some((prov, pkg)) = m.candidates.get(idx).cloned() {
                    if let Some(p_idx) = m.providers.iter().position(|p| p == &prov) {
                        m.provider_idx = p_idx;
                    }
                    m.input = pkg;
                    m.search_hint = Some(format!("已填入候选 #{}: {prov}", idx + 1));
                }
            }
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(m) = state.modal.as_mut() {
                m.input.push(c);
            }
        }
        _ => {}
    }
}

fn rect_contains(r: Rect, col: u16, row: u16) -> bool {
    col >= r.x
        && col < r.x.saturating_add(r.width)
        && row >= r.y
        && row < r.y.saturating_add(r.height)
}

fn draw_ui(f: &mut Frame, state: &mut TuiState<'_>) {
    let wide = f.area().width >= 110;

    if wide {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(10),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(f.area());

        state.header_area = rows[0];
        draw_header(f, rows[0], state);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(20),
                Constraint::Percentage(48),
                Constraint::Percentage(32),
            ])
            .split(rows[1]);

        state.left_area = cols[0];
        state.middle_area = cols[1];

        draw_categories(f, cols[0], state);
        draw_items_table(f, cols[1], state);
        draw_inspector(f, cols[2], state);
        draw_status_line(f, rows[2], state);
        draw_keybar(f, rows[3]);
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(10),
                Constraint::Length(6),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(f.area());

        state.header_area = rows[0];
        draw_header(f, rows[0], state);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
            .split(rows[1]);

        state.left_area = cols[0];
        state.middle_area = cols[1];

        draw_categories(f, cols[0], state);
        draw_items_table(f, cols[1], state);
        draw_inspector(f, rows[2], state);
        draw_status_line(f, rows[3], state);
        draw_keybar(f, rows[4]);
    }

    if state.modal.is_some() {
        draw_mapping_modal(f, state);
    }
    if state.show_help {
        draw_help_modal(f);
    }
    if state.confirm_quit {
        draw_quit_confirm_modal(f);
    }
}

fn draw_header(f: &mut Frame, area: Rect, state: &TuiState<'_>) {
    let selected = state.manifest.selected_count();
    let total = state.manifest.total_count();
    let review_cnt = state.manual_review_count();

    let target_label = if state.preview_target_os == TargetOs::Linux {
        format!(" linux ({}) [t/d/点击] ", state.linux_distro_label())
    } else {
        format!(" {} [t/点击切换] ", state.preview_target_os)
    };

    let mut spans = vec![
        Span::styled(
            " Move ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  {} ({}) -> ",
            state.manifest.source.os, state.manifest.source.arch
        )),
        Span::styled(
            target_label,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!("   已选: {selected}/{total}")),
    ];

    if review_cnt > 0 {
        spans.push(Span::styled(
            format!("   |   待手动映射: {review_cnt} "),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    } else {
        spans.push(Span::styled(
            "   |   映射已全部就绪 ✓ ",
            Style::default().fg(Color::Green),
        ));
    }

    if state.only_manual_review {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " 仅看待映射 ",
            Style::default().fg(Color::Black).bg(Color::Magenta),
        ));
    }
    if state.prefer_modern {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " 现代工具链 ",
            Style::default().fg(Color::Black).bg(Color::Green),
        ));
    }
    if !state.search_query.is_empty() && !state.search_active {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            format!(" 搜索: {} ", state.search_query),
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ));
    }

    let header = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" 跨平台开发环境迁移清单审查 "),
    );
    f.render_widget(header, area);
}

fn draw_categories(f: &mut Frame, area: Rect, state: &mut TuiState<'_>) {
    let is_active = state.active_pane == ActivePane::Categories;
    let items: Vec<ListItem> = CategoryFilter::all_tabs()
        .iter()
        .map(|filter| {
            let (sel, tot) = state.count_for_filter(*filter);
            ListItem::new(format!("{} ({sel}/{tot})", filter.label()))
        })
        .collect();

    let border_style = if is_active {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let title = if is_active {
        " ● 资产分类 "
    } else {
        " 资产分类 "
    };

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border_style)
                .title(title),
        )
        .highlight_symbol("▸ ")
        .highlight_style(if is_active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        });
    f.render_stateful_widget(list, area, &mut state.cat_state);
}

fn draw_items_table(f: &mut Frame, area: Rect, state: &mut TuiState<'_>) {
    let is_active = state.active_pane == ActivePane::Items;
    let indices = state.filtered_indices();

    let header = Row::new(vec![
        Cell::from("选"),
        Cell::from("名称 / 版本"),
        Cell::from("来源"),
        Cell::from(format!("目标 ({})", state.preview_target_os)),
    ])
    .style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );

    let manifest = &*state.manifest;
    let rows: Vec<Row> = indices
        .iter()
        .map(|&entry| {
            let selected = entry.selected(manifest);
            let check_cell = if selected {
                Cell::from("[✓]").style(Style::default().fg(Color::Green))
            } else {
                Cell::from("[ ]").style(Style::default().fg(Color::DarkGray))
            };
            let name_style = Style::default().fg(if selected {
                Color::White
            } else {
                Color::DarkGray
            });
            let idx = match entry {
                Entry::Conda(i) => {
                    let env = &manifest.conda_envs[i];
                    return Row::new(vec![
                        check_cell,
                        Cell::from(env.name.as_str()).style(name_style),
                        Cell::from("Conda").style(Style::default().fg(Color::Magenta)),
                        Cell::from(if selected {
                            "按原名恢复"
                        } else {
                            "不迁移"
                        })
                        .style(Style::default().fg(if selected {
                            Color::Cyan
                        } else {
                            Color::DarkGray
                        })),
                    ]);
                }
                Entry::Package(i) => i,
            };
            let item = &manifest.items[idx];
            let step = state.preview(item, state.preview_target_os);

            let ver = item
                .version
                .as_deref()
                .map(|v| format!("@{v}"))
                .unwrap_or_default();
            let name_cell = Cell::from(format!("{}{}", item.name, ver)).style(name_style);

            let src_cell =
                Cell::from(item.provider.as_str()).style(Style::default().fg(Color::Magenta));

            let target_cell = match step.action {
                StepAction::Install | StepAction::AlreadyInstalled => {
                    let tp = step.target_provider.as_deref().unwrap_or("?");
                    let tpkg = step.target_package.as_deref().unwrap_or(&item.name);
                    let star = if item.target_overrides.contains_key(&state.preview_target_os) {
                        " ★"
                    } else {
                        ""
                    };
                    Cell::from(format!("{tp}:{tpkg}{star}")).style(Style::default().fg(Color::Cyan))
                }
                StepAction::SkipIncompatible => {
                    Cell::from("跳过 (系统不兼容)").style(Style::default().fg(Color::DarkGray))
                }
                StepAction::NeedsManualReview => {
                    Cell::from("待手动映射 [e]").style(Style::default().fg(Color::Yellow))
                }
                StepAction::MissingTool => {
                    Cell::from("缺少所需工具").style(Style::default().fg(Color::Red))
                }
            };

            Row::new(vec![check_cell, name_cell, src_cell, target_cell])
        })
        .collect();

    let border_style = if is_active {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let title = format!(
        " {} {}（{} 项）",
        if is_active { "●" } else { " " },
        state.current_filter().label(),
        indices.len()
    );

    let widths = [
        Constraint::Length(4),
        Constraint::Percentage(40),
        Constraint::Length(12),
        Constraint::Fill(1),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .column_spacing(1)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border_style)
                .title(title),
        )
        .row_highlight_style(if is_active {
            Style::default()
                .bg(Color::Rgb(35, 50, 75))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().bg(Color::Rgb(28, 32, 40))
        });

    f.render_stateful_widget(table, area, &mut state.table_state);
}

fn draw_inspector(f: &mut Frame, area: Rect, state: &TuiState<'_>) {
    let entry = state.selected_entry();
    let lines: Vec<Line> = if let Some(Entry::Conda(i)) = entry {
        let env = &state.manifest.conda_envs[i];
        let status = if env.selected {
            "将迁移"
        } else {
            "不迁移"
        };
        let mut out = vec![
            Line::styled(
                format!("Conda 环境  {}  ·  {status}", env.name),
                Style::default().fg(Color::Cyan),
            ),
            Line::raw("新机已有同名环境时保留原环境。"),
        ];
        if !env.channels.is_empty() {
            out.push(Line::raw(format!("软件源  {}", env.channels.join(", "))));
        }
        out.push(Line::raw(format!(
            "依赖（{}）  {}",
            env.dependencies.len(),
            env.dependencies.join(", ")
        )));
        out
    } else if let Some(Entry::Package(idx)) = entry {
        let item = &state.manifest.items[idx];
        let active_step = state.preview(item, state.preview_target_os);

        let mut out = vec![
            Line::from(vec![
                Span::styled("软件: ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    item.name.as_str(),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("版本: ", Style::default().fg(Color::DarkGray)),
                Span::raw(item.version.as_deref().unwrap_or("未指定")),
            ]),
            Line::from(vec![
                Span::styled("来源: ", Style::default().fg(Color::DarkGray)),
                Span::styled(item.provider.as_str(), Style::default().fg(Color::Magenta)),
                Span::raw(format!("  ({})", item.category.display_name())),
            ]),
            Line::from(vec![
                Span::styled("状态: ", Style::default().fg(Color::DarkGray)),
                if item.selected {
                    Span::styled("✓ 已勾选迁移", Style::default().fg(Color::Green))
                } else {
                    Span::styled("✗ 已取消迁移", Style::default().fg(Color::DarkGray))
                },
            ]),
            Line::raw(""),
            Line::styled(
                "【三平台映射一览】",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ];

        for os in [TargetOs::Macos, TargetOs::Windows, TargetOs::Linux] {
            let step = state.preview(item, os);
            let marker = if os == state.preview_target_os {
                "▸ "
            } else {
                "  "
            };
            let (summary, color) = match step.action {
                StepAction::Install | StepAction::AlreadyInstalled => {
                    let tp = step.target_provider.as_deref().unwrap_or("?");
                    let tpkg = step.target_package.as_deref().unwrap_or(&item.name);
                    (format!("{tp}:{tpkg}"), Color::Green)
                }
                StepAction::SkipIncompatible => ("自动跳过 (不兼容)".into(), Color::DarkGray),
                StepAction::NeedsManualReview => ("待手动映射 [按 e]".into(), Color::Yellow),
                StepAction::MissingTool => ("缺少所需工具".into(), Color::Red),
            };
            out.push(Line::from(vec![
                Span::styled(
                    format!("{marker}{:<8}", os.as_str()),
                    if os == state.preview_target_os {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Gray)
                    },
                ),
                Span::styled(summary, Style::default().fg(color)),
            ]));
        }

        out.push(Line::raw(""));
        out.push(Line::styled(
            format!("【{} 执行命令】", state.preview_target_os),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
        if let Some(cmd) = active_step.command_preview() {
            out.push(Line::styled(cmd, Style::default().fg(Color::Cyan)));
        } else {
            out.push(Line::styled(
                "暂无自动安装命令（按 e 指定目标包名，或按空格跳过迁移）",
                Style::default().fg(Color::Yellow),
            ));
        }

        out.push(Line::raw(""));
        out.push(Line::styled(
            "【说明】",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
        out.push(Line::raw(active_step.reason));
        if let Some(note) = &item.note {
            out.push(Line::styled(
                note.clone(),
                Style::default().fg(Color::DarkGray),
            ));
        }

        out
    } else {
        vec![Line::raw(
            "当前视图无匹配项目（可按 f 退出筛选或按 Esc 清除搜索）。",
        )]
    };

    let inspector = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .title(if matches!(entry, Some(Entry::Conda(_))) {
                " 环境详情 "
            } else {
                " 选中项详情 & 三平台映射 "
            }),
    );
    f.render_widget(inspector, area);
}

fn draw_status_line(f: &mut Frame, area: Rect, state: &TuiState<'_>) {
    let line = if state.search_active {
        Line::from(vec![
            Span::styled(
                " / 搜索 ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                format!("{}_", state.search_query),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "   (Enter 锁定 | Esc 清空退出)",
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                " 状态 ",
                Style::default().fg(Color::Black).bg(Color::DarkGray),
            ),
            Span::raw(" "),
            Span::styled(state.status_msg.as_str(), Style::default().fg(Color::Gray)),
        ])
    };
    f.render_widget(Paragraph::new(line), area);
}

fn draw_keybar(f: &mut Frame, area: Rect) {
    let keys = Line::from(vec![
        Span::styled(" ↑↓ ", Style::default().fg(Color::Black).bg(Color::Cyan)),
        Span::raw("移动 "),
        Span::styled(
            " ←→/右键 ",
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ),
        Span::raw("切区 "),
        Span::styled(" 空格 ", Style::default().fg(Color::Black).bg(Color::Cyan)),
        Span::raw("勾选 "),
        Span::styled(" / ", Style::default().fg(Color::Black).bg(Color::Cyan)),
        Span::raw("搜索 "),
        Span::styled(
            " t/点顶栏 ",
            Style::default().fg(Color::Black).bg(Color::Yellow),
        ),
        Span::raw("切平台 "),
        Span::styled(" e ", Style::default().fg(Color::Black).bg(Color::Yellow)),
        Span::raw("映射 "),
        Span::styled(" f ", Style::default().fg(Color::Black).bg(Color::Magenta)),
        Span::raw("待映射 "),
        Span::styled(" m ", Style::default().fg(Color::Black).bg(Color::Green)),
        Span::raw("现代链 "),
        Span::styled(" s ", Style::default().fg(Color::Black).bg(Color::Green)),
        Span::raw("保存 "),
        Span::styled(" ? ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw("帮助 "),
        Span::styled(" q ", Style::default().fg(Color::Black).bg(Color::Red)),
        Span::raw("退出"),
    ]);
    f.render_widget(Paragraph::new(keys), area);
}

fn draw_help_modal(f: &mut Frame) {
    let area = centered_rect(68, 17, f.area());
    f.render_widget(Clear, area);
    let lines = vec![
        Line::styled(
            "【导航与区域切换】",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Line::raw("  ↑/↓ 或 j/k / 滚轮       在当前聚焦面板内上下移动"),
        Line::raw("  ←/→、h/l、Tab、右键      在「资产分类」与「项目列表」间切换焦点"),
        Line::raw("  鼠标左键                 直接点选分类或包（点复选框/双击勾选）"),
        Line::raw(""),
        Line::styled(
            "【筛选、映射与保存】",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Line::raw("  空格 / a / n             勾选当前项 / 当前视图全选 / 全不选"),
        Line::raw("  /                        按软件名、环境名或来源搜索（Esc 清空）"),
        Line::raw("  t 或点击顶部黄色标签      切换预览目标系统（macos / windows / linux）"),
        Line::raw(
            "  d                        切换 Linux 发行版预览（debian / ubuntu / fedora / arch）",
        ),
        Line::raw("  f / m                    仅看待手动映射项 / 切换现代工具链（uv / fnm）"),
        Line::raw("  e (或待映射项按 Enter)    打开手动映射弹窗（内支持 Ctrl+S 搜候选）"),
        Line::raw("  s / q                    保存清单并退出 / 退出（有改动会防误退提醒）"),
        Line::raw(""),
        Line::styled(
            "按 Esc / ? / Enter 关闭此帮助窗口",
            Style::default().fg(Color::Yellow),
        ),
    ];
    let p = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .title(" Move TUI 完整操作帮助 "),
    );
    f.render_widget(p, area);
}

fn draw_quit_confirm_modal(f: &mut Frame) {
    let area = centered_rect(58, 7, f.area());
    f.render_widget(Clear, area);
    let lines = vec![
        Line::raw(""),
        Line::styled(
            "你有未保存的勾选或手动映射修改，确定直接退出吗？",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Line::raw(""),
        Line::from(vec![
            Span::styled(" s ", Style::default().fg(Color::Black).bg(Color::Green)),
            Span::raw(" 保存并退出   "),
            Span::styled(" q ", Style::default().fg(Color::Black).bg(Color::Red)),
            Span::raw(" 放弃改动退出   "),
            Span::styled(" Esc ", Style::default().fg(Color::Black).bg(Color::Cyan)),
            Span::raw(" 返回继续编辑"),
        ]),
    ];
    let p = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )
            .title(" 未保存改动确认 "),
    );
    f.render_widget(p, area);
}

fn draw_mapping_modal(f: &mut Frame, state: &TuiState<'_>) {
    let Some(modal) = &state.modal else { return };
    let item = &state.manifest.items[modal.item_idx];
    let provider = &modal.providers[modal.provider_idx];
    let cmd_preview = build_install_command(provider, modal.input.trim());

    let extra_rows = if modal.candidates.is_empty() {
        if modal.search_hint.is_some() {
            2
        } else {
            0
        }
    } else {
        modal.candidates.len() as u16 + 2
    };
    let area = centered_rect(76, 15 + extra_rows, f.area());
    f.render_widget(Clear, area);

    let provider_spans: Vec<Span> = modal
        .providers
        .iter()
        .enumerate()
        .flat_map(|(i, p)| {
            let style = if i == modal.provider_idx {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            vec![Span::styled(format!(" {p} "), style), Span::raw(" ")]
        })
        .collect();

    let remember_badge = if modal.save_to_user_registry {
        Span::styled(
            "[✓] 记住到个人映射库 (Ctrl+G)",
            Style::default().fg(Color::Green),
        )
    } else {
        Span::styled(
            "[ ] 仅本次清单生效 (Ctrl+G)",
            Style::default().fg(Color::DarkGray),
        )
    };

    let mut lines = vec![
        Line::from(vec![
            Span::raw("源软件: "),
            Span::styled(
                format!("{} ({})", item.name, item.provider),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("   ->   目标系统: {}", modal.target_os)),
        ]),
        Line::raw(""),
        Line::from(
            std::iter::once(Span::raw("目标包管理器 (←→/Tab 切换): "))
                .chain(provider_spans)
                .collect::<Vec<_>>(),
        ),
        Line::raw(""),
        Line::from(vec![
            Span::raw(if provider == "custom" {
                "自定义安装命令: "
            } else {
                "目标包名 (直接输入): "
            }),
            Span::styled(
                format!(" {}_ ", modal.input),
                Style::default()
                    .fg(Color::White)
                    .bg(Color::Rgb(40, 50, 70))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::raw(""),
        Line::from(vec![
            Span::styled("预览命令: ", Style::default().fg(Color::DarkGray)),
            Span::styled(cmd_preview, Style::default().fg(Color::Cyan)),
        ]),
        Line::raw(""),
        Line::from(vec![remember_badge]),
    ];

    if let Some(hint) = &modal.search_hint {
        lines.push(Line::raw(""));
        lines.push(Line::styled(hint.clone(), Style::default().fg(Color::Cyan)));
    }
    for (i, (prov, pkg)) in modal.candidates.iter().enumerate() {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  [{}] ", i + 1),
                Style::default().fg(Color::Yellow),
            ),
            Span::styled(format!("{prov}:"), Style::default().fg(Color::Magenta)),
            Span::styled(pkg.clone(), Style::default().fg(Color::Green)),
        ]));
    }

    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "Enter 保存 | Ctrl+S 本机搜候选 | Ctrl+X 不迁此包 | Ctrl+U 清空 | Ctrl+D 清除覆盖 | Esc 取消",
        Style::default().fg(Color::Yellow),
    )));

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )
            .title(" 处理手动映射 / 指定目标包 "),
    );
    f.render_widget(widget, area);
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(height.min(area.height)),
            Constraint::Fill(1),
        ])
        .split(area);

    let horizontal = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1]);

    horizontal[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use move_core::planner::build_plan_with;
    use ratatui::backend::TestBackend;
    use std::path::Path;

    fn fixture() -> MoveManifest {
        MoveManifest::load_toml(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../move-registry/tests/fixtures/mac-old-machine.toml"),
        )
        .unwrap()
    }

    fn key(state: &mut TuiState<'_>, c: char) {
        handle_main_key(state, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    #[test]
    fn deselecting_everything_includes_conda_and_its_bootstrap() {
        let mut manifest = fixture();
        let mut registry = CanonicalRegistry::load_embedded().unwrap();
        let mut ui = TuiState::new(&mut manifest, &mut registry);
        let total = ui.manifest.items.len() + ui.manifest.conda_envs.len();
        assert_eq!(ui.count_for_filter(CategoryFilter::All), (total, total));
        key(&mut ui, 'n');
        assert!(!ui.manifest.conda_envs[0].selected);
        assert_eq!(ui.manifest.selected_count(), 0);
        let plan = build_plan_with(
            ui.manifest,
            TargetOs::Windows,
            None,
            false,
            ui.registry,
            &|_| false,
            true,
        );
        assert!(plan.steps.is_empty());
        key(&mut ui, 'a');
        assert_eq!(ui.manifest.selected_count(), total);
        ui.search_query = "conda".into();
        ui.clamp_item_selection();
        key(&mut ui, 'n');
        assert_eq!(ui.manifest.selected_count(), total - 1);
        assert!(!ui.manifest.conda_envs[0].selected);
        assert!(ui.manifest.items.iter().all(|p| p.selected));
        key(&mut ui, 'f');
        assert!(ui.filtered_indices().is_empty());
    }

    #[test]
    fn conda_only_manifest_supports_both_layouts_and_mouse() {
        let mut manifest = fixture();
        manifest.items.clear();
        let mut registry = CanonicalRegistry::load_embedded().unwrap();
        let mut ui = TuiState::new(&mut manifest, &mut registry);
        for width in [92, 150] {
            let mut terminal = Terminal::new(TestBackend::new(width, 28)).unwrap();
            terminal.draw(|f| draw_ui(f, &mut ui)).unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(
                text.replace(' ', "").contains("Conda环境")
                    && text.contains("ml")
                    && text.contains("1/1"),
                "{text}"
            );
        }
        key(&mut ui, 'e');
        assert!(ui.modal.is_none());
        key(&mut ui, ' ');
        assert!(!ui.manifest.conda_envs[0].selected);
        handle_main_key(&mut ui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(ui.manifest.conda_envs[0].selected);
        let area = ui.middle_area;
        handle_mouse(
            &mut ui,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: area.x + 2,
                row: area.y + 2,
                modifiers: KeyModifiers::NONE,
            },
        );
        assert!(!ui.manifest.conda_envs[0].selected);
    }
}
