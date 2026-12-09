use crate::state::{BranchTab, Confirm, HISTORY_ROWS, Nav, PROJECT_HISTORY_ROWS, Prompt, State};
use opentui::prelude::*;
use opentui::widget::DiffColors;

/// Dims the panels behind the command palette.
pub struct Scrim;

impl Component for Scrim {
    fn paint(&self, painter: &mut Painter<'_>) {
        let (width, height) = painter.size();
        painter.color_matrix(0, 0, width, height, &ColorMatrix::gain(0.35));
    }
}

/// Terminal palette colors, so the UI follows the terminal's theme.
pub fn theme() -> Theme {
    Theme {
        background: Color::TRANSPARENT,
        surface: Color::TRANSPARENT,
        foreground: Color::DEFAULT_FOREGROUND,
        muted: Color::BRIGHT_BLACK,
        accent: Color::BRIGHT_BLUE,
        border: Color::BRIGHT_BLACK,
        focus: Color::BRIGHT_BLUE,
        selection_bg: Color::BLUE,
        selection_fg: Color::DEFAULT_FOREGROUND,
        highlight_bg: Color::BRIGHT_BLUE,
        highlight_fg: Color::BLACK,
        input_bg: Color::TRANSPARENT,
        input_focused_bg: Color::TRANSPARENT,
        cursor: Color::BRIGHT_BLUE,
        track: Color::BRIGHT_BLACK,
        thumb: Color::WHITE,
        success: Color::GREEN,
        warning: Color::YELLOW,
        error: Color::RED,
    }
}

fn diff_colors(app: &App) -> DiffColors {
    let light = app.palette().and_then(|palette| palette.mode()) == Some(ThemeMode::Light);
    let (added_bg, removed_bg) = if light {
        (Color::indexed(194), Color::indexed(224))
    } else {
        (Color::indexed(22), Color::indexed(52))
    };
    DiffColors {
        line_number: Color::BRIGHT_BLACK,
        line_number_bg: Color::TRANSPARENT,
        added_bg,
        removed_bg,
        context_bg: Color::TRANSPARENT,
        added_content_bg: None,
        removed_content_bg: None,
        context_content_bg: None,
        added_sign: Color::GREEN,
        removed_sign: Color::RED,
        added_line_number_bg: Color::TRANSPARENT,
        removed_line_number_bg: Color::TRANSPARENT,
    }
}

/// Widget handles, kept so the controller can push state into them.
pub struct Ui {
    pub left: View,
    pub filter: Input,
    pub filter_row: View,
    pub projects: Table,
    pub branches: Table,
    pub review: Table,
    pub files: Table,
    pub commits_view: View,
    pub commit_lines: Vec<Text>,
    pub commits_label: Text,
    pub commits_row: View,
    pub diff: Diff,
    pub ci_log: Code,
    pub projects_label: Text,
    pub branches_header: View,
    pub branches_label: Text,
    pub branch_tabs: TabSelect,
    pub files_label: Text,
    pub files_gap: Text,
    pub commit_info: View,
    pub commit_title: Text,
    pub commit_body: Text,
    pub commit_meta: Text,
    pub diff_label: Text,
    pub header: Text,
    pub message: Text,
    pub hint: Text,
    pub confirm_overlay: View,
    pub confirm_text: Text,
    pub commit: Input,
    pub commit_row: View,
    pub command: Input,
    pub command_row: View,
    pub prompt_gap: Text,
    pub scrim: Custom<Scrim>,
    pub palette: View,
    pub palette_label: Text,
    pub palette_input: Input,
    pub palette_list: Select,
}

