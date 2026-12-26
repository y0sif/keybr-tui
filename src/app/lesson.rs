//! Lesson results, the live per-lesson metrics, and moving from one
//! lesson to the next. Each result carries its lesson's text type, and
//! the dashboard's numbers read the current type's results only
//! (`history_of_type`).

use super::{App, AppScreen};
use crate::engine::numbers::DIGITS;
use crate::engine::{LessonType, LetterFilter, TextType};
use crate::persistence::cap_history;

/// Results stored after a lesson completes.
#[derive(Debug, Clone)]
pub struct LessonResult {
    pub wpm: f64,
    pub accuracy: f64,
    /// The text type of the lesson these results are from.
    pub text_type: TextType,
    /// Letter that was unlocked at the end of this lesson, if any. Only
    /// `App::last_lesson` carries it: the callout belongs to the lesson
    /// just finished, so history entries hold `None`.
    pub newly_unlocked: Option<char>,
}

/// Approximate keybr-style score from a lesson's wpm + accuracy.
/// Real keybr weights speed and accuracy together; we use a simple
/// product that rewards both — keep this in sync with any deltas
/// displayed in the dashboard.
pub fn lesson_score(wpm: f64, accuracy: f64) -> f64 {
    let acc_ratio = (accuracy / 100.0).clamp(0.0, 1.0);
    (wpm * acc_ratio * acc_ratio * 100.0).round()
}

impl App {
    /// The keys the current lesson type teaches, in display order: the
    /// language's letters for Guided, the digits for Numbers.
    pub fn practice_keys(&self) -> Vec<char> {
        match self.lesson_type {
            LessonType::Guided => self.language.letters().to_vec(),
            LessonType::Numbers => DIGITS.to_vec(),
        }
    }

    /// True when the current lesson type practices `key` now: an unlocked
    /// letter in Guided, any digit in Numbers (keybr.com's Numbers lesson
    /// teaches every digit from the start).
    pub fn is_key_active(&self, key: char) -> bool {
        match self.lesson_type {
            LessonType::Guided => self.scheduler.active_keys.contains(&key),
            LessonType::Numbers => DIGITS.contains(&key),
        }
    }

    /// The finished lessons of the current lesson type, oldest first.
    pub fn history_of_type(&self) -> impl Iterator<Item = &LessonResult> {
        let text_type = self.lesson_type.text_type();
        self.lesson_history
            .iter()
            .filter(move |r| r.text_type == text_type)
    }

    /// The latest finished lesson of the current lesson type.
    pub fn last_lesson_of_type(&self) -> Option<&LessonResult> {
        let text_type = self.lesson_type.text_type();
        self.last_lesson
            .as_ref()
            .filter(|r| r.text_type == text_type)
            .or_else(|| self.history_of_type().last())
    }

    /// WPM for the current lesson so far.
    /// Only first-attempt correct characters count toward speed.
    pub fn lesson_wpm(&self) -> f64 {
        let start = match self.lesson_start {
            Some(s) => s,
            None => return 0.0,
        };
        let elapsed_secs = start.elapsed().as_secs_f64();
        if elapsed_secs < 1.0 {
            return 0.0;
        }
        // Use first_attempt_correct count for accurate WPM
        let correct_chars = self.first_attempt_correct.len() as f64;
        (correct_chars / 5.0) / (elapsed_secs / 60.0)
    }

    /// Mean WPM of the current type's lessons *excluding* the most
    /// recent one, so deltas computed from this don't self-compare.
    /// Returns `None` when there's no prior lesson to compare against.
    pub fn prev_mean_wpm(&self) -> Option<f64> {
        self.prev_mean(|r| r.wpm)
    }

    /// Mean accuracy of the current type's lessons *excluding* the most
    /// recent one.
    pub fn prev_mean_accuracy(&self) -> Option<f64> {
        self.prev_mean(|r| r.accuracy)
    }

    /// Mean score (derived from wpm + accuracy) of the current type's
    /// lessons except the last.
    pub fn prev_mean_score(&self) -> Option<f64> {
        self.prev_mean(|r| lesson_score(r.wpm, r.accuracy))
    }

    /// Mean of `value` over `history_of_type` without its last entry.
    fn prev_mean(&self, value: impl Fn(&LessonResult) -> f64) -> Option<f64> {
        let history: Vec<&LessonResult> = self.history_of_type().collect();
        let n = history.len();
        if n < 2 {
            return None;
        }
        let sum: f64 = history[..n - 1].iter().map(|r| value(r)).sum();
        Some(sum / (n - 1) as f64)
    }

