// Layout orchestration

pub mod chat_markdown;
mod chat_table;
pub mod chat_view;
pub mod config_modal;
pub mod confirm;
mod diagram;
pub mod global_settings;
pub mod group_manager;
pub mod help;
pub mod home;
pub mod input;
pub mod integration_manager;
pub mod layout;
pub mod notice;
pub mod panels;
pub mod plugin_sidecar;
pub mod preview;
pub mod review;
pub mod routine_editor;
pub mod search_feedback;
pub mod task_chat;
pub mod terminal_title;
pub(crate) mod text;
pub(crate) mod text_form;
pub mod theme;
pub mod upgrade;
pub mod workspace_nav;
pub mod workspace_tree;

use crate::app::{App, GroupManagerPurpose, Mode, SPINNER_FRAMES};
use crate::ui::{
    config_modal::render_config_modal,
    confirm::render_confirm,
    global_settings::render as render_global_settings,
    group_manager::{render_group_manager, GroupManagerView},
    input::render_input,
    layout::{terminal_sidebar_width, FrameLayout, TerminalLayout, EXPANDED_SIDEBAR_WIDTH},
    preview::{
        render_empty_preview, render_project_preview, render_terminal_preview,
        render_worktree_preview,
    },
    search_feedback::{search_status, SearchFeedback},
    terminal_title::TerminalTitleView,
    text::truncate_to_width,
    workspace_nav::{fit_group_strip, header_title, SidebarLayout},
    workspace_tree::{compute_scroll, render_compact_tree, render_tree, CompactTreeView, TreeView},
};
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, Clear, Paragraph},
};
use wsx_core::{config::global::TerminalSidebar, model::workspace::Selection};

fn git_remote_status_color(behind: usize, ahead: usize) -> Color {
    match (behind, ahead) {
        (0, _) => theme::SUCCESS,
        (_, 0) => theme::ERROR,
        _ => theme::WARNING,
    }
}

fn compact_port_label(ports: &[u16], max_width: usize) -> Option<String> {
    let mut best = None;
    for shown in 1..=ports.len() {
        let mut label = ports[..shown]
            .iter()
            .map(|port| format!(":{port}"))
            .collect::<Vec<_>>()
            .join(" ");
        let remaining = ports.len() - shown;
        if remaining > 0 {
            label.push_str(&format!(" +{remaining}"));
        }
        if Line::from(label.as_str()).width() > max_width {
            break;
        }
        best = Some(label);
    }
    best
}

/// Center a popup of given size within `area`.
pub fn popup_center(area: Rect, w: u16, h: u16) -> Rect {
    let width = w.min(area.width);
    let height = h.min(area.height);
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    Rect::new(x, y, width, height)
}

/// Place a popup in the upper third of `area`.
pub fn popup_upper(area: Rect, w: u16, h: u16) -> Rect {
    let width = w.min(area.width);
    let height = h.min(area.height);
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = (area.y + area.height / 3).min(area.bottom().saturating_sub(height));
    Rect::new(x, y, width, height)
}

pub(crate) fn popup_block<'a>(title: Line<'a>, hints: Line<'a>, border_style: Style) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .title(title)
        .title_bottom(hints.right_aligned())
        .border_style(border_style)
}

fn render_workspace_header(frame: &mut Frame, area: Rect, app: &App) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let title = header_title(app.active_profile.as_deref());
    frame.render_widget(
        Paragraph::new(Span::styled(
            title.as_str(),
            Style::default().fg(theme::TEXT).bold(),
        )),
        area,
    );
    let groups = app.config.ordered_group_keys();
    let strip = fit_group_strip(
        &title,
        &groups,
        &app.active_group,
        usize::from(area.width),
        app.group_header_scroll,
    );
    if let Some(cells) = &strip.left_cells {
        frame.render_widget(
            Paragraph::new(Span::styled("‹", theme::group_scroll_control())),
            Rect::new(area.x.saturating_add(cells.start as u16), area.y, 1, 1),
        );
    }
    for chip in strip.chips {
        let style = theme::group_chip(chip.active);
        frame.render_widget(
            Paragraph::new(Span::styled(format!(" {} ", chip.label), style)),
            Rect::new(
                area.x.saturating_add(chip.cells.start as u16),
                area.y,
                chip.cells.end.saturating_sub(chip.cells.start) as u16,
                1,
            ),
        );
    }
    if let Some(cells) = &strip.right_cells {
        frame.render_widget(
            Paragraph::new(Span::styled("›", theme::group_scroll_control())),
            Rect::new(area.x.saturating_add(cells.start as u16), area.y, 1, 1),
        );
    }
}