pub fn build(app: &App) -> Ui {
    let theme = app.theme();
    let root = app.root();
    root.column();

    let title = Text::new(app, " fp ").fg(theme.accent).bold();
    let header = Text::new(app, "").fg(theme.muted).grow(1.0).truncate(true);
    let message = Text::new(app, "").fg(theme.muted).truncate(true);
    let top = View::new(app)
        .row()
        .gap(1)
        .padding_x(2)
        .height(1)
        .child(&title)
        .child(&header)
        .child(&message);
    root.add(&Text::new(app, "").height(1));
    root.add(&top);
    root.add(&Text::new(app, "").height(1));

    let filter = Input::new(app).placeholder("/ filter");
    let projects_label = Text::new(app, "Projects").fg(theme.muted).height(1);
    let branches_label = Text::new(app, "Branches").fg(theme.muted).height(1);
    let branch_tabs = TabSelect::new(app)
        .options(["Local", "Remote"])
        .tab_width(8)
        .width(Length::Cells(16.0))
        .show_underline(false)
        .show_description(false)
        .show_arrows(false)
        .wrap_selection(true)
        .focusable(false)
        .colors(theme.muted, Color::TRANSPARENT)
        .focused_colors(theme.muted, Color::TRANSPARENT)
        .selected_colors(theme.accent, Color::TRANSPARENT);
    let branches_header = View::new(app)
        .column()
        .child(&Text::new(app, "").height(1))
        .child(
            &View::new(app)
                .row()
                .height(1)
                .child(&branches_label)
                .child(&branch_tabs),
        );

    let projects = Table::new(app)
        .set_columns([
            Column::new("project"),
            Column::new("branch").width(ColumnWidth::Cells(14)),
            Column::new("sync")
                .width(ColumnWidth::Cells(7))
                .align(Alignment::Right),
            Column::new("changes")
                .width(ColumnWidth::Cells(6))
                .align(Alignment::Right),
        ])
        .show_header(false)
        .grow(1.0);
    let branches = Table::new(app)
        .set_columns([
            Column::new("branch"),
            Column::new("").width(ColumnWidth::Cells(3)),
        ])
        .show_header(false)
        .grow(1.0);
    let review = Table::new(app)
        .set_columns([
            Column::new("").width(ColumnWidth::Cells(3)),
            Column::new("file"),
        ])
        .show_header(false)
        .grow(1.0);
    let filter_row = View::new(app)
        .column()
        .child(&filter)
        .child(&Text::new(app, "").height(1));
    let commits_label = Text::new(app, "History").fg(theme.muted).height(1);
    let commits_view = View::new(app).column();
    let mut commit_lines = Vec::new();
    for _ in 0..HISTORY_ROWS {
        let line = Text::new(app, "")
            .height(1)
            .width(Length::Percent(100.0))
            .truncate(true);
        commits_view.add(&line);
        commit_lines.push(line);
    }
    let commits_row = View::new(app)
        .column()
        .child(&Text::new(app, "").height(1))
        .child(&commits_label)
        .child(&commits_view);

    let left = View::new(app)
        .column()
        .width(Length::Percent(32.0))
        .max_width(Length::Cells(50.0))
        .child(&projects_label)
        .child(&filter_row)
        .child(&projects)
        .child(&branches_header)
        .child(&branches)
        .child(&review)
        .child(&commits_row);
    branches.visible(false);
    review.visible(false);

    let files_label = Text::new(app, "Changes").fg(theme.muted).height(1);
    let files = Table::new(app)
        .set_columns([
            Column::new("state").width(ColumnWidth::Cells(3)),
            Column::new("file"),
        ])
        .show_header(false)
        .height(1);
    let files_gap = Text::new(app, "").height(1);
    let commit_title = Text::new(app, "")
        .fg(theme.foreground)
        .bold()
        .height(1)
        .truncate(true);
    let commit_body = Text::new(app, "")
        .fg(theme.muted)
        .wrap(WrapMode::Word)
        .height(0);
    let commit_meta = Text::new(app, "").fg(theme.muted).height(1).truncate(true);
    let commit_info = View::new(app)
        .column()
        .child(&commit_title)
        .child(&commit_body)
        .child(&Text::new(app, "").height(1))
        .child(&commit_meta)
        .visible(false);
    let diff_label = Text::new(app, "Diff").fg(theme.muted).height(1);
    let diff = Diff::new(app)
        .line_numbers(true)
        .colors(diff_colors(app))
        .grow(1.0);
    let ci_log = Code::new(app)
        .line_numbers(false)
        .follow(true)
        .grow(1.0)
        .visible(false);

    let right = View::new(app)
        .column()
        .grow(1.0)
        .child(&files_label)
        .child(&files)
        .child(&files_gap)
        .child(&commit_info)
        .child(&diff_label)
        .child(&diff)
        .child(&ci_log);

    let main = View::new(app)
        .row()
        .grow(1.0)
        .gap(4)
        .padding_x(2)
        .child(&left)
        .child(&right);
    root.add(&main);

    let commit = Input::new(app).placeholder("commit message").grow(1.0);
    let prompt_gap = Text::new(app, "").height(1).visible(false);
    root.add(&prompt_gap);
    let commit_row = View::new(app)
        .row()
        .padding_x(2)
        .height(1)
        .child(&commit)
        .visible(false);
    root.add(&commit_row);
    let command = Input::new(app).placeholder("command in project").grow(1.0);
    let command_prompt = Text::new(app, ">").fg(theme.accent).height(1);
    let command_row = View::new(app)
        .row()
        .gap(1)
        .padding_x(2)
        .height(1)
        .child(&command_prompt)
        .child(&command)
        .visible(false);
    root.add(&command_row);

    root.add(&Text::new(app, "").height(1));
    let hint = Text::new(app, "")
        .fg(theme.muted)
        .padding_x(2)
        .height(1)
        .truncate(true);
    root.add(&hint);

    let scrim = Custom::new(app, Scrim)
        .absolute()
        .position(Edge::All, 0)
        .visible(false);
    root.add(&scrim);

    let palette_label = Text::new(app, "")
        .fg(theme.foreground)
        .bold()
        .grow(1.0)
        .height(1);
    let palette_header = View::new(app)
        .row()
        .child(&palette_label)
        .child(&Text::new(app, "esc").fg(theme.muted).height(1));
    let palette_input = Input::new(app).placeholder("type an action");
    let palette_list = Select::new(app)
        .show_description(false)
        .show_scroll_indicator(true)
        .grow(1.0);
    let light = app.palette().and_then(|palette| palette.mode()) == Some(ThemeMode::Light);
    let palette_bg = if light {
        Color::indexed(254)
    } else {
        Color::indexed(236)
    };
    let palette = View::new(app)
        .column()
        .absolute()
        .position(Edge::Left, Length::Percent(18.0))
        .position(Edge::Top, Length::Percent(12.0))
        .width(Length::Percent(64.0))
        .height(Length::Cells(10.0))
        .padding(1)
        .bg(palette_bg)
        .child(&palette_header)
        .child(&palette_input)
        .child(&palette_list)
        .visible(false);
    root.add(&palette);

    let confirm_text = Text::new(app, "")
        .fg(theme.foreground)
        .wrap(WrapMode::Word)
        .align(Alignment::Center);
    let confirm_hint = Text::new(app, "enter confirm · esc cancel")
        .fg(theme.muted)
        .align(Alignment::Center);
    let confirm_box = View::new(app)
        .column()
        .bg(Color::DEFAULT_BACKGROUND)
        .padding(2)
        .gap(1)
        .width(Length::Percent(60.0))
        .child(&confirm_text)
        .child(&confirm_hint);
    let confirm_overlay = View::new(app)
        .absolute()
        .position(Edge::All, 0)
        .justify(Justify::Center)
        .align_items(Align::Center)
        .child(&confirm_box)
        .visible(false);
    root.add(&confirm_overlay);

    Ui {
        left,
        filter,
        filter_row,
        projects,
        branches,
        review,
        files,
        commits_view,
        commit_lines,
        commits_label,
        commits_row,
        diff,
        projects_label,
        branches_header,
        branches_label,
        branch_tabs,
        files_label,
        files_gap,
        commit_info,
        commit_title,
        commit_body,
        commit_meta,
        diff_label,
        ci_log,
        header,
        message,
        hint,
        confirm_overlay,
        confirm_text,
        commit,
        commit_row,
        command,
        command_row,
        prompt_gap,
        scrim,
        palette,
        palette_label,
        palette_input,
        palette_list,
    }
}

