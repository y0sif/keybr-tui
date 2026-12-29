//! Entry point: parses the CLI, loads config.toml and the stats, and runs
//! the event loop (draw, `update`, then flush the saves it requested).
//! Every save in the TUI goes through `persistence::Saver`. On quit `main`
//! waits for the last saves and prints their failures once the terminal is
//! restored; a panic hook waits up to 2 s for them, because the release
//! profile aborts on panic.

mod app;
mod components;
mod config;
mod engine;
mod events;
#[cfg(test)]
mod golden_tests;
mod import;
mod metrics;
mod persistence;
mod screens;
// The whole taria integration is unix-only: taria's transport is a unix
// domain socket, so `taria-ratatui` does not compile for Windows. Every
// touch point below is gated the same way, and the Windows build runs
// exactly as it did before taria existed.
#[cfg(unix)]
mod tree;
mod tui;
mod ui;
mod update;

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use color_eyre::eyre::WrapErr;
#[cfg(unix)]
use taria_ratatui::{InputStatus, TariaLayer};

use app::{App, ErrorMode, Theme};
use config::{Config, ErrorModeSerde};
use engine::{Language, LessonType};
use events::setup_event_channel;
use import::LayoutChoice;
use persistence::{SaveReport, SavedStats, Saver};
use ui::view;
use update::update;
#[cfg(unix)]
use update::{apply_agent_input, Applied};

/// A terminal typing trainer that ports the keybr.com algorithm.
#[derive(Parser)]
#[command(
    version,
    about,
    after_help = "Copyright (C) 2026 keybr-tui contributors. Licensed under AGPL-3.0-only. No warranty."
)]
struct Cli {
    /// Target typing speed in words per minute.
    #[arg(long)]
    target_wpm: Option<u32>,

    /// Error handling mode: "move-on" or "stop-on-error".
    #[arg(long)]
    error_mode: Option<String>,

    /// Delete the practice language's saved stats and start fresh (keeps
    /// config and other languages' stats).
    #[arg(long)]
    reset: bool,

    /// Print the data directory path and exit.
    #[arg(long)]
    data_dir: bool,

    /// Import a keybr.com data export (typing-data.json) and exit.
    /// Rebuilds per-key stats and unlocked letters from the practice
    /// language's sessions in one layout family (see --layout).
    #[arg(long, value_name = "FILE")]
    import: Option<std::path::PathBuf>,

    /// With --import: replace existing stats (a .bak backup is written).
    #[arg(long)]
    force: bool,

    /// With --import: the keybr.com layout family to import, since keybr.com
    /// keeps each family's key stats apart. A family (colemak), a layout id
    /// standing for its family (en-colemak), or "all" to merge every family.
    /// Default: the family of your latest session.
    #[arg(long, value_name = "LAYOUT", requires = "import", value_parser = LayoutChoice::parse)]
    layout: Option<LayoutChoice>,

    // Practice language; the help text lists the codes (`language_help`).
    #[arg(long, value_name = "CODE", value_parser = parse_language, help = language_help())]
    language: Option<Language>,
}

/// Help for `--language`, listing the codes from the language table so it
/// never goes stale when a language is added.
fn language_help() -> String {
    format!(
        "Practice language: {} (default en), or its name. Saved to config.toml, so later runs keep it. Each language keeps its own stats.",
        Language::supported_codes()
    )
}

/// Clap parser for `--language`: an unknown code is rejected on the spot,
/// with the usual clap error, since the user is right there to fix it.
fn parse_language(code: &str) -> Result<Language, String> {
    Language::from_code(code).ok_or_else(|| {
        format!(
            "unknown language (supported: {})",
            Language::supported_codes()
        )
    })
}

/// Resolve the practice language: `--language` wins over the config file.
/// An unknown code in the config file is only a warning, so a typo there
/// never stops the app from starting.
///
/// Saves nothing: `--data-dir` and `--import` use the language too, and a
/// failed import must not switch the config to it. `main` writes it back
/// (see `remember_language`) only after a successful import or once it is
/// about to launch the TUI.
fn resolve_language(cli: Option<Language>, config: &Config) -> Language {
    if let Some(language) = cli {
        return language;
    }
    Language::from_code(&config.language).unwrap_or_else(|| {
        eprintln!(
            "Warning: unknown language '{}' in config.toml. Using English.",
            config.language
        );
        Language::English
    })
}

