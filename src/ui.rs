use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Block,
    Frame,
};

use crate::app::{App, AppScreen, ErrorMode};
use crate::components::{dashboard, menu, progress, settings, theme, typing_area};

pub fn view(app: &App, frame: &mut Frame) {
    let area = frame.area();
    // Paint first, not Clear: widget styles patch these cells, so every
    // blank row and margin keeps the active theme's background too.
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::palette(app.theme).background)),
        area,
    );
    match app.screen {
        AppScreen::Menu => menu::render(app, frame, area),
        AppScreen::Typing => render_typing_screen(app, frame, area),
        AppScreen::Progress => progress::render(app, frame, area),
        AppScreen::Settings => settings::render(app, frame, area),
    }
}

fn render_typing_screen(app: &App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }
    let band = dashboard::band(app, area);
    let mut prompt = band;

    // Keep the last row for typing on the smallest screens. The dashboard
    // only appears if it fits whole and leaves at least two prompt lines.
    if band.height >= 2 && band.width >= 7 {
        render_footer(
            app,
            frame,
            Rect::new(band.x, band.bottom() - 1, band.width, 1),
        );
        prompt.height -= 1;
    }
    if prompt.height >= 2 && band.width >= 7 {
        render_header(app, frame, Rect::new(band.x, band.y, band.width, 1));
        prompt.y += 1;
        prompt.height -= 1;
    }
    let rows = dashboard::height(app, band.width);
    if band.width >= 36 && prompt.height >= rows + 2 {
        dashboard::render(app, frame, Rect::new(band.x, prompt.y, band.width, rows));
        prompt.y += rows;
        prompt.height -= rows;
    }
    typing_area::render(app, frame, prompt);
}

fn render_header(app: &App, frame: &mut Frame, area: Rect) {
    let colors = theme::palette(app.theme);
    let lesson = app.lesson_type.label();
    let title = format!("{lesson} · {}", app.language.display_name());
    let bold = Style::default()
        .fg(colors.text)
        .add_modifier(Modifier::BOLD);
    let mut heading = Span::styled(title, bold);
    if heading.width() > usize::from(area.width) {
        heading = Span::styled(lesson, bold);
    }
    let number = Span::styled(
        format!("Lesson {}", app.lesson_count.saturating_add(1)),
        Style::default().fg(colors.dim),
    );
    if heading.width() + number.width() < usize::from(area.width) {
        let width = number.width() as u16;
        frame.render_widget(
            number,
            Rect::new(area.x + area.width - width, area.y, width, 1),
        );
    }
    frame.render_widget(heading, area);
}

