pub(crate) mod rows;

use ratatui::{
    layout::{Constraint, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
    Frame,
};

use super::theme::palette;
use crate::app::App;
use crate::screens::settings::{SETTINGS_COUNT, THEME_ROW};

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
    if area.is_empty() {
        return;
    }
    let colors = palette(app.theme);
    let text = Style::default().fg(colors.text);
    let dim = Style::default().fg(colors.dim);
    let bold = text.add_modifier(Modifier::BOLD);
    let rows = rows::rows(app);
    let selected = app.settings_selection;
    let height = usize::from(area.height);

    // Give the longest label and value room before adding the section column.
    let (width, section_width, label_width): (u16, usize, usize) = match area.width {
        66.. => (62, 15, 23),
        60.. => (56, 11, 19),
        48.. => (area.width, 11, 19),
        34.. => (area.width, 0, 16),
        _ => (area.width, 0, 0),
    };

    // Reserve the same space for all selections so the list stays still
    // when the palette appears. Narrow terminals wrap help onto two lines.
    let footer = usize::from(height >= 3 && width >= 8);
    let wrap_help = rows
        .iter()
        .any(|row| row.description.len() > usize::from(width));
    let help = 1 + usize::from(wrap_help);
    let extra_line = usize::from(height > SETTINGS_COUNT + footer + help);
    let details = if width >= 32 {
        (help + extra_line).min(height.saturating_sub(footer + 1))
    } else {
        0
    };
    let room = height - footer - details;
    let first = (selected + 1).saturating_sub(room);
    let spare = room.saturating_sub(SETTINGS_COUNT);
    let gaps = rows
        .windows(2)
        .filter(|w| w[0].section != w[1].section)
        .count();
    let mut lines = Vec::new();
    if spare >= 1 {
        lines.push(Line::from(Span::styled("Settings", bold)));
    }
    if spare >= 3 {
        lines.push(Line::default());
    }

    for (i, row) in rows.iter().enumerate().skip(first).take(room) {
        let start = i == first || row.section != rows[i - 1].section;
        if start && i != first && spare >= 3 + gaps {
            lines.push(Line::default());
        }
        let mut spans = Vec::new();
        if section_width > 0 {
            let section = if start { row.section } else { "" };
            let style = if row.section == rows[selected].section {
                bold
            } else {
                dim
            };
            spans.push(Span::styled(format!("{section:<section_width$}"), style));
        }

        let mut style = if row.unused { dim } else { text };
        let marker = if i == selected {
            style = style.add_modifier(Modifier::BOLD);
            "> "
        } else {
            "  "
        };
        let padding = label_width.max(row.label.len() + 1);
        spans.push(Span::styled(
            format!("{marker}{:<padding$}{}", row.label, row.value),
            style,
        ));
        lines.push(Line::from(spans));
    }

    if spare >= 2 {
        lines.push(Line::default());
    }
    let gap = usize::from(spare >= 4 + gaps);
    let total = lines.len() + details + gap + footer;
    let inner = area.centered(Constraint::Length(width), Constraint::Length(total as u16));
    let y = inner.y + lines.len() as u16;
    frame.render_widget(Paragraph::new(lines), inner);

    // Share the last line of help with the preview on short terminals.
    let preview = (selected == THEME_ROW && details > 0)
        .then(|| palette_preview(app))
        .filter(|line| line.width() <= usize::from(width));
    let help_height = details - usize::from(preview.is_some());
    let description = rows[selected].description;
    if help_height >= 2 || (help_height == 1 && description.len() <= usize::from(width)) {
        frame.render_widget(
            Paragraph::new(description)
                .style(text)
                .wrap(Wrap { trim: true }),
            Rect::new(inner.x, y, width, help_height as u16),
        );
    }
    if let Some(mut sample) = preview {
        if details == 1 && description.len() + 2 + sample.width() <= usize::from(width) {
            sample
                .spans
                .insert(0, Span::styled(format!("{description}  "), text));
        }
        frame.render_widget(sample, Rect::new(inner.x, y + details as u16 - 1, width, 1));
    }
    if footer > 0 {
        let keys = match width {
            32.. => "↑↓ Move    ←→ Change    Esc Back",
            26.. => "↑↓ Move ←→ Change Esc Back",
            _ => "Esc Back",
        };
        frame.render_widget(
            Span::styled(keys, dim),
            Rect::new(inner.x, inner.bottom() - 1, width, 1),
        );
    }
}
