use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::app::{App, AppScreen, ErrorMode};
use crate::components::{dashboard, menu, progress, settings, typing_area};

pub fn view(app: &App, frame: &mut Frame) {
    match app.screen {
        AppScreen::Menu => menu::render(app, frame, frame.area()),
        AppScreen::Typing => render_typing_screen(app, frame),
        AppScreen::Progress => progress::render(app, frame, frame.area()),
        AppScreen::Settings => settings::render(app, frame, frame.area()),
    }
}

fn render_typing_screen(app: &App, frame: &mut Frame) {
    let area = frame.area();

    // Top-to-bottom layout:
    //   Row A: dashboard (Metrics / All keys / Current / Daily / callout):
    //          5 rows, more when the heatmap wraps on a narrow terminal
    //   Row B: blank spacer so the dashboard doesn't crowd the typing area
    //   Row C: typing area, vertically centered inside the remaining space
    //   Row D: 1-row footer with key hints
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(dashboard::height(app, area.width)), // Row A: dashboard
            Constraint::Length(1),                                  // Row B: spacer
            Constraint::Min(0),    // Row C: typing area (centered internally)
            Constraint::Length(1), // Row D: footer
        ])
        .split(area);

    dashboard::render(app, frame, chunks[0]);
    typing_area::render(app, frame, chunks[2]);
    render_footer(app, frame, chunks[3]);
}

