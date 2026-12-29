//! The top dashboard strip on the typing screen.
//!
//! This is keybr.com's "progress and session summary" card translated to a
//! TUI: four sections stacked vertically, plus one row for the ephemeral
//! "letter unlocked!" callout. Every section is one row, except the
//! heatmap when the terminal is too narrow for it (see `heatmap_rows`).
//!
//! Layout (each row, label-aligned):
//!
//! ```text
//! Metrics     94 wpm ↑+24  ·  99% acc ↑+3  ·  9,328 ↑+612
//! All keys     A  B  C  D  E  F  G  H  I  J  K  L  M ... X  Y  Z
//! Current      Q    last 71 wpm 89%  ·  top 76 wpm 95%
//! Daily goal  ▓▓▓▓▓░░░░░  53% / 30 min
//!             + 'b' unlocked!
//! ```
//!
//! The heatmap is one colored tile per key the lesson type practices
//! (`App::practice_keys`): the language's letters, alphabetical, or the
//! ten digits. On a narrow terminal it splits into balanced rows under the
//! same label:
//!
//! ```text
//! All keys     A  B  C  D  E  F  G  H  I  J  K  L  M
//!              N  O  P  Q  R  S  T  U  V  W  X  Y  Z
//! ```
//!
//! The Metrics row and its deltas read the current lesson type's lessons
//! only (`App::last_lesson_of_type`, `App::history_of_type`). Deltas need
//! both a previous result and room for all three. The daily goal counts
//! practice time of every type.

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    Frame,
};

use super::theme::{palette, Palette};
use crate::app::{lesson_score, App};
use crate::components::key_bar;
use crate::engine::filter::FocusRule;
use crate::engine::LessonType;

/// Width reserved for row labels (e.g. "Metrics     "). Keeps section
/// values left-aligned in a consistent column across all four rows.
const LABEL_WIDTH: usize = 12;

/// Maximum width of the daily-goal bar in cells.
const GOAL_BAR_CELLS: usize = 10;

/// Center the whole practice screen on the language's heatmap, even for
/// Numbers. Add side margins only when they cost no extra heatmap rows.
pub fn band(app: &App, area: Rect) -> Rect {
    let count = app.language.letters().len();
    let full = LABEL_WIDTH as u16 + count as u16 * key_bar::TILE_WIDTH;
    let mut width = area.width.min(full);
    if area.width >= 60 && area.width < full {
        let tiles = area.width - LABEL_WIDTH as u16;
        if key_bar::rows_for(count, tiles - 4) == key_bar::rows_for(count, tiles) {
            width -= 4;
        }
    }
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y,
        width,
        area.height,
    )
}

/// Rows the heatmap takes in a dashboard `width` cells wide: what
/// `key_bar::rows_for` gives for the cells the tiles actually get, the
/// band (clamped to the terminal) minus the label column.
fn heatmap_rows(app: &App, width: u16) -> u16 {
    key_bar::rows_for(
        app.practice_keys().len(),
        width.saturating_sub(LABEL_WIDTH as u16),
    )
}

/// Height of the whole dashboard in a frame `width` cells wide: one row
/// per section plus the callout, and the heatmap's extra rows when it
/// wraps. The typing screen reserves exactly this, so a wrapped heatmap
/// never runs into the typing area.
pub fn height(app: &App, width: u16) -> u16 {
    4 + heatmap_rows(app, width)
}

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    // 4 dashboard sections + 1 callout row that's either blank or shows
    // the "+letter unlocked!" message. Every row is one line except the
    // heatmap, which takes more when it has to wrap.
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),                             // Metrics
            Constraint::Length(heatmap_rows(app, area.width)), // All keys
            Constraint::Length(1),                             // Current key
            Constraint::Length(1),                             // Daily goal
            Constraint::Length(1),                             // Callout (unlock) / blank
        ])
        .split(area);

    render_metrics_row(app, frame, rows[0]);
    render_keys_row(app, frame, rows[1]);
    render_current_key_row(app, frame, rows[2]);
    render_daily_goal_row(app, frame, rows[3]);
    render_callout_row(app, frame, rows[4]);
}

/// Align values by padding labels to `LABEL_WIDTH`.
fn label_span(app: &App, text: &str) -> Span<'static> {
    let label = format!("{:<width$}", text, width = LABEL_WIDTH);
    Span::styled(label, Style::default().fg(palette(app.theme).dim))
}

// ─── Row 1: Metrics ─────────────────────────────────────────────────────

