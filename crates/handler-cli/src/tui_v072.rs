//! Modern Green-Black Codex-Style Ratatui TUI Renderer & Hit-Test Geometry (Handler v0.8.0).
//!
//! Visual design aligned 1:1 with Handler Desktop (obsidian black + emerald green) and Codex CLI:
//! 1. Deep obsidian black canvas (`#111112`) + Handler emerald green (`#10B981` / `#34D399`).
//! 2. Centered official Handler Brain-Shield H Logo rendered in crisp Unicode Braille dot-matrix art.
//! 3. Minimal top-left header (`>_ Handler (v0.8.0)` + cwd + permissions/mode) with zero heavy box clutter.
//! 4. Bottom-sheet 4-step interactive `/model` picker (Model -> Execution Mode -> Reasoning Effort -> Context)
//!    plus interactive `/provider` Add Model Provider wizard.
//! 5. Collapsible left Projects & Tasks sidebar (`←`/`→` keyboard + mouse click) matching Codex Group:Project UX.
//! 6. Borderless streaming feed with `┃` semantic left bars, collapsible tool cards (`Ctrl+O`), and `/btw` overlay (`Ctrl+B`).

use ratatui::{
    backend::TestBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
    Frame, Terminal,
};

// ---- Handler Desktop Green-Black Palette ----
pub const COLOR_BG_BLACK: Color = Color::Rgb(17, 17, 18); // #111112 (--bg-canvas)
pub const COLOR_BG_SLATE: Color = COLOR_BG_BLACK; // alias kept for compatibility
pub const COLOR_SURFACE: Color = Color::Rgb(26, 28, 30); // #1A1C1E
pub const COLOR_SURFACE_ELEVATED: Color = Color::Rgb(32, 36, 38); // #202426
pub const COLOR_USER_STRIP_BG: Color = Color::Rgb(48, 51, 56); // Codex-style elevated white-tinted user bar (Image 3)
pub const COLOR_BORDER: Color = Color::Rgb(42, 50, 47); // subtle dark green-gray hairline
pub const COLOR_GREEN_SOLID: Color = Color::Rgb(16, 185, 129); // #10B981 (selection bar)
pub const COLOR_EMERALD: Color = Color::Rgb(52, 211, 153); // #34D399 (brand primary accent)
pub const COLOR_GREEN_DIM: Color = Color::Rgb(42, 138, 102); // subtle logo emerald
pub const COLOR_CYAN: Color = COLOR_EMERALD; // unified emerald accent across TUI
pub const COLOR_AMBER: Color = Color::Rgb(251, 191, 36); // #FBBF24
pub const COLOR_ROSE: Color = Color::Rgb(248, 113, 113); // #F87171
pub const COLOR_TEXT_PRIMARY: Color = Color::Rgb(242, 242, 243); // #F2F2F3
pub const COLOR_TEXT_SECONDARY: Color = Color::Rgb(161, 161, 170); // #A1A1AA
pub const COLOR_TEXT_MUTED: Color = Color::Rgb(113, 113, 122); // #71717A
pub const COLOR_TEXT_ON_GREEN: Color = Color::Rgb(10, 14, 13); // crisp dark text on emerald bar

/// Official Handler Brain-Shield H logo converted directly from `handler-logo.png` into Unicode Braille dot-matrix art.
pub const HANDLER_BRAILLE_LOGO: &[&str] = &[
    "⠀⠀⢀⠤⠐⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠂⠤⡀⠀⠀",
    "⠀⡔⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠈⢢⠀",
    "⢰⠀⠀⠀⠀⠀⠀⠀⠀⠀⣠⡾⠛⢷⡄⠀⢸⣿⣷⣦⣤⣀⡀⠀⠀⠀⠀⠀⠀⡆",
    "⢸⠀⠀⠀⠀⠀⢀⣴⠟⠛⠛⢀⡀⠀⣿⠀⢸⣿⠀⠈⠉⠛⠿⢿⣶⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠀⠀⣾⢁⣀⣀⣠⡿⠁⠀⣿⠀⢸⣿⠀⢰⣷⡆⠀⢸⣿⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠀⣠⣿⡏⠉⠉⠻⣷⠀⢀⣿⠀⢸⣿⠀⣸⣿⡇⠀⢸⣿⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⣼⠏⠀⠙⠷⠄⢀⣿⠟⠛⣿⣴⣾⡿⠿⠛⠋⠁⠀⢸⣿⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⢿⡄⠠⣶⣴⡞⠻⣧⠀⠀⠋⠉⢀⣀⣤⣴⣶⡇⠀⢸⣿⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠈⢷⣤⣀⣼⠇⠀⣿⠂⠀⣾⠿⢿⣿⠉⢩⣿⡇⠀⢸⣿⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠀⠀⠈⣿⣣⡴⠞⠃⠀⠀⣿⠀⢸⣿⠀⢸⣿⠃⠀⣾⡟⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠀⠀⠀⢿⣏⠀⣰⠟⠁⠀⣿⠀⢸⣿⠀⠈⠁⢀⣾⡟⠀⠀⠀⠀⠀⡇",
    "⢸⠀⠀⠀⠀⠀⠀⠀⠙⠛⢿⣄⣀⣠⡟⠀⢸⣿⢀⣠⣶⡿⠋⠀⠀⠀⠀⠀⠀⡇",
    "⠸⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠉⠋⠉⠀⠀⢸⣿⠿⠛⠁⠀⠀⠀⠀⠀⠀⠀⠀⠇",
    "⠀⠣⡀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠈⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⠜⠀",
    "⠀⠀⠈⠒⠠⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠄⠒⠁⠀⠀",
];

/// Backward-compatible alias for T59 & callers referencing `HANDLER_BRAND_LOGO`.
pub const HANDLER_BRAND_LOGO: &[&str] = HANDLER_BRAILLE_LOGO;

/// Computes exact terminal display column width of a Unicode character (CJK / Fullwidth / Emoji = 2).
pub fn char_display_width(c: char) -> usize {
    if c.is_control() {
        return 0;
    }
    let cp = c as u32;
    // Zero-width combining marks & variation selectors
    if (0x0300..=0x036F).contains(&cp)
        || (0x1AB0..=0x1AFF).contains(&cp)
        || (0x1DC0..=0x1DFF).contains(&cp)
        || (0x20D0..=0x20FF).contains(&cp)
        || (0xFE00..=0xFE0F).contains(&cp)
        || (0xFE20..=0xFE2F).contains(&cp)
        || matches!(cp, 0x200B | 0x200C | 0x200D | 0xFEFF)
    {
        return 0;
    }
    // East Asian Wide / Fullwidth / CJK / Hangul / Kana / Common Emoji
    if (0x1100..=0x115F).contains(&cp)
        || (0x2329..=0x232A).contains(&cp)
        || (0x2E80..=0x303E).contains(&cp)
        || (0x3040..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE19).contains(&cp)
        || (0xFE30..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x20000..=0x3FFFD).contains(&cp)
    {
        return 2;
    }
    1
}

/// Computes exact terminal display column width of a string (for accurate CJK IME hardware cursor positioning).
pub fn unicode_display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