/// Warn about a `lesson_type` in config.toml this build does not know,
/// the way `resolve_language` warns about a language. `App::apply_config`
/// falls back to Guided for it.
fn warn_unknown_lesson_type(config: &Config) {
    if LessonType::from_config(&config.lesson_type).is_none() {
        eprintln!(
            "Warning: unknown lesson type '{}' in config.toml. Using guided.",
            config.lesson_type
        );
    }
}

/// Warn about a `theme` this build does not know. `App::apply_config`
/// falls back to Default, just as it does for an unknown lesson type.
fn warn_unknown_theme(config: &Config) {
    if Theme::from_config(&config.theme).is_none() {
        eprintln!(
            "Warning: unknown theme '{}' in config.toml. Using default.",
            config.theme
        );
    }
}

/// The language code to write back to config.toml so that
/// `keybr-tui --language tr` once is enough: `--language`'s code, unless
/// the config already holds it (or the flag is absent).
fn language_to_save(cli: Option<Language>, config: &Config) -> Option<&'static str> {
    cli.map(Language::code)
        .filter(|&code| config.language != code)
}

/// Write `--language` back to config.toml (see `language_to_save`).
fn remember_language(cli: Option<Language>, config: &mut Config) {
    if let Some(code) = language_to_save(cli, config) {
        config.language = code.to_string();
        if let Err(e) = config.save() {
            eprintln!("Warning: failed to save language to config: {e}");
        }
    }
}

fn main() -> color_eyre::Result<ExitCode> {
    color_eyre::install()?;

    let cli = Cli::parse();
    let mut config = Config::load();
    let language = resolve_language(cli.language, &config);

    // --data-dir: print path and exit
    if cli.data_dir {
        match SavedStats::path(language) {
            Some(p) => {
                if let Some(dir) = p.parent() {
                    println!("{}", dir.display());
                }
            }
            None => eprintln!("Could not determine data directory for this platform."),
        }
        return Ok(ExitCode::SUCCESS);
    }

    // --import: replay a keybr.com export into stats.json and exit
    if let Some(ref import_path) = cli.import {
        let target_wpm = cli.target_wpm.unwrap_or(config.target_wpm);
        let target_cpm = target_wpm as f64 * 5.0;
        let layout = cli.layout.unwrap_or_default();
        import::run_import(import_path, target_cpm, cli.force, language, layout)?;
        // Remembered only once the import succeeded, so the next plain
        // launch opens the language just imported.
        remember_language(cli.language, &mut config);
        return Ok(ExitCode::SUCCESS);
    }

    // --language is also remembered by a run that goes on to the TUI
    // (including --reset), never by --data-dir.
    remember_language(cli.language, &mut config);

    // --reset: delete stats file and continue fresh
    if cli.reset {
        match SavedStats::delete(language) {
            Ok(true) => println!("Stats reset. Starting fresh."),
            Ok(false) => println!("No stats file found. Starting fresh."),
            Err(e) => eprintln!("Warning: could not delete stats: {e}"),
        }
    }

    // Determine settings: CLI args override config file
    let target_wpm = cli.target_wpm.unwrap_or(config.target_wpm);

    let error_mode = if let Some(ref mode_str) = cli.error_mode {
        match mode_str.as_str() {
            "stop-on-error" | "stop" => ErrorMode::StopOnError,
            _ => ErrorMode::ForgiveMistakes,
        }
    } else {
        match config.error_mode {
            ErrorModeSerde::StopOnError => ErrorMode::StopOnError,
            ErrorModeSerde::ForgiveMistakes => ErrorMode::ForgiveMistakes,
        }
    };

    warn_unknown_lesson_type(&config);
    warn_unknown_theme(&config);

    // Load saved stats (unless --reset was used)
    let saved_stats = if cli.reset {
        None
    } else {
        SavedStats::load(language)
    };

    // Bind the taria layer (agent accessibility) before entering the
    // alternate screen, so a bind failure's warning lands in the primary
    // buffer. Unix only: see `bind_taria_layer`.
    #[cfg(unix)]
    let mut layer = bind_taria_layer();

    // Every save from here on is written on the saver's thread (see
    // `persistence::Saver`). Started before the alternate screen, like the
    // layer, so a failure to start lands in the primary buffer.
    let saver = Saver::spawn().wrap_err("could not start the thread that saves your stats")?;
    wait_for_saves_on_panic(&saver);

    let mut terminal = tui::init()?;

    let mut app = App::new_with_language(target_wpm, error_mode, saved_stats, language);
    // The rest of the settings come from config.toml, through the helper
    // the in-app language switch uses too. Order matters there: the
    // scheduler re-runs with the configured alphabet_size BEFORE the pins
    // are validated, so a pin on a force-unlocked letter survives (see
    // `App::apply_config`).
    app.apply_config(&config);
    // `update` has no frame to measure, so it learns the terminal height
    // here and from every resize event after (the Progress scroll clamp).
    app.terminal_height = terminal.size()?.height;
    let rx = setup_event_channel();

    while app.running {
        // Agent inputs are drained around the blocking recv below; the
        // 50ms tick bounds the latency between an agent act and its
        // effect. `apply_agent_input` is as pure as `update`: it only
        // raises the same save flags and language switch request,
        // flushed at the bottom of the loop.
        #[cfg(unix)]
        drain_agent_input(&mut app, &layer);

        terminal.draw(|frame| view(&app, frame))?;

        // Publish the semantic tree for the exact state just drawn; the
        // layer dedups identical trees, so publishing every frame is free.
        #[cfg(unix)]
        layer.publish(tree::build_nodes(&app));

        match rx.recv() {
            Ok(event) => update(&mut app, event),
            Err(_) => break,
        }

        #[cfg(unix)]
        drain_agent_input(&mut app, &layer);

        // `update` never touches the disk: it only raises save flags and
        // records a language switch. Flushing here (including on the quit
        // event, before the loop exits) is the single place saves are
        // requested: it serializes them and queues them on the saver,
        // whose thread writes them. The switch, which loads the new
        // language's stats and replaces `app`, happens here too.
        app.flush_pending_saves(&saver);
    }

    tui::restore()?;

    // Only now the alternate screen is gone is printing safe again. These
    // four counters are agent traffic that went nowhere; the layer keeps
    // them precisely because it must not print them itself.
    #[cfg(unix)]
    report_taria_counters(&layer);

    // Waits for the last saves, including the one quitting just queued,
    // to reach the disk.
    Ok(report_saves(saver.finish()))
}

