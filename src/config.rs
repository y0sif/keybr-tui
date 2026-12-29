//! User settings and `config.toml`. This module owns the file's format
//! (the serde shape of [`Config`]) and its path, not `persistence`, and it
//! reads and writes the file through `persistence::read_user_file` and
//! `write_atomic`. The golden tests pin the format.

use std::path::{Path, PathBuf};

use color_eyre::eyre::WrapErr;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::persistence::{read_user_file, write_atomic, Loaded};

fn default_target_wpm() -> u32 {
    35
}

fn default_fragment_length() -> usize {
    100
}

fn default_natural_words() -> bool {
    true
}

fn default_daily_goal_minutes() -> u32 {
    30
}

fn default_language() -> String {
    "en".to_string()
}

fn is_default_language(code: &String) -> bool {
    code == "en"
}

fn default_lesson_type() -> String {
    "guided".to_string()
}

fn is_default_lesson_type(value: &String) -> bool {
    value == "guided"
}

fn default_theme() -> String {
    "default".to_string()
}

fn is_default_theme(value: &String) -> bool {
    value == "default"
}

/// Deserialize a fraction key (`alphabet_size`, `capitals`,
/// `punctuation`), clamping out-of-range values to [0.0, 1.0]. A
/// non-finite value falls back to 0.0, the default of all three.
fn de_fraction<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = f64::deserialize(deserializer)?;
    if value.is_finite() {
        Ok(value.clamp(0.0, 1.0))
    } else {
        Ok(0.0)
    }
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Serializable error mode for config file.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorModeSerde {
    #[default]
    ForgiveMistakes,
    StopOnError,
}

/// User configuration, persisted to `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_target_wpm")]
    pub target_wpm: u32,

    #[serde(default)]
    pub error_mode: ErrorModeSerde,

    #[serde(default = "default_fragment_length")]
    pub fragment_length: usize,

    /// When true, the word generator draws from real dictionary words of
    /// the practice language that fit the active letter filter, padded
    /// with phonetic order-4 words when fewer than 15 fit.
    #[serde(default = "default_natural_words")]
    pub natural_words: bool,

    /// Daily practice goal in minutes. 0 hides the daily-goal indicator
    /// in the dashboard. Defaults to 30 to match the in-app default.
    #[serde(default = "default_daily_goal_minutes")]
    pub daily_goal_minutes: u32,

    /// Fraction of the non-starter alphabet to force-include regardless of
    /// confidence (keybr's `alphabetSize`). Clamped to [0.0, 1.0] on load;
    /// 0.0 (default) keeps the pure earn-by-confidence progression.
    #[serde(default, deserialize_with = "de_fraction")]
    pub alphabet_size: f64,

    /// User-pinned focus letter (keybr's manual lesson focus); `None`
    /// means the scheduler picks automatically. The `skip_serializing_if`
    /// is load-bearing: TOML cannot represent `None`, so serializing it
    /// would make `Config::save()` error, so the key is omitted instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_letter: Option<char>,

    /// User-pinned combination drill: a bigram (`"cr"`) or a word ending
    /// (`"-tion"`), in `FocusRule::config_value` spelling. `None` means no
    /// pattern pin. A usable value here outranks `focus_letter`; the two
    /// resolve to one runtime pin in `App::set_manual_focus_from_config`.
    ///
    /// Deliberately a second key rather than a widened `focus_letter`.
    /// `focus_letter` is a `char`, so an older keybr-tui reading `"cr"`
    /// there would fail to parse the file, and `load()` answers a parse
    /// failure by discarding the *whole* config: target WPM, error mode,
    /// fragment length and alphabet size would all silently reset. An
    /// unknown key is ignored instead, which costs the user nothing but
    /// the pin. `skip_serializing_if` for the same reason as
    /// `focus_letter`: TOML cannot represent `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_pattern: Option<String>,

    /// Chance, 0.0 to 1.0, that a lesson word starts with a capital
    /// letter: keybr.com's `lesson.capitals`
    /// (packages/keybr-lesson/lib/settings.ts). Clamped on load like
    /// `alphabet_size`. Omitted at 0.0, the default, so a file that never
    /// set it saves back byte-identical.
    #[serde(
        default,
        deserialize_with = "de_fraction",
        skip_serializing_if = "is_zero"
    )]
    pub capitals: f64,

    /// Chance, 0.0 to 1.0, that a lesson word gets one punctuation mark:
    /// keybr.com's `lesson.punctuators` (same file). Clamped and omitted
    /// like `capitals`.
    #[serde(
        default,
        deserialize_with = "de_fraction",
        skip_serializing_if = "is_zero"
    )]
    pub punctuation: f64,

    /// Filter generated words against the language's blacklist. Omitted when off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub censor: bool,

    /// Color theme, a [`Theme`](crate::app::Theme) config value. Kept as
    /// the raw string so an unknown value costs only the theme, not the
    /// rest of the file. Omitted for Default to keep existing files
    /// byte-identical.
    #[serde(default = "default_theme", skip_serializing_if = "is_default_theme")]
    pub theme: String,

    /// Practice language code, one of
    /// [`Language::supported_codes`](crate::engine::Language::supported_codes).
    /// Kept as the raw string so a typo or a language this build does not
    /// know costs only the language (with a warning in `main`), never the
    /// rest of the file.
    /// Omitted when English, so English users' files stay byte-identical.
    #[serde(
        default = "default_language",
        skip_serializing_if = "is_default_language"
    )]
    pub language: String,

    /// Lesson type, a [`LessonType`](crate::engine::LessonType) config
    /// value: `"guided"` or `"numbers"`. Kept as the raw string, like
    /// `language`, so a value this build does not know costs only the
    /// lesson type (with a warning in `main`). Omitted when Guided, so
    /// files that never set it save back byte-identical.
    #[serde(
        default = "default_lesson_type",
        skip_serializing_if = "is_default_lesson_type"
    )]
    pub lesson_type: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target_wpm: default_target_wpm(),
            error_mode: ErrorModeSerde::default(),
            fragment_length: default_fragment_length(),
            natural_words: default_natural_words(),
            daily_goal_minutes: default_daily_goal_minutes(),
            alphabet_size: 0.0,
            focus_letter: None,
            focus_pattern: None,
            capitals: 0.0,
            punctuation: 0.0,
            censor: false,
            theme: default_theme(),
            language: default_language(),
            lesson_type: default_lesson_type(),
        }
    }
}

