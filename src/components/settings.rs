use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::Paragraph,
    Frame,
};

use super::theme::palette;
use crate::app::{App, ErrorMode};
use crate::engine::filter::FocusRule;
use crate::engine::scheduler::forced_extra_letters;
use crate::screens::settings::{unused_row_note, SETTINGS_COUNT};

/// Value shown by the "Focus letter" row: the pinned letter, or "Auto"
/// when the scheduler picks. A pattern pin shares the same field, and
/// reads as Auto here, so exactly one of the two rows ever shows a value.
///
/// `pub(crate)` so the taria tree (`crate::tree`, unix only) publishes the
/// string the human sees, from one definition.
pub(crate) fn focus_letter_value(app: &App) -> String {
    match app.manual_focus {
        Some(FocusRule::Key(c)) => app.language.upper(c),
        _ => "Auto".to_string(),
    }
}

/// Value shown by the "Focus pattern" row: the pinned drill's label, or
/// "Off" when no pattern is pinned.
///
/// "None yet" replaces "Off" when the unlocked alphabet cannot fill any
/// drill, which is the normal state of an early profile. An empty box
/// there would read as a bug rather than as a row with nothing to offer.
///
/// A pinned pattern is shown only while it is still on offer, the same
/// test `App::effective_focus` applies, so this row can never name a
/// drill the generator is not running. `available_patterns` is stored
/// state, so both tests are slice scans over a handful of entries.
pub(crate) fn focus_pattern_value(app: &App) -> String {
    match app.manual_focus {
        Some(rule @ (FocusRule::Contains(_) | FocusRule::Suffix(_)))
            if app.available_patterns().contains(&rule) =>
        {
            rule.label_in(app.language)
        }
        _ if app.available_patterns().is_empty() => "None yet".to_string(),
        _ => "Off".to_string(),
    }
}

/// Value shown by the "Censor" row: `On` or `Off`. `pub(crate)` for the
/// taria tree, as above.
pub(crate) fn censor_value(app: &App) -> String {
    if app.censor {
        "On".to_string()
    } else {
        "Off".to_string()
    }
}

/// Value shown by the "Capitals" and "Punctuation" rows: the chance as a
/// whole percent, `25%`. `pub(crate)` for the taria tree, as above.
pub(crate) fn chance_value(chance: f64) -> String {
    format!("{:.0}%", chance * 100.0)
}

