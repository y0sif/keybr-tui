//! Named-ANSI color palettes shared by every view.
//!
//! `App` stores only the [`Theme`] selection. Keeping the actual colors here
//! lets the model and config stay independent of ratatui while giving every
//! widget one consistent palette. No RGB or indexed colors are used: terminal
//! emulators remain free to map the standard ANSI colors to their own shades.

use ratatui::style::Color;

use crate::app::Theme;

/// Colors for one theme. `heatmap` runs from unpracticed/struggling through
/// early, progressing and strong to learned, matching `key_bar`'s thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    pub background: Color,
    pub text: Color,
    pub dim: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub heatmap_locked: Color,
    pub heatmap: [Color; 5],
    pub heatmap_text: Color,
}

pub(crate) fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Default => Palette {
            background: Color::Reset,
            text: Color::White,
            dim: Color::DarkGray,
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            heatmap_locked: Color::DarkGray,
            heatmap: [
                Color::Red,
                Color::LightRed,
                Color::Yellow,
                Color::LightGreen,
                Color::Green,
            ],
            heatmap_text: Color::White,
        },
        Theme::Midnight => Palette {
            background: Color::Black,
            text: Color::LightCyan,
            dim: Color::LightBlue,
            success: Color::LightGreen,
            warning: Color::LightYellow,
            error: Color::LightRed,
            heatmap_locked: Color::DarkGray,
            heatmap: [
                Color::LightBlue,
                Color::LightMagenta,
                Color::LightCyan,
                Color::LightGreen,
                Color::LightYellow,
            ],
            heatmap_text: Color::Black,
        },
        Theme::Ocean => Palette {
            background: Color::Reset,
            text: Color::LightBlue,
            dim: Color::LightCyan,
            success: Color::LightGreen,
            warning: Color::LightYellow,
            error: Color::LightRed,
            heatmap_locked: Color::Gray,
            heatmap: [
                Color::LightRed,
                Color::LightMagenta,
                Color::LightBlue,
                Color::LightCyan,
                Color::LightGreen,
            ],
            heatmap_text: Color::Black,
        },
        Theme::Forest => Palette {
            background: Color::DarkGray,
            text: Color::LightGreen,
            dim: Color::Gray,
            success: Color::LightGreen,
            warning: Color::Yellow,
            error: Color::LightRed,
            heatmap_locked: Color::Black,
            heatmap: [
                Color::Red,
                Color::LightRed,
                Color::Yellow,
                Color::Green,
                Color::LightGreen,
            ],
            heatmap_text: Color::White,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_theme_has_its_own_palette_and_gradient() {
        for theme in [Theme::Default, Theme::Ocean] {
            assert_eq!(palette(theme).background, Color::Reset, "{theme:?}");
        }
        let palettes: Vec<Palette> = Theme::ALL.iter().copied().map(palette).collect();
        let gradients: HashSet<String> = palettes
            .iter()
            .map(|palette| format!("{:?}", palette.heatmap))
            .collect();
        assert_eq!(gradients.len(), Theme::ALL.len());
        for (index, palette) in palettes.iter().enumerate() {
            let steps: HashSet<String> = palette
                .heatmap
                .iter()
                .map(|color| format!("{color:?}"))
                .collect();
            assert_eq!(
                steps.len(),
                palette.heatmap.len(),
                "{:?} repeats a gradient step",
                Theme::ALL[index]
            );
            for other in &palettes[index + 1..] {
                assert_ne!(palette, other);
            }
        }
    }

    #[test]
    fn palettes_use_only_named_ansi_colors() {
        fn assert_named(color: Color) {
            assert!(
                matches!(
                    color,
                    Color::Reset
                        | Color::Black
                        | Color::Red
                        | Color::Green
                        | Color::Yellow
                        | Color::Blue
                        | Color::Magenta
                        | Color::Cyan
                        | Color::Gray
                        | Color::DarkGray
                        | Color::LightRed
                        | Color::LightGreen
                        | Color::LightYellow
                        | Color::LightBlue
                        | Color::LightMagenta
                        | Color::LightCyan
                        | Color::White
                ),
                "{color:?} is not a named ANSI color"
            );
        }

        for theme in Theme::ALL.iter().copied() {
            let palette = palette(theme);
            for color in [
                palette.background,
                palette.text,
                palette.dim,
                palette.success,
                palette.warning,
                palette.error,
                palette.heatmap_locked,
                palette.heatmap_text,
            ] {
                assert_named(color);
            }
            for color in palette.heatmap {
                assert_named(color);
            }
        }
    }
}