fn render_metrics_row(app: &App, frame: &mut Frame, area: Rect) {
    let colors = palette(app.theme);
    let dim = Style::default().fg(colors.dim);
    let strong = Style::default().fg(colors.text);

    let label = label_span(app, "Metrics");

    // The metrics row reflects the most recently *completed* lesson — never
    // in-progress values. Falling back to live `lesson_wpm()` / `lesson_accuracy()`
    // here made the row flicker every keystroke on the first lesson, which
    // read as buggy. Until at least one lesson of the current type is done,
    // show placeholders.
    let Some(last) = app.last_lesson_of_type() else {
        frame.render_widget(
            Line::from(vec![label, Span::styled("— wpm  ·  — acc  ·  —", dim)]),
            area,
        );
        return;
    };

    let wpm = last.wpm;
    let accuracy = last.accuracy;
    let score = lesson_score(wpm, accuracy);

    let fields = [
        (
            format!("{wpm:.0} wpm"),
            delta_span(&colors, wpm, app.prev_mean_wpm()),
        ),
        (
            format!("{accuracy:.0}% acc"),
            delta_span(&colors, accuracy, app.prev_mean_accuracy()),
        ),
        (
            format_score(score),
            delta_span(&colors, score, app.prev_mean_score()),
        ),
    ];
    // A clipped suffix (e.g. the k in 10.0k) changes the value.
    let mut line = Line::from(label);
    let sep = if area.width < 64 { "  " } else { "  ·  " };
    for (i, (value, delta)) in fields.iter().enumerate() {
        if i > 0 {
            line.spans.push(Span::styled(sep, dim));
        }
        line.spans.push(Span::styled(value.as_str(), strong));
        if let Some(change) = delta {
            line.spans.push(Span::raw(" "));
            line.spans.push(change.clone());
        }
    }
    if line.width() > usize::from(area.width) {
        line.spans.truncate(1);
        for (value, _) in &fields {
            let field = Span::styled(value.as_str(), strong);
            if line.width() + field.width() > usize::from(area.width) {
                break;
            }
            line.spans.push(field);
            line.spans.push(Span::raw(" "));
        }
    }
    frame.render_widget(line, area);
}

/// "12,345" — comma-grouped score for readability.
fn format_score(score: f64) -> String {
    let n = score.max(0.0) as u64;
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Build the "↑+24" or "↓3" delta span, or `None` when there's no
/// baseline yet (first lesson). The theme's success color for an improvement
/// vs the rolling mean, its error color for a regression, and dim when the
/// delta rounds to zero.
fn delta_span(palette: &Palette, current: f64, baseline: Option<f64>) -> Option<Span<'static>> {
    let baseline = baseline?;
    let diff = current - baseline;
    // Treat near-zero as "no change" so we don't render misleading arrows
    // for floating-point dust.
    let rounded = diff.round();
    let (arrow, color) = if rounded > 0.0 {
        ("↑+", palette.success)
    } else if rounded < 0.0 {
        ("↓", palette.error)
    } else {
        ("·", palette.dim)
    };
    let abs = rounded.abs();
    let text = if rounded == 0.0 {
        format!("{arrow} 0")
    } else if abs >= 1000.0 {
        format!("{arrow}{:.1}k", abs / 1000.0)
    } else {
        format!("{arrow}{abs:.0}")
    };
    Some(Span::styled(text, Style::default().fg(color)))
}

// ─── Row 2: All keys ────────────────────────────────────────────────────

fn render_keys_row(app: &App, frame: &mut Frame, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(LABEL_WIDTH as u16), Constraint::Min(0)])
        .split(area);

    frame.render_widget(label_span(app, "All keys"), cols[0]);
    key_bar::render(app, frame, cols[1]);
}

// ─── Row 3: Current key ─────────────────────────────────────────────────