fn pipeline_badge(status: &str, theme: &Theme) -> (&'static str, Color) {
    match status {
        "success" => ("✓", theme.success),
        "failed" => ("✕", theme.error),
        "running" => ("●", theme.warning),
        "pending" | "created" => ("○", theme.warning),
        "canceled" | "skipped" | "manual" => ("–", theme.muted),
        _ => ("?", theme.muted),
    }
}

/// Up to three author names, with a count for the rest.
fn author_summary(authors: &[String]) -> String {
    const SHOWN: usize = 3;
    if authors.len() <= SHOWN {
        authors.join(", ")
    } else {
        format!("{}, +{}", authors[..SHOWN].join(", "), authors.len() - SHOWN)
    }
}

fn branch_color(branch: &str, current: &str, theme: &Theme) -> Color {
    if branch.is_empty() || branch == current {
        return theme.accent;
    }
    const PALETTE: [Color; 6] = [
        Color::GREEN,
        Color::YELLOW,
        Color::MAGENTA,
        Color::CYAN,
        Color::RED,
        Color::BRIGHT_GREEN,
    ];
    let hash = branch.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    PALETTE[hash as usize % PALETTE.len()]
}

pub fn sync(app: &App, ui: &Ui, state: &State) {
    let theme = app.theme();
    let focused = app.focused();

    let reviewing = state.nav == Nav::Review;
    let log = state.ci_log.as_ref();
    ui.ci_log.visible(!reviewing && log.is_some());
    ui.diff.visible(reviewing || log.is_none());
    let (left_percent, left_max) = if reviewing { (28.0, 44) } else { (32.0, 50) };
    ui.left
        .width(Length::Percent(left_percent))
        .max_width(Length::Cells(left_max as f32));
    ui.projects.visible(state.nav == Nav::Projects);
    let branches_visible = state.nav == Nav::Projects && state.selected_project().is_some();
    let branches_focused = focused
        .as_ref()
        .is_some_and(|focused| focused.is(&ui.branches));
    ui.branches.visible(branches_visible);
    ui.branches_header.visible(branches_visible);
    ui.branch_tabs
        .visible(branches_focused)
        .select(state.branch_tab.index());
    ui.review.visible(reviewing);
    ui.filter_row
        .visible(state.nav == Nav::Projects || reviewing);
    ui.projects.focusable(false);
    ui.review.focusable(false);
    ui.files_label.visible(!reviewing);
    ui.files.visible(!reviewing);
    ui.files_gap.visible(!reviewing);

    let nav_label = match state.nav {
        Nav::Projects => "Projects",
        Nav::Review => "Review",
    };
    let nav_focused = focused
        .as_ref()
        .is_some_and(|focused| focused.is(&ui.filter));
    ui.projects_label.set_text(if nav_focused {
        format!("▌ {nav_label}")
    } else {
        nav_label.to_string()
    });
    ui.projects_label.fg(if nav_focused {
        theme.accent
    } else {
        theme.muted
    });
    ui.projects_label.attributes(if nav_focused {
        Attributes::BOLD
    } else {
        Attributes::NONE
    });
    // The tabs sit on the heading row and only show while the pane is focused,
    // so the heading drops the caret marker to keep a narrow pane from clipping.
    ui.branches_label.fg(if branches_focused {
        theme.accent
    } else {
        theme.muted
    });
    ui.branches_label.attributes(if branches_focused {
        Attributes::BOLD
    } else {
        Attributes::NONE
    });

    // Keep the project name readable: metadata columns only appear while the
    // name still has room, and they disappear before it gets squeezed.
    let (width, height) = app.size();
    let left_width = (((width.saturating_sub(4)) as f32 * 0.32).floor() as u32).min(50);
    let branch_width = if left_width >= 44 {
        Some(14)
    } else if left_width >= 36 {
        Some(9)
    } else {
        None
    };
    let mut columns = vec![Column::new("project")];
    if let Some(width) = branch_width {
        columns.push(
            Column::new("branch")
                .width(ColumnWidth::Cells(width))
                .align(Alignment::Right),
        );
    }
    columns.push(
        Column::new("changes")
            .width(ColumnWidth::Cells(4))
            .align(Alignment::Right),
    );
    ui.projects.set_columns(columns);

    let mut project_rows: Vec<Vec<String>> = state
        .visible
        .iter()
        .map(|&index| {
            let project = &state.projects[index];
            let changes = project.change_count();
            let marker = if project.error.is_some() {
                "!".to_string()
            } else if changes == 0 {
                String::new()
            } else {
                format!("●{changes}")
            };
            let mut row = vec![project.label.clone()];
            if branch_width.is_some() {
                let sync = project.sync();
                let branch = if sync.is_empty() {
                    project.branch().to_string()
                } else {
                    format!("{} {}", project.branch(), sync)
                };
                row.push(branch);
            }
            row.push(marker);
            row
        })
        .collect();
    let name_width = left_width
        .saturating_sub(if branch_width.is_some() { 20 } else { 5 })
        .saturating_sub(1) as usize;
    let recent = state.recent_count();
    let separator = recent > 0 && recent < project_rows.len() && name_width > 0;
    if separator {
        let mut row = vec!["─".repeat(name_width)];
        if branch_width.is_some() {
            row.push(String::new());
        }
        row.push(String::new());
        project_rows.insert(recent, row);
    }
    let project_count = project_rows.len();
    ui.projects.set_rows(project_rows);
    let display = if separator && state.project_sel >= recent {
        state.project_sel + 1
    } else {
        state.project_sel
    };
    ui.projects.select((project_count > 0).then_some(display));

    let branch_current = state.branch_current();
    let stash_count = if branch_current {
        state.stashes.len()
    } else {
        0
    };
    let total = state.history_len();
    let visible = total.min(PROJECT_HISTORY_ROWS);
    let history_offset = state.history_offset.min(total.saturating_sub(visible));
    let branch_loading = !branch_current && state.branch_loading;
    let show_commits = state.nav == Nav::Projects
        && state.selected_project().is_some()
        && (state.loading || branch_loading || total > 0);
    ui.commits_row.visible(show_commits);
    ui.commits_view.focusable(show_commits);
    let history_focused = focused
        .as_ref()
        .is_some_and(|focused| focused.is(&ui.commits_view));
    let history_label = if branch_loading {
        "History · loading…"
    } else {
        "History"
    };
    ui.commits_label.set_text(if history_focused {
        format!("▌ {history_label}")
    } else {
        history_label.to_string()
    });
    ui.commits_label.fg(if history_focused {
        theme.accent
    } else {
        theme.muted
    });
    ui.commits_label.attributes(if history_focused {
        Attributes::BOLD
    } else {
        Attributes::NONE
    });
    let loading = if branch_current {
        state.loading && state.commits.is_empty() && state.stashes.is_empty()
    } else {
        branch_loading
    };
    let selected = state.history_sel.min(total.saturating_sub(1));
    let current_branch = state
        .selected_project()
        .map(|project| project.branch().to_string())
        .unwrap_or_default();
    for (line_index, line) in ui.commit_lines.iter().enumerate() {
        if loading && line_index == if branch_current { 1 } else { 0 } {
            line.set_text("loading…".fg(theme.muted)).visible(true);
            continue;
        }
        if line_index >= visible {
            line.visible(false);
            continue;
        }
        let index = history_offset + line_index;
        let is_selected = index == selected;
        if branch_current && index == 0 {
            if is_selected {
                line.set_text(
                    format!("{:<80}", "Working tree")
                        .fg(theme.highlight_fg)
                        .bg(theme.highlight_bg),
                )
                .visible(true);
            } else {
                let bullet = if state.files.is_empty() {
                    "✓ ".fg(theme.success)
                } else {
                    "● ".fg(theme.warning)
                };
                line.set_text(vec![bullet, "Working tree".fg(theme.foreground)])
                    .visible(true);
            }
            continue;
        }
        if branch_current && index <= stash_count {
            let stash = &state.stashes[index - 1];
            if is_selected {
                let plain = format!("{:<12}{}", stash.reference, stash.message);
                line.set_text(
                    format!("{plain:<80}")
                        .fg(theme.highlight_fg)
                        .bg(theme.highlight_bg),
                )
                .visible(true);
            } else {
                let reference = format!("{:<12}", stash.reference);
                line.set_text(vec![
                    reference.as_str().fg(theme.warning),
                    stash.message.as_str().fg(theme.foreground),
                ])
                .visible(true);
            }
            continue;
        }
        let commit_index = if branch_current {
            index.saturating_sub(1 + stash_count)
        } else {
            index
        };
        match state.history_commits().get(commit_index) {
            Some(commit) => {
                let (mark, mark_color) = state
                    .commit_pipeline(commit)
                    .map(|pipeline| pipeline_badge(&pipeline.status, &theme))
                    .unwrap_or(if commit.unpushed {
                        ("↑", theme.warning)
                    } else {
                        (" ", theme.muted)
                    });
                if is_selected {
                    let plain = format!(
                        "{:<8} {} {:<3}{}",
                        commit.hash, mark, commit.initials, commit.subject
                    );
                    line.set_text(
                        format!("{plain:<80}")
                            .fg(theme.highlight_fg)
                            .bg(theme.highlight_bg),
                    )
                    .visible(true);
                } else {
                    let branch = commit.branch.as_deref().unwrap_or(&current_branch);
                    let color = branch_color(branch, &current_branch, &theme);
                    let hash = format!("{:<8} ", commit.hash);
                    let mark = format!("{mark} ");
                    let initials = format!("{:<3}", commit.initials);
                    line.set_text(vec![
                        hash.as_str().fg(color),
                        mark.as_str().fg(mark_color),
                        initials.as_str().fg(theme.muted),
                        commit.subject.as_str().fg(theme.foreground),
                    ])
                    .visible(true);
                }
            }
            None => {
                line.visible(false);
            }
        }
    }
    let rows = if show_commits {
        PROJECT_HISTORY_ROWS
    } else {
        0
    };
    ui.commits_view.height(Length::Cells(rows as f32));
    if state.nav == Nav::Projects {
        let branch_height = state.active_branches().len().clamp(1, 4);
        let fixed = 1
            + 2
            + if branches_visible {
                3 + branch_height
            } else {
                0
            }
            + if show_commits { 2 + rows } else { 0 };
        let main_height = height.saturating_sub(5) as usize;
        let project_height = main_height.saturating_sub(fixed).max(2);
        ui.projects
            .grow(0.0)
            .height(Length::Cells(project_height as f32));
    }

    let preview = state.preview.as_ref();
    let preview_loading = state.preview_loading;
    let file_rows: Vec<[String; 2]> = if preview_loading {
        Vec::new()
    } else if let Some(preview) = preview {
        state
            .preview_nodes()
            .iter()
            .map(|node| match node {
                crate::state::PathNode::Dir { label, depth, .. } => {
                    [String::new(), format!("{}{}/", "  ".repeat(*depth), label)]
                }
                crate::state::PathNode::File { row, name, depth } => [
                    preview.files[*row].status.to_string(),
                    format!("{}{}", "  ".repeat(*depth), name),
                ],
            })
            .collect()
    } else {
        state
            .change_nodes()
            .iter()
            .map(|node| match node {
                crate::state::PathNode::Dir { label, depth, rows } => [
                    if rows.iter().all(|row| state.files[*row].staged) {
                        "●".to_string()
                    } else {
                        String::new()
                    },
                    format!("{}{}/", "  ".repeat(*depth), label),
                ],
                crate::state::PathNode::File { row, name, depth } => {
                    let file = &state.files[*row];
                    [
                        format!("{}{}", if file.staged { "●" } else { " " }, file.status),
                        format!("{}{}", "  ".repeat(*depth), name),
                    ]
                }
            })
            .collect()
    };
    let change_count = file_rows.len();
    ui.files.set_rows(file_rows);
    let selected_change = if preview.is_some() {
        state.preview_sel
    } else {
        state.file_sel
    };
    ui.files
        .select((change_count > 0).then_some(selected_change));
    ui.files
        .height(Length::Cells(change_count.clamp(1, 12) as f32));
    let file_count = if preview_loading {
        0
    } else {
        preview
            .map(|preview| preview.files.len())
            .unwrap_or(state.files.len())
    };

    if preview_loading {
        ui.commit_info.visible(true);
        ui.commit_title.set_text("loading…");
        ui.commit_body.visible(false);
        ui.commit_meta.set_text("");
    } else if let Some(preview) = preview {
        ui.commit_info.visible(true);
        ui.commit_title.set_text(&preview.title);
        let body = preview.body.trim();
        let body_lines = body.lines().count().min(4);
        ui.commit_body
            .set_text(body)
            .height(Length::Cells(body_lines as f32))
            .visible(!body.is_empty());
        let mut meta = Vec::new();
        if !preview.author.is_empty() {
            meta.push(preview.author.clone());
        }
        if !preview.when.is_empty() {
            meta.push(preview.when.clone());
        }
        meta.push(format!(
            "{} file{} · +{} −{}",
            preview.files.len(),
            if preview.files.len() == 1 { "" } else { "s" },
            preview.additions,
            preview.deletions
        ));
        ui.commit_meta.set_text(meta.join(" · "));
    } else {
        ui.commit_info.visible(false);
        ui.commit_body.visible(false);
    }

    let branch_rows: Vec<[String; 2]> = state
        .active_branches()
        .iter()
        .map(|branch| {
            let base = state.base_branch.as_deref() == Some(branch.name.as_str());
            [
                branch.name.clone(),
                format!(
                    "{}{}",
                    if branch.current { "●" } else { "" },
                    if base { "◆" } else { "" }
                ),
            ]
        })
        .collect();
    let branch_count = branch_rows.len();
    ui.branches.set_rows(branch_rows);
    ui.branches
        .select((branch_count > 0).then_some(state.branch_index()));
    ui.branches
        .grow(0.0)
        .height(Length::Cells(branch_count.clamp(1, 4) as f32));

    let review_rows: Vec<[String; 2]> = state
        .review
        .as_ref()
        .map(|review| {
            review
                .nodes()
                .iter()
                .map(|node| match node {
                    crate::state::PathNode::Dir { label, depth, .. } => {
                        [String::new(), format!("{}{}/", "  ".repeat(*depth), label)]
                    }
                    crate::state::PathNode::File { row, name, depth } => [
                        review.files[*row].status.to_string(),
                        format!("{}{}", "  ".repeat(*depth), name),
                    ],
                })
                .collect()
        })
        .unwrap_or_default();
    let review_count = review_rows.len();
    ui.review.set_rows(review_rows);
    ui.review.select(
        (review_count > 0).then_some(
            state
                .review
                .as_ref()
                .map(|review| review.selected)
                .unwrap_or(0),
        ),
    );

    let (diff_text, diff_label) = if reviewing {
        state
            .review
            .as_ref()
            .map(|review| (review.diff.as_str(), review.diff_label.as_str()))
            .unwrap_or(("", ""))
    } else {
        (state.diff.as_str(), state.diff_label.as_str())
    };
    if ui.diff.diff() != diff_text {
        ui.diff.set_diff(diff_text);
        let path = diff_label.split(" · ").next().unwrap_or(diff_label);
        ui.diff.filetype(opentui::syntax::filetype_for_path(path));
    }

    let files_focused = focused
        .as_ref()
        .is_some_and(|focused| focused.is(&ui.files));
    let diff_focused = focused.as_ref().is_some_and(|focused| {
        let (left, right) = ui.diff.code_views();
        focused.is(&left) || focused.is(&right) || focused.is(&ui.ci_log)
    });

    if !reviewing {
        let changes_label = if state.preview_loading {
            "Files · loading…".to_string()
        } else if let Some(preview) = &state.preview {
            format!(
                "Files · {} · {} file{}",
                preview.label,
                preview.files.len(),
                if preview.files.len() == 1 { "" } else { "s" }
            )
        } else {
            match state.selected_project() {
                Some(project) if file_count == 0 => {
                    format!("Changes · {} · clean", project.label)
                }
                Some(project) => format!("Changes · {}", project.label),
                None => "Changes".to_string(),
            }
        };
        ui.files_label.set_text(if files_focused {
            format!("▌ {changes_label}")
        } else {
            changes_label
        });
        ui.files_label.fg(if files_focused {
            theme.accent
        } else {
            theme.muted
        });
        ui.files_label.attributes(if files_focused {
            Attributes::BOLD
        } else {
            Attributes::NONE
        });
    }

    if let Some(log) = log
        && ui.ci_log.code() != log.text
    {
        ui.ci_log.set_code(log.text.clone());
    }
    let diff_title = if let Some(log) = log {
        format!("Log · {} · {}", log.job, log.status)
    } else if diff_label.is_empty() {
        "Diff".to_string()
    } else {
        format!("Diff · {diff_label}")
    };
    ui.diff_label.set_text(if diff_focused {
        format!("▌ {diff_title}")
    } else {
        diff_title
    });
    ui.diff_label.fg(if diff_focused {
        theme.accent
    } else {
        theme.muted
    });
    ui.diff_label.attributes(if diff_focused {
        Attributes::BOLD
    } else {
        Attributes::NONE
    });

    let header: Vec<Span> = if let Some(review) = &state.review {
        let project = state
            .selected_project()
            .map(|project| project.label.clone())
            .unwrap_or_default();
        let mut spans = vec![
            format!("{project} ").fg(theme.foreground),
            "review ".fg(theme.muted),
            format!("{}...{}", review.base, review.head).fg(theme.accent),
            format!(
                " · {} file{}",
                review.files.len(),
                if review.files.len() == 1 { "" } else { "s" }
            )
            .fg(theme.muted),
            " · ".fg(theme.muted),
            format!("+{}", review.additions).fg(theme.success),
            format!(" −{}", review.deletions).fg(theme.error),
        ];
        if !review.authors.is_empty() {
            spans.push(" · ".fg(theme.muted));
            spans.push(author_summary(&review.authors).fg(theme.foreground));
        }
        spans
    } else {
        match state.selected_project() {
            Some(project) => {
                let mut spans: Vec<Span> = Vec::new();
                let dirty = project.change_count() > 0 || project.error.is_some();
                spans.push(if dirty {
                    "● ".fg(theme.warning)
                } else {
                    "✓ ".fg(theme.success)
                });
                spans.push(project.label.clone().fg(theme.foreground));
                spans.push(" → ".fg(theme.muted));
                spans.push(project.branch().to_string().fg(theme.accent));
                let sync = project.sync();
                if !sync.is_empty() {
                    spans.push(format!(" {sync}").fg(theme.muted));
                }
                let changes = project.change_count();
                if changes > 0 {
                    spans.push(
                        format!("  {changes} change{}", if changes == 1 { "" } else { "s" })
                            .fg(theme.muted),
                    );
                }
                spans
            }
            None if state.scanning => vec!["scanning…".fg(theme.muted)],
            None => vec!["no projects".fg(theme.muted)],
        }
    };
    ui.header.set_text(header);

    match &state.message {
        Some(message) => {
            ui.message.set_text(&message.text);
            ui.message.fg(if message.error {
                theme.error
            } else {
                theme.success
            });
        }
        None => {
            let scanning = state.scanning && state.projects.is_empty();
            ui.message.set_text(if scanning { "scanning…" } else { "" });
            ui.message.fg(theme.muted);
        }
    }

    let palette_width = width.saturating_sub(6).min(100);
    let palette_left = width.saturating_sub(palette_width) / 2;
    ui.palette
        .width(Length::Cells(palette_width as f32))
        .position(Edge::Left, Length::Cells(palette_left as f32));
    ui.scrim
        .visible(state.palette.is_some() || state.confirm.is_some());
    ui.palette.visible(state.palette.is_some());
    ui.confirm_overlay.visible(state.confirm.is_some());
    if let Some(confirm) = state.confirm.clone() {
        let question = match confirm {
            Confirm::Discard(index) => {
                let path = state
                    .files
                    .get(index)
                    .map(|file| file.path.as_str())
                    .unwrap_or("this file");
                format!("Discard all changes in {path}?")
            }
            Confirm::DropStash(index) => {
                let reference = state
                    .stashes
                    .get(index)
                    .map(|stash| stash.reference.as_str())
                    .unwrap_or("this stash");
                format!("Drop {reference}?")
            }
            Confirm::DeleteBranch(branch) => format!("Delete branch {branch}?"),
        };
        ui.confirm_text.set_text(question);
    }
    if let Some(palette) = &state.palette {
        let context = match palette.context {
            crate::state::PaletteContext::Projects => "project",
            crate::state::PaletteContext::Branches => "branches",
            crate::state::PaletteContext::Files => "changes",
            crate::state::PaletteContext::Diff => "diff",
            crate::state::PaletteContext::History => "history",
            crate::state::PaletteContext::Review => "review",
        };
        ui.palette_label.set_text(format!("Actions · {context}"));
        let rows: Vec<String> = palette
            .visible
            .iter()
            .map(|index| palette.entries[*index].line())
            .collect();
        let count = rows.len();
        ui.palette_list.options(rows);
        if count > 0 {
            ui.palette_list.select(palette.selected);
        }
        ui.palette_list
            .height(Length::Cells(count.clamp(1, 10) as f32));
        ui.palette
            .height(Length::Cells((count.clamp(1, 10) + 4) as f32));
    }

    let filter_focused = focused
        .as_ref()
        .is_some_and(|focused| focused.is(&ui.filter));
    let hint = if state.palette.is_some() {
        " type to filter · ↑/↓ move · enter run · esc close".to_string()
    } else if reviewing {
        " type to filter files · ↑/↓ move · tab diff · esc back · ctrl-k actions".to_string()
    } else if filter_focused {
        " type to filter · ↑/↓ move · ctrl-f/p fetch/pull · ctrl-k actions · esc clear".to_string()
    } else if history_focused
        && state.commits_loading_more
        && state.confirm.is_none()
        && state.prompt.is_none()
    {
        " loading more commits…".to_string()
    } else if history_focused && state.confirm.is_none() && state.prompt.is_none() {
        match state.selected_pipeline() {
            Some(pipeline) if pipeline.status == "failed" => format!(
                " CI #{} failed · l logs · j/k move · ctrl-k actions · esc back",
                pipeline.id
            ),
            Some(pipeline) => format!(
                " CI #{} {} · j/k move · ctrl-k actions · esc back",
                pipeline.id, pipeline.status
            ),
            None => match &state.ci_error {
                Some(error) if state.pipelines.is_empty() => {
                    format!(" CI: {error} · j/k move · ctrl-k actions · esc back")
                }
                _ => " j/k move · ctrl-k actions · esc back".to_string(),
            },
        }
    } else if let Some(prompt) = state.prompt {
        match prompt {
            Prompt::Commit { amend: true } => {
                " enter: amend with this message (empty keeps it) · esc: cancel".to_string()
            }
            Prompt::Commit { amend: false } => " enter: commit · esc: cancel".to_string(),
            Prompt::SquashCommit => {
                " enter: commit squash merge · esc: cancel (changes stay staged)".to_string()
            }
            Prompt::NewBranch => " enter: create branch from HEAD · esc: cancel".to_string(),
            Prompt::Command => " enter: run command · esc: cancel".to_string(),
        }
    } else if state.ci_log.is_some()
        && focused
            .as_ref()
            .is_some_and(|focused| focused.is(&ui.ci_log))
    {
        " j/k scroll · esc close log".to_string()
    } else if branches_focused && state.confirm.is_none() && state.prompt.is_none() {
        if state.branch_tab == BranchTab::Local {
            " j/k · [ ] tabs · b new · space checkout · ctrl-space base · ctrl-m merge · D delete · ctrl-v review · esc filter"
        } else {
            " j/k · [ ] tabs · space checkout · ctrl-v review · esc filter"
        }
        .to_string()
    } else if state.preview_active() {
        " j/k move · tab diff · esc back to history · read-only commit".to_string()
    } else {
        match state.nav {
            Nav::Projects => {
                " j/k move · space stage · d discard · c commit · : actions · b branch · S stash · / filter · enter open · r reload · q quit"
                    .to_string()
            }
            Nav::Review => {
                " type to filter files · ↑/↓ move · tab diff · esc back · ctrl-k actions".to_string()
            }
        }
    };
    ui.hint.set_text(hint);

    ui.commit_row.visible(matches!(
        state.prompt,
        Some(Prompt::Commit { .. } | Prompt::SquashCommit | Prompt::NewBranch)
    ));
    ui.commit.placeholder(if matches!(state.prompt, Some(Prompt::NewBranch)) {
        "new branch name"
    } else {
        "commit message"
    });
    ui.command_row
        .visible(matches!(state.prompt, Some(Prompt::Command)));
    ui.prompt_gap.visible(state.prompt.is_some());
}