/// Truncates a string cleanly to fit within `max_cols` terminal columns without splitting wide CJK characters.
pub fn truncate_to_display_width(s: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut w = 0usize;
    for c in s.chars() {
        let cw = char_display_width(c);
        if w + cw > max_cols {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

#[derive(Debug, Clone)]
pub struct TuiFeedItem {
    pub role: String,
    pub body: String,
    pub is_thought: bool,
    pub is_tool: bool,
    pub meta_footer: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarGroupMode {
    #[default]
    Project,
    Flat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarStatusFilter {
    #[default]
    All,
    Working,
    Ready,
}

#[derive(Debug, Clone)]
pub struct TuiSideChatLine {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarRowKind {
    ProjectHeader {
        workspace_path: String,
        task_count: usize,
        is_standalone: bool,
        is_expanded: bool,
    },
    TaskItem {
        workspace_path: String,
        thread_id: String,
        status: String,
        project_tag: String,
    },
    NewTaskAction { workspace_path: String },
}

#[derive(Debug, Clone)]
pub struct SidebarRow {
    pub label: String,
    pub sublabel: String,
    pub is_active: bool,
    pub kind: SidebarRowKind,
}

#[derive(Debug, Clone)]
pub struct PickerOption {
    pub id: String,
    pub label: String,
    pub description: String,
    pub is_current: bool,
}

#[derive(Debug, Clone)]
pub struct PickerViewModel {
    pub title: String,
    pub subtitle: String,
    pub options: Vec<PickerOption>,
    pub selected: usize,
}

#[derive(Debug, Clone)]
pub struct ProviderFormField {
    pub label: String,
    pub value: String,
    pub placeholder: String,
    pub is_secret: bool,
}

#[derive(Debug, Clone)]
pub struct ProviderFormViewModel {
    pub title: String,
    pub fields: Vec<ProviderFormField>,
    pub active_field: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SkillBrowserItem {
    pub slug: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct SkillsBrowserViewModel {
    pub title: String,
    pub query: String,
    pub toggle_mode: bool,
    pub items: Vec<SkillBrowserItem>,
    pub selected: usize,
}

/// Interactive hit-test regions computed during rendering so mouse clicks map 1:1 to UI elements.
#[derive(Debug, Clone, Default)]
pub struct TuiHitMap {
    pub term_width: u16,
    pub sidebar_area: Option<Rect>,
    pub sidebar_border_x: Option<u16>,
    pub sidebar_group_toggle_y: Option<u16>,
    pub sidebar_filter_y: Option<u16>,
    /// Exact screen `y` -> `sidebar_rows` index mapping (supports mixed 1-line headers & 2-line Codex task cards).
    pub sidebar_row_hits: Vec<(u16, usize)>,
    pub sidebar_list_start_y: u16,
    pub sidebar_scroll: usize,
    pub picker_area: Option<Rect>,
    pub picker_list_start_y: u16,
    pub picker_scroll: usize,
    pub skills_list_area: Option<Rect>,
    pub skills_list_start_y: u16,
    pub skills_scroll: usize,
    pub slash_area: Option<Rect>,
    pub slash_list_start_y: u16,
    pub slash_scroll: usize,
    pub main_area: Option<Rect>,
    pub composer_area: Option<Rect>,
    pub thought_toggle_rows: Vec<u16>,
    pub tool_toggle_rows: Vec<u16>,
    pub tool_detail_toggle_rows: Vec<u16>,
}

#[derive(Debug, Clone)]
pub struct TuiRenderModel {
    pub thread_id: String,
    pub host_label: String,
    pub mode_label: String,
    pub profile_label: String,
    pub model_name: String,
    pub tokens_used: usize,
    pub context_pct: usize,
    pub desktop_linked: bool,
    pub cluster_frozen: bool,
    pub tools_expanded: bool,
    pub side_chat_open: bool,
    pub command_palette_open: bool,
    pub has_user_message: bool,
    pub input: String,
    pub status_hint: String,
    pub feed: Vec<TuiFeedItem>,
    pub side_chat_messages: Vec<TuiSideChatLine>,
    pub scroll_offset: u16,
    pub active_turn: bool,
    pub slash_matches: Vec<(String, String)>,
    pub at_matches: Vec<String>,
    pub pending_approval: Option<(String, String)>,
}

/// Extended interactive overlay/sidebar state layered seamlessly onto `TuiRenderModel`.
#[derive(Debug, Clone, Default)]
pub struct TuiInteractiveView {
    pub cwd_display: String,
    pub active_title: String,
    pub effort_label: String,
    pub context_label: String,
    pub cursor_char_idx: usize,
    pub thoughts_expanded: bool,
    pub tool_details_expanded: bool,
    pub sidebar_open: bool,
    pub sidebar_focused: bool,
    pub sidebar_width: u16,
    pub dragging_sidebar_border: bool,
    pub sidebar_group_mode: SidebarGroupMode,
    pub sidebar_status_filter: SidebarStatusFilter,
    pub sidebar_working_count: usize,
    pub sidebar_ready_count: usize,
    pub sidebar_rows: Vec<SidebarRow>,
    pub sidebar_selected: usize,
    pub sidebar_scroll: usize,
    pub picker: Option<PickerViewModel>,
    pub provider_form: Option<ProviderFormViewModel>,
    pub skills_browser: Option<SkillsBrowserViewModel>,
    pub delete_confirm: Option<(String, String)>,
    pub shortcuts_help_open: bool,
    pub spinner_tick: usize,
    pub slash_selected: usize,
}

/// Computes a 6-char `#xxxxxx` short thread code so headers never truncate raw UUIDs.
pub fn short_thread_code(thread_id: &str) -> String {
    if thread_id.trim().is_empty() {
        return "draft".to_string();
    }
    let stripped = thread_id
        .trim()
        .strip_prefix("run_")
        .or_else(|| thread_id.trim().strip_prefix("thread_"))
        .unwrap_or(thread_id.trim());
    let clean: String = stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let tail: String = if clean.len() >= 6 {
        clean.chars().take(6).collect()
    } else if clean.is_empty() {
        "000000".to_string()
    } else {
        clean
    };
    format!("#{tail}")
}

/// Backward-compatible entry point used by T59 snapshot tests.
pub fn draw_v072_ui(f: &mut Frame, model: &TuiRenderModel) {
    let default_extra = TuiInteractiveView {
        cwd_display: "~".to_string(),
        effort_label: "high".to_string(),
        context_label: "256K".to_string(),
        cursor_char_idx: model.input.chars().count(),
        ..Default::default()
    };
    let _ = draw_v072_ui_interactive(f, model, &default_extra);
}

/// Full green-black Codex-style interactive renderer returning exact mouse hit-test regions.
pub fn draw_v072_ui_interactive(
    f: &mut Frame,
    model: &TuiRenderModel,
    extra: &TuiInteractiveView,
) -> TuiHitMap {
    let area = f.area();
    let mut hit = TuiHitMap::default();
    hit.term_width = area.width;

    // Base deep obsidian black fill (#111112)
    f.render_widget(
        Block::default().style(Style::default().bg(COLOR_BG_BLACK)),
        area,
    );

    // Optional Left Sidebar (resizable via dragging divider border or `[` / `]`)
    let main_rect = if extra.sidebar_open && area.width >= 54 {
        let max_side = (area.width / 2).clamp(24, 64);
        let default_w = (area.width / 4).clamp(27, 36);
        let side_w = if extra.sidebar_width >= 18 {
            extra.sidebar_width.clamp(18, max_side)
        } else {
            default_w
        };
        let h_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(side_w), Constraint::Min(32)])
            .split(area);
        hit.sidebar_border_x = Some(h_chunks[0].x + h_chunks[0].width.saturating_sub(1));
        draw_left_sidebar(f, h_chunks[0], extra, &mut hit);
        h_chunks[1]
    } else {
        area
    };
    hit.main_area = Some(main_rect);

    let w = main_rect.width;
    let short_id = short_thread_code(&model.thread_id);
    let show_splash = !model.has_user_message
        && main_rect.height >= 18
        && extra.picker.is_none()
        && extra.provider_form.is_none()
        && extra.skills_browser.is_none();

    // Reserve bottom area for searchable skills browser, provider/CRUD form, picker, OR normal composer
    let bottom_h: u16 = if extra.skills_browser.is_some() {
        (main_rect.height.saturating_sub(3)).clamp(12, 24)
    } else if let Some(ref form) = extra.provider_form {
        (form.fields.len() as u16 * 2 + 6)
            .min(main_rect.height.saturating_sub(4))
            .max(10)
    } else if let Some(ref picker) = extra.picker {
        (picker.options.len() as u16 + 6)
            .min(main_rect.height.saturating_sub(4))
            .clamp(8, 16)
    } else {
        5 // 3-line shaded composer + 2-line Codex-style status footer
    };

    let top_h: u16 = if show_splash { 3 } else { 1 };
    let v_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(4),
            Constraint::Length(bottom_h),
        ])
        .split(main_rect);

    // 1. Minimal Codex-Style Header
    draw_header(f, v_chunks[0], model, extra, &short_id, show_splash);

    // 2. Center Canvas: Centered Braille Handler Logo OR Borderless Stream Feed
    if show_splash {
        draw_braille_splash(f, v_chunks[1], model, &short_id);
    } else {
        draw_borderless_feed(f, v_chunks[1], model, extra, &mut hit);
    }

    // 3. Bottom Area: Skills Browser (Image 4) OR CRUD Form OR Picker (Image 3/4/5) OR Composer
    if let Some(ref sb) = extra.skills_browser {
        draw_skills_browser(f, v_chunks[2], sb, &mut hit);
    } else if let Some(ref form) = extra.provider_form {
        draw_provider_form(f, v_chunks[2], form);
    } else if let Some(ref picker) = extra.picker {
        draw_bottom_picker(f, v_chunks[2], picker, &mut hit);
    } else {
        hit.composer_area = Some(v_chunks[2]);
        draw_composer_and_footer(f, v_chunks[2], model, extra, &short_id, w);
    }

    // 4. `/btw` Half-Height Companion Side-Chat Overlay (`Ctrl+B`)
    if model.side_chat_open {
        draw_side_chat_overlay(f, main_rect, model, &short_id);
    }

    // 5. `?` Shortcuts Help Overlay
    if extra.shortcuts_help_open {
        draw_shortcuts_overlay(f, main_rect);
    }

    // 6. `/` Slash Command Palette or `@` File Completion (only when no bottom overlay is active)
    if extra.picker.is_none() && extra.provider_form.is_none() && extra.skills_browser.is_none() {
        if model.command_palette_open || !model.slash_matches.is_empty() {
            draw_slash_palette(f, main_rect, v_chunks[2], model, extra.slash_selected, &mut hit);
        } else if !model.at_matches.is_empty() {
            draw_at_palette(f, main_rect, v_chunks[2], model);
        }
    }

    // 7. Permission Approval Modal
    if let Some((ref tool_name, ref summary)) = model.pending_approval {
        draw_approval_modal(f, main_rect, tool_name, summary);
    }

    // 8. Delete Task / Project Confirmation Modal
    if let Some((ref title, ref detail)) = extra.delete_confirm {
        draw_delete_confirm_modal(f, main_rect, title, detail);
    }

    hit
}

fn draw_header(
    f: &mut Frame,
    area: Rect,
    model: &TuiRenderModel,
    extra: &TuiInteractiveView,
    short_id: &str,
    expanded_top_left: bool,
) {
    let w = area.width;
    if expanded_top_left {
        // Exact Image 3 top-left minimal header in Handler Green-Black
        let cwd = if extra.cwd_display.is_empty() {
            "~"
        } else {
            extra.cwd_display.as_str()
        };
        let lines = vec![
            Line::from(vec![
                Span::styled(" >_ ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
                Span::styled("Handler", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
                Span::styled(" (v0.8.0)", Style::default().fg(COLOR_TEXT_MUTED)),
                Span::styled(format!("  {short_id}"), Style::default().fg(COLOR_GREEN_DIM)),
            ]),
            Line::from(Span::styled(format!("    {cwd}"), Style::default().fg(COLOR_TEXT_MUTED))),
            Line::from(vec![
                Span::styled(" mode: ", Style::default().fg(COLOR_TEXT_MUTED)),
                Span::styled(
                    model.mode_label.clone(),
                    Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
                ),
                Span::styled(" · profile: ", Style::default().fg(COLOR_TEXT_MUTED)),
                Span::styled(model.profile_label.clone(), Style::default().fg(COLOR_TEXT_SECONDARY)),
                Span::styled(
                    if model.desktop_linked {
                        " · Server :6522"
                    } else {
                        " · Core :6522"
                    },
                    Style::default().fg(COLOR_GREEN_DIM),
                ),
            ]),
        ];
        f.render_widget(Paragraph::new(lines), area);
        return;
    }

    // Crisp 1-line compact top bar once conversation begins (shows adaptive title + zero truncation)
    let title_badge = if !extra.active_title.trim().is_empty() {
        format!(" {} ", truncate_to_display_width(extra.active_title.trim(), 26))
    } else {
        format!(" v0.8.0 {short_id} ")
    };
    let mut spans = vec![
        Span::styled(
            " >_ HANDLER ",
            Style::default()
                .fg(COLOR_TEXT_ON_GREEN)
                .bg(COLOR_GREEN_SOLID)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            title_badge,
            Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD),
        ),
    ];
    if w >= 110 {
        spans.push(Span::styled(
            format!(
                "· v0.8.0 {short_id} · {} · {} · {} · {} ",
                if model.desktop_linked { "Server :6522" } else { "Core :6522" },
                model.host_label,
                model.mode_label,
                model.profile_label,
            ),
            Style::default().fg(COLOR_TEXT_SECONDARY),
        ));
        if model.cluster_frozen {
            spans.push(Span::styled(
                " [FROZEN] ",
                Style::default()
                    .fg(COLOR_TEXT_ON_GREEN)
                    .bg(COLOR_AMBER)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    } else if w >= 78 {
        spans.push(Span::styled(
            format!("· {short_id} · {} · {} ", model.mode_label, model.profile_label),
            Style::default().fg(COLOR_TEXT_SECONDARY),
        ));
    } else {
        spans.push(Span::styled(
            format!("· {}", model.mode_label),
            Style::default().fg(COLOR_TEXT_SECONDARY),
        ));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(COLOR_SURFACE)),
        area,
    );
}

fn draw_braille_splash(f: &mut Frame, area: Rect, model: &TuiRenderModel, short_id: &str) {
    let mut lines: Vec<Line> = Vec::new();
    let logo_h = if area.width >= 36 && area.height >= 17 {
        HANDLER_BRAILLE_LOGO.len() as u16
    } else {
        3
    };
    let content_h = logo_h + 4;
    let pad_top = area.height.saturating_sub(content_h) / 2;
    for _ in 0..pad_top {
        lines.push(Line::from(""));
    }

    if area.width >= 36 && area.height >= 17 {
        for (idx, row) in HANDLER_BRAILLE_LOGO.iter().enumerate() {
            // Subtle vertical emerald gradient on the Braille Handler logo
            let col = if idx >= 3 && idx <= 11 {
                COLOR_EMERALD
            } else {
                COLOR_GREEN_DIM
            };
            lines.push(Line::from(Span::styled(*row, Style::default().fg(col))));
        }
    } else {
        lines.push(Line::from(Span::styled(
            "H A N D L E R   v 0 . 7 . 2",
            Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
        )));
    }

    lines.push(Line::from(""));
    let capsule = if area.width >= 76 {
        format!(
            " ● Server :6522 · Host {} · Legion Ready · 0.3ms execd · {short_id} ",
            model.host_label
        )
    } else {
        format!(" ● :6522 · {} · 0.3ms · {short_id} ", model.host_label)
    };
    lines.push(Line::from(Span::styled(
        capsule,
        Style::default().fg(COLOR_EMERALD).bg(COLOR_SURFACE),
    )));
    lines.push(Line::from(vec![
        Span::styled("/model ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("模型/模式  ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("/host ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("切换主机  ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("/provider ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("添加供应商  ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("← ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("项目/任务", Style::default().fg(COLOR_TEXT_MUTED)),
    ]));

    f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
}

fn draw_left_sidebar(
    f: &mut Frame,
    area: Rect,
    extra: &TuiInteractiveView,
    hit: &mut TuiHitMap,
) {
    hit.sidebar_area = Some(area);
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(if extra.dragging_sidebar_border {
            COLOR_AMBER
        } else if extra.sidebar_focused {
            COLOR_EMERALD
        } else {
            COLOR_BORDER
        }))
        .style(Style::default().bg(Color::Rgb(14, 15, 16)));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 5 || inner.width < 12 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(2),
            Constraint::Length(1),
        ])
        .split(inner);

    let group_label = match extra.sidebar_group_mode {
        SidebarGroupMode::Project => "Project",
        SidebarGroupMode::Flat => "Flat",
    };
    let all_count = extra.sidebar_working_count + extra.sidebar_ready_count;

    hit.sidebar_group_toggle_y = Some(chunks[0].y);
    hit.sidebar_filter_y = Some(chunks[0].y + 1);

    // Exact Image 4 Codex header:
    //   Group: Project  ctrl+g
    //   ‹ All N  Working W  Ready R ›
    let chip = |text: String, active: bool| {
        if active {
            Span::styled(
                format!(" {text} "),
                Style::default()
                    .fg(COLOR_TEXT_PRIMARY)
                    .bg(COLOR_SURFACE_ELEVATED)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!(" {text} "), Style::default().fg(COLOR_TEXT_MUTED))
        }
    };

    let filter_line = if inner.width >= 32 {
        Line::from(vec![
            Span::styled(" ‹", Style::default().fg(COLOR_TEXT_MUTED)),
            chip(
                format!("All {all_count}"),
                extra.sidebar_status_filter == SidebarStatusFilter::All,
            ),
            chip(
                format!("Working {}", extra.sidebar_working_count),
                extra.sidebar_status_filter == SidebarStatusFilter::Working,
            ),
            chip(
                format!("Ready {}", extra.sidebar_ready_count),
                extra.sidebar_status_filter == SidebarStatusFilter::Ready,
            ),
            Span::styled("›", Style::default().fg(COLOR_TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled(" ‹", Style::default().fg(COLOR_TEXT_MUTED)),
            chip(
                format!("All {all_count}"),
                extra.sidebar_status_filter == SidebarStatusFilter::All,
            ),
            chip(
                format!("W:{}", extra.sidebar_working_count),
                extra.sidebar_status_filter == SidebarStatusFilter::Working,
            ),
            chip(
                format!("R:{}", extra.sidebar_ready_count),
                extra.sidebar_status_filter == SidebarStatusFilter::Ready,
            ),
            Span::styled("›", Style::default().fg(COLOR_TEXT_MUTED)),
        ])
    };

    let header = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                " Group: ",
                Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{group_label}  "), Style::default().fg(COLOR_EMERALD)),
            Span::styled("ctrl+g", Style::default().fg(COLOR_TEXT_MUTED)),
        ]),
        filter_line,
        Line::from(Span::styled(
            "─".repeat(inner.width as usize),
            Style::default().fg(COLOR_BORDER),
        )),
    ]);
    f.render_widget(header, chunks[0]);

    hit.sidebar_list_start_y = chunks[1].y;
    hit.sidebar_scroll = extra.sidebar_scroll;
    hit.sidebar_row_hits.clear();

    let max_lines = chunks[1].height as usize;
    let max_cols = chunks[1].width.saturating_sub(4) as usize;
    let full_w = chunks[1].width as usize;
    let mut rendered_lines: Vec<Line> = Vec::new();
    let mut cur_y = chunks[1].y;

    for (idx, row) in extra.sidebar_rows.iter().enumerate().skip(extra.sidebar_scroll) {
        let row_height = match row.kind {
            SidebarRowKind::TaskItem { .. } => 2usize,
            _ => 1usize,
        };
        if rendered_lines.len() + row_height > max_lines {
            break;
        }
        let is_sel = idx == extra.sidebar_selected;
        let clipped = truncate_to_display_width(&row.label, max_cols);

        match &row.kind {
            SidebarRowKind::ProjectHeader {
                task_count,
                is_standalone,
                is_expanded,
                ..
            } => {
                let arrow = if *is_expanded { "▾" } else { "▸" };
                let txt = if *is_standalone {
                    format!(" {arrow} ~  {task_count}")
                } else {
                    format!(" {arrow} {clipped}  {task_count}")
                };
                let padded = pad_to_display_width(&txt, full_w);
                let line = if is_sel {
                    Line::from(Span::styled(
                        padded,
                        Style::default()
                            .fg(COLOR_TEXT_ON_GREEN)
                            .bg(COLOR_GREEN_SOLID)
                            .add_modifier(Modifier::BOLD),
                    ))
                } else {
                    Line::from(Span::styled(
                        txt,
                        Style::default()
                            .fg(if *is_standalone { COLOR_TEXT_SECONDARY } else { COLOR_EMERALD })
                            .add_modifier(Modifier::BOLD),
                    ))
                };
                hit.sidebar_row_hits.push((cur_y, idx));
                rendered_lines.push(line);
                cur_y += 1;
            }
            SidebarRowKind::TaskItem {
                status,
                project_tag,
                ..
            } => {
                // Exact Image 4 two-line Codex task card:
                //   > ● 回应问候
                //       Ready   (or Working)
                let is_working = status.eq_ignore_ascii_case("running")
                    || status.eq_ignore_ascii_case("working");
                let status_text = if is_working { "Working" } else { "Ready" };
                let prefix = if is_sel {
                    "> ● "
                } else if row.is_active {
                    "  ● "
                } else {
                    "  ○ "
                };
                let title_line_raw = format!("{prefix}{clipped}");
                let sub_line_raw = if extra.sidebar_group_mode == SidebarGroupMode::Flat
                    && !project_tag.is_empty()
                {
                    format!("    {status_text} · {}", truncate_to_display_width(project_tag, max_cols.saturating_sub(10)))
                } else {
                    format!("    {status_text}")
                };

                if is_sel {
                    let l1 = pad_to_display_width(&title_line_raw, full_w);
                    let l2 = pad_to_display_width(&sub_line_raw, full_w);
                    rendered_lines.push(Line::from(Span::styled(
                        l1,
                        Style::default()
                            .fg(COLOR_TEXT_ON_GREEN)
                            .bg(COLOR_GREEN_SOLID)
                            .add_modifier(Modifier::BOLD),
                    )));
                    rendered_lines.push(Line::from(Span::styled(
                        l2,
                        Style::default()
                            .fg(COLOR_TEXT_ON_GREEN)
                            .bg(COLOR_GREEN_SOLID)
                            .add_modifier(Modifier::BOLD),
                    )));
                } else {
                    rendered_lines.push(Line::from(vec![
                        Span::styled(
                            prefix,
                            Style::default().fg(if is_working {
                                COLOR_AMBER
                            } else if row.is_active {
                                COLOR_EMERALD
                            } else {
                                COLOR_TEXT_MUTED
                            }),
                        ),
                        Span::styled(
                            clipped,
                            Style::default()
                                .fg(if row.is_active {
                                    COLOR_TEXT_PRIMARY
                                } else {
                                    COLOR_TEXT_SECONDARY
                                })
                                .add_modifier(if row.is_active {
                                    Modifier::BOLD
                                } else {
                                    Modifier::empty()
                                }),
                        ),
                    ]));
                    rendered_lines.push(Line::from(Span::styled(
                        sub_line_raw,
                        Style::default().fg(if is_working {
                            COLOR_EMERALD
                        } else {
                            COLOR_TEXT_MUTED
                        }),
                    )));
                }
                hit.sidebar_row_hits.push((cur_y, idx));
                hit.sidebar_row_hits.push((cur_y + 1, idx));
                cur_y += 2;
            }
            SidebarRowKind::NewTaskAction { .. } => {
                let txt = format!("   + {clipped}");
                let padded = pad_to_display_width(&txt, full_w);
                let line = if is_sel {
                    Line::from(Span::styled(
                        padded,
                        Style::default()
                            .fg(COLOR_TEXT_ON_GREEN)
                            .bg(COLOR_GREEN_SOLID)
                            .add_modifier(Modifier::BOLD),
                    ))
                } else {
                    Line::from(Span::styled(txt, Style::default().fg(COLOR_GREEN_DIM)))
                };
                hit.sidebar_row_hits.push((cur_y, idx));
                rendered_lines.push(line);
                cur_y += 1;
            }
        }
    }
    f.render_widget(Paragraph::new(rendered_lines), chunks[1]);

    let footer_hint = if inner.width >= 34 {
        " d/Del 删 · [/] 宽 · Tab 滤 · ^G 组"
    } else if inner.width >= 26 {
        " d/Del 删 · [/] 宽 · ^G 组"
    } else {
        " d 删 · [/] 宽 · ^G 组"
    };
    let footer = Paragraph::new(Line::from(Span::styled(
        footer_hint,
        Style::default().fg(COLOR_TEXT_MUTED),
    )));
    f.render_widget(footer, chunks[2]);
}

/// Wraps a line accurately to `max_cols` Unicode display columns so CJK / long prompts never clip or break layering.
fn wrap_to_display_width(text: &str, max_cols: usize) -> Vec<String> {
    let cap = max_cols.max(8);
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;
    for ch in text.chars() {
        let cw = char_display_width(ch);
        if cur_w + cw > cap && !cur.is_empty() {
            out.push(cur);
            cur = String::new();
            cur_w = 0;
        }
        cur.push(ch);
        cur_w += cw;
    }
    out.push(cur);
    out
}

/// Pads a line with trailing spaces to `target_cols` display columns (for full-width highlight strips).
fn pad_to_display_width(s: &str, target_cols: usize) -> String {
    let w = unicode_display_width(s);
    if w >= target_cols {
        truncate_to_display_width(s, target_cols)
    } else {
        let mut out = String::with_capacity(s.len() + (target_cols - w));
        out.push_str(s);
        for _ in 0..(target_cols - w) {
            out.push(' ');
        }
        out
    }
}

fn classify_agy_step(entry: &TuiFeedItem) -> (&'static str, Color, &'static str, String) {
    let first_line = entry.body.lines().next().unwrap_or("").trim();
    if entry.is_thought && !entry.is_tool {
        return ("◇", COLOR_TEXT_SECONDARY, "Thought", first_line.to_string());
    }
    let low = first_line.to_ascii_lowercase();
    if low.contains("read_file") || low.contains("list_dir") || low.contains("grep") || low.contains("analyzed") {
        let label = first_line
            .strip_prefix("Running:")
            .or_else(|| first_line.strip_prefix("Done:"))
            .unwrap_or(first_line)
            .trim()
            .to_string();
        return ("◈", COLOR_AMBER, "Analyzed", label);
    }
    if low.contains("write_file") || low.contains("edit_file") || low.contains("edited") {
        let label = first_line
            .strip_prefix("Running:")
            .or_else(|| first_line.strip_prefix("Done:"))
            .unwrap_or(first_line)
            .trim()
            .to_string();
        return ("✎", COLOR_EMERALD, "Edited", label);
    }
    if entry.role == "MCP" || low.contains("mcp:") || low.contains("mcp_call") {
        let label = first_line
            .strip_prefix("Running:")
            .or_else(|| first_line.strip_prefix("Done:"))
            .unwrap_or(first_line)
            .trim()
            .to_string();
        return ("⚙", COLOR_EMERALD, "Called", label);
    }
    let label = first_line
        .strip_prefix("Running:")
        .or_else(|| first_line.strip_prefix("Done:"))
        .unwrap_or(first_line)
        .trim()
        .to_string();
    ("⌘", COLOR_TEXT_SECONDARY, "Ran", label)
}

fn summarize_agy_group(group: &[&TuiFeedItem]) -> String {
    let mut has_thought = false;
    let mut has_read = false;
    let mut has_cmd = false;
    let mut has_edit = false;
    let mut has_mcp = false;
    for item in group {
        let (_, _, verb, _) = classify_agy_step(item);
        match verb {
            "Thought" => has_thought = true,
            "Analyzed" => has_read = true,
            "Edited" => has_edit = true,
            "Called" => has_mcp = true,
            _ => has_cmd = true,
        }
    }
    let mut parts = Vec::new();
    if has_thought {
        parts.push("思考推演");
    }
    if has_read {
        parts.push("探索文件");
    }
    if has_cmd {
        parts.push("执行命令");
    }
    if has_mcp {
        parts.push("调用工具");
    }
    if has_edit {
        parts.push("编辑文件");
    }
    if parts.is_empty() {
        "执行步骤".to_string()
    } else {
        parts.join("、")
    }
}

fn draw_borderless_feed(
    f: &mut Frame,
    area: Rect,
    model: &TuiRenderModel,
    extra: &TuiInteractiveView,
    hit: &mut TuiHitMap,
) {
    let mut lines: Vec<Line> = Vec::new();
    let full_w = area.width as usize;
    let max_step_cols = area.width.saturating_sub(24).max(16) as usize;
    hit.thought_toggle_rows.clear();
    hit.tool_toggle_rows.clear();
    hit.tool_detail_toggle_rows.clear();

    let mut raw_thought_line_indices: Vec<usize> = Vec::new();
    let mut raw_tool_line_indices: Vec<usize> = Vec::new();
    let mut raw_detail_line_indices: Vec<usize> = Vec::new();

    let is_activity = |e: &TuiFeedItem| {
        e.is_thought
            || e.is_tool
            || matches!(e.role.as_str(), "TOOL" | "SHELL" | "MCP" | "THINK")
    };

    let mut i = 0usize;
    while i < model.feed.len() {
        let entry = &model.feed[i];

        // 1. User Input Strip (Image 1 fix: ONE unbroken contiguous shaded block with exact display-width wrap!)
        // Using a non-whitespace left accent `▎` on every line prevents ratatui's WordWrapper from ever
        // collapsing blank paragraph lines into black gaps, and explicit wrapping eliminates right-edge clipping.
        if entry.role == "USER" {
            let content_w = full_w.saturating_sub(5).max(16);
            let mut is_first_visual_line = true;
            for raw_ln in entry.body.lines() {
                for seg in wrap_to_display_width(raw_ln, content_w) {
                    let prefix_span = if is_first_visual_line {
                        is_first_visual_line = false;
                        Span::styled(
                            " › ",
                            Style::default()
                                .fg(COLOR_EMERALD)
                                .bg(COLOR_USER_STRIP_BG)
                                .add_modifier(Modifier::BOLD),
                        )
                    } else {
                        Span::styled(
                            "   ",
                            Style::default()
                                .fg(COLOR_TEXT_PRIMARY)
                                .bg(COLOR_USER_STRIP_BG),
                        )
                    };
                    let seg_padded = pad_to_display_width(&seg, full_w.saturating_sub(4));
                    lines.push(Line::from(vec![
                        Span::styled(
                            "▎",
                            Style::default()
                                .fg(COLOR_GREEN_DIM)
                                .bg(COLOR_USER_STRIP_BG),
                        ),
                        prefix_span,
                        Span::styled(
                            seg_padded,
                            Style::default()
                                .fg(COLOR_TEXT_PRIMARY)
                                .bg(COLOR_USER_STRIP_BG),
                        ),
                    ]));
                }
            }
            lines.push(Line::from(""));
            i += 1;
            continue;
        }

        // 1b. Codex-style `/mcp` Server Status View (Image 2 exact color-coded layout!)
        if entry.role == "MCP_STATUS" {
            for ln in entry.body.lines() {
                if let Some(rest) = ln.strip_prefix("CMD:") {
                    lines.push(Line::from(Span::styled(
                        format!(" {rest}"),
                        Style::default().fg(COLOR_EMERALD),
                    )));
                    lines.push(Line::from(""));
                } else if let Some(rest) = ln.strip_prefix("HDR:") {
                    lines.push(Line::from(vec![
                        Span::styled(" 🔌 ", Style::default().fg(COLOR_EMERALD)),
                        Span::styled(
                            rest.to_string(),
                            Style::default()
                                .fg(COLOR_TEXT_PRIMARY)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    lines.push(Line::from(""));
                } else if let Some(rest) = ln.strip_prefix("SRV:") {
                    // Format: `SRV:<name>|<state>|<tool_count>`
                    let parts: Vec<&str> = rest.splitn(3, '|').collect();
                    let sname = parts.first().copied().unwrap_or("");
                    let sstate = parts.get(1).copied().unwrap_or("disabled");
                    let scount = parts.get(2).copied().unwrap_or("0");
                    let (dot_col, state_col) = match sstate {
                        "connected" => (COLOR_EMERALD, COLOR_EMERALD),
                        "failed" => (COLOR_ROSE, COLOR_ROSE),
                        _ => (COLOR_TEXT_MUTED, COLOR_TEXT_MUTED),
                    };
                    lines.push(Line::from(vec![
                        Span::styled("  • ", Style::default().fg(dot_col)),
                        Span::styled(
                            format!("{sname}: "),
                            Style::default()
                                .fg(COLOR_TEXT_PRIMARY)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            sstate.to_string(),
                            Style::default().fg(state_col).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!(" ({scount} tools)"),
                            Style::default().fg(COLOR_TEXT_MUTED),
                        ),
                    ]));
                } else if let Some(rest) = ln.strip_prefix("TOOL:") {
                    lines.push(Line::from(Span::styled(
                        format!("      └ {rest}"),
                        Style::default().fg(COLOR_TEXT_SECONDARY),
                    )));
                } else if let Some(rest) = ln.strip_prefix("FOOT:") {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        format!(" {rest}"),
                        Style::default().fg(COLOR_TEXT_MUTED),
                    )));
                } else {
                    lines.push(Line::from(Span::styled(
                        format!(" {ln}"),
                        Style::default().fg(COLOR_TEXT_SECONDARY),
                    )));
                }
            }
            lines.push(Line::from(""));
            i += 1;
            continue;
        }

        // 2. Image 5 + AGY Collapsible Thinking & Tool Stream (`Ctrl+O` / `Ctrl+T` / Click to fold/unfold!)
        if is_activity(entry) {
            let start = i;
            while i < model.feed.len() && is_activity(&model.feed[i]) {
                i += 1;
            }
            let group: Vec<&TuiFeedItem> = model.feed[start..i].iter().collect();
            let thought_count = group.iter().filter(|e| e.is_thought && !e.is_tool).count();
            let tool_count = group.len().saturating_sub(thought_count);
            let summary_text = summarize_agy_group(&group);

            let any_expanded = model.tools_expanded || extra.thoughts_expanded;
            let outer_arrow = if any_expanded { "▾" } else { "▸" };
            let count_note = match (thought_count, tool_count) {
                (t, 0) => format!("思考 {t} 步"),
                (0, c) => format!("调用 {c} 步"),
                (t, c) => format!("思考 {t} 步 · 工具 {c} 步"),
            };

            // Outer collapsible group toggle bar
            raw_tool_line_indices.push(lines.len());
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {outer_arrow} 已工作 ({count_note}) "),
                    Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if any_expanded {
                        "· Ctrl+O 收起全部 · Ctrl+T 展开/收起思考".to_string()
                    } else {
                        format!("· {summary_text}  (Ctrl+O / 点击展开 · Ctrl+T 思考)")
                    },
                    Style::default().fg(COLOR_TEXT_MUTED),
                ),
            ]));

            if any_expanded {
                for item in &group {
                    let (_, _, verb, label) = classify_agy_step(item);
                    let extra_lines: Vec<&str> = item
                        .body
                        .lines()
                        .map(str::trim_end)
                        .filter(|l| !l.trim().is_empty())
                        .collect();

                    if item.is_thought && !item.is_tool {
                        // Image 5 crisp thinking stream: `~ Thinking...` collapsible with Ctrl+T or click
                        let sub_arrow = if extra.thoughts_expanded { "▾" } else { "▸" };
                        let preview = truncate_to_display_width(&label, max_step_cols);
                        raw_thought_line_indices.push(lines.len());
                        lines.push(Line::from(vec![
                            Span::styled("  ~ ", Style::default().fg(COLOR_TEXT_MUTED)),
                            Span::styled(
                                if extra.thoughts_expanded {
                                    format!("Thinking ({} lines) {sub_arrow}", extra_lines.len().max(1))
                                } else {
                                    format!("{preview}  ({} lines) {sub_arrow}", extra_lines.len().max(1))
                                },
                                Style::default().fg(COLOR_TEXT_SECONDARY),
                            ),
                        ]));
                        if extra.thoughts_expanded {
                            for tl in extra_lines.iter().take(28) {
                                lines.push(Line::from(Span::styled(
                                    format!("    {tl}"),
                                    Style::default().fg(COLOR_TEXT_PRIMARY),
                                )));
                            }
                            lines.push(Line::from(""));
                        }
                    } else {
                        // Image 5 crisp tool call rendering:
                        //   Shell -> `$ <cmd>` + collapsible indented output
                        //   Tool/MCP -> `⚙ <tool_name> [<args>]` + collapsible output
                        let is_shell = item.role == "SHELL"
                            || verb == "Ran"
                            || label.starts_with("$ ");
                        let has_more = extra_lines.len() > 1;
                        let show_detail = extra.tool_details_expanded || model.tools_expanded;
                        let sub_arrow = if !has_more {
                            ""
                        } else if show_detail {
                            " ▾"
                        } else {
                            " ▸"
                        };
                        let clean_cmd = label.trim_start_matches("$ ").trim();
                        let clipped = truncate_to_display_width(clean_cmd, max_step_cols);
                        raw_detail_line_indices.push(lines.len());
                        if is_shell {
                            lines.push(Line::from(vec![
                                Span::styled(
                                    "  $ ",
                                    Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(
                                    clipped,
                                    Style::default()
                                        .fg(COLOR_TEXT_PRIMARY)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(sub_arrow, Style::default().fg(COLOR_TEXT_MUTED)),
                            ]));
                        } else {
                            let (tname, targs) = match clean_cmd.split_once(' ') {
                                Some((n, a)) => (n, format!(" [{a}]")),
                                None => (clean_cmd, String::new()),
                            };
                            let args_clipped =
                                truncate_to_display_width(&targs, max_step_cols.saturating_sub(tname.len() + 4));
                            lines.push(Line::from(vec![
                                Span::styled("  ⚙ ", Style::default().fg(COLOR_AMBER)),
                                Span::styled(
                                    tname.to_string(),
                                    Style::default()
                                        .fg(COLOR_TEXT_PRIMARY)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(args_clipped, Style::default().fg(COLOR_TEXT_MUTED)),
                                Span::styled(sub_arrow, Style::default().fg(COLOR_TEXT_MUTED)),
                            ]));
                        }
                        if show_detail && has_more {
                            for dl in extra_lines.iter().skip(1).take(16) {
                                lines.push(Line::from(Span::styled(
                                    format!("    {dl}"),
                                    Style::default().fg(COLOR_TEXT_SECONDARY),
                                )));
                            }
                        }
                    }
                }
            }
            lines.push(Line::from(""));
            continue;
        }

        // 3. Codex-style single-line status bullet
        if entry.role == "SYSTEM" && entry.body.starts_with("• ") {
            lines.push(Line::from(Span::styled(
                format!(" {}", entry.body),
                Style::default().fg(COLOR_TEXT_SECONDARY),
            )));
            lines.push(Line::from(""));
            i += 1;
            continue;
        }

        // 4. Codex-style Assistant Output (` • <text>` + `   Worked for 5s · 17:22`)
        if entry.role == "HANDLER" {
            for (li, ln) in entry.body.lines().enumerate() {
                if li == 0 {
                    lines.push(Line::from(vec![
                        Span::styled(" • ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
                        Span::styled(ln.to_string(), Style::default().fg(COLOR_TEXT_PRIMARY)),
                    ]));
                } else {
                    lines.push(Line::from(Span::styled(
                        format!("   {ln}"),
                        Style::default().fg(COLOR_TEXT_PRIMARY),
                    )));
                }
            }
            if let Some(ref meta) = entry.meta_footer {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!("   {meta}"),
                    Style::default().fg(COLOR_TEXT_MUTED),
                )));
            }
            lines.push(Line::from(""));
            i += 1;
            continue;
        }

        let (bar_color, label) = match entry.role.as_str() {
            "JEV" => (COLOR_EMERALD, "JEV VERIFIED"),
            "ERROR" => (COLOR_ROSE, "ERROR"),
            _ => (COLOR_TEXT_MUTED, entry.role.as_str()),
        };
        lines.push(Line::from(vec![
            Span::styled(" ┃ ", Style::default().fg(bar_color).add_modifier(Modifier::BOLD)),
            Span::styled(
                label.to_string(),
                Style::default().fg(bar_color).add_modifier(Modifier::BOLD),
            ),
        ]));
        for ln in entry.body.lines() {
            lines.push(Line::from(vec![
                Span::styled(" ┃ ", Style::default().fg(bar_color)),
                Span::styled(ln.to_string(), Style::default().fg(COLOR_TEXT_PRIMARY)),
            ]));
        }
        lines.push(Line::from(""));
        i += 1;
    }

    // Map clickable AGY Activity, Thinking, and Tool Detail rows to visible screen `y` coordinates
    let scroll = model.scroll_offset as usize;
    let vis_h = area.height as usize;
    for idx in raw_thought_line_indices {
        if idx >= scroll && idx < scroll + vis_h {
            hit.thought_toggle_rows.push(area.y + (idx - scroll) as u16);
        }
    }
    for idx in raw_tool_line_indices {
        if idx >= scroll && idx < scroll + vis_h {
            hit.tool_toggle_rows.push(area.y + (idx - scroll) as u16);
        }
    }
    for idx in raw_detail_line_indices {
        if idx >= scroll && idx < scroll + vis_h {
            hit.tool_detail_toggle_rows.push(area.y + (idx - scroll) as u16);
        }
    }

    let feed = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((model.scroll_offset, 0));
    f.render_widget(feed, area);
}

fn draw_composer_and_footer(
    f: &mut Frame,
    area: Rect,
    model: &TuiRenderModel,
    extra: &TuiInteractiveView,
    short_id: &str,
    w: u16,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Shaded Codex-style prompt box (Image 3)
            Constraint::Length(1), // Model · effort · mode · ctx · cwd
            Constraint::Length(1), // Hints
        ])
        .split(area);

    let spinner_frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    let prompt_glyph = if model.active_turn {
        format!(" {} ", spinner_frames[extra.spinner_tick % spinner_frames.len()])
    } else {
        " » ".to_string()
    };

    let inner_avail_cols = chunks[0].width.saturating_sub(4) as usize;
    let cursor_col_offset: u16;

    let input_line = if model.input.is_empty() {
        cursor_col_offset = 0;
        Line::from(vec![
            Span::styled(
                prompt_glyph,
                Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Ask Handler to do anything (/model, /provider, /btw, !cmd)",
                Style::default().fg(COLOR_TEXT_MUTED),
            ),
        ])
    } else {
        // Compute exact Unicode display columns for CJK IME hardware cursor positioning (Image 1 fix!)
        let chars: Vec<char> = model.input.chars().collect();
        let cur = extra.cursor_char_idx.min(chars.len());
        let prefix_widths: Vec<usize> = chars.iter().map(|&c| char_display_width(c)).collect();
        let cursor_display_w: usize = prefix_widths[..cur].iter().sum();

        // Horizontal window scroll when user types beyond terminal width
        let mut start_char = 0usize;
        let mut skipped_w = 0usize;
        if inner_avail_cols > 4 && cursor_display_w >= inner_avail_cols {
            let target_skip = cursor_display_w + 2 - inner_avail_cols;
            while start_char < cur && skipped_w < target_skip {
                skipped_w += prefix_widths[start_char];
                start_char += 1;
            }
        }
        let mut visible = String::new();
        let mut used_w = 0usize;
        for i in start_char..chars.len() {
            let cw = prefix_widths[i];
            if used_w + cw > inner_avail_cols {
                break;
            }
            visible.push(chars[i]);
            used_w += cw;
        }
        cursor_col_offset = cursor_display_w.saturating_sub(skipped_w) as u16;

        Line::from(vec![
            Span::styled(
                prompt_glyph,
                Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
            ),
            Span::styled(visible, Style::default().fg(COLOR_TEXT_PRIMARY)),
        ])
    };

    let composer_block = Paragraph::new(vec![Line::from(""), input_line, Line::from("")])
        .style(Style::default().bg(COLOR_SURFACE_ELEVATED));
    f.render_widget(composer_block, chunks[0]);

    // Anchor real terminal hardware cursor at exact CJK display column so Windows IME (`ni'hao`)
    // and candidate box appear right where the user types (never at the end of placeholder text!).
    let composer_has_focus = !extra.sidebar_focused
        && extra.picker.is_none()
        && extra.provider_form.is_none()
        && extra.skills_browser.is_none()
        && extra.delete_confirm.is_none()
        && !extra.shortcuts_help_open
        && model.pending_approval.is_none();
    if composer_has_focus && chunks[0].width > 3 && chunks[0].height >= 2 {
        let cx = (chunks[0].x + 3 + cursor_col_offset)
            .min(chunks[0].x + chunks[0].width.saturating_sub(1));
        let cy = chunks[0].y + 1;
        f.set_cursor_position((cx, cy));
    }

    // Line 1 below composer (Image 3): `<model> <effort> · <mode> · <ctx> · <cwd>`
    let ring = match model.context_pct {
        0..=25 => "◔",
        26..=50 => "◑",
        51..=75 => "◕",
        _ => "●",
    };
    let cwd_short = if extra.cwd_display.is_empty() {
        "~"
    } else {
        extra.cwd_display.as_str()
    };
    let host_short = if model.host_label.trim().is_empty() {
        "local"
    } else {
        model.host_label.as_str()
    };
    let status_line = if w >= 100 {
        Line::from(vec![
            Span::styled(
                format!(" {} ", model.model_name),
                Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "{} · {} · {} · {} ",
                    extra.effort_label, model.mode_label, extra.context_label, host_short
                ),
                Style::default().fg(COLOR_TEXT_SECONDARY),
            ),
            Span::styled(format!("· {cwd_short} "), Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled(
                format!("│ {ring} {}% ({} tok)", model.context_pct, model.tokens_used),
                Style::default().fg(if model.context_pct > 80 { COLOR_ROSE } else { COLOR_GREEN_DIM }),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                format!(" {} {short_id} ", model.model_name),
                Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{ring}{}% · {} · {}", model.context_pct, model.mode_label, host_short),
                Style::default().fg(COLOR_TEXT_SECONDARY),
            ),
        ])
    };
    f.render_widget(Paragraph::new(status_line), chunks[1]);

    // Line 2 below composer: exact Image 3 bottom hints with /host, Ctrl+T think & Ctrl+O tools
    let hint_text = if w >= 100 {
        " ← projects · /model · /host · /provider · Ctrl+B /btw · Ctrl+T think · Ctrl+O steps"
    } else if w >= 72 {
        " ← proj · /model · /host · ^B /btw · ^T think · ^O steps"
    } else {
        " ← proj · /model · /host · ^O steps"
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(hint_text, Style::default().fg(COLOR_TEXT_MUTED)))),
        chunks[2],
    );
}

