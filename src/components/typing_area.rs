use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    Frame,
};

use super::theme::{palette, Palette};
use crate::app::{App, Theme};

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }

    let (lines, cursor_row) = wrap_lesson(app, usize::from(area.width));
    let height = usize::from(area.height);
    // Leave one line of lookahead until the last row comes into view.
    let first = cursor_row
        .saturating_sub(height.saturating_sub(2))
        .min(lines.len().saturating_sub(height));
    let padding = height.saturating_sub(lines.len()) / 2;
    for (row, line) in area.rows().skip(padding).zip(lines.into_iter().skip(first)) {
        frame.render_widget(line, row);
    }
}

/// Keep each space with the preceding word when possible. Even a separator
/// at a line break is a target the user must be able to see and type.
fn wrap_lesson(app: &App, width: usize) -> (Vec<Line<'_>>, usize) {
    let colors = palette(app.theme);
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut used = 0;
    let mut index = 0;
    let mut cursor_row = 0;

    for word in app.generated_text.split_inclusive(' ') {
        let word_width = Span::raw(word.trim_end()).width();
        // Words longer than the strip can only wrap character by character.
        let new_line = word_width <= width && used + word_width > width;
        for (offset, ch) in word.char_indices() {
            let symbol = &word[offset..offset + ch.len_utf8()];
            let span = Span::styled(symbol, character_style(app, &colors, index));
            let cells = span.width();
            if used > 0 && ((offset == 0 && new_line) || used + cells > width) {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            if index == app.cursor_pos {
                cursor_row = lines.len();
            }
            line.spans.push(span);
            used += cells;
            index += 1;
        }
    }
    if !line.spans.is_empty() {
        lines.push(line);
    }
    (lines, cursor_row)
}

fn character_style(app: &App, colors: &Palette, index: usize) -> Style {
    let style = Style::default();
    if index < app.cursor_pos {
        if app.error_positions.contains(&index) {
            style.fg(colors.error)
        } else if app.recovered_positions.contains(&index) {
            style.fg(colors.warning)
        } else {
            style.fg(colors.success)
        }
    } else if index == app.cursor_pos {
        let cursor = style.add_modifier(Modifier::REVERSED);
        if app.theme == Theme::Default {
            cursor
        } else {
            cursor.fg(colors.text).bg(colors.background)
        }
    } else {
        style.fg(colors.dim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn wrapping_keeps_the_cursor_and_next_character_visible() {
        let mut app = App::new();
        app.generated_text = "à élan 123456789 mot été".into();
        let chars: Vec<_> = app.generated_text.chars().collect();
        for (width, height) in [(5, 2), (4, 3), (1, 2), (6, 1)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height))
                .unwrap_or_else(|err| panic!("{width}x{height}: {err}"));
            for (index, ch) in chars.iter().enumerate() {
                let case = format!("{width}x{height}, cursor {index}");
                app.cursor_pos = index;
                let frame = terminal
                    .draw(|frame| render(&app, frame, frame.area()))
                    .unwrap_or_else(|err| panic!("{case}: {err}"));
                let mut cells = frame.buffer.content.iter();
                let cursor = cells
                    .find(|cell| cell.modifier.contains(Modifier::REVERSED))
                    .unwrap_or_else(|| panic!("{case}: missing cursor"));
                assert_eq!(cursor.symbol(), ch.to_string(), "{case}");
                if height > 1 && index + 1 < chars.len() {
                    let next = cells
                        .find(|cell| cell.fg == palette(app.theme).dim)
                        .unwrap_or_else(|| panic!("{case}: missing lookahead"));
                    assert_eq!(next.symbol(), chars[index + 1].to_string(), "{case}");
                }
            }
        }
    }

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
            let (lines, _) = wrap_lesson(&app, 5);
            let spans = &lines[0].spans;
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
