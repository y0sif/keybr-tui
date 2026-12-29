use ratatui::{
    layout::{Constraint, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::theme::palette;
use crate::app::App;
use crate::screens::menu::MENU_ITEMS;

pub(crate) fn lesson_summary(app: &App, width: u16) -> String {
    let lesson = app.lesson_type.label();
    let language = app.language.display_name();
    let target = app.target_wpm();
    let full = format!("{lesson} · {language} · Target {target} wpm");
    if Line::from(full.as_str()).width() <= usize::from(width) {
        full
    } else {
        format!("{lesson} · {language} · {target} wpm")
    }
}

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }
    let colors = palette(app.theme);
    let text = Style::default().fg(colors.text);
    let dim = Style::default().fg(colors.dim);
    let bold = text.add_modifier(Modifier::BOLD);
    let height = usize::from(area.height);
    let spare = height.saturating_sub(MENU_ITEMS.len());
    let mut lines = Vec::new();

    // Reserve rows for the choices first, then hints, title and summary.
    if spare >= 2 && area.width >= 9 {
        lines.push(Line::from(Span::styled("keybr-tui", bold)));
        if spare >= 5 {
            lines.push(Line::default());
        }
    }
    let first = (app.menu_selection + 1).saturating_sub(height);
    for (i, item) in MENU_ITEMS.iter().enumerate().skip(first).take(height) {
        let (marker, style) = if i == app.menu_selection {
            ("> ", bold)
        } else {
            ("  ", text)
        };
        lines.push(Line::from(Span::styled(format!("{marker}{item}"), style)));
    }

    if spare >= 3 {
        let summary = Span::styled(lesson_summary(app, area.width), text);
        if summary.width() <= usize::from(area.width) {
            if spare >= 4 {
                lines.push(Line::default());
            }
            lines.push(Line::from(summary));
        }
    }
    if spare >= 1 && area.width >= 6 {
        if spare >= 6 {
            lines.push(Line::default());
        }
        let keys = match area.width {
            33.. => "↑↓ Move    Enter Select    q Quit",
            27.. => "↑↓ Move Enter Select q Quit",
            19.. => "Enter Select q Quit",
            _ => "q Quit",
        };
        lines.push(Line::from(Span::styled(keys, dim)));
    }

    let width = lines.iter().map(Line::width).max().unwrap_or_default() as u16;
    let inner = area.centered(
        Constraint::Length(width.min(area.width)),
        Constraint::Length(lines.len() as u16),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}