/// Bottom-sheet interactive picker matching Images 4 & 5 with Handler green highlight bar.
fn draw_bottom_picker(
    f: &mut Frame,
    area: Rect,
    picker: &PickerViewModel,
    hit: &mut TuiHitMap,
) {
    hit.picker_area = Some(area);
    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(COLOR_EMERALD))
        .style(Style::default().bg(COLOR_SURFACE));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(2),
            Constraint::Length(1),
        ])
        .split(inner);

    let title_p = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                format!(" {}", picker.title),
                Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("   {}", picker.subtitle),
                Style::default().fg(COLOR_TEXT_MUTED),
            ),
        ]),
        Line::from(""),
    ]);
    f.render_widget(title_p, chunks[0]);

    let visible_h = chunks[1].height as usize;
    let scroll = if picker.selected >= visible_h {
        picker.selected + 1 - visible_h
    } else {
        0
    };
    hit.picker_list_start_y = chunks[1].y;
    hit.picker_scroll = scroll;

    let label_col_w = 32usize.min((chunks[1].width as usize).saturating_sub(14)).max(16);
    let mut items: Vec<ListItem> = Vec::new();
    for (idx, opt) in picker.options.iter().enumerate().skip(scroll).take(visible_h) {
        let is_sel = idx == picker.selected;
        let num = idx + 1;
        let cur_tag = if opt.is_current { " (current)" } else { "" };
        let left_raw = format!("{num}. {}{cur_tag}", opt.label);
        let left_pad = format!("{:<width$}", left_raw, width = label_col_w);
        let prefix = if is_sel { "› " } else { "  " };
        let line = if is_sel {
            Line::from(vec![
                Span::styled(
                    format!("{prefix}{left_pad}  {}", opt.description),
                    Style::default()
                        .fg(COLOR_TEXT_ON_GREEN)
                        .bg(COLOR_GREEN_SOLID)
                        .add_modifier(Modifier::BOLD),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled(
                    format!("{prefix}{left_pad}"),
                    Style::default().fg(if opt.is_current {
                        COLOR_EMERALD
                    } else {
                        COLOR_TEXT_PRIMARY
                    }),
                ),
                Span::styled(format!("  {}", opt.description), Style::default().fg(COLOR_TEXT_MUTED)),
            ])
        };
        items.push(ListItem::new(line));
    }
    f.render_widget(List::new(items), chunks[1]);

    let footer = Paragraph::new(Line::from(vec![
        Span::styled(" enter ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
        Span::styled("select · ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("↑/↓ ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
        Span::styled("move · ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("click ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("pick · ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("esc ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
        Span::styled("back", Style::default().fg(COLOR_TEXT_MUTED)),
    ]));
    f.render_widget(footer, chunks[2]);
}

/// Interactive Add Model Provider bottom-sheet wizard (`/provider`).
fn draw_provider_form(f: &mut Frame, area: Rect, form: &ProviderFormViewModel) {
    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(COLOR_EMERALD))
        .style(Style::default().bg(COLOR_SURFACE));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let subtitle_hint = if form.title.contains("SSH") {
        "  (SSH 密码自动加密存入系统 Keyring，同步写入 Desktop hosts.json)"
    } else if form.title.contains("Routing") || form.title.contains("Route") {
        "  (路由组配置同步写入 handler.toml，与 Desktop 100% 共用)"
    } else if form.title.contains("JEV") {
        "  (JEV 裁判配置同步写入 handler.toml，密钥自动存入系统 Keyring)"
    } else {
        "  (API Key 自动安全存入系统 Keyring / DPAPI，不落盘明文)"
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} ", form.title),
                Style::default()
                    .fg(COLOR_TEXT_ON_GREEN)
                    .bg(COLOR_GREEN_SOLID)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(subtitle_hint, Style::default().fg(COLOR_TEXT_MUTED)),
        ]),
        Line::from(""),
    ];

    for (idx, field) in form.fields.iter().enumerate() {
        let active = idx == form.active_field;
        let display_val = if field.value.is_empty() {
            field.placeholder.clone()
        } else if field.is_secret {
            "•".repeat(field.value.chars().count().min(28))
        } else {
            field.value.clone()
        };
        let label_s = format!("{:<18}", field.label);
        if active {
            lines.push(Line::from(vec![
                Span::styled(" › ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
                Span::styled(label_s, Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!(" {display_val} "),
                    Style::default()
                        .fg(COLOR_TEXT_PRIMARY)
                        .bg(COLOR_SURFACE_ELEVATED)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled("   ", Style::default().fg(COLOR_TEXT_MUTED)),
                Span::styled(label_s, Style::default().fg(COLOR_TEXT_SECONDARY)),
                Span::styled(
                    format!(" {display_val}"),
                    Style::default().fg(if field.value.is_empty() {
                        COLOR_TEXT_MUTED
                    } else {
                        COLOR_TEXT_PRIMARY
                    }),
                ),
            ]));
        }
    }

    if let Some(ref err) = form.error {
        lines.push(Line::from(Span::styled(
            format!(" ⚠ {err}"),
            Style::default().fg(COLOR_ROSE),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(" Tab/↑/↓ ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("切换字段 · ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("Enter ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("下一步/保存 · ", Style::default().fg(COLOR_TEXT_MUTED)),
        Span::styled("Esc ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
        Span::styled("取消", Style::default().fg(COLOR_TEXT_MUTED)),
    ]));

    f.render_widget(Paragraph::new(lines), inner);

    // Position hardware cursor inside the active `/provider` field for proper CJK IME support
    if let Some(active_f) = form.fields.get(form.active_field) {
        let val_w = if active_f.is_secret {
            active_f.value.chars().count().min(28)
        } else {
            unicode_display_width(&active_f.value)
        };
        let cx = (inner.x + 22 + val_w as u16).min(inner.x + inner.width.saturating_sub(1));
        let cy = (inner.y + 2 + form.active_field as u16)
            .min(inner.y + inner.height.saturating_sub(1));
        f.set_cursor_position((cx, cy));
    }
}

/// Image 4 Searchable Skills Browser (`/skill` -> List skills or Enable/Disable Skills, or `$` shortcut).
fn draw_skills_browser(
    f: &mut Frame,
    area: Rect,
    sb: &SkillsBrowserViewModel,
    hit: &mut TuiHitMap,
) {
    hit.skills_list_area = Some(area);
    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(COLOR_EMERALD))
        .style(Style::default().bg(COLOR_BG_BLACK));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 6 || inner.width < 20 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Header: Skills     esc
            Constraint::Length(1), // Blank
            Constraint::Length(1), // Search skills...
            Constraint::Length(1), // Blank
            Constraint::Length(1), // Section header: Skills (N)
            Constraint::Min(2),    // Scrollable skills list
            Constraint::Length(1), // Footer hints
        ])
        .split(inner);

    // Row 0: ` Skills` on left, `esc ` on right
    let right_esc = "esc ";
    let left_title = format!(" {}", sb.title);
    let pad_mid = (inner.width as usize)
        .saturating_sub(unicode_display_width(&left_title) + right_esc.len());
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                left_title,
                Style::default()
                    .fg(COLOR_TEXT_PRIMARY)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(pad_mid)),
            Span::styled(right_esc, Style::default().fg(COLOR_TEXT_MUTED)),
        ])),
        chunks[0],
    );

    // Row 2: Live Search Input (`Search skills...`)
    let search_line = if sb.query.is_empty() {
        Line::from(vec![
            Span::raw(" "),
            Span::styled("S", Style::default().fg(COLOR_TEXT_ON_GREEN).bg(COLOR_GREEN_SOLID)),
            Span::styled("earch skills...", Style::default().fg(COLOR_TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::raw(" "),
            Span::styled(sb.query.clone(), Style::default().fg(COLOR_TEXT_PRIMARY)),
            Span::styled(" ", Style::default().bg(COLOR_GREEN_SOLID)),
        ])
    };
    f.render_widget(Paragraph::new(search_line), chunks[2]);

    // Position hardware cursor in search bar for CJK IME
    let q_w = unicode_display_width(&sb.query);
    let cx = (chunks[2].x + 1 + q_w as u16).min(chunks[2].x + chunks[2].width.saturating_sub(1));
    f.set_cursor_position((cx, chunks[2].y));

    // Row 4: Section Header (`Skills`)
    let sec_title = if sb.toggle_mode {
        format!(" Skills · Enable/Disable ({})", sb.items.len())
    } else {
        format!(" Skills ({})", sb.items.len())
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            sec_title,
            Style::default()
                .fg(COLOR_EMERALD)
                .add_modifier(Modifier::BOLD),
        ))),
        chunks[4],
    );

    // Row 5: Full-width scrollable list matching Image 4
    let visible_h = chunks[5].height as usize;
    let scroll = if sb.selected >= visible_h {
        sb.selected + 1 - visible_h
    } else {
        0
    };
    hit.skills_list_start_y = chunks[5].y;
    hit.skills_scroll = scroll;

    let full_w = chunks[5].width as usize;
    let slug_col = (full_w / 3).clamp(18, 34);
    let mut rows: Vec<ListItem> = Vec::new();
    if sb.items.is_empty() {
        rows.push(ListItem::new(Line::from(Span::styled(
            "  未找到匹配的技能，试试其他关键词或按 Backspace 清除搜索",
            Style::default().fg(COLOR_TEXT_MUTED),
        ))));
    } else {
        for (idx, item) in sb.items.iter().enumerate().skip(scroll).take(visible_h) {
            let is_sel = idx == sb.selected;
            let prefix = if sb.toggle_mode {
                if item.enabled { " [✓] " } else { " [ ] " }
            } else {
                " "
            };
            let slug_disp = pad_to_display_width(
                &format!("{prefix}{}", item.slug),
                slug_col,
            );
            let desc_avail = full_w.saturating_sub(slug_col + 5);
            let desc_trim = truncate_to_display_width(&item.description, desc_avail);
            let full_line = pad_to_display_width(&format!("{slug_disp} ... {desc_trim}"), full_w);
            if is_sel {
                rows.push(ListItem::new(Line::from(Span::styled(
                    full_line,
                    Style::default()
                        .fg(COLOR_TEXT_ON_GREEN)
                        .bg(COLOR_GREEN_SOLID)
                        .add_modifier(Modifier::BOLD),
                ))));
            } else {
                let slug_col_style = if sb.toggle_mode && !item.enabled {
                    Style::default().fg(COLOR_TEXT_MUTED)
                } else {
                    Style::default()
                        .fg(COLOR_TEXT_PRIMARY)
                        .add_modifier(Modifier::BOLD)
                };
                rows.push(ListItem::new(Line::from(vec![
                    Span::styled(slug_disp, slug_col_style),
                    Span::styled(
                        format!(" ... {desc_trim}"),
                        Style::default().fg(COLOR_TEXT_MUTED),
                    ),
                ])));
            }
        }
    }
    f.render_widget(List::new(rows), chunks[5]);

    // Row 6: Footer
    let foot = if sb.toggle_mode {
        Line::from(vec![
            Span::styled(" space/enter ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::styled("toggle · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("↑/↓ ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("move · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("type ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("search · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("esc ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("back", Style::default().fg(COLOR_TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled(" enter ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::styled("insert /skill · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("↑/↓ ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("move · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("type ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("search · ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled("esc ", Style::default().fg(COLOR_TEXT_PRIMARY).add_modifier(Modifier::BOLD)),
            Span::styled("back", Style::default().fg(COLOR_TEXT_MUTED)),
        ])
    };
    f.render_widget(Paragraph::new(foot), chunks[6]);
}

fn draw_side_chat_overlay(f: &mut Frame, area: Rect, model: &TuiRenderModel, short_id: &str) {
    let overlay_h = (area.height / 2).max(8).min(area.height.saturating_sub(4));
    let overlay_w = area.width.saturating_sub(4).max(28);
    let rect = Rect::new(
        area.x + 2,
        area.y + area.height.saturating_sub(overlay_h + 5),
        overlay_w,
        overlay_h,
    );
    f.render_widget(Clear, rect);

    let mut lines = vec![Line::from(Span::styled(
        "只读主线黑板快照 · 零主会话污染 · 可随时 Steer 注入或 Pin 到黑板",
        Style::default().fg(COLOR_TEXT_MUTED),
    ))];
    lines.push(Line::from(""));
    if model.side_chat_messages.is_empty() {
        lines.push(Line::from(Span::styled(
            "在不打断主对话的情况下发起支线提问 — 输入 `/btw <问题>` 即可秒回。",
            Style::default().fg(COLOR_TEXT_PRIMARY),
        )));
    } else {
        for msg in model.side_chat_messages.iter().rev().take(8).rev() {
            let col = if msg.role == "user" {
                COLOR_EMERALD
            } else {
                COLOR_TEXT_PRIMARY
            };
            lines.push(Line::from(vec![
                Span::styled("┃ ", Style::default().fg(COLOR_EMERALD)),
                Span::styled(
                    format!("{}: ", msg.role.to_uppercase()),
                    Style::default().fg(col).add_modifier(Modifier::BOLD),
                ),
                Span::styled(msg.content.clone(), Style::default().fg(COLOR_TEXT_PRIMARY)),
            ]));
        }
    }

    let panel = Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_EMERALD))
                .style(Style::default().bg(COLOR_SURFACE))
                .title(format!(" /btw 侧聊伴随 {short_id} (Ctrl+B 关闭) ")),
        );
    f.render_widget(panel, rect);
}

fn draw_shortcuts_overlay(f: &mut Frame, area: Rect) {
    let box_w = area.width.saturating_sub(6).min(70).max(36);
    let box_h = 15.min(area.height.saturating_sub(2));
    let rect = Rect::new(
        area.x + (area.width.saturating_sub(box_w)) / 2,
        area.y + (area.height.saturating_sub(box_h)) / 2,
        box_w,
        box_h,
    );
    f.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(" ← / Ctrl+G  ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("打开/聚焦左侧栏（拖拽竖线或 [/] 可左右拉伸宽度）"),
        ]),
        Line::from(vec![
            Span::styled(" d / Del     ", Style::default().fg(COLOR_ROSE).add_modifier(Modifier::BOLD)),
            Span::raw("侧边栏删除选中任务或移除项目（带安全确认，保留源码）"),
        ]),
        Line::from(vec![
            Span::styled(" /model      ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("四步配置：模型 → 模式 → 推理强度 → 上下文"),
        ]),
        Line::from(vec![
            Span::styled(" /host       ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("两步切换：主机（本机/WSL/SSH/+添加）→ 终端/范围"),
        ]),
        Line::from(vec![
            Span::styled(" /mcp        ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("查看 MCP 服务状态与工具数（/mcp verbose 看详情）"),
        ]),
        Line::from(vec![
            Span::styled(" /skill / $  ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("浏览、实时搜索、一键启用/停用本地技能"),
        ]),
        Line::from(vec![
            Span::styled(" /route /jev ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("路由组与 JEV 裁判完整增删改查（同步 Desktop）"),
        ]),
        Line::from(vec![
            Span::styled(" Ctrl+B      ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("开关 /btw 侧聊伴随浮层（0 主会话污染）"),
        ]),
        Line::from(vec![
            Span::styled(" Ctrl+T      ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("展开 / 折叠思考过程（也可直接点击 Thinking 栏）"),
        ]),
        Line::from(vec![
            Span::styled(" Ctrl+O      ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("展开 / 折叠工具执行过程（也可直接点击 Tool 栏）"),
        ]),
        Line::from(vec![
            Span::styled(" Ctrl+K / /  ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("打开命令面板 · Tab 切换模式或自动补全"),
        ]),
        Line::from(vec![
            Span::styled(" !cmd        ", Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD)),
            Span::raw("0.3ms 热执行本地 Shell 命令"),
        ]),
        Line::from(""),
        Line::from(Span::styled(" 按 Esc 或 ? 关闭此帮助", Style::default().fg(COLOR_TEXT_MUTED))),
    ];
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_EMERALD))
                .style(Style::default().bg(COLOR_SURFACE))
                .title(" Handler v0.8.0 Shortcuts "),
        ),
        rect,
    );
}

fn draw_slash_palette(
    f: &mut Frame,
    main_rect: Rect,
    composer_rect: Rect,
    model: &TuiRenderModel,
    selected_idx: usize,
    hit: &mut TuiHitMap,
) {
    let items_src = if !model.slash_matches.is_empty() {
        model.slash_matches.clone()
    } else {
        vec![
            ("/model".into(), "4-step picker: Model -> Mode -> Effort -> Context".into()),
            ("/host".into(), "2-step host selector: Local / WSL / SSH / + Add SSH".into()),
            ("/mcp".into(), "List MCP servers & connection status (`/mcp verbose`)".into()),
            ("/skill".into(), "Browse, search & enable/disable skills (`$` shortcut)".into()),
            ("/route".into(), "Routing Groups CRUD (create/edit/delete/use)".into()),
            ("/jev".into(), "JEV Judge CRUD (toggle/add/edit/delete judges)".into()),
            ("/provider".into(), "Add new LLM model provider interactively".into()),
            ("/btw".into(), "Open zero-pollution companion side chat (Ctrl+B)".into()),
        ]
    };
    // Cap strictly to 8 visible rows with scroll and NO full-screen `Clear` call -> zero ConPTY flicker!
    let max_visible = 8usize.min(main_rect.height.saturating_sub(8) as usize).max(3);
    let visible_count = items_src.len().min(max_visible);
    let popup_h = (visible_count as u16 + 2).max(4);
    let popup_w = main_rect.width.saturating_sub(4).min(80).max(28);
    let popup_area = Rect::new(
        main_rect.x + 2,
        composer_rect.y.saturating_sub(popup_h),
        popup_w,
        popup_h,
    );
    let sel = selected_idx.min(items_src.len().saturating_sub(1));
    let scroll = if sel >= visible_count {
        sel + 1 - visible_count
    } else {
        0
    };
    hit.slash_area = Some(popup_area);
    hit.slash_list_start_y = popup_area.y + 1;
    hit.slash_scroll = scroll;

    let inner_w = popup_w.saturating_sub(2) as usize;
    let list_items: Vec<ListItem> = items_src
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible_count)
        .map(|(i, (cmd, desc))| {
            let line_txt = pad_to_display_width(&format!(" {cmd:<14} {desc}"), inner_w);
            if i == sel {
                ListItem::new(Line::from(Span::styled(
                    line_txt,
                    Style::default()
                        .fg(COLOR_TEXT_ON_GREEN)
                        .bg(COLOR_GREEN_SOLID)
                        .add_modifier(Modifier::BOLD),
                )))
            } else {
                let cmd_part = format!(" {cmd:<14} ");
                let desc_part = pad_to_display_width(desc, inner_w.saturating_sub(cmd_part.len()));
                ListItem::new(Line::from(vec![
                    Span::styled(
                        cmd_part,
                        Style::default()
                            .fg(COLOR_EMERALD)
                            .bg(COLOR_SURFACE)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        desc_part,
                        Style::default()
                            .fg(COLOR_TEXT_SECONDARY)
                            .bg(COLOR_SURFACE),
                    ),
                ]))
            }
        })
        .collect();
    let title = if items_src.len() > visible_count {
        format!(
            " Commands {}/{} (↑/↓ · Enter · Click) ",
            sel + 1,
            items_src.len()
        )
    } else {
        " Commands (↑/↓ · Enter · Click) ".to_string()
    };
    f.render_widget(
        List::new(list_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_EMERALD))
                .style(Style::default().bg(COLOR_SURFACE))
                .title(title),
        ),
        popup_area,
    );
}

fn draw_at_palette(f: &mut Frame, main_rect: Rect, composer_rect: Rect, model: &TuiRenderModel) {
    let popup_h = (model.at_matches.len() as u16 + 2).min(8);
    let popup_w = main_rect.width.saturating_sub(4).min(52).max(20);
    let popup_area = Rect::new(
        main_rect.x + 2,
        composer_rect.y.saturating_sub(popup_h),
        popup_w,
        popup_h,
    );
    let list_items: Vec<ListItem> = model
        .at_matches
        .iter()
        .map(|name| {
            ListItem::new(Line::from(Span::styled(
                format!(" @{name}"),
                Style::default().fg(COLOR_EMERALD),
            )))
        })
        .collect();
    f.render_widget(Clear, popup_area);
    f.render_widget(
        List::new(list_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_EMERALD))
                .style(Style::default().bg(COLOR_SURFACE))
                .title(" Workspace Files (@) "),
        ),
        popup_area,
    );
}