    /// Accuracy for the current lesson so far.
    pub fn lesson_accuracy(&self) -> f64 {
        if self.lesson_positions == 0 {
            return 100.0;
        }
        ((self.lesson_positions - self.lesson_errors) as f64 / self.lesson_positions as f64) * 100.0
    }

    /// Called when the user finishes typing all chars in the current batch.
    /// Records the lesson in its type's history, runs the scheduler after a
    /// Guided lesson, and starts the next lesson.
    pub fn finish_lesson(&mut self) {
        self.lesson_count += 1;
        let wpm = self.lesson_wpm();
        let accuracy = self.lesson_accuracy();

        let old_count = self.scheduler.active_keys.len();

        // Fold each key's lesson-mean latency into its smoothed time before
        // the scheduler reads confidences — keybr updates stats per result.
        for stats in self.per_key_stats.values_mut() {
            stats.finish_lesson();
        }

        // Update scheduler with current stats (and the drill list, which
        // a newly unlocked letter can widen). Only a Guided lesson does: a
        // Numbers lesson types no letters, and the scheduler unlocks one
        // letter per run, so running it anyway could unlock the next
        // letter on what the last Guided lesson left.
        match self.lesson_type {
            LessonType::Guided => self.run_scheduler_update(),
            LessonType::Numbers => {}
        }

        let newly_unlocked = if self.scheduler.active_keys.len() > old_count {
            Some(*self.scheduler.active_keys.last().unwrap())
        } else {
            None
        };

        let text_type = self.lesson_type.text_type();
        let result = LessonResult {
            wpm,
            accuracy,
            text_type,
            newly_unlocked,
        };
        // Push to in-memory history so the dashboard can compute deltas
        // against the running mean. Capped per type, so a long session
        // can't grow this unboundedly.
        self.lesson_history.push(LessonResult {
            newly_unlocked: None,
            ..result.clone()
        });
        cap_history(&mut self.lesson_history, text_type, |r| r.text_type);
        self.last_lesson = Some(result);

        // Immediately roll into the next lesson — no separate summary screen.
        // `start_next_lesson` regenerates text, resets per-lesson counters,
        // and sets `screen = AppScreen::Typing`.
        self.start_next_lesson();
    }

    /// Generate the next lesson's text, of the current lesson type, and
    /// show it on the typing screen. Start Practice comes through here
    /// too, so a lesson type picked in Settings applies to the first
    /// lesson after it.
    pub fn start_next_lesson(&mut self) {
        self.generated_text = match self.lesson_type {
            LessonType::Guided => {
                // Settings changes take effect at the next lesson boundary.
                self.apply_text_settings();
                let filter = LetterFilter::new(&self.scheduler.active_keys, self.effective_focus());
                self.generator
                    .generate_fragment(&filter, self.fragment_length)
            }
            // Digits only: no letter filter, focus, capitals or marks.
            LessonType::Numbers => self.generator.generate_numbers(),
        };
        self.cursor_pos = 0;
        self.error_positions.clear();
        self.first_attempt_correct.clear();
        self.recovered_positions.clear();
        self.ever_error_positions.clear();
        self.key_target_start = None;
        self.lesson_start = None;
        self.lesson_correct = 0;
        self.lesson_positions = 0;
        self.lesson_errors = 0;
        self.screen = AppScreen::Typing;
    }

