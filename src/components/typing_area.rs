use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame,
};

use super::theme::palette;
use crate::app::{App, Theme};

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let spans = build_spans(app);
    let line = Line::from(spans);
    let text = Text::from(line);

    let para = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .alignment(Alignment::Left)
        .block(Block::default().borders(Borders::NONE));

    // Center vertically inside whatever the parent layout gave us, then
    // narrow horizontally to ~80% of that strip.
    let v_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(33),
            Constraint::Min(0),
            Constraint::Percentage(33),
        ])
        .split(area);
    let inner = centered_rect(v_split[1], 80);
    frame.render_widget(para, inner);
}

/// Build the styled span list for the current generated text.
fn build_spans(app: &App) -> Vec<Span<'static>> {
    let colors = palette(app.theme);
    let text_chars: Vec<char> = app.generated_text.chars().collect();
    let mut spans = Vec::with_capacity(text_chars.len());

    for (i, &ch) in text_chars.iter().enumerate() {
        let s = ch.to_string();
        let span = if i < app.cursor_pos {
            if app.error_positions.contains(&i) {
                Span::styled(s, Style::default().fg(colors.error))
            } else if app.recovered_positions.contains(&i) {
                Span::styled(s, Style::default().fg(colors.warning))
            } else {
                Span::styled(s, Style::default().fg(colors.success))
            }
        } else if i == app.cursor_pos {
            // Default keeps the original terminal-default reversed cursor.
            // Other themes set both sides explicitly so the cursor remains
            // visible against their chosen app background.
            let style = if app.theme == Theme::Default {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
                    .fg(colors.text)
                    .bg(colors.background)
                    .add_modifier(Modifier::REVERSED)
            };
            Span::styled(s, style)
        } else {
            Span::styled(s, Style::default().fg(colors.dim))
        };
        spans.push(span);
    }

    spans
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_highlights_and_cursor_follow_the_theme() {
        let mut app = App::new();
        app.generated_text = "abcde".to_string();
        app.error_positions.insert(1);
        app.recovered_positions.insert(2);
        app.cursor_pos = 3;

        for &theme in Theme::ALL {
            app.theme = theme;
            let colors = palette(theme);
            let spans = build_spans(&app);
            for (index, state, color) in [
                (0, "correct", colors.success),
                (1, "error", colors.error),
                (2, "recovered", colors.warning),
                (4, "upcoming", colors.dim),
            ] {
                assert_eq!(spans[index].style.fg, Some(color), "{theme:?} {state}");
            }

            let style = spans[app.cursor_pos].style;
            assert!(style.add_modifier.contains(Modifier::REVERSED), "{theme:?}");
            if theme == Theme::Default {
                assert_eq!(style.fg, None, "Default keeps the terminal foreground");
                assert_eq!(style.bg, None, "Default keeps the terminal background");
            } else {
                assert_eq!(style.fg, Some(colors.text), "{theme:?}");
                assert_eq!(style.bg, Some(colors.background), "{theme:?}");
            }
        }
    }
}
