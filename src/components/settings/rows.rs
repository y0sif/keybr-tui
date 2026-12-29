//! Settings in keyboard order. The terminal and Taria share each row's
//! value and help. Sections group rows without adding navigation stops.

use crate::app::{App, ErrorMode};
use crate::engine::filter::FocusRule;
use crate::engine::scheduler::forced_extra_letters;
use crate::engine::LessonType;
use crate::screens::settings::{unused_row_note, SETTINGS_COUNT};

pub(crate) struct Row {
    pub(crate) section: &'static str,
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) description: &'static str,
    pub(crate) unused: bool,
}

fn focus_letter_value(app: &App) -> String {
    match app.manual_focus {
        Some(FocusRule::Key(c)) => app.language.upper(c),
        _ => "Auto".into(),
    }
}

/// Only show a pinned drill while it is still on offer, as in
/// `App::effective_focus`. "None yet" means there is no drill to select.
fn focus_pattern_value(app: &App) -> String {
    let patterns = app.available_patterns();
    match app.manual_focus {
        Some(rule) if patterns.contains(&rule) => rule.label_in(app.language),
        _ if patterns.is_empty() => "None yet".into(),
        _ => "Off".into(),
    }
}

fn chance_value(chance: f64) -> String {
    format!("{:.0}%", chance * 100.0)
}

pub(crate) fn rows(app: &App) -> [Row; SETTINGS_COUNT] {
    let mode = match app.error_mode {
        ErrorMode::ForgiveMistakes => "Forgive Mistakes",
        ErrorMode::StopOnError => "Stop On Error",
    };
    let extra = forced_extra_letters(app.language, app.alphabet_size);
    let row = |section, label, value, description| Row {
        section,
        label,
        value,
        description,
        unused: false,
    };
    let mut rows = [
        row(
            "Practice",
            "Target WPM",
            app.target_wpm().to_string(),
            match app.lesson_type {
                LessonType::Guided => "A higher speed target delays new letters.",
                LessonType::Numbers => "Set the speed goal for each digit.",
            },
        ),
        row(
            "Practice",
            "Error Mode",
            mode.into(),
            "Move past mistakes or wait for the correct key.",
        ),
        row(
            "Practice",
            "Fragment Length",
            app.fragment_length.to_string(),
            "Set the minimum number of characters per lesson.",
        ),
        row(
            "Focus",
            "Alphabet size",
            format!("+{extra} letters"),
            "Unlock extra letters early. They stay unlocked.",
        ),
        row(
            "Focus",
            "Focus letter",
            focus_letter_value(app),
            "Practice one letter or let Auto pick your weakest.",
        ),
        row(
            "Focus",
            "Focus pattern",
            focus_pattern_value(app),
            "Practice a letter pair or word ending in English.",
        ),
        row(
            "Words",
            "Capitals",
            chance_value(app.capitals),
            "Chance that a word starts with a capital letter.",
        ),
        row(
            "Words",
            "Punctuation",
            chance_value(app.punctuation),
            "Chance that a word gets a punctuation mark.",
        ),
        row(
            "Words",
            "Censor",
            if app.censor { "On" } else { "Off" }.into(),
            "Skip offensive generated words. Keep dictionary words.",
        ),
        row(
            "General",
            "Lesson",
            app.lesson_type.label().into(),
            "Practice words or digits in your next lesson.",
        ),
        row(
            "General",
            "Theme",
            app.theme.label().into(),
            "Change app colors.",
        ),
        row(
            "General",
            "Language",
            app.language.display_name().into(),
            "Switch languages and load that language's stats.",
        ),
    ];
    for (i, row) in rows.iter_mut().enumerate() {
        if let Some(note) = unused_row_note(i, app.lesson_type, app.language) {
            row.description = note;
            row.unused = true;
        }
    }
    rows
}