fn draw_approval_modal(f: &mut Frame, area: Rect, tool_name: &str, summary: &str) {
    let box_w = area.width.saturating_sub(6).min(64).max(30);
    let box_h = 8.min(area.height.saturating_sub(2));
    let box_area = Rect::new(
        area.x + (area.width.saturating_sub(box_w)) / 2,
        area.y + (area.height.saturating_sub(box_h)) / 2,
        box_w,
        box_h,
    );
    f.render_widget(Clear, box_area);
    let body = Paragraph::new(vec![
        Line::from(Span::styled(
            format!("Tool: {tool_name}"),
            Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(summary, Style::default().fg(COLOR_TEXT_PRIMARY))),
        Line::from(""),
        Line::from(Span::styled(
            "[Y] Approve   ·   [N] Deny",
            Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
        )),
    ])
    .wrap(Wrap { trim: true })
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(COLOR_EMERALD))
            .style(Style::default().bg(COLOR_SURFACE))
            .title(" Permission Approval "),
    );
    f.render_widget(body, box_area);
}

fn draw_delete_confirm_modal(f: &mut Frame, area: Rect, title: &str, detail: &str) {
    let box_w = area.width.saturating_sub(6).min(64).max(32);
    let box_h = 8.min(area.height.saturating_sub(2));
    let box_area = Rect::new(
        area.x + (area.width.saturating_sub(box_w)) / 2,
        area.y + (area.height.saturating_sub(box_h)) / 2,
        box_w,
        box_h,
    );
    f.render_widget(Clear, box_area);
    let body = Paragraph::new(vec![
        Line::from(Span::styled(
            title,
            Style::default().fg(COLOR_ROSE).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(detail, Style::default().fg(COLOR_TEXT_PRIMARY))),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "[Y / Enter] 确认删除",
                Style::default().fg(COLOR_ROSE).add_modifier(Modifier::BOLD),
            ),
            Span::styled("   ·   ", Style::default().fg(COLOR_TEXT_MUTED)),
            Span::styled(
                "[N / Esc] 取消",
                Style::default().fg(COLOR_EMERALD).add_modifier(Modifier::BOLD),
            ),
        ]),
    ])
    .wrap(Wrap { trim: true })
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(COLOR_ROSE))
            .style(Style::default().bg(COLOR_SURFACE))
            .title(" 删除确认 "),
    );
    f.render_widget(body, box_area);
}

