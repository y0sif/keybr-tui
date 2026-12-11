//! Lesson types, as keybr.com's `LessonType`
//! (packages/keybr-lesson/lib/lessontype.ts), and the text type each one
//! stamps on its results, keybr.com's `TextType`
//! (packages/keybr-result/lib/texttype.ts).
//!
//! keybr.com keeps no key stats per lesson type: every result feeds the
//! per-key stats by codepoint, and a lesson reads only the keys it teaches
//! (Guided the language's letters, Numbers the digits). The text type tags
//! a lesson's result so the dashboard can compare a lesson against others
//! of its type.

use serde::{Deserialize, Deserializer, Serialize};

/// What a lesson practices. The Settings row and `lesson_type` in
/// config.toml pick it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LessonType {
    /// keybr.com's adaptive lesson: unlocked letters, a focus key, words
    /// from the phonetic model and the word list.
    #[default]
    Guided,
    /// Groups of digits, every digit taught from the first lesson.
    Numbers,
}

impl LessonType {
    /// Every lesson type, in the order the Settings row steps through.
    pub const ALL: &'static [LessonType] = &[LessonType::Guided, LessonType::Numbers];

    /// The name the UI shows (keybr.com's tab names, shortened).
    #[allow(dead_code)] // read by the views
    pub fn label(self) -> &'static str {
        match self {
            LessonType::Guided => "Guided",
            LessonType::Numbers => "Numbers",
        }
    }

    /// The config.toml value: keybr.com's lesson type id.
    pub fn config_value(self) -> &'static str {
        match self {
            LessonType::Guided => "guided",
            LessonType::Numbers => "numbers",
        }
    }

    /// Parse a config.toml value, ignoring case and surrounding space,
    /// since the file is hand-edited. `None` for a value this build does
    /// not know.
    pub fn from_config(value: &str) -> Option<Self> {
        let value = value.trim();
        LessonType::ALL
            .iter()
            .copied()
            .find(|t| t.config_value().eq_ignore_ascii_case(value))
    }

    /// The text type this lesson's results carry.
    pub fn text_type(self) -> TextType {
        match self {
            LessonType::Guided => TextType::Generated,
            LessonType::Numbers => TextType::Numbers,
        }
    }
}

/// The kind of text a lesson's result was typed from, keybr.com's
/// `TextType`, written as its id: `"generated"`, `"natural"`, `"numbers"`
/// or `"code"`. A stats file or an export holding an id this build does
/// not know reads it as `Generated`, so the file still loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TextType {
    /// Guided lessons.
    #[default]
    Generated,
    /// keybr.com's word list, book and custom text lessons.
    Natural,
    /// Numbers lessons.
    Numbers,
    /// keybr.com's source code lessons.
    Code,
}

impl TextType {
    /// Read keybr.com's id for a text type; an unknown id is `Generated`.
    pub fn from_keybr(id: &str) -> Self {
        match id {
            "natural" => TextType::Natural,
            "numbers" => TextType::Numbers,
            "code" => TextType::Code,
            _ => TextType::Generated,
        }
    }

    /// True for the default, which the stats file leaves out.
    pub fn is_generated(&self) -> bool {
        *self == TextType::Generated
    }
}

impl<'de> Deserialize<'de> for TextType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Ok(TextType::from_keybr(&id))
    }
}