fn render_footer(app: &App, frame: &mut Frame, area: Rect) {
    let colors = theme::palette(app.theme);
    let dim = Style::default().fg(colors.dim);
    let active = Style::default().fg(colors.text);

    let (current, next) = match app.error_mode {
        ErrorMode::ForgiveMistakes => ("Forgive", "Stop"),
        ErrorMode::StopOnError => ("Stop", "Forgive"),
    };

    let (before, after) = match area.width {
        53.. => (
            "Esc Menu    Mode ",
            format!("    Tab → {next}    Ctrl+C Quit"),
        ),
        44.. => ("Esc Menu Mode ", format!(" Tab → {next} Ctrl+C Quit")),
        37.. => ("Esc Menu ", format!(" Tab→{next} Ctrl+C Quit")),
        22.. => ("Esc ", " Tab Ctrl+C".into()),
        11.. => ("", " Tab".into()),
        _ => ("", String::new()),
    };
    let line = Line::from(vec![
        Span::styled(before, dim),
        Span::styled(current, active),
        Span::styled(after, dim),
    ]);
    frame.render_widget(line, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{LessonResult, Theme};
    use crate::engine::numbers::DIGITS;
    use crate::engine::{Language, LessonType, TextType};
    use crate::events::AppEvent;
    use crate::metrics::KeyStats;
    use crate::screens::settings::{CENSOR_ROW, LANGUAGE_ROW, THEME_ROW};
    use crate::update::update;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{
        backend::TestBackend,
        buffer::Buffer,
        style::{Color, Modifier},
        Terminal,
    };

    /// A fresh app on the typing screen.
    fn typing_app(language: Language) -> App {
        let mut app = App::new_with_language(35, ErrorMode::ForgiveMistakes, None, language);
        app.screen = AppScreen::Typing;
        app
    }

    /// Render `app`'s screen into a `width` x 30 buffer.
    fn draw(app: &App, width: u16) -> Buffer {
        draw_at(app, width, 30)
    }

    fn draw_at(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        terminal.draw(|frame| view(app, frame)).expect("draw");
        terminal.backend().buffer().clone()
    }

    fn row_text(buffer: &Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }

    /// Every cell's visible styling, deliberately excluding its symbol so a
    /// theme test cannot pass merely because the Theme row's label changed.
    fn style_signature(buffer: &Buffer) -> Vec<(Color, Color, Modifier)> {
        (0..buffer.area.height)
            .flat_map(|y| {
                (0..buffer.area.width).map(move |x| {
                    let cell = &buffer[(x, y)];
                    (cell.fg, cell.bg, cell.modifier)
                })
            })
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
            let shown: String = (2..=3).map(|y| tile_letters(&buffer, y)).collect();
            assert_eq!(shown, all_tiles(language), "{language:?}");

            // Wrapped rows share one left edge, so tile columns line up.
            let first_tile_x = |y: u16| (0..80).find(|&x| buffer[(x, y)].bg != Color::Reset);
            assert_eq!(first_tile_x(2), first_tile_x(3), "{language:?}");
            for (row, label) in [
                (0, "Guided"),
                (1, "Metrics"),
                (2, "All keys"),
                (4, "Current"),
                (5, "Daily goal"),
                (29, "Esc Menu"),
            ] {
                assert_eq!(
                    row_text(&buffer, row).find(label),
                    Some(2),
                    "{language:?} {label}"
                );
            }
            assert_eq!(row_text(&buffer, 6).trim(), "", "{language:?}");
        }
    }

    #[test]
    fn menu_keeps_lesson_details_controls_and_selection_visible() {
        for (language, lesson, wpm, summary) in [
            (
                Language::English,
                LessonType::Guided,
                35,
                "Guided · English · Target 35 wpm",
            ),
            (
                Language::German,
                LessonType::Numbers,
                52,
                "Numbers · Deutsch · Target 52 wpm",
            ),
        ] {
            let mut app = App::new_with_language(wpm, ErrorMode::ForgiveMistakes, None, language);
            app.lesson_type = lesson;
            for (width, height) in [(60, 14), (40, 10)] {
                let buffer = draw_at(&app, width, height);
                for label in [
                    "> Start Practice",
                    summary,
                    "↑↓ Move    Enter Select    q Quit",
                ] {
                    assert!(
                        (0..height).any(|y| row_text(&buffer, y).trim() == label),
                        "{summary} {width}x{height}: missing {label}"
                    );
                }
            }
        }
        let mut app = App::new();
        app.menu_selection = crate::screens::menu::MENU_ITEMS.len() - 1;
        for height in [1, 2] {
            let buffer = draw_at(&app, 20, height);
            assert_eq!(
                row_text(&buffer, height - 1).trim(),
                "> Quit",
                "{height} rows"
            );
        }
    }

    #[test]
    fn practice_keeps_the_active_key_visible_across_resize_and_backspace() {
        for (lesson, group, next, history, metrics) in [
            (
                LessonType::Guided,
                "real area ",
                'n',
                [(30.0, 100.0), (40.0, 95.0)],
                "40 wpm ↑+10  95% acc ↓5  3,610 ↑+610",
            ),
            (
                LessonType::Numbers,
                "1234 5678 ",
                '9',
                [(0.0, 0.0), (100.0, 100.0)],
                "100 wpm 100% acc 10,000",
            ),
        ] {
            let mut app = typing_app(Language::English);
            app.lesson_type = lesson;
            app.lesson_history = history
                .map(|(wpm, accuracy)| LessonResult {
                    wpm,
                    accuracy,
                    text_type: lesson.text_type(),
                    newly_unlocked: None,
                })
                .into();
            app.generated_text = group.repeat(40);
            app.cursor_pos = app.generated_text.chars().count();
            app.generated_text.push(next);
            app.scheduler.focused_key = Some('e');
            let stats = app.per_key_stats.entry('e').or_default();
            stats.add_smoothed_sample(100.0);
            stats.add_smoothed_sample(300.0);
            app.today_seconds_practiced = 15 * 60;
            for (width, height, backspace) in [
                (60, 14, false),
                (40, 10, false),
                (36, 14, false),
                (10, 1, false),
                (10, 1, true),
                (60, 14, true),
            ] {
                let case = format!("{lesson:?} {width}x{height} backspace={backspace}");
                update(&mut app, AppEvent::Resize(height));
                if backspace {
                    update(
                        &mut app,
                        AppEvent::Key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
                    );
                }
                let buffer = draw_at(&app, width, height);
                let cursor = buffer
                    .content
                    .iter()
                    .find(|c| c.modifier.contains(Modifier::REVERSED));
                let target = app.generated_text.chars().nth(app.cursor_pos);
                assert_eq!(
                    cursor.and_then(|c| c.symbol().chars().next()),
                    target,
                    "{case}"
                );
                if width == 60 || (width == 40 && lesson == LessonType::Numbers) {
                    assert!(row_text(&buffer, 1).trim_end().ends_with(metrics), "{case}");
                }
                if width == 36 && lesson == LessonType::Guided {
                    let current = row_text(&buffer, 6);
                    let goal = row_text(&buffer, 7);
                    assert!(current.ends_with("E  last 100 top 120 wpm"), "{case}");
                    assert!(goal.ends_with("▓▓▓▓▓░░░░   50% / 30 min"), "{case}");
                }
                if width == 60 {
                    let header = row_text(&buffer, 0);
                    assert!(
                        header.starts_with(&format!("  {} · English", lesson.label())),
                        "{case}"
                    );
                    assert!(header.ends_with("Lesson 1  "), "{case}");
                    assert_eq!(
                        row_text(&buffer, height - 1).trim(),
                        "Esc Menu    Mode Forgive    Tab → Stop    Ctrl+C Quit",
                        "{case}"
                    );
                }
            }
        }
    }

    /// The grouped list keeps values aligned and the selected row visible
    /// as the terminal shrinks, down to a single line.
    #[test]
    fn short_terminal_settings_keep_the_selection_visible() {
        let mut app = App::new();
        app.screen = AppScreen::Settings;
        for (height, selection, marker) in [
            (18, LANGUAGE_ROW, "> Language"),
            (12, LANGUAGE_ROW, "> Language"),
            (10, THEME_ROW, "> Theme"),
            (6, CENSOR_ROW, "> Censor"),
            (1, LANGUAGE_ROW, "> Language"),
            (1, 0, "> Target WPM"),
        ] {
            app.settings_selection = selection;
            let buffer = draw_at(&app, 40, height);
            assert!(
                (0..height).any(|y| row_text(&buffer, y).contains(marker)),
                "{height} lines: missing {marker}"
            );
            if selection == THEME_ROW {
                assert!(row_text(&buffer, height - 3).contains("Change app colors."));
                assert!(row_text(&buffer, height - 2).contains("Palette"));
            }
        }

        for (width, height) in [(60, 14), (80, 24)] {
            for selection in [0, THEME_ROW] {
                app.settings_selection = selection;
                let buffer = draw_at(&app, width, height);
                let rows: Vec<_> = (0..height).map(|y| row_text(&buffer, y)).collect();
                let case = format!("{width}x{height} selection {selection}");
                let row = |label: &str| {
                    rows.iter()
                        .find(|r| r.contains(label))
                        .unwrap_or_else(|| panic!("{case}: missing {label} in {rows:#?}"))
                };
                let column = row("Error Mode")
                    .find("Forgive Mistakes")
                    .unwrap_or_else(|| panic!("{case}: clipped Error Mode"));
                for (group, label, value) in [
                    ("Practice", "Target WPM", "35"),
                    ("Focus", "Alphabet size", "+0 letters"),
                    ("Words", "Capitals", "0%"),
                    ("General", "Lesson", "Guided"),
                ] {
                    assert!(row(label).contains(group), "{case}: missing {group}");
                    assert_eq!(row(label).find(value), Some(column), "{case}: {label}");
                }
                assert_eq!(row("Theme").find("Default"), Some(column), "{case}");
                let palette = rows.iter().any(|r| r.contains("Palette"));
                assert_eq!(palette, selection == THEME_ROW, "{case}");
                if !palette {
                    row("A higher speed target delays new letters.");
                } else {
                    assert_eq!(
                        row("Change app colors.").contains("Palette"),
                        height == 14,
                        "{case}"
                    );
                }
                let footer = row("Move");
                assert!(
                    footer.contains("Change") && footer.contains("Esc"),
                    "{case}"
                );
            }
        }

        for &language in Language::ALL {
            let mut app = App::new_with_language(35, ErrorMode::ForgiveMistakes, None, language);
            app.screen = AppScreen::Settings;
            app.settings_selection = CENSOR_ROW;
            app.censor = true;
            for &lesson in LessonType::ALL {
                app.lesson_type = lesson;
                let case = format!("{language:?} {lesson:?}");
                let buffer = draw_at(&app, 60, 14);
                let rows: Vec<_> = (0..14).map(|y| row_text(&buffer, y)).collect();
                assert!(
                    rows.iter()
                        .any(|r| r.contains("Language") && r.contains(language.display_name())),
                    "{case}"
                );
                let (x, y) = rows
                    .iter()
                    .enumerate()
                    .find_map(|(y, r)| Some((r.find("> Censor")?, y)))
                    .unwrap_or_else(|| panic!("{case}: no selected Censor in {rows:#?}"));
                assert!(rows[y].contains("On"), "{case}");
                let (fg, help) = match lesson {
                    LessonType::Numbers => (Color::DarkGray, "Not used by Numbers lessons"),
                    LessonType::Guided if language.blacklist().is_empty() => {
                        (Color::DarkGray, "No list for this language")
                    }
                    LessonType::Guided => (Color::White, "generated"),
                };
                assert_eq!(buffer[((x + 2) as u16, y as u16)].fg, fg, "{case}");
                assert!(
                    rows.iter().any(|r| r.contains(help)),
                    "{case}: missing {help}"
                );
            }
        }
    }

    #[test]
    fn every_theme_renders_a_different_style_on_every_screen() {
        for screen in [
            AppScreen::Menu,
            AppScreen::Typing,
            AppScreen::Progress,
            AppScreen::Settings,
        ] {
            let mut app = App::new();
            app.screen = screen;
            app.settings_selection = THEME_ROW;
            let mut rendered = Vec::new();
            for &selected in Theme::ALL {
                app.theme = selected;
                let buffer = draw(&app, 120);
                let colors = theme::palette(selected);
                // Margins and otherwise unused corners come from the root
                // view, not from an individual widget.
                for (x, y) in [(0, 0), (119, 0), (0, 29), (119, 29)] {
                    assert_eq!(
                        buffer[(x, y)].bg,
                        colors.background,
                        "{screen:?} {selected:?}: root background at {x},{y}"
                    );
                }
                let styles = style_signature(&buffer);
                assert!(
                    styles.iter().any(|(fg, _, _)| *fg == colors.text),
                    "{screen:?} {selected:?}: normal text color is unused"
                );
                assert!(
                    styles.iter().any(|(fg, _, _)| *fg == colors.dim),
                    "{screen:?} {selected:?}: dim text color is unused"
                );
                rendered.push((selected, styles));
            }
            for (index, (selected, styles)) in rendered.iter().enumerate() {
                for (other, other_styles) in &rendered[index + 1..] {
                    assert_ne!(
                        styles, other_styles,
                        "{screen:?}: {selected:?} and {other:?} must not render alike"
                    );
                }
            }
        }
    }

    #[test]
    fn typing_heatmap_renders_all_five_steps_for_every_theme() {
        let mut app = typing_app(Language::English);
        let target_time = 60_000.0 / app.target_cpm;
        // One active key in each gradient band. The sixth active key, `r`,
        // stays unpracticed and therefore shares step 0; every other letter
        // is locked. These values sit inside the bands rather than on a
        // floating-point threshold.
        for (key, confidence) in [('a', 0.1), ('e', 0.3), ('i', 0.6), ('l', 0.8), ('n', 1.2)] {
            let mut stats = KeyStats::default();
            stats.add_smoothed_sample(target_time / confidence);
            app.per_key_stats.insert(key, stats);
        }
        let mut active = app.scheduler.active_keys.clone();
        active.sort_unstable();
        assert_eq!(active, vec!['a', 'e', 'i', 'l', 'n', 'r']);

        let keys = Language::English.letters();
        let width = 120;
        for &selected in Theme::ALL {
            app.theme = selected;
            let buffer = draw(&app, width);
            let colors = theme::palette(selected);
            assert_eq!(dashboard::height(&app, width), 5);
            // At this width the 90-cell dashboard band starts at column 15.
            // Tiles follow its 12-cell label and are three cells wide; inspect
            // the middle cell of each real tile drawn on the Typing screen.
            let left = (width - (12 + keys.len() as u16 * 3)) / 2;
            for (index, &key) in keys.iter().enumerate() {
                let expected = match key {
                    'a' | 'r' => colors.heatmap[0],
                    'e' => colors.heatmap[1],
                    'i' => colors.heatmap[2],
                    'l' => colors.heatmap[3],
                    'n' => colors.heatmap[4],
                    _ => colors.heatmap_locked,
                };
                let x = left + 12 + index as u16 * 3 + 1;
                assert_eq!(
                    buffer[(x, 2)].symbol(),
                    Language::English.upper(key),
                    "{selected:?} {key:?}: tile position"
                );
                assert_eq!(
                    buffer[(x, 2)].bg,
                    expected,
                    "{selected:?} {key:?}: rendered heatmap background"
                );
                assert_eq!(
                    buffer[(x, 2)].fg,
                    colors.heatmap_text,
                    "{selected:?} {key:?}: rendered heatmap foreground"
                );
            }
        }
    }

    #[test]
    fn theme_row_restyles_settings_and_saves_every_step() {
        let mut app = App::new();
        app.screen = AppScreen::Settings;
        app.settings_selection = THEME_ROW;
        let initial = style_signature(&draw(&app, 120));
        let mut previous = initial.clone();
        let press = |key| AppEvent::Key(KeyEvent::new(key, KeyModifiers::NONE));

        for key in [KeyCode::Right, KeyCode::Left] {
            let mut cycle = Theme::ALL[1..].to_vec();
            if key == KeyCode::Left {
                cycle.reverse();
            }
            cycle.push(Theme::Default);
            for expected in cycle {
                let case = format!("{key:?} to {expected:?}");
                app.pending_config_save = false;
                update(&mut app, press(key));
                assert_eq!(app.theme, expected, "{case}");
                assert!(app.pending_config_save, "{case} must save");
                assert_eq!(app.to_config().theme, expected.config_value(), "{case}");
                let current = style_signature(&draw(&app, 120));
                assert_ne!(previous, current, "{case} must restyle Settings");
                previous = current;
            }
            assert_eq!(previous, initial, "{key:?} must restore the original style");
        }

        app.pending_config_save = false;
        update(&mut app, press(KeyCode::Enter));
        assert_eq!(app.theme, Theme::Default);
        assert!(!app.pending_config_save, "Enter does not adjust this row");
    }

    #[test]
    fn settings_palette_preview_tracks_every_theme() {
        let mut app = App::new();
        app.screen = AppScreen::Settings;
        app.settings_selection = THEME_ROW;
        for &selected in Theme::ALL {
            app.theme = selected;
            let buffer = draw(&app, 120);
            let y = (0..buffer.area.height)
                .find(|&y| row_text(&buffer, y).contains("Palette"))
                .unwrap_or_else(|| panic!("{selected:?}: no palette preview"));
            let cells: Vec<_> = (0..buffer.area.width).map(|x| &buffer[(x, y)]).collect();
            let colors = theme::palette(selected);
            assert!(
                cells
                    .iter()
                    .any(|cell| cell.fg == colors.text && cell.bg == colors.background),
                "{selected:?}: background/text sample"
            );
            assert!(
                cells.iter().any(|cell| cell.fg == colors.dim),
                "{selected:?}: dim sample"
            );
            assert!(
                cells.iter().any(|cell| cell.bg == colors.heatmap_locked),
                "{selected:?}: locked sample"
            );
            for color in colors.heatmap {
                assert!(
                    cells.iter().any(|cell| cell.bg == color),
                    "{selected:?}: gradient sample {color:?}"
                );
            }
        }
    }

    /// Each lesson type shows its own keys and its own lessons: after a Guided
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
                    "— wpm",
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
                assert!(row(1).starts_with("Metrics"), "{case}");
                assert!(row(1).contains(metrics), "{case}: {}", row(1));
                assert!(row(2).starts_with("All keys"), "{case}");
                // Trimmed, a tile is its label: one letter centered, or the
                // two of Armenian `ԵՎ`. Its middle cell carries its style.
                let mut tiles = (0, 0);
                for (i, &c) in keys.iter().enumerate() {
                    let x = left + 12 + 3 * i as u16;
                    let tile: String = (x..x + 3).map(|x| buffer[(x, 2)].symbol()).collect();
                    assert_eq!(tile.trim(), language.upper(c), "{case}");
                    let middle = &buffer[(x + 1, 2)];
                    tiles.0 += usize::from(middle.bg == Color::DarkGray);
                    tiles.1 += usize::from(middle.modifier.contains(Modifier::BOLD));
                }
                assert_eq!(tiles, (locked, focused), "{case}: (locked, focused)");
                let shown: String = keys.iter().map(|&c| language.upper(c)).collect();
                assert_eq!(tile_letters(&buffer, 2), shown, "{case}");
                assert!(row(3).starts_with("Current"), "{case}");
                assert!(row(3).contains(current), "{case}: {}", row(3));
                assert_eq!(row(5).trim(), callout, "{case}");
            }
        }
    }
}