/// A live sample of the active theme: app background, normal and dim text,
/// the locked-key color, then all five heatmap gradient steps. The numeric
/// labels also make adjacent ANSI shades distinguishable without color.
fn palette_preview(app: &App) -> Line<'static> {
    let colors = palette(app.theme);
    let dim = Style::default().fg(colors.dim);
    let mut spans = vec![
        Span::styled("Palette ", dim),
        Span::styled("BG", Style::default().fg(colors.text).bg(colors.background)),
        Span::styled(
            " Text ",
            Style::default().fg(colors.text).bg(colors.background),
        ),
        Span::styled(
            " Dim ",
            Style::default().fg(colors.dim).bg(colors.background),
        ),
        Span::styled(" Heat:", dim),
        Span::styled(
            "L",
            Style::default()
                .fg(colors.heatmap_text)
                .bg(colors.heatmap_locked),
        ),
    ];
    for (step, color) in colors.heatmap.into_iter().enumerate() {
        spans.push(Span::styled(
            step.to_string(),
            Style::default().fg(colors.heatmap_text).bg(color),
        ));
    }
    Line::from(spans)
}

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let colors = palette(app.theme);
    let v_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(30),
            // Title, preview, hint, three gaps and one line of slack.
            Constraint::Min(SETTINGS_COUNT as u16 + 7),
            Constraint::Percentage(30),
        ])
        .split(area);

    let inner = centered_rect(v_chunks[1], 60);

    // Give controls priority. If even those do not fit, scroll just
    // enough to keep the selected row visible.
    let height = usize::from(inner.height);
    let first = (app.settings_selection + 1).saturating_sub(height);
    let spare = height.saturating_sub(SETTINGS_COUNT);
    let mut lines: Vec<Line> = Vec::new();
    if spare >= 3 {
        lines.push(Line::from(Span::styled(
            "Settings",
            Style::default()
                .fg(colors.text)
                .add_modifier(Modifier::BOLD),
        )));
    }
    if spare >= 4 {
        lines.push(Line::from(""));
    }

    let mode_label = match app.error_mode {
        ErrorMode::ForgiveMistakes => "Forgive Mistakes",
        ErrorMode::StopOnError => "Stop On Error",
    };
    let extra = forced_extra_letters(app.language, app.alphabet_size);
    // Each row's label, padded to its value, its value and the verb of its
    // Left/Right hint, in `screens::settings` row order.
    let rows: [(&str, String, &str); SETTINGS_COUNT] = [
        (
            "Target WPM         ",
            app.target_wpm().to_string(),
            "adjust",
        ),
        ("Error Mode         ", mode_label.to_string(), "toggle"),
        (
            "Fragment Length     ",
            app.fragment_length.to_string(),
            "adjust",
        ),
        // Extra letters force-included beyond the 6 starters
        (
            "Alphabet size       ",
            format!("+{extra} letters"),
            "adjust",
        ),
        // A manual pin overriding the scheduler's auto pick
        ("Focus letter        ", focus_letter_value(app), "adjust"),
        // A combination drill: a bigram reach or a word ending
        ("Focus pattern       ", focus_pattern_value(app), "adjust"),
        // The chance a lesson word gets a capital, or a mark
        ("Capitals            ", chance_value(app.capitals), "adjust"),
        (
            "Punctuation         ",
            chance_value(app.punctuation),
            "adjust",
        ),
        // keybr.com's offensive-word filter for the phonetic model
        ("Censor              ", censor_value(app), "toggle"),
        (
            "Lesson              ",
            app.lesson_type.label().to_string(),
            "switch",
        ),
        (
            "Theme             ",
            app.theme.label().to_string(),
            "switch",
        ),
        // Each language has its own stats, loaded when switched to
        (
            "Language            ",
            app.language.display_name().to_string(),
            "switch",
        ),
    ];
    for (row, (label, value, verb)) in rows.into_iter().enumerate().skip(first) {
        let selected = app.settings_selection == row;
        let note = unused_row_note(row, app.lesson_type, app.language);
        // Unused rows stay dim even when selected. Bold still marks the selection.
        let fg = if selected && note.is_none() {
            colors.text
        } else {
            colors.dim
        };
        let mut style = Style::default().fg(fg);
        if selected {
            style = style.add_modifier(Modifier::BOLD);
        }
        let marker = if selected { "> " } else { "  " };
        let hint = note.map_or_else(|| format!("Left/Right to {verb}"), str::to_owned);
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{label}"), style),
            Span::styled(format!("[  {value}  ]"), style),
            Span::styled(format!("     {hint}"), Style::default().fg(colors.dim)),
        ]));
    }

    if spare >= 5 {
        lines.push(Line::from(""));
    }
    if spare >= 1 {
        lines.push(palette_preview(app));
    }
    if spare >= 6 {
        lines.push(Line::from(""));
    }
    if spare >= 2 {
        lines.push(Line::from(Span::styled(
            "[Esc] Back to menu",
            Style::default().fg(colors.dim),
        )));
    }

    let para = Paragraph::new(Text::from(lines)).alignment(Alignment::Center);
    frame.render_widget(para, inner);
}

fn centered_rect(area: Rect, max_width_pct: u16) -> Rect {
    let h_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - max_width_pct) / 2),
            Constraint::Percentage(max_width_pct),
            Constraint::Percentage((100 - max_width_pct) / 2),
        ])
        .split(area);
    h_split[1]
}