impl Config {
    /// Return the config file path, or `None` if the platform has no config dir.
    pub fn path() -> Option<PathBuf> {
        ProjectDirs::from("", "", "keybr-tui").map(|dirs| dirs.config_dir().join("config.toml"))
    }

    /// Load config.toml for launch: defaults if there is no file, or if it
    /// is broken, in which case it is moved aside first (see `load_from`)
    /// with a warning on stderr. Call it before the TUI starts, so the
    /// warning is still on screen after exit.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| Self::load_from(&path).found_or_print())
            .unwrap_or_default()
    }

    /// Load the config file at `path`. A file that is there but cannot be
    /// read or parsed is moved aside to `<name>.corrupt-<unix seconds>`
    /// before this returns, so the next settings change cannot overwrite
    /// it.
    pub fn load_from(path: &Path) -> Loaded<Self> {
        read_user_file(path, "config", "Using defaults.", |contents| {
            toml::from_str::<Config>(contents)
        })
    }

    /// The file contents a save writes.
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Save config.toml now, on this thread. For `main` before the TUI
    /// starts; the TUI queues its saves on `persistence::Saver` instead.
    pub fn save(&self) -> color_eyre::Result<()> {
        match Self::path() {
            Some(path) => self.save_to(&path),
            None => Ok(()),
        }
    }

    /// Save to `path` atomically (see `persistence::write_atomic`),
    /// creating directories if needed.
    pub fn save_to(&self, path: &Path) -> color_eyre::Result<()> {
        write_atomic(path, self.to_toml()?.as_bytes())
            .wrap_err_with(|| format!("could not save config to {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Theme;
    use crate::persistence::test_support::TestDir;

    #[test]
    fn config_serialization_roundtrip() {
        let cfg = Config {
            target_wpm: 50,
            error_mode: ErrorModeSerde::StopOnError,
            fragment_length: 120,
            natural_words: false,
            daily_goal_minutes: 45,
            alphabet_size: 0.35,
            focus_letter: Some('c'),
            focus_pattern: None,
            capitals: 0.0,
            punctuation: 0.0,
            censor: true,
            theme: "ocean".to_string(),
            language: "en".to_string(),
            lesson_type: "numbers".to_string(),
        };
        let serialized = toml::to_string_pretty(&cfg).unwrap();
        let deserialized: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.target_wpm, 50);
        assert_eq!(deserialized.error_mode, ErrorModeSerde::StopOnError);
        assert_eq!(deserialized.fragment_length, 120);
        assert!(!deserialized.natural_words);
        assert_eq!(deserialized.daily_goal_minutes, 45);
        assert_eq!(deserialized.alphabet_size, 0.35);
        assert_eq!(deserialized.focus_letter, Some('c'));
        assert_eq!(deserialized.focus_pattern, None);
        assert!(deserialized.censor);
        assert_eq!(deserialized.theme, "ocean");
        assert_eq!(deserialized.lesson_type, "numbers");
    }

    #[test]
    fn config_focus_pattern_roundtrips() {
        let cfg = Config {
            focus_pattern: Some("-tion".to_string()),
            ..Config::default()
        };
        let serialized = toml::to_string_pretty(&cfg).unwrap();
        let deserialized: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.focus_pattern, Some("-tion".to_string()));
        assert_eq!(deserialized.focus_letter, None);
    }

    #[test]
    fn config_focus_pattern_none_is_omitted() {
        // Same contract as `focus_letter`: TOML has no `None`, so the key
        // must be omitted rather than serialized.
        let cfg = Config::default();
        let serialized = toml::to_string_pretty(&cfg).unwrap();
        assert!(!serialized.contains("focus_pattern"));
        let deserialized: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.focus_pattern, None);
    }

    #[test]
    fn config_with_focus_pattern_keeps_every_other_field() {
        // A file this build wrote: `focus_pattern` set alongside every
        // other setting. All of them must come back as written rather
        // than falling back to defaults. The back-compat half of the
        // story, an older build meeting a key it does not know, is
        // `unknown_key_is_ignored_instead_of_failing_the_load` below.
        let toml_str = r#"
            target_wpm = 65
            error_mode = "stop-on-error"
            fragment_length = 140
            natural_words = false
            daily_goal_minutes = 15
            alphabet_size = 0.4
            focus_pattern = "cr"
        "#;
        let cfg: Config = toml::from_str(toml_str).expect("focus_pattern must parse");
        assert_eq!(cfg.focus_pattern, Some("cr".to_string()));
        // Everything else survived rather than falling back to defaults.
        assert_eq!(cfg.target_wpm, 65);
        assert_eq!(cfg.error_mode, ErrorModeSerde::StopOnError);
        assert_eq!(cfg.fragment_length, 140);
        assert!(!cfg.natural_words);
        assert_eq!(cfg.daily_goal_minutes, 15);
        assert_eq!(cfg.alphabet_size, 0.4);
    }

    #[test]
    fn config_with_only_focus_letter_still_loads() {
        // A config file written by a pre-pattern build.
        let toml_str = r#"
            target_wpm = 45
            focus_letter = "r"
        "#;
        let cfg: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(cfg.target_wpm, 45);
        assert_eq!(cfg.focus_letter, Some('r'));
        assert_eq!(cfg.focus_pattern, None);
    }

    #[test]
    fn unknown_key_is_ignored_instead_of_failing_the_load() {
        // The guarantee that made `focus_pattern` a separate key rather
        // than a wider `focus_letter`: an older keybr-tui reading a
        // config this build wrote must ignore the key it does not know.
        // `load()` answers a parse error by throwing the whole file away,
        // so a rejected key would silently reset target WPM, error mode,
        // fragment length and alphabet size too.
        //
        // `Config` carries no `deny_unknown_fields`, which is what makes
        // that true, so this tests it directly with a key no build knows
        // rather than with `focus_pattern`, which this build does know.
        let toml_str = r#"
            target_wpm = 65
            error_mode = "stop-on-error"
            fragment_length = 140
            natural_words = false
            daily_goal_minutes = 15
            alphabet_size = 0.4
            focus_letter = "r"
            focus_from_the_future = "whatever this turns out to be"
        "#;
        let cfg: Config = toml::from_str(toml_str).expect("an unknown key must not fail the load");
        assert_eq!(cfg.target_wpm, 65);
        assert_eq!(cfg.error_mode, ErrorModeSerde::StopOnError);
        assert_eq!(cfg.fragment_length, 140);
        assert!(!cfg.natural_words);
        assert_eq!(cfg.daily_goal_minutes, 15);
        assert_eq!(cfg.alphabet_size, 0.4);
        assert_eq!(cfg.focus_letter, Some('r'));
    }

    #[test]
    fn unrecognised_string_values_parse_and_resolve_later() {
        // An unknown *value* under a known key, which is what a retired
        // preset or a hand-edited typo looks like. Parsing must still
        // succeed and leave the rest of the config alone; the pin is
        // dropped later, when `FocusRule::from_config` fails to resolve
        // it; the lesson type and theme fall back to their defaults the
        // same way, not by rejecting the file.
        let toml_str = r#"
            target_wpm = 65
            focus_pattern = "banana"
            lesson_type = "banana"
            theme = "banana"
        "#;
        let cfg: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(cfg.target_wpm, 65);
        assert_eq!(cfg.focus_pattern, Some("banana".to_string()));
        assert_eq!(
            crate::engine::filter::FocusRule::from_config(cfg.focus_pattern.as_deref().unwrap()),
            None,
            "an unrecognised value must resolve to no pin",
        );
        let mut app = crate::app::App::new();
        app.apply_config(&cfg);
        assert_eq!(app.lesson_type, crate::engine::LessonType::Guided);
        assert_eq!(app.theme, Theme::Default);
        // Known values, hand-edited, are read whatever their case.
        app.apply_config(&Config {
            lesson_type: " Numbers ".to_string(),
            theme: " Ocean ".to_string(),
            ..cfg
        });
        assert_eq!(app.lesson_type, crate::engine::LessonType::Numbers);
        assert_eq!(app.theme, Theme::Ocean);
    }

    #[test]
    fn config_focus_letter_none_roundtrip() {
        // TOML has no `None`; serialization must omit the key rather than
        // error, and the omitted key must load back as `None`.
        let cfg = Config::default();
        let serialized = toml::to_string_pretty(&cfg).unwrap();
        assert!(!serialized.contains("focus_letter"));
        let deserialized: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.focus_letter, None);
    }

    #[test]
    fn config_without_focus_letter_loads_as_none() {
        let cfg: Config = toml::from_str("target_wpm = 40").unwrap();
        assert_eq!(cfg.focus_letter, None);
    }

    #[test]
    fn config_defaults_on_empty_toml() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.target_wpm, 35);
        assert_eq!(cfg.error_mode, ErrorModeSerde::ForgiveMistakes);
        assert_eq!(cfg.fragment_length, 100);
        assert!(cfg.natural_words);
        assert_eq!(cfg.daily_goal_minutes, 30);
        assert_eq!(cfg.alphabet_size, 0.0);
        assert!(!cfg.censor);
        assert_eq!(cfg.theme, "default");
    }

    #[test]
    fn config_clamps_fraction_keys() {
        // Out of range clamps to [0.0, 1.0]; a non-finite value falls back
        // to the default, 0.0.
        type Field = fn(&Config) -> f64;
        let keys: [(&str, Field); 3] = [
            ("alphabet_size", |cfg| cfg.alphabet_size),
            ("capitals", |cfg| cfg.capitals),
            ("punctuation", |cfg| cfg.punctuation),
        ];
        for (key, value) in keys {
            for (written, loaded) in [
                ("1.5", 1.0),
                ("-0.2", 0.0),
                ("0.5", 0.5),
                ("nan", 0.0),
                ("inf", 0.0),
            ] {
                let row = format!("{key} = {written}");
                let cfg: Config = toml::from_str(&row).unwrap_or_else(|e| panic!("{row}: {e}"));
                assert_eq!(value(&cfg), loaded, "{row}");
            }
        }
    }

    #[test]
    fn config_ignores_unknown_keys() {
        let toml_str = r#"
            target_wpm = 40
            some_future_key = "hello"
        "#;
        let cfg: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(cfg.target_wpm, 40);
    }

    #[test]
    fn config_save_to_and_load_from_round_trip() {
        let dir = TestDir::new("config-round-trip");
        let path = dir.path().join("keybr-tui").join("config.toml");
        let cfg = Config {
            target_wpm: 55,
            language: "tr".to_string(),
            ..Config::default()
        };
        cfg.save_to(&path).unwrap();
        let Loaded::Found(back) = Config::load_from(&path) else {
            panic!("expected the saved config back");
        };
        assert_eq!(back.target_wpm, 55);
        assert_eq!(back.language, "tr");
        assert!(matches!(
            Config::load_from(&dir.path().join("missing.toml")),
            Loaded::Missing
        ));
    }

    #[test]
    fn a_malformed_config_is_kept_aside_not_overwritten() {
        let dir = TestDir::new("config-malformed");
        let path = dir.path().join("config.toml");
        let broken = b"target_wpm = 60\nerror_mode = \"stop-on-err";
        std::fs::write(&path, broken).unwrap();

        let Loaded::Broken(warning) = Config::load_from(&path) else {
            panic!("a malformed config must not load");
        };
        let aside = dir.only_file_starting_with("config.toml.corrupt-");
        assert_eq!(std::fs::read(&aside).unwrap(), broken);
        assert!(!path.exists());
        assert!(
            warning.starts_with("Warning: malformed config at "),
            "{warning}"
        );
        assert!(warning.contains(&aside.display().to_string()), "{warning}");
        assert!(warning.ends_with("Using defaults."), "{warning}");

        // The next settings change writes a new file beside it.
        Config::default().save_to(&path).unwrap();
        assert!(matches!(Config::load_from(&path), Loaded::Found(c) if c.target_wpm == 35));
        assert_eq!(std::fs::read(&aside).unwrap(), broken);
        assert_eq!(dir.entries().len(), 2, "{:?}", dir.entries());
    }

    #[test]
    fn config_path_is_some() {
        // On most platforms this should succeed
        assert!(Config::path().is_some());
    }

    #[test]
    fn language_defaults_to_english_and_is_omitted() {
        let cfg: Config = toml::from_str("target_wpm = 40").unwrap();
        assert_eq!(cfg.language, "en");
        let out = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!out.contains("language"), "{out}");
    }

    #[test]
    fn every_theme_round_trips_through_config_toml() {
        let dir = TestDir::new("config-themes");
        let path = dir.path().join("config.toml");
        let cases = [
            (Theme::Default, "default"),
            (Theme::Midnight, "midnight"),
            (Theme::Ocean, "ocean"),
            (Theme::Forest, "forest"),
        ];
        assert_eq!(Theme::ALL, &cases.map(|(theme, _)| theme));
        for (theme, value) in cases {
            assert_eq!(Theme::from_config(value), Some(theme), "{value}");
            let cfg = Config {
                theme: value.to_string(),
                ..Config::default()
            };
            let out = cfg.to_toml().unwrap_or_else(|err| panic!("{value}: {err}"));
            if theme == Theme::Default {
                assert!(!out.contains("theme"), "Default stays omitted: {out}");
            } else {
                assert!(
                    out.contains(&format!("theme = \"{value}\"")),
                    "{value}: {out}"
                );
            }

            cfg.save_to(&path)
                .unwrap_or_else(|err| panic!("{value}: {err}"));
            let Loaded::Found(back) = Config::load_from(&path) else {
                panic!("expected the saved {theme:?} config back");
            };
            assert_eq!(back.theme, value, "{theme:?}");
            let mut app = crate::app::App::new();
            app.apply_config(&back);
            assert_eq!(app.theme, theme, "{value}");
            assert_eq!(app.to_config().theme, value, "{theme:?}");
        }
    }

    #[test]
    fn turkish_language_round_trips() {
        let cfg = Config {
            language: "tr".to_string(),
            focus_letter: Some('ş'),
            ..Config::default()
        };
        let out = toml::to_string_pretty(&cfg).unwrap();
        assert!(out.contains("language = \"tr\""), "{out}");
        let back: Config = toml::from_str(&out).unwrap();
        assert_eq!(back.language, "tr");
        assert_eq!(back.focus_letter, Some('ş'));
    }
}