/// Pure offscreen renderer for deterministic multi-resolution snapshot tests (T59: 140x40, 100x30, 72x24).
pub fn render_v072_snapshot_text(width: u16, height: u16, model: &TuiRenderModel) -> String {
    render_v072_interactive_snapshot_text(width, height, model, &TuiInteractiveView {
        cwd_display: "~".into(),
        effort_label: "high".into(),
        context_label: "256K".into(),
        cursor_char_idx: model.input.chars().count(),
        ..Default::default()
    })
}

/// Pure offscreen renderer supporting interactive overlays (`/model` 4-step picker, `/provider`, left sidebar).
pub fn render_v072_interactive_snapshot_text(
    width: u16,
    height: u16,
    model: &TuiRenderModel,
    extra: &TuiInteractiveView,
) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("create TestBackend terminal");
    terminal
        .draw(|f| {
            let _ = draw_v072_ui_interactive(f, model, extra);
        })
        .expect("draw v0.8.0 TUI frame");
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..height {
        let mut x = 0u16;
        while x < width {
            let sym = buf[(x, y)].symbol();
            out.push_str(sym);
            let is_wide_cjk = sym.chars().next().is_some_and(|c| {
                ('\u{2E80}'..='\u{9FFF}').contains(&c)
                    || ('\u{F900}'..='\u{FAFF}').contains(&c)
                    || ('\u{FF00}'..='\u{FFEF}').contains(&c)
            });
            x += if is_wide_cjk { 2 } else { 1 };
        }
        out.push('\n');
    }
    out
}