/// Row D — single-line footer with key hints, centered.
///
/// The mode segment makes the current error mode visible at a glance and
/// shows what \[Tab\] will switch to next, so users always know which mode
/// they're in without trial-and-error. Lesson count moved here from the
/// dashboard so the dashboard rows stay focused on per-lesson stats.
fn render_footer(app: &App, frame: &mut Frame, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let active = Style::default().fg(Color::White);

    let (current_label, next_label) = match app.error_mode {
        ErrorMode::ForgiveMistakes => ("Forgive", "Stop"),
        ErrorMode::StopOnError => ("Stop", "Forgive"),
    };

    let spans = vec![
        Span::styled(format!("Lesson {}  ·  ", app.lesson_count + 1), dim),
        Span::styled("[Esc] menu  ·  Mode: ", dim),
        Span::styled(current_label, active),
        Span::styled(format!("  [Tab → {}]  ·  [Ctrl+C] quit", next_label), dim),
    ];

    let para = Paragraph::new(Line::from(spans)).alignment(Alignment::Center);
    frame.render_widget(para, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::LessonResult;
    use crate::engine::numbers::DIGITS;
    use crate::engine::{Language, LessonType, TextType};
    use ratatui::{backend::TestBackend, buffer::Buffer, style::Modifier, Terminal};

    /// A fresh app on the typing screen.
    fn typing_app(language: Language) -> App {
        let mut app = App::new_with_language(35, ErrorMode::ForgiveMistakes, None, language);
        app.screen = AppScreen::Typing;
        app
    }

    /// Render `app`'s screen into a `width` x 30 buffer.
    fn draw(app: &App, width: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, 30)).expect("terminal");
        terminal.draw(|frame| view(app, frame)).expect("draw");
        terminal.backend().buffer().clone()
    }

    fn row_text(buffer: &Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }

    /// The letters drawn on tiles (cells with a background color) in row
    /// `y`, left to right.
    fn tile_letters(buffer: &Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| &buffer[(x, y)])
            .filter(|cell| cell.bg != Color::Reset && cell.symbol() != " ")
            .map(|cell| cell.symbol())
            .collect()
    }

    fn all_tiles(language: Language) -> String {
        language
            .letters()
            .iter()
            .map(|&c| language.upper(c))
            .collect()
    }

    /// At 80 columns no language's heatmap fits on one row: every letter
    /// still shows exactly once, in order, and the rows below it move
    /// down instead of being drawn over.
    #[test]
    fn narrow_terminal_wraps_the_heatmap_without_losing_letters() {
        for &language in Language::ALL {
            let app = typing_app(language);
            let buffer = draw(&app, 80);
            let heatmap_rows = dashboard::height(&app, 80) - 4;
            assert_eq!(heatmap_rows, 2, "{language:?}");

            let shown: String = (1..1 + heatmap_rows)
                .map(|y| tile_letters(&buffer, y))
                .collect();
            assert_eq!(shown, all_tiles(language), "{language:?}");

            // Wrapped rows share one left edge, so tile columns line up.
            let first_tile_x = |y: u16| (0..80).find(|&x| buffer[(x, y)].bg != Color::Reset);
            assert_eq!(first_tile_x(1), first_tile_x(2), "{language:?}");

            // The band fills the 80 columns, so every label starts at x 0.
            assert!(row_text(&buffer, 0).starts_with("Metrics:"));
            assert!(row_text(&buffer, 1).starts_with("All keys:"));
            assert!(row_text(&buffer, 3).starts_with("Current:"), "{language:?}");
            assert!(
                row_text(&buffer, 4).starts_with("Daily goal:"),
                "{language:?}"
            );
            // Callout (blank on a fresh app) and spacer stay clear.
            assert_eq!(row_text(&buffer, 5).trim(), "", "{language:?}");
            assert_eq!(row_text(&buffer, 6).trim(), "", "{language:?}");
            assert!(row_text(&buffer, 29).contains("Lesson 1"));
        }
    }

    /// On a short terminal the settings box still holds every row, the
    /// Lesson row and then the Language row last with their values, and
    /// the hint below. The selected row is white, and dark gray where it
    /// does not apply to the lesson type; every such row's hint says so.
    #[test]
    fn short_terminal_settings_keep_the_language_row_and_the_hint() {
        for &language in Language::ALL {
            // (lesson type, the selected Fragment Length row's color, hint)
            for (lesson_type, fg, hint) in [
                (LessonType::Guided, Color::White, "Left/Right to adjust"),
                (
                    LessonType::Numbers,
                    Color::DarkGray,
                    "Not used by Numbers lessons",
                ),
            ] {
                let mut app =
                    App::new_with_language(35, ErrorMode::ForgiveMistakes, None, language);
                app.screen = AppScreen::Settings;
                app.lesson_type = lesson_type;
                app.settings_selection = 2;
                // 15 rows is the shortest settings screen that keeps the
                // eleven rows, the blank and both hints whole (see the
                // layout comment in components/settings.rs).
                let mut terminal = Terminal::new(TestBackend::new(120, 15)).expect("terminal");
                terminal.draw(|frame| view(&app, frame)).expect("draw");
                let buffer = terminal.backend().buffer().clone();
                let rows: Vec<String> = (0..15).map(|y| row_text(&buffer, y)).collect();
                let case = format!("{language:?} {lesson_type:?}");

                let language_row = rows
                    .iter()
                    .position(|r| r.contains("Language"))
                    .unwrap_or_else(|| panic!("{case}: no Language row in {rows:#?}"));
                assert!(
                    rows[language_row].contains(language.display_name()),
                    "{case}"
                );
                let lesson = format!("Lesson              [  {}  ]", lesson_type.label());
                assert!(rows[language_row - 1].contains(&lesson), "{case}");
                assert!(rows[language_row - 2].contains("Censor"), "{case}");
                assert!(rows[language_row - 3].contains("Punctuation"), "{case}");
                assert!(
                    rows[language_row + 1..]
                        .iter()
                        .any(|r| r.contains("[Esc] Back to menu")),
                    "{case}: hint clipped in {rows:#?}"
                );

                // Blank up to the marker, so its byte offset is its column.
                let (x, y) = rows
                    .iter()
                    .enumerate()
                    .find_map(|(y, r)| Some((r.find("> Fragment Length")?, y)))
                    .unwrap_or_else(|| panic!("{case}: no selected row in {rows:#?}"));
                assert_eq!(buffer[(x as u16, y as u16)].fg, fg, "{case}");
                assert!(rows[y].contains(hint), "{case}: {}", rows[y]);
                // An unselected row of the same kind carries the same hint.
                let alphabet = rows.iter().find(|r| r.contains("Alphabet size"));
                assert!(alphabet.is_some_and(|r| r.contains(hint)), "{case}");
            }
        }
    }

    /// Wide enough for the single row, the dashboard keeps its five rows
    /// and the heatmap sits centered on row 1, as it always has. Each
    /// lesson type shows its own keys and its own lessons: after a Guided
    /// lesson that unlocked a letter, Numbers shows the ten digits, all
    /// unlocked and none focused, keybr.com's line for no focused key, no
    /// lesson of its own yet and no unlock.
    #[test]
    fn wide_terminal_keeps_the_single_centered_row() {
        // Wide enough for the longest alphabet's row.
        let longest = Language::ALL.iter().map(|l| l.letters().len()).max();
        let width = 12 + longest.unwrap() as u16 * 3;
        for &language in Language::ALL {
            let letters = language.letters();
            // (lesson type, tiles, locked tiles, focused tiles, Metrics,
            // Current and callout row text)
            let cases = [
                (
                    LessonType::Guided,
                    letters,
                    letters.len() - 6,
                    1,
                    "40 wpm",
                    "last —",
                    "+ 'b' unlocked!",
                ),
                (
                    LessonType::Numbers,
                    &DIGITS[..],
                    0,
                    0,
                    "—  wpm",
                    "All keys are unlocked.",
                    "",
                ),
            ];
            for (lesson_type, keys, locked, focused, metrics, current, callout) in cases {
                let mut app = typing_app(language);
                app.last_lesson = Some(LessonResult {
                    wpm: 40.0,
                    accuracy: 95.0,
                    text_type: TextType::Generated,
                    newly_unlocked: Some('b'),
                });
                app.lesson_type = lesson_type;
                let buffer = draw(&app, width);
                let case = format!("{language:?} {lesson_type:?}");
                assert_eq!(dashboard::height(&app, width), 5, "{case}");

                // The band is the language's in every lesson type.
                let band = 12 + letters.len() as u16 * 3;
                let left = (width - band) / 2;
                // Everything left of the band is blank, so byte offset = column.
                let row = |y: u16| row_text(&buffer, y)[left as usize..].to_string();
                assert!(row(0).starts_with("Metrics:"), "{case}");
                assert!(row(0).contains(metrics), "{case}: {}", row(0));
                assert!(row(1).starts_with("All keys:"), "{case}");
                // Trimmed, a tile is its label: one letter centered, or the
                // two of Armenian `ԵՎ`. Its middle cell carries its style.
                let mut tiles = (0, 0);
                for (i, &c) in keys.iter().enumerate() {
                    let x = left + 12 + 3 * i as u16;
                    let tile: String = (x..x + 3).map(|x| buffer[(x, 1)].symbol()).collect();
                    assert_eq!(tile.trim(), language.upper(c), "{case}");
                    let middle = &buffer[(x + 1, 1)];
                    tiles.0 += usize::from(middle.bg == Color::DarkGray);
                    tiles.1 += usize::from(middle.modifier.contains(Modifier::BOLD));
                }
                assert_eq!(tiles, (locked, focused), "{case}: (locked, focused)");
                let shown: String = keys.iter().map(|&c| language.upper(c)).collect();
                assert_eq!(tile_letters(&buffer, 1), shown, "{case}");
                assert!(row(2).starts_with("Current:"), "{case}");
                assert!(row(2).contains(current), "{case}: {}", row(2));
                assert_eq!(row(4).trim(), callout, "{case}");
            }
        }
    }
}