/// With `panic = "abort"` (the release profile) a panic ends the process
/// as soon as the panic hook returns, before `main` can wait for `saver`,
/// so the save a lesson or a quit just queued would be lost. This chains a
/// hook that runs the existing one first (color-eyre's, which prints the
/// message; ratatui's, installed later by `tui::init`, restores the
/// terminal before either) and then waits up to 2 s for the queued saves.
fn wait_for_saves_on_panic(saver: &Saver) {
    let flush = saver.panic_flush();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        flush.wait(Duration::from_secs(2));
    }));
}

/// Print what went wrong with the session's saves, now that the terminal
/// is restored, and pick the exit code: a save that never reached the disk
/// makes it non-zero, so a script or a wrapper notices too.
fn report_saves(report: SaveReport) -> ExitCode {
    for warning in &report.warnings {
        eprintln!("{warning}");
    }
    for failure in &report.failures {
        eprintln!("{failure}");
    }
    if report.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Bind the taria layer (agent accessibility). Called before entering the
/// alternate screen, so a bind failure's warning lands in the primary
/// buffer.
///
/// A successful bind prints nothing: `taria-mcp --app keybr-tui` finds the
/// socket on its own, so the path is no use to the person typing.
///
/// `bind_or_disabled` cannot fail: a layer that could not bind is inert and
/// answers every method, so the loop in `main` needs no branch on whether
/// taria came up, and the app can never refuse to start because of it. The
/// layer itself never prints, so reporting is ours to place.
#[cfg(unix)]
fn bind_taria_layer() -> TariaLayer {
    let layer = TariaLayer::bind_or_disabled("keybr-tui");
    if let Some(err) = layer.bind_error() {
        eprintln!("keybr-tui: taria layer disabled ({err}); continuing without it");
    }
    layer
}

/// Apply every queued agent input, telling the layer which ones the app
/// deliberately ignored.
///
/// The layer acks `Delivered` as it hands an input over, which says only
/// that this loop dequeued it, so returning `Delivered` sends nothing more.
/// Returning `Ignored` sends the follow-up that tells an agent waiting on an
/// effect that none is coming: an act on the wrong screen, an unknown node
/// id, a key the grammar rejects, text sent while no lesson is running. The
/// layer sends it before the next frame's tree is published.
#[cfg(unix)]
fn drain_agent_input(app: &mut App, layer: &TariaLayer) {
    layer.drain(|input| match apply_agent_input(app, input) {
        Applied::Handled => InputStatus::Delivered,
        Applied::Ignored => InputStatus::Ignored,
    });
}

/// Report agent input that never reached the app (or whose answer never
/// reached the agent). Call after the terminal is restored.
#[cfg(unix)]
fn report_taria_counters(layer: &TariaLayer) {
    let stats = layer.stats();
    let dropped = stats.dropped_inputs;
    if dropped > 0 {
        eprintln!("keybr-tui: dropped {dropped} agent input(s): the app could not keep up");
    }
    let stale = stats.stale_inputs;
    if stale > 0 {
        eprintln!(
            "keybr-tui: discarded {stale} agent input(s): the bridge connection they arrived \
             on ended first"
        );
    }
    let unknown = stats.unknown_inputs;
    if unknown > 0 {
        eprintln!(
            "keybr-tui: could not read {unknown} agent input(s): the bridge speaks a newer \
             taria than this build; raise the taria dependency"
        );
    }
    let acks = stats.dropped_acks;
    if acks > 0 {
        eprintln!(
            "keybr-tui: lost the answer to {acks} agent input(s): the bridge read them slower \
             than the app answered, so those agent calls timed out instead"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(language: &str) -> Config {
        Config {
            language: language.to_string(),
            ..Config::default()
        }
    }

    #[test]
    fn language_flag_wins_over_config() {
        let tr = Language::Turkish;
        assert_eq!(resolve_language(Some(tr), &config_with("en")), tr);
        assert_eq!(resolve_language(None, &config_with("tr")), tr);
        // An unknown code in the file only warns and falls back.
        assert_eq!(
            resolve_language(None, &config_with("xx")),
            Language::English
        );
    }

    #[test]
    fn language_flag_lists_every_supported_code() {
        assert_eq!(parse_language("de"), Ok(Language::German));
        let err = parse_language("xx").unwrap_err();
        let codes = Language::supported_codes();
        assert!(err.contains(&codes), "{err}");
        assert!(language_help().contains(&codes));
    }

    #[test]
    fn layout_flag_needs_import_and_a_known_value() {
        let parse = |args: &[&str]| Cli::try_parse_from([&["keybr-tui"], args].concat());
        let cli = parse(&["--import", "data.json", "--layout", "en-colemak"]).unwrap();
        assert_eq!(cli.layout, Some(LayoutChoice::Family("colemak")));
        let cli = parse(&["--import", "data.json", "--layout", "all"]).unwrap();
        assert_eq!(cli.layout, Some(LayoutChoice::All));
        let cli = parse(&["--import", "data.json"]).unwrap();
        assert_eq!(cli.layout, None);
        assert!(parse(&["--layout", "colemak"]).is_err());
        let err = parse(&["--import", "data.json", "--layout", "colemack"])
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("'colemack'"), "{err}");
        assert!(err.contains("layout family"), "{err}");
    }

    #[test]
    fn language_is_saved_only_when_the_flag_changes_it() {
        let (en, tr) = (Language::English, Language::Turkish);
        assert_eq!(language_to_save(Some(tr), &config_with("en")), Some("tr"));
        assert_eq!(language_to_save(Some(tr), &config_with("tr")), None);
        assert_eq!(language_to_save(Some(en), &config_with("en")), None);
        // The flag replaces a code this build does not know.
        assert_eq!(language_to_save(Some(en), &config_with("xx")), Some("en"));
        assert_eq!(language_to_save(None, &config_with("tr")), None);
    }
}