    /// Hand the settings that shape lesson text (natural words, capitals,
    /// punctuation) to the generator.
    pub(super) fn apply_text_settings(&mut self) {
        self.generator.set_natural_words(self.natural_words);
        self.generator.set_capitals(self.capitals);
        self.generator.set_censor(self.censor);
        self.generator.set_punctuation(self.punctuation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::unlock_all_letters;
    use crate::engine::filter::{FocusRule, FOCUS_PATTERNS};
    use crate::metrics::KeyStats;

    #[test]
    fn accuracy_is_100_with_no_errors() {
        let mut app = App::new();
        app.lesson_positions = 20;
        app.lesson_errors = 0;
        assert!((app.lesson_accuracy() - 100.0).abs() < f64::EPSILON);
    }

    #[test]
    fn accuracy_reflects_errors() {
        let mut app = App::new();
        app.lesson_positions = 10;
        app.lesson_errors = 2;
        // (10 - 2) / 10 * 100 = 80.0
        assert!((app.lesson_accuracy() - 80.0).abs() < f64::EPSILON);
    }

    #[test]
    fn wpm_is_zero_before_lesson_starts() {
        let app = App::new();
        assert!((app.lesson_wpm() - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn finishing_a_lesson_refreshes_the_drill_list() {
        // `finish_lesson` runs the scheduler, which can unlock a letter.
        // The debug assertion inside `available_patterns` catches a list
        // left behind; this pins the refresh down in release builds too.
        let mut app = App::new();
        app.alphabet_size = 1.0;
        app.scheduler.alphabet_size = 1.0;
        app.generated_text = "en".to_string();
        app.finish_lesson();
        assert_eq!(app.available_patterns().len(), FOCUS_PATTERNS.len());
    }

    #[test]
    fn a_numbers_lesson_leaves_guided_alone() {
        let mut app = App::new();
        // Every starter letter learned: the end of a Guided lesson would
        // unlock the next letter.
        for &key in &app.scheduler.active_keys {
            let mut learned = KeyStats::default();
            learned.add_smoothed_sample(200.0);
            app.per_key_stats.insert(key, learned);
        }
        app.manual_focus = Some(FocusRule::Key('r'));
        let guided_keys = app.scheduler.active_keys.clone();

        app.lesson_type = LessonType::Numbers;
        app.start_next_lesson();
        app.finish_lesson();
        assert_eq!(app.scheduler.active_keys, guided_keys, "no letter unlocked");
        let last = app.last_lesson_of_type().expect("the Numbers lesson");
        assert_eq!(last.text_type, TextType::Numbers);
        assert_eq!(last.newly_unlocked, None);

        // Back to Guided, from its next lesson: its own history (none
        // yet), its pin, letters, and the unlock Numbers held back.
        app.lesson_type = LessonType::Guided;
        assert!(app.last_lesson_of_type().is_none());
        assert_eq!(app.effective_focus(), Some(FocusRule::Key('r')));
        app.start_next_lesson();
        assert!(
            app.generated_text.chars().any(char::is_alphabetic),
            "{}",
            app.generated_text
        );
        app.finish_lesson();
        assert_eq!(app.scheduler.active_keys.len(), guided_keys.len() + 1);
        assert_eq!(app.lesson_history.len(), 2);
        // Only the lesson just finished carries its unlock, so a later
        // switch back to Guided never shows it again from history.
        assert!(app.last_lesson.as_ref().unwrap().newly_unlocked.is_some());
        assert!(app
            .lesson_history
            .iter()
            .all(|r| r.newly_unlocked.is_none()));

        // Each type's Metrics row reads its own lessons only: its last
        // one, and no earlier one of the other type to compare against.
        for (lesson_type, text_type) in [
            (LessonType::Guided, TextType::Generated),
            (LessonType::Numbers, TextType::Numbers),
        ] {
            app.lesson_type = lesson_type;
            let last = app.last_lesson_of_type().expect("one lesson of each");
            assert_eq!(last.text_type, text_type, "{lesson_type:?}");
            assert_eq!(app.history_of_type().count(), 1, "{lesson_type:?}");
            assert_eq!(app.prev_mean_wpm(), None, "{lesson_type:?}");
        }
    }

    #[test]
    fn pinned_letter_capitals_and_marks_reach_every_generated_word() {
        let mut app = App::new();
        app.manual_focus = Some(FocusRule::Key('r'));
        app.capitals = 1.0;
        app.punctuation = 1.0;
        app.start_next_lesson();
        assert!(!app.generated_text.is_empty());
        for word in app.generated_text.split_whitespace() {
            let first = word.chars().find(|c| c.is_alphabetic());
            assert!(
                word.to_lowercase().contains('r')
                    && first.is_some_and(char::is_uppercase)
                    && word.chars().any(|c| c.is_ascii_punctuation()),
                "pinned 'r', capital or mark missing from word '{}' in: {}",
                word,
                app.generated_text
            );
        }
    }

    #[test]
    fn pinned_pattern_is_satisfied_by_every_generated_word() {
        for rule in [FocusRule::Contains("cr"), FocusRule::Suffix("ing")] {
            let mut app = App::new();
            unlock_all_letters(&mut app);
            assert!(app.available_patterns().contains(&rule));
            app.manual_focus = Some(rule);
            app.start_next_lesson();
            assert!(!app.generated_text.is_empty());
            for word in app.generated_text.split_whitespace() {
                assert!(
                    rule.matches(word),
                    "pinned {} not satisfied by word '{}' in: {}",
                    rule.config_value(),
                    word,
                    app.generated_text
                );
            }
        }
    }
}