fn render_current_key_row(app: &App, frame: &mut Frame, area: Rect) {
    let colors = palette(app.theme);
    let dim = Style::default().fg(colors.dim);
    let strong = Style::default().fg(colors.text);
    let sep = Span::styled("  ·  ", dim);

    let mut spans = vec![label_span(app, "Current")];

    let Some(rule) = app.effective_focus() else {
        let text = match app.lesson_type {
            // No focused key (every active key is "learned"). Say so
            // explicitly rather than leaving the row blank — that's a
            // milestone worth highlighting.
            LessonType::Guided => "all keys at target speed",
            // Every digit is in play from the first lesson and none is
            // focused: keybr.com's wording for a lesson with no focused
            // key (packages/keybr-lesson-ui/lib/CurrentKey.tsx).
            LessonType::Numbers => "All keys are unlocked.",
        };
        spans.push(Span::styled(text, dim));
        frame.render_widget(Line::from(spans), area);
        return;
    };

    let FocusRule::Key(focused) = rule else {
        // A combination drill has no bucket in `per_key_stats`, which is
        // keyed by single characters: there is no wpm for "CR". Name the
        // drill rather than invent numbers for it or borrow one letter's.
        spans.push(Span::styled(rule.label_in(app.language), strong));
        spans.push(Span::styled("  combination drill", dim));
        frame.render_widget(Line::from(spans), area);
        return;
    };

    let stats = app.per_key_stats.get(&focused);
    let best_conf = stats
        .map(|s| s.best_confidence(app.target_cpm))
        .unwrap_or(0.0);
    let is_active = app.is_key_active(focused);

    // The focus is a manual pin when it came from the pin itself (a
    // stale pin already fell back to auto inside `effective_focus`).
    let is_pinned = app.focus_is_pinned();
    spans.extend(key_bar::key_tile_spans(
        &colors,
        app.language,
        focused,
        best_conf,
        is_active,
        true,
        is_pinned,
    ));
    let key_end = spans.len();
    spans.push(Span::raw("   "));

    // "Last" pair: current smoothed wpm + current confidence as % of target.
    spans.push(Span::styled("last ", dim));
    match stats.and_then(|s| s.wpm()) {
        Some(wpm) => {
            spans.push(Span::styled(format!("{:.0} wpm", wpm), strong));
            if let Some(cur_conf) = stats.map(|s| s.confidence(app.target_cpm)) {
                spans.push(Span::styled(
                    format!(" {:.0}%", (cur_conf * 100.0).min(999.0)),
                    dim,
                ));
            }
        }
        None => spans.push(Span::styled("—", dim)),
    }

    spans.push(sep);

    // "Top" pair: historical best wpm + best confidence as % of target.
    spans.push(Span::styled("top ", dim));
    match stats.and_then(|s| s.best_wpm()) {
        Some(best_wpm) => {
            spans.push(Span::styled(format!("{:.0} wpm", best_wpm), strong));
            spans.push(Span::styled(
                format!(" {:.0}%", (best_conf * 100.0).min(999.0)),
                dim,
            ));
        }
        None => spans.push(Span::styled("—", dim)),
    }

    let mut line = Line::from(spans);
    if line.width() > usize::from(area.width) {
        line.spans.truncate(key_end);
        let speed = |value: Option<f64>| value.map_or_else(|| "—".into(), |v| format!("{v:.0}"));
        let last = speed(stats.and_then(|s| s.wpm()));
        let best = speed(stats.and_then(|s| s.best_wpm()));
        let summary = Span::styled(format!(" last {last} top {best} wpm"), strong);
        if line.width() + summary.width() <= usize::from(area.width) {
            line.spans.push(summary);
        }
    }
    frame.render_widget(line, area);
}

// ─── Row 4: Daily goal ──────────────────────────────────────────────────

fn render_daily_goal_row(app: &App, frame: &mut Frame, area: Rect) {
    let colors = palette(app.theme);
    let dim = Style::default().fg(colors.dim);

    if app.daily_goal_minutes == 0 {
        // User turned the goal off — show that state explicitly so the
        // row doesn't look like a layout glitch.
        let spans = vec![label_span(app, "Daily goal"), Span::styled("off", dim)];
        frame.render_widget(Line::from(spans), area);
        return;
    }

    let goal_min = app.daily_goal_minutes;
    let practiced_secs = app.today_seconds_practiced;
    let goal_secs = goal_min.saturating_mul(60);
    let pct = if goal_secs == 0 {
        0.0
    } else {
        (practiced_secs as f64 / goal_secs as f64).clamp(0.0, 1.0)
    };
    let pct_text = format!("  {:>3.0}% / {} min", pct * 100.0, goal_min);
    let cells = usize::from(area.width)
        .saturating_sub(LABEL_WIDTH + pct_text.len())
        .min(GOAL_BAR_CELLS);
    let filled_cells = (pct * cells as f64).round() as usize;

    // Use the theme's success color once we've met the goal, otherwise
    // its normal text color so the bar reads as "in progress".
    let filled_color = if filled_cells >= cells {
        colors.success
    } else {
        colors.text
    };

    let filled_str: String = "▓".repeat(filled_cells);
    let empty_str: String = "░".repeat(cells - filled_cells);

    let spans = vec![
        label_span(app, "Daily goal"),
        Span::styled(filled_str, Style::default().fg(filled_color)),
        Span::styled(empty_str, dim),
        Span::styled(pct_text, dim),
    ];
    frame.render_widget(Line::from(spans), area);
}