// ^ [[wsx UI Patterns]] Responsive layout, capability hints, and direct state projection.
pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    // ^ docs/daemon-live-upgrade.md: the workspace is not shown on a daemon that is being replaced.
    if let Some(gate) = app.upgrade_gate() {
        upgrade::render(frame, area, gate);
        return;
    }
    app.is_mobile = app.force_mobile || area.width < 60;
    let is_mobile = app.is_mobile;
    let layout = FrameLayout::new(area);
    let status = status_bar_view(app);
    let main_area = layout.content;
    app.group_header_area = layout.header;
    match &app.mode {
        Mode::Chats { home } => home::render_header(frame, layout.header, home),
        _ => render_workspace_header(frame, layout.header, app),
    }

    let terminal_mode = matches!(app.mode, Mode::Terminal { .. });
    let terminal_sidebar = app.effective_terminal_sidebar();
    let compact_terminal =
        !is_mobile && terminal_mode && terminal_sidebar == TerminalSidebar::Compact;
    let (tree_area, preview_area) = if is_mobile && terminal_mode {
        (Rect::default(), main_area)
    } else if is_mobile {
        (main_area, Rect::default())
    } else {
        let sidebar_width = if terminal_mode {
            terminal_sidebar_width(terminal_sidebar)
        } else {
            EXPANDED_SIDEBAR_WIDTH
        };
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sidebar_width), Constraint::Min(0)])
            .split(main_area);
        (chunks[0], chunks[1])
    };

    let workspace_focused = matches!(app.mode, Mode::Workspace);
    let sidebar_layout = if compact_terminal {
        SidebarLayout::compact_rail(tree_area)
    } else {
        SidebarLayout::bordered(tree_area)
    };
    let visible_height = sidebar_layout.list.height as usize;
    app.tree_visible_height = visible_height;
    if app.tree_scroll_manual {
        (app.tree_scroll, app.tree_selected) = workspace_tree::scroll_viewport(
            app.tree_scroll,
            app.tree_selected,
            visible_height,
            app.flat().len(),
            0,
        );
    } else {
        app.tree_scroll = compute_scroll(app.tree_selected, visible_height, app.tree_scroll);
    }
    app.tree_area = tree_area;
    app.preview_area = preview_area;
    let sidecar = terminal_mode
        .then(|| app.terminal_sidecar_descriptor(area.width, preview_area.width))
        .flatten();
    let (terminal_preview_area, plugin_area) = match &sidecar {
        Some(descriptor) => {
            let width = descriptor
                .spec
                .preferred_width
                .min(preview_area.width.saturating_sub(60));
            (
                Rect::new(
                    preview_area.x,
                    preview_area.y,
                    preview_area.width.saturating_sub(width),
                    preview_area.height,
                ),
                Rect::new(
                    preview_area.right().saturating_sub(width),
                    preview_area.y,
                    width,
                    preview_area.height,
                ),
            )
        }
        None => (preview_area, Rect::default()),
    };
    app.plugin_area = plugin_area;
    let has_terminal_preview = matches!(
        app.current_selection(),
        Selection::Session(..) | Selection::Pane(..)
    );
    let terminal_layout = has_terminal_preview
        .then(|| TerminalLayout::new(terminal_preview_area, app.config.terminal_title_position));
    app.terminal_area = terminal_layout.map_or(Rect::default(), |layout| layout.viewport);
    let terminal_breadcrumb_area =
        terminal_layout.map_or(Rect::default(), |layout| layout.breadcrumb);

    let is_move_mode = matches!(
        app.mode,
        Mode::Move { .. } | Mode::MoveWorktree { .. } | Mode::MoveSession { .. }
    );
    if tree_area.width > 0 && tree_area.height > 0 {
        if workspace_focused {
            frame.render_widget(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme::TEXT_SUBTLE)),
                tree_area,
            );
        }
        if let Mode::GroupManager {
            selected,
            scroll,
            purpose,
        } = &app.mode
        {
            let assign_path = match purpose {
                GroupManagerPurpose::Assign { project_idx } => app
                    .workspace
                    .projects
                    .get(*project_idx)
                    .map(|p| p.path.as_path()),
                GroupManagerPurpose::Switch => None,
            };
            render_group_manager(
                frame,
                tree_area,
                GroupManagerView {
                    selected: *selected,
                    scroll: *scroll,
                    config: &app.config,
                    active_group: &app.active_group,
                    assign_path,
                },
            );
        } else {
            let search = if let Mode::Search { query, .. } = &app.mode {
                Some(SearchFeedback {
                    query,
                    counts: app.search_counts().unwrap_or_default(),
                })
            } else {
                None
            };
            if compact_terminal {
                render_compact_tree(
                    frame,
                    sidebar_layout,
                    CompactTreeView {
                        muted_terminals: app.muted_terminals(),
                        workspace: &app.workspace,
                        flat: app.flat(),
                        stale_projects: app.stale_collapsed_projects(),
                        attention: app.chat_asks(),
                        selected: app.tree_selected,
                        scroll_offset: app.tree_scroll,
                        animation_frame: app.spinner_frame,
                        search,
                    },
                );
            } else {
                render_tree(
                    frame,
                    sidebar_layout,
                    TreeView {
                        muted_terminals: app.muted_terminals(),
                        workspace: &app.workspace,
                        flat: app.flat(),
                        stale_projects: app.stale_collapsed_projects(),
                        attention: app.chat_asks(),
                        selected: app.tree_selected,
                        scroll_offset: app.tree_scroll,
                        is_move_mode,
                        port_visibility: app.config.port_visibility,
                        animation_frame: app.spinner_frame,
                        search,
                    },
                );
            }
        }
    }
    if !is_mobile && !workspace_focused && tree_area.width > 0 {
        let divider_x = tree_area.x + tree_area.width.saturating_sub(1);
        let buffer = frame.buffer_mut();
        for y in tree_area.y..tree_area.y + tree_area.height {
            buffer[(divider_x, y)].set_symbol("│");
            buffer[(divider_x, y)].set_style(Style::default().fg(theme::DIVIDER));
        }
    }

    if preview_area.width > 0 {
        match app.current_selection() {
            Selection::Session(pi, wi, si) => {
                if let Some((project, worktree, session)) =
                    app.workspace.projects.get(pi).and_then(|project| {
                        project.worktrees.get(wi).and_then(|worktree| {
                            worktree
                                .sessions
                                .get(si)
                                .map(|session| (project, worktree, session))
                        })
                    })
                {
                    terminal_title::render(
                        frame,
                        terminal_breadcrumb_area,
                        TerminalTitleView {
                            project,
                            worktree,
                            session,
                            pane: None,
                            animation_frame: app.spinner_frame,
                        },
                    );
                    render_terminal_preview(
                        frame,
                        app.terminal_area,
                        app.terminal_surface(session.pane_id, session.terminal_id),
                        matches!(app.mode, Mode::Terminal { .. }),
                    );
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::Pane(pi, wi, si, pane_idx) => {
                if let Some((project, worktree, session, pane)) =
                    app.workspace.projects.get(pi).and_then(|project| {
                        project.worktrees.get(wi).and_then(|worktree| {
                            worktree.sessions.get(si).and_then(|session| {
                                session
                                    .panes
                                    .get(pane_idx)
                                    .map(|pane| (project, worktree, session, pane))
                            })
                        })
                    })
                {
                    terminal_title::render(
                        frame,
                        terminal_breadcrumb_area,
                        TerminalTitleView {
                            project,
                            worktree,
                            session,
                            pane: Some(pane),
                            animation_frame: app.spinner_frame,
                        },
                    );
                    render_terminal_preview(
                        frame,
                        app.terminal_area,
                        app.terminal_surface(pane.pane_id, pane.terminal_id),
                        matches!(app.mode, Mode::Terminal { .. }),
                    );
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::Worktree(pi, wi) => {
                let found = app.workspace.projects.get(pi).and_then(|p| {
                    p.worktrees.get(wi).map(|wt| {
                        let title = format!("{} › {}", p.name, wt.display_name());
                        title
                    })
                });
                if let Some(title) = found {
                    if let Some(wt) = app
                        .workspace
                        .projects
                        .get(pi)
                        .and_then(|p| p.worktrees.get(wi))
                    {
                        if let Some(review) = app.review.as_ref().filter(|r| r.path == wt.path) {
                            self::review::render(
                                frame,
                                preview_area,
                                preview::worktree_preview_lines(wt, preview_area, false),
                                review,
                            );
                        } else {
                            render_worktree_preview(frame, preview_area, wt, &title);
                        }
                    } else {
                        render_empty_preview(frame, preview_area);
                    }
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::Project(pi) => {
                if let Some(project) = app.workspace.projects.get(pi) {
                    render_project_preview(frame, preview_area, project);
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::RoutinesHeader(pi) => {
                if let Some(project) = app.workspace.projects.get(pi) {
                    preview::render_routines_preview(frame, preview_area, project);
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::Routine(pi, ri) => {
                if let Some(project) = app.workspace.projects.get(pi) {
                    if let Some(routine) = project.routines.get(ri) {
                        preview::render_routine_preview(frame, preview_area, project, routine, 0);
                    } else {
                        render_empty_preview(frame, preview_area);
                    }
                } else {
                    render_empty_preview(frame, preview_area);
                }
            }
            Selection::None => render_empty_preview(frame, preview_area),
        }
    }

    if let Some(descriptor) = sidecar.as_ref() {
        plugin_sidecar::render(
            frame,
            plugin_area,
            descriptor,
            app.plugin_view(&descriptor.plugin_id),
        );
    }

    let mut footer = layout.footer;
    // ^ Printing the physical bottom-right cell can scroll an autowrapping alternate screen.
    // Keep the guard in outer chrome so the embedded terminal retains its complete rectangle.
    footer.width = footer.width.saturating_sub(1);
    render_status_bar(frame, footer, app, &status);
    notice::render(frame, area, app);
    render_overlay(frame, main_area, app);
}

fn render_overlay(frame: &mut Frame, area: Rect, app: &mut App) {
    match &mut app.mode {
        Mode::Input { context, state } => {
            let title = context.title();
            render_input(frame, area, state, title);
        }
        Mode::Confirm { message, .. } => {
            render_confirm(frame, area, message);
        }
        Mode::Config { project_idx } => {
            let pi = *project_idx;
            if let Some(project) = app.workspace.projects.get(pi) {
                let default_config;
                let config = match &project.config {
                    Some(config) => config,
                    None => {
                        default_config = Default::default();
                        &default_config
                    }
                };
                render_config_modal(frame, area, config, &project.name);
            }
        }
        Mode::GlobalSettings { form } => render_global_settings(frame, area, form),
        Mode::IntegrationManager { manager, .. } => {
            integration_manager::render(frame, area, manager)
        }
        Mode::Help(_) => {}
        Mode::RoutinePresetPicker { selected, .. } => {
            routine_editor::render_preset_picker(frame, area, *selected)
        }
        Mode::RoutineEditor {
            form,
            original_name,
            can_rename,
            ..
        } => routine_editor::render(frame, area, form, original_name.is_some(), *can_rename),
        Mode::RoutineDetail {
            project_path,
            routine_name,
            scroll,
        } => {
            if let Some(project) = app
                .workspace
                .projects
                .iter()
                .find(|project| project.path == *project_path)
            {
                if let Some(routine) = project
                    .routines
                    .iter()
                    .find(|view| view.routine.name == *routine_name)
                {
                    frame.render_widget(Clear, area);
                    preview::render_routine_preview(frame, area, project, routine, *scroll);
                } else {
                    render_empty_preview(frame, area);
                }
            }
        }
        Mode::Panels { view } => panels::render(frame, area, view),
        Mode::Chats { home } => {
            // ^ From `chat.wide_columns` Home's list is a sidebar with the selected chat beside it.
            let wide = area.width >= app.config.chat.wide_columns
                && home.screen == crate::home::Screen::Home
                && home.usage.is_none();
            home.wide.set(wide);
            home.areas.clear();
            home.areas
                .composer_lines
                .set(usize::from(app.config.chat.composer_lines));
            home.areas
                .spinner
                .set(SPINNER_FRAMES[app.spinner_frame % SPINNER_FRAMES.len()]);
            home.areas
                .window_margin
                .set(usize::from(app.config.chat.window_margin));
            home.areas
                .page_entries
                .set(usize::from(app.config.chat.page_entries));
            let mut rest = area;
            if wide {
                let side = home::sidebar_width(area.width);
                home::render_sidebar(
                    frame,
                    Rect {
                        width: side,
                        ..area
                    },
                    home,
                );
                rest = Rect {
                    x: area.x + side,
                    width: area.width - side,
                    ..area
                };
            }
            match &home.view {
                // ^ The usage screen takes the whole pane, over the chat a wide terminal keeps open.
                _ if home.usage.is_some() => home::render(frame, area, home),
                Some(view) => {
                    view.sidebar.set(wide);
                    chat_view::render(frame, rest, view, &home.areas);
                }
                None if wide => {}
                None => home::render(frame, area, home),
            }
            if let (true, Some((_, form))) = (wide, &home.new_chat) {
                home::render_new_chat(frame, area, form, home.areas.composer_lines.get());
            }
            if let Some(form) = &home.line {
                home::render_line_form(frame, area, form);
            }
        }
        Mode::Workspace
        | Mode::Terminal { .. }
        | Mode::Move { .. }
        | Mode::MoveWorktree { .. }
        | Mode::MoveSession { .. }
        | Mode::Search { .. }
        | Mode::GroupManager { .. } => {}
    }
    help::render(frame, area, app);
}

pub(crate) const IDLE_ITERATION_HINT: &str = "(i/I)idle";
pub(crate) const ACTIVE_ITERATION_HINT: &str = "(a/A)active";
pub(crate) const ATTENTION_ITERATION_HINT: &str = "(n/N)attention";
const SESSION_ITERATION_HINTS: [&str; 3] = [
    IDLE_ITERATION_HINT,
    ACTIVE_ITERATION_HINT,
    ATTENTION_ITERATION_HINT,
];

struct StatusBarView {
    mode: &'static str,
    badge: theme::ModeBadge,
    hints: Vec<String>,
    accent_first_hint: bool,
    global_hints: Vec<String>,
    /// A deploy or release running now (`ChatScreen::deploying`), in the open chat.
    deploy: Option<String>,
    release: StatusReleaseView,
}

struct StatusReleaseView {
    current: &'static str,
    update: Option<String>,
    visible: bool,
    wake_mode: bool,
}

fn status_bar_view(app: &App) -> StatusBarView {
    let (mode, badge, hints) = match &app.mode {
        Mode::Workspace => {
            let mut hints = match app.current_selection() {
                Selection::Project(_) if app.config.groups.is_empty() => vec![
                    "(e)dit",
                    "(w)orktree",
                    "(u)routine",
                    "(d)unregister",
                    "(v/M)panels",
                    "(T)groups",
                ],
                Selection::Project(_) => vec![
                    "(e)dit",
                    "(w)orktree",
                    "(u)routine",
                    "(d)unregister",
                    "(v/M)panels",
                    "(m)ove",
                    "(g)roup",
                ],
                Selection::Worktree(..) => {
                    if let Some(review) = &app.review {
                        if review.diff_focus {
                            vec![
                                "(j/k)scroll",
                                "([/])hunk",
                                "(PgUp/PgDn)page",
                                "(r)efresh",
                                "(esc)files",
                            ]
                        } else {
                            vec!["(j/k)file", "(enter)diff", "(r)efresh", "(esc)workspace"]
                        }
                    } else if app.review_available {
                        vec![
                            "(tab)changes",
                            "(s)ession",
                            "(u)routine",
                            "(m)ove",
                            "(d)elete",
                            "(?)help",
                        ]
                    } else {
                        vec!["(s)ession", "(u)routine", "(m)ove", "(d)elete", "(?)help"]
                    }
                }
                Selection::Session(..) => vec![
                    "(C)interrupt",
                    "(|/-)split",
                    "(u)routine",
                    "(m)ove",
                    "(d)close",
                    "(?)help",
                ],
                Selection::Pane(..) => vec![
                    "(|)split",
                    "(-)split",
                    "(C)interrupt",
                    "(u)routine",
                    "(d)close",
                ],
                Selection::RoutinesHeader(_) => vec!["(u)new", "(?)help"],
                Selection::Routine(..) => {
                    vec!["(r)un", "(space)on/off", "(e)dit", "(d)elete", "(?)help"]
                }
                Selection::None => vec!["(p)add project", "(?)help"],
            }
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
            hints.extend(SESSION_ITERATION_HINTS.map(str::to_string));
            // ^ Last, so a narrow footer drops it first.
            hints.push("(M)achine".into());
            ("WORKSPACE", theme::ModeBadge::Navigation, hints)
        }
        Mode::Terminal { .. } => (
            "TERMINAL",
            theme::ModeBadge::Terminal,
            app.terminal_command_hints(),
        ),
        Mode::Input { .. } => ("INPUT", theme::ModeBadge::Input, Vec::new()),
        Mode::Confirm { .. } => ("CONFIRM", theme::ModeBadge::Confirm, Vec::new()),
        Mode::Config { .. } | Mode::GlobalSettings { .. } | Mode::IntegrationManager { .. } => {
            ("CONFIG", theme::ModeBadge::Config, Vec::new())
        }
        Mode::Move { .. } | Mode::MoveWorktree { .. } | Mode::MoveSession { .. } => (
            "MOVE",
            theme::ModeBadge::Move,
            vec!["(j/k)reorder".into(), "Esc: done".into()],
        ),
        Mode::Help(_) => ("HELP", theme::ModeBadge::Info, Vec::new()),
        Mode::Search { .. } => (
            "SEARCH",
            theme::ModeBadge::Input,
            vec!["Enter: next".into(), "Esc: exit".into()],
        ),
        Mode::GroupManager { purpose, .. } => match purpose {
            GroupManagerPurpose::Switch => (
                "GROUPS",
                theme::ModeBadge::Config,
                vec![
                    "(j/k)navigate".into(),
                    "(Space)toggle".into(),
                    "(a)dd".into(),
                    "(r)ename".into(),
                    "(d)elete".into(),
                    "Esc: back".into(),
                ],
            ),
            GroupManagerPurpose::Assign { .. } => (
                "GROUPS",
                theme::ModeBadge::Config,
                vec![
                    "(j/k)navigate".into(),
                    "(Space)toggle".into(),
                    "Esc: close".into(),
                ],
            ),
        },
        Mode::RoutinePresetPicker { .. } => ("RUNNER", theme::ModeBadge::Routine, Vec::new()),
        Mode::RoutineEditor { .. } => ("ROUTINE", theme::ModeBadge::Routine, Vec::new()),
        Mode::RoutineDetail { .. } => (
            "DETAIL",
            theme::ModeBadge::Info,
            vec!["(j/k)scroll".into(), "Esc: close".into()],
        ),
        Mode::Panels { view } => {
            let mut hints = vec!["(j/k)scroll".to_string()];
            if view.panels.as_ref().is_some_and(|panels| panels.len() > 1) {
                hints.push("(tab)next".into());
            }
            hints.extend(["(R)un".into(), "Esc: close".into()]);
            ("PANELS", theme::ModeBadge::Info, hints)
        }
        Mode::Chats { home } if home.new_chat.is_some() => (
            "NEW CHAT",
            theme::ModeBadge::Info,
            vec!["Enter: create".into(), "Esc: cancel".into()],
        ),
        Mode::Chats { home } if home.line.is_some() => (
            "CHATS",
            theme::ModeBadge::Info,
            vec!["Enter: save".into(), "Esc: cancel".into()],
        ),
        Mode::Chats { home } if home.usage.is_some() => (
            "USAGE",
            theme::ModeBadge::Info,
            vec!["(u)tokens".into(), "(a)gent".into(), "Esc: back".into()],
        ),
        Mode::Chats { home } if home.closing().is_some_and(|(_, unapplied)| unapplied > 0) => (
            "CHATS",
            theme::ModeBadge::Info,
            vec!["(A)pply".into(), "(D)rop".into(), "Esc: cancel".into()],
        ),
        Mode::Chats { home } if home.close_chat.is_some() => (
            "CHATS",
            theme::ModeBadge::Info,
            vec!["(y)es".into(), "(n)o".into()],
        ),
        Mode::Chats { home } => match &home.view {
            None => {
                let mut hints = vec!["(j/k)move".to_string()];
                if home.screen == crate::home::Screen::Routines {
                    hints.extend(["(r)un now".into(), "(e)nable or disable".into()]);
                } else {
                    hints.push("(enter)open".into());
                }
                if home.screen == crate::home::Screen::Home {
                    hints.extend([
                        "(n)ew chat".into(),
                        "(d)close chat".into(),
                        "(x)dismiss".into(),
                    ]);
                }
                hints.extend([
                    "(tab)switch".into(),
                    "(u)sage".into(),
                    "(?)help".into(),
                    "Esc: quit".into(),
                ]);
                match home.screen {
                    crate::home::Screen::Home => ("HOME", theme::ModeBadge::Info, hints),
                    crate::home::Screen::Activity => ("ACTIVITY", theme::ModeBadge::Info, hints),
                    crate::home::Screen::Routines => ("ROUTINES", theme::ModeBadge::Info, hints),
                }
            }
            Some(view) => chat_view_status(view),
        },
    };
    // ^ Global quit hints stay right-aligned; single-key labels complete the word after the key.
    let global_hints = match &app.mode {
        Mode::Workspace => vec!["(,)config".into(), "(q)uit".into()],
        Mode::Terminal { .. } => Vec::new(),
        _ => Vec::new(),
    };
    StatusBarView {
        mode,
        badge,
        hints,
        accent_first_hint: matches!(app.mode, Mode::Terminal { .. })
            && app.terminal_prefix_pending(),
        global_hints,
        deploy: match &app.mode {
            Mode::Chats { home } => home
                .view
                .as_ref()
                .and_then(|view| view.chat.deploying.clone()),
            _ => None,
        },
        release: StatusReleaseView {
            current: env!("CARGO_PKG_VERSION"),
            update: app.update_available.clone(),
            visible: app.config.show_release_status,
            wake_mode: cfg!(target_os = "macos") && app.config.wake_mode,
        },
    }
}

fn fit_hints(hints: &[String], available_width: usize) -> String {
    let mut visible = String::new();
    for hint in hints {
        let candidate = if visible.is_empty() {
            hint.clone()
        } else {
            format!("{visible}  {hint}")
        };
        if Line::from(candidate.as_str()).width() > available_width {
            break;
        }
        visible = candidate;
    }
    visible
}

fn status_release_line(view: &StatusReleaseView, available_width: usize) -> Line<'static> {
    let wake = view.wake_mode.then_some(" ☕︎");
    let current = view.visible.then(|| format!(" v{} ", view.current));
    if let (Some(current), Some(update)) = (current.as_ref(), &view.update) {
        let wake = wake.unwrap_or_default();
        let displayed_current = if wake.is_empty() {
            current.as_str()
        } else {
            current.trim_start()
        };
        let update = format!("↑ v{update} ");
        if Line::from(format!("{wake}{displayed_current}{update}")).width() <= available_width {
            let mut spans = Vec::new();
            if !wake.is_empty() {
                spans.push(Span::styled(wake, Style::default().fg(theme::TEXT_MUTED)));
            }
            spans.push(Span::styled(
                displayed_current.to_string(),
                Style::default().fg(theme::TEXT_MUTED),
            ));
            spans.push(Span::styled(
                update,
                Style::default().fg(theme::WARNING).bold(),
            ));
            return Line::from(spans);
        }
    }
    if let (Some(wake), Some(current)) = (wake, current.as_ref()) {
        let current = current.trim_start();
        if Line::from(format!("{wake}{current}")).width() <= available_width {
            return Line::from(Span::styled(
                format!("{wake}{current}"),
                Style::default().fg(theme::TEXT_MUTED),
            ));
        }
    }
    if let Some(current) = current {
        if Line::from(current.as_str()).width() <= available_width {
            return Line::from(Span::styled(
                current,
                Style::default().fg(theme::TEXT_MUTED),
            ));
        }
    }
    if let Some(wake) = wake {
        if Line::from(wake).width() <= available_width {
            return Line::from(Span::styled(wake, Style::default().fg(theme::TEXT_MUTED)));
        }
    }
    Line::default()
}

/// A running deploy at the key bar's right, before the version: `> deploying 175e59f3 · 7m`, the
/// `>` in the accent and the words muted (the web's `DeployLine`). None of it when less than a
/// short stretch is left beside `release`.
fn status_deploy(words: Option<&str>, release: Line<'static>, available: usize) -> Line<'static> {
    let Some(words) = words else { return release };
    let room = available.saturating_sub(release.width() + 3);
    if room < 12 {
        return release;
    }
    let mut spans = vec![
        Span::styled("> ", Style::default().fg(theme::ACCENT)),
        Span::styled(
            truncate_to_width(words, room),
            Style::default().fg(theme::TEXT_MUTED),
        ),
        Span::raw(" "),
    ];
    spans.extend(release.spans);
    Line::from(spans)
}

fn status_regions(area: Rect, release_width: usize) -> (Rect, Rect) {
    let release_width = u16::try_from(release_width)
        .unwrap_or(u16::MAX)
        .min(area.width);
    let content_width = area.width.saturating_sub(release_width);
    (
        Rect::new(area.x, area.y, content_width, area.height),
        Rect::new(
            area.x.saturating_add(content_width),
            area.y,
            release_width,
            area.height,
        ),
    )
}

fn render_status_bar(frame: &mut Frame, area: Rect, app: &App, view: &StatusBarView) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let mode_text = format!(" {} ", view.mode);
    let badge_width = Line::from(mode_text.as_str()).width();
    let context_min_width = if let Mode::Search { query, .. } = &app.mode {
        Line::from(format!(" /{query}_ ({})", app.search_total())).width()
    } else {
        view.hints
            .first()
            .map(|hint| Line::from(format!(" {hint}")).width())
            .unwrap_or(0)
    };
    let right = usize::from(area.width).saturating_sub(badge_width + context_min_width);
    let release = status_deploy(
        view.deploy.as_deref(),
        status_release_line(&view.release, right),
        right,
    );
    let release_width = release.width();
    let (content_area, release_area) = status_regions(area, release_width);
    let badge_style = theme::mode_badge(view.badge);

    let activity = if app.is_busy() {
        let labels = app
            .jobs
            .iter()
            .map(|job| job.label.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        Some((
            format!(
                " {} {} ",
                SPINNER_FRAMES[app.spinner_frame % SPINNER_FRAMES.len()],
                labels
            ),
            Style::default().fg(theme::WORKING),
        ))
    } else {
        None
    };
    let activity_width = activity
        .as_ref()
        .map(|(text, _)| Line::from(text.as_str()).width())
        .unwrap_or(0);
    let content_width = usize::from(content_area.width);
    let global_available =
        content_width.saturating_sub(badge_width + activity_width + context_min_width);
    let global = fit_hints(&view.global_hints, global_available.saturating_sub(2));
    let global_text = if global.is_empty() {
        String::new()
    } else {
        format!(" {global} ")
    };
    let global_width = Line::from(global_text.as_str()).width();
    let available = content_width.saturating_sub(badge_width + global_width + activity_width + 1);
    let hint_text = if let Mode::Search { query, .. } = &app.mode {
        search_status(query, app.search_total(), available)
    } else {
        let fitted = fit_hints(&view.hints, available.saturating_sub(1));
        if fitted.is_empty() {
            String::new()
        } else {
            format!(" {fitted}")
        }
    };
    let left_width = badge_width + Line::from(hint_text.as_str()).width();
    let pad = content_width.saturating_sub(left_width + global_width + activity_width);
    let mut spans = vec![Span::styled(mode_text, badge_style)];
    let first_hint = view
        .hints
        .first()
        .map(|hint| format!(" {hint}"))
        .unwrap_or_default();
    if view.accent_first_hint && hint_text.starts_with(&first_hint) {
        spans.push(Span::styled(
            first_hint.clone(),
            Style::default().fg(theme::ACCENT).bold(),
        ));
        spans.push(Span::styled(
            hint_text[first_hint.len()..].to_string(),
            Style::default().fg(theme::TEXT_MUTED),
        ));
    } else {
        spans.push(Span::styled(
            hint_text,
            Style::default().fg(theme::TEXT_MUTED),
        ));
    }
    spans.extend([
        Span::raw(" ".repeat(pad)),
        Span::styled(global_text, Style::default().fg(theme::TEXT_MUTED)),
    ]);
    if let Some((text, style)) = activity {
        spans.push(Span::styled(text, style));
    }
    if content_area.width > 0 {
        frame.render_widget(Paragraph::new(Line::from(spans)), content_area);
    }
    if release_area.width > 0 {
        frame.render_widget(
            Paragraph::new(release).alignment(Alignment::Right),
            release_area,
        );
    }
}

/// The footer of the open chat: its rail, task or messages, whichever has the keys.
fn chat_view_status(
    view: &crate::chat_view::ChatView,
) -> (&'static str, theme::ModeBadge, Vec<String>) {
    use crate::chat_view::Region;
    match view.focus() {
        Region::Rail => (
            "CHATS",
            theme::ModeBadge::Info,
            vec![
                "(j/k)move".into(),
                "Enter: write".into(),
                "(n)ew chat".into(),
                "(d)close chat".into(),
                "(tab)Activity".into(),
                "(?)help".into(),
                "Esc: quit".into(),
            ],
        ),
        // ^ The task beside the chat while it has the keys: its actions, then how to leave it.
        Region::Task => {
            let hints = match view.confirm {
                Some(_) => vec!["(y)es".into(), "(n)o".into()],
                None => {
                    let mut hints = chat_view::detail_hints(view);
                    hints.insert(1, "(S)hell".into());
                    hints.push(
                        if view.sidebar.get() {
                            "tab: chats"
                        } else {
                            "tab: chat"
                        }
                        .into(),
                    );
                    hints.push("Esc: close".into());
                    hints
                }
            };
            ("TASK", theme::ModeBadge::Info, hints)
        }
        Region::Chat => {
            let mut hints = task_chat::hints(&view.chat);
            if view.chat.focus == crate::task_chat::Focus::Chat {
                if view.detail_task().is_some() {
                    hints.insert(0, "tab: task".into());
                }
                hints.push("^g chats".into());
            }
            (
                if view.chat.chat.is_some() {
                    "CHAT"
                } else {
                    "LEAD"
                },
                theme::ModeBadge::Info,
                hints,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compact_port_label, fit_hints, status_deploy, status_regions, status_release_line, theme,
        StatusReleaseView,
    };

    fn line_text(line: &ratatui::text::Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn compact_port_labels_show_actual_ports_that_fit() {
        let ports = [5173, 8081, 9000];

        assert_eq!(
            compact_port_label(&ports, 18).as_deref(),
            Some(":5173 :8081 :9000")
        );
        assert_eq!(compact_port_label(&ports, 13).as_deref(), Some(":5173 +2"));
        assert_eq!(compact_port_label(&ports, 7), None);
    }

    #[test]
    fn status_hints_stop_before_exceeding_one_line() {
        let hints = vec![
            "(C)interrupt".to_string(),
            "(d)close".to_string(),
            "(?)help".to_string(),
        ];
        assert_eq!(fit_hints(&hints, 29), "(C)interrupt  (d)close");
        assert_eq!(fit_hints(&hints, 5), "");
    }

    #[test]
    fn a_running_deploy_stands_before_the_version_in_the_accent_and_muted() {
        let view = StatusReleaseView {
            current: "0.20.0",
            update: None,
            visible: true,
            wake_mode: false,
        };
        let words = "deploying 175e59f3 · 7m";
        let line = status_deploy(Some(words), status_release_line(&view, 80), 60);
        assert_eq!(line_text(&line), format!("> {words}  v0.20.0 "));
        assert_eq!(line.spans[0].style.fg, Some(theme::ACCENT));
        assert_eq!(line.spans[1].style.fg, Some(theme::TEXT_MUTED));
        let narrow = status_deploy(Some(words), status_release_line(&view, 20), 20);
        assert_eq!(line_text(&narrow), " v0.20.0 ");
        let ended = status_deploy(None, status_release_line(&view, 80), 60);
        assert_eq!(line_text(&ended), " v0.20.0 ");
    }

    #[test]
    fn status_release_always_shows_the_running_version() {
        let view = StatusReleaseView {
            current: "0.20.0",
            update: None,
            visible: true,
            wake_mode: false,
        };

        let current = status_release_line(&view, 80);
        assert_eq!(line_text(&current), " v0.20.0 ");
        assert_eq!(current.spans[0].style.fg, Some(theme::TEXT_MUTED));
    }

    #[test]
    fn status_release_shows_current_and_available_versions() {
        let view = StatusReleaseView {
            current: "0.20.0",
            update: Some("0.21.0".into()),
            visible: true,
            wake_mode: false,
        };

        let full = status_release_line(&view, 80);
        assert_eq!(line_text(&full), " v0.20.0 ↑ v0.21.0 ");
        assert_eq!(full.spans[0].style.fg, Some(theme::TEXT_MUTED));
        assert_eq!(full.spans[1].style.fg, Some(theme::WARNING));
    }

    #[test]
    fn narrow_status_drops_update_before_running_version() {
        let view = StatusReleaseView {
            current: "0.20.0",
            update: Some("0.21.0".into()),
            visible: true,
            wake_mode: false,
        };

        assert_eq!(line_text(&status_release_line(&view, 13)), " v0.20.0 ");
        assert_eq!(line_text(&status_release_line(&view, 9)), " v0.20.0 ");
        assert!(status_release_line(&view, 8).spans.is_empty());
    }

    #[test]
    fn hidden_release_status_reserves_no_footer_space() {
        let view = StatusReleaseView {
            current: "0.20.0",
            update: Some("0.21.0".into()),
            visible: false,
            wake_mode: false,
        };

        assert!(status_release_line(&view, 80).spans.is_empty());
    }

    #[test]
    fn wake_mode_indicator_precedes_release_and_remains_without_version() {
        let mut view = StatusReleaseView {
            current: "0.20.0",
            update: None,
            visible: true,
            wake_mode: true,
        };
        let configured = status_release_line(&view, 80);
        assert_eq!(line_text(&configured), " ☕︎v0.20.0 ");
        assert_eq!(configured.spans[0].style.fg, Some(theme::TEXT_MUTED));

        view.update = Some("0.21.0".into());
        assert_eq!(
            line_text(&status_release_line(&view, 80)),
            " ☕︎v0.20.0 ↑ v0.21.0 "
        );

        view.visible = false;
        assert_eq!(line_text(&status_release_line(&view, 80)), " ☕︎");
    }

    #[test]
    fn rust_ui_sources_reject_duplicated_parenthesized_mnemonics() {
        fn rust_files(directory: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(directory).unwrap().filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    rust_files(&path, files);
                } else if path.extension().and_then(|value| value.to_str()) == Some("rs") {
                    files.push(path);
                }
            }
        }

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&root, &mut files);
        let mut violations = Vec::new();
        for path in files {
            let source = std::fs::read(&path).unwrap();
            for (index, window) in source.windows(4).enumerate() {
                if window[0] == b'('
                    && window[1].is_ascii_alphabetic()
                    && window[2] == b')'
                    && window[1].eq_ignore_ascii_case(&window[3])
                {
                    let line = source[..index]
                        .iter()
                        .filter(|byte| **byte == b'\n')
                        .count()
                        + 1;
                    violations.push(format!("{}:{line}", path.display()));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "mnemonic key is repeated after its parenthesized prefix: {violations:?}"
        );
    }

    #[test]
    fn release_region_stays_at_the_bottom_right_boundary() {
        let area = ratatui::layout::Rect::new(4, 9, 80, 1);
        let (content, release) = status_regions(area, 14);

        assert_eq!(content, ratatui::layout::Rect::new(4, 9, 66, 1));
        assert_eq!(release, ratatui::layout::Rect::new(70, 9, 14, 1));
        assert_eq!(release.right(), area.right());
    }
}