// ─── Row 5: unlock callout (ephemeral) ─────────────────────────────────

fn render_callout_row(app: &App, frame: &mut Frame, area: Rect) {
    // Only a lesson of the current type can carry an unlock: a Guided
    // unlock is not news in Numbers, which unlocks nothing.
    let unlocked = app.last_lesson_of_type().and_then(|r| r.newly_unlocked);
    let Some(ch) = unlocked else {
        return; // blank row when there's nothing to celebrate
    };
    let spans = vec![
        label_span(app, ""), // empty label keeps the column rhythm
        Span::styled(
            format!("+ '{}' unlocked!", ch),
            Style::default()
                .fg(palette(app.theme).success)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    frame.render_widget(Line::from(spans), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{ErrorMode, Theme};
    use crate::engine::Language;
    use ratatui::style::Color;

    fn delta_span(current: f64, baseline: Option<f64>) -> Option<Span<'static>> {
        super::delta_span(&palette(Theme::Default), current, baseline)
    }

    /// Heatmap rows by terminal width. Each language keeps its one row
    /// down to its full band (label + 3 cells a letter: 90, 99 and 102
    /// columns) and wraps one column narrower.
    #[test]
    fn heatmap_rows_by_terminal_width() {
        let cases: [(Language, &[(u16, u16)]); 3] = [
            (
                Language::English,
                &[
                    (120, 1),
                    (102, 1),
                    (99, 1),
                    (90, 1),
                    (89, 2),
                    (80, 2),
                    (60, 2),
                    (50, 3),
                ],
            ),
            (
                Language::Turkish,
                &[
                    (120, 1),
                    (102, 1),
                    (99, 1),
                    (98, 2),
                    (90, 2),
                    (80, 2),
                    (60, 2),
                    (50, 3),
                ],
            ),
            (
                Language::German,
                &[
                    (120, 1),
                    (102, 1),
                    (101, 2),
                    (99, 2),
                    (90, 2),
                    (80, 2),
                    (60, 2),
                    (50, 3),
                ],
            ),
        ];
        for (language, widths) in cases {
            let app = App::new_with_language(35, ErrorMode::ForgiveMistakes, None, language);
            for &(width, rows) in widths {
                assert_eq!(heatmap_rows(&app, width), rows, "{language:?} at {width}");
                assert_eq!(height(&app, width), 4 + rows, "{language:?} at {width}");
            }
            // No room past the label: the row stays one (clipped) line.
            for width in 0..=LABEL_WIDTH as u16 {
                assert_eq!(heatmap_rows(&app, width), 1, "{language:?} at {width}");
            }
        }
    }

    #[test]
    fn format_score_inserts_thousands_separators() {
        assert_eq!(format_score(0.0), "0");
        assert_eq!(format_score(42.0), "42");
        assert_eq!(format_score(1_234.0), "1,234");
        assert_eq!(format_score(12_345.0), "12,345");
        assert_eq!(format_score(1_234_567.0), "1,234,567");
    }

    #[test]
    fn delta_span_is_none_without_baseline() {
        assert!(delta_span(50.0, None).is_none());
    }

    #[test]
    fn delta_span_positive_uses_green() {
        let s = delta_span(75.0, Some(50.0)).expect("delta");
        assert!(s.content.contains("↑+"));
        assert_eq!(s.style.fg, Some(Color::Green));
    }

    #[test]
    fn delta_span_negative_uses_red() {
        let s = delta_span(40.0, Some(50.0)).expect("delta");
        assert!(s.content.contains("↓"));
        assert_eq!(s.style.fg, Some(Color::Red));
    }

    #[test]
    fn delta_span_zero_is_dim() {
        let s = delta_span(50.4, Some(50.0)).expect("delta");
        // Rounded difference is 0 — render the "no change" form.
        assert!(s.content.contains("0"));
        assert_eq!(s.style.fg, Some(Color::DarkGray));
    }

    #[test]
    fn delta_span_large_value_uses_k_suffix() {
        let s = delta_span(7_500.0, Some(1_000.0)).expect("delta");
        assert!(s.content.contains("k"));
    }
}
