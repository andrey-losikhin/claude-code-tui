use ratatui::style::{Color, Modifier, Style};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    orange: bool,
    // Some(true) is Codex, Some(false) is Claude, None means no chat.
    agent: Option<bool>,
    truecolor: bool,
    colors_enabled: bool,
    bright_colors_enabled: bool,
    light_background: Option<bool>,
}

impl Theme {
    pub fn from_environment() -> Self {
        let term = std::env::var("TERM").unwrap_or_default().to_lowercase();
        let color_term = std::env::var("COLORTERM")
            .unwrap_or_default()
            .to_lowercase();
        let term_has_basic_color = ["xterm", "screen", "tmux", "rxvt", "ansi", "linux"]
            .iter()
            .any(|prefix| term.starts_with(prefix))
            || term.contains("color");
        let term_has_bright_color = term.contains("256color");
        let colorterm_has_color = matches!(color_term.as_str(), "truecolor" | "24bit");
        let colors_enabled = std::env::var_os("NO_COLOR").is_none()
            && term != "dumb"
            && (term_has_basic_color || !color_term.is_empty());
        let bright_colors_enabled =
            colors_enabled && (term_has_bright_color || colorterm_has_color);
        let light_background = std::env::var("COLORFGBG")
            .ok()
            .and_then(|value| value.rsplit(';').next()?.parse::<u8>().ok())
            .filter(|value| *value <= 15)
            .map(|value| value >= 7);

        Self {
            orange: false,
            agent: None,
            truecolor: colorterm_has_color,
            colors_enabled,
            bright_colors_enabled,
            light_background,
        }
    }

    pub fn with_orange(mut self, enabled: bool) -> Self {
        self.orange = enabled && self.colors_enabled;
        self
    }

    pub fn orange_enabled(self) -> bool {
        self.orange
    }

    pub fn for_chat(mut self, id: Option<&str>) -> Self {
        self.agent = id.map(crate::codex::is_codex);
        self
    }
    fn accent(self) -> Color {
        if self.agent == Some(true) {
            return match (self.truecolor, self.bright_colors_enabled) {
                (true, _) => Color::Rgb(115, 226, 184),
                (_, true) => Color::Indexed(79),
                _ => Color::Cyan,
            };
        }
        match (self.truecolor, self.bright_colors_enabled) {
            (true, _) => Color::Rgb(217, 119, 87),
            (_, true) => Color::Indexed(173),
            _ => Color::Yellow,
        }
    }

    /// Agent color regardless of the accent toggle.
    pub fn agent(mut self, codex: bool) -> Style {
        if !self.colors_enabled {
            return Style::default();
        }
        self.agent = Some(codex);
        Style::default().fg(self.accent())
    }

    pub fn near_limit(self, percent: u8, normal: Style) -> Style {
        if percent >= 90 && self.colors_enabled {
            self.stopped_icon().add_modifier(Modifier::BOLD)
        } else {
            normal
        }
    }

    pub fn usage_value(self) -> Style {
        if self.orange {
            Style::default().fg(self.accent())
        } else {
            Style::default()
        }
    }

    pub fn empty_bar(self) -> Style {
        if self.colors_enabled {
            Style::default().fg(Color::DarkGray)
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    }

    pub fn project_heading(self) -> Style {
        let color = match (self.colors_enabled, self.light_background) {
            _ if self.orange => Color::Gray,
            (true, Some(true)) => Color::Blue,
            (true, Some(false)) if self.bright_colors_enabled => Color::LightCyan,
            (true, Some(false)) | (true, None) => Color::Cyan,
            _ => Color::Reset,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }

    pub fn project_icon(self) -> Style {
        let color = match (self.colors_enabled, self.light_background) {
            _ if self.orange => Color::Gray,
            (true, Some(true)) => Color::Yellow,
            (true, Some(false)) if self.bright_colors_enabled => Color::LightYellow,
            (true, Some(false)) | (true, None) => Color::Yellow,
            _ => Color::Reset,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }

    pub fn session_icon(self, active: bool) -> Style {
        if self.orange {
            return self.project_heading();
        }
        let color = match (self.colors_enabled, self.light_background, active) {
            (true, Some(true), true) => Color::Blue,
            (true, Some(true), false) => Color::Green,
            (true, Some(false) | None, true) if self.bright_colors_enabled => Color::LightGreen,
            (true, Some(false) | None, true) => Color::Green,
            (true, Some(false) | None, false) if self.bright_colors_enabled => Color::LightCyan,
            (true, Some(false) | None, false) => Color::Cyan,
            _ => Color::Reset,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }

    pub fn history_icon(self) -> Style {
        let color = match (self.colors_enabled, self.light_background) {
            (true, Some(true)) => Color::DarkGray,
            (true, Some(false)) if self.bright_colors_enabled => Color::DarkGray,
            (true, Some(false) | None) if self.bright_colors_enabled => Color::Gray,
            (true, Some(false) | None) => Color::White,
            _ => Color::Reset,
        };
        Style::default().fg(color)
    }

    pub fn stopped_icon(self) -> Style {
        let color = if self.colors_enabled {
            Color::Red
        } else {
            Color::Reset
        };
        Style::default().fg(color)
    }

    pub fn active_chat(self) -> Style {
        self.project_heading()
    }

    pub fn panel_border(self) -> Style {
        let color = match (self.colors_enabled, self.light_background) {
            _ if self.orange => Color::DarkGray,
            (true, Some(true)) if self.bright_colors_enabled => Color::DarkGray,
            (true, Some(true)) => Color::Black,
            (true, Some(false)) if self.bright_colors_enabled => Color::DarkGray,
            (true, Some(false)) | (true, None) => Color::Cyan,
            _ => Color::Reset,
        };
        Style::default().fg(color)
    }

    pub fn focused_border(self, focused: bool) -> Style {
        if !focused {
            return self.panel_border();
        }
        // ANSI palette slots are resolved by the terminal's current theme.
        let color = match (self.colors_enabled, self.bright_colors_enabled) {
            _ if self.orange || (self.agent.is_some() && self.colors_enabled) => self.accent(),
            (true, true) => Color::LightMagenta,
            (true, false) => Color::Magenta,
            _ => Color::Reset,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }

    pub fn focused_title(self, focused: bool) -> Style {
        if focused {
            self.focused_border(true)
        } else {
            self.panel_title()
        }
    }

    pub fn panel_heading(self, focused: bool) -> Style {
        let style = self.focused_title(focused);
        if focused {
            style.add_modifier(Modifier::REVERSED)
        } else {
            style
        }
    }

    pub fn panel_title(self) -> Style {
        self.project_heading()
    }

    pub fn panel_selection(self, focused: bool) -> Style {
        if self.orange && !focused {
            return Style::default().fg(Color::Black).bg(Color::Gray);
        }
        self.selected_row()
    }

    pub fn selected_row(self) -> Style {
        if !self.colors_enabled {
            return Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED);
        }
        match self.light_background {
            _ if self.orange => Style::default().fg(Color::Black).bg(self.accent()),
            Some(true) => Style::default().fg(Color::White).bg(Color::Blue),
            Some(false) | None if self.bright_colors_enabled => {
                Style::default().fg(Color::Black).bg(Color::LightCyan)
            }
            Some(false) | None => Style::default().fg(Color::Black).bg(Color::Cyan),
        }
        .add_modifier(Modifier::BOLD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_panel_is_distinct_on_light_dark_and_unknown_backgrounds() {
        for light_background in [None, Some(true), Some(false)] {
            for bright_colors_enabled in [false, true] {
                let theme = Theme {
                    orange: false,
                    agent: None,
                    truecolor: false,
                    colors_enabled: true,
                    bright_colors_enabled,
                    light_background,
                };
                let orange = theme.with_orange(true);
                assert_eq!(orange.usage_value().fg, Some(orange.accent()));
                assert_ne!(orange.usage_value().fg, orange.empty_bar().fg);
                assert_eq!(theme.usage_value(), Style::default());
                assert_eq!(orange.selected_row().bg, orange.focused_border(true).fg);
                assert_eq!(orange.panel_border().fg, Some(Color::DarkGray));
                assert_eq!(orange.panel_title().fg, Some(Color::Gray));
                assert_eq!(orange.panel_selection(false).bg, Some(Color::Gray));
                assert_eq!(orange.panel_selection(true).bg, Some(orange.accent()));
                assert_eq!(orange.panel_heading(true).fg, Some(orange.accent()));
                assert_ne!(orange.empty_bar().fg, orange.project_heading().fg);
                assert_eq!(
                    orange.with_orange(false).selected_row(),
                    theme.selected_row()
                );
                assert_ne!(
                    theme.focused_border(true).fg,
                    theme.focused_border(false).fg
                );
                assert!(
                    theme
                        .panel_heading(true)
                        .add_modifier
                        .contains(Modifier::REVERSED)
                );
                assert_eq!(theme.panel_heading(false), theme.panel_title());
                assert!(theme.selected_row().add_modifier.contains(Modifier::BOLD));
                assert_ne!(theme.focused_title(true).fg, theme.focused_title(false).fg);
                assert!(theme.focused_title(false).bg.is_none());
            }
        }
        let monochrome = Theme {
            orange: false,
            agent: None,
            truecolor: false,
            colors_enabled: false,
            bright_colors_enabled: false,
            light_background: None,
        };
        assert!(
            monochrome
                .panel_heading(true)
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        assert_eq!(monochrome.focused_border(true).fg, Some(Color::Reset));
        assert!(
            monochrome
                .focused_title(true)
                .add_modifier
                .contains(Modifier::BOLD)
        );
    }

    #[test]
    fn agent_focus_color_ignores_accent_toggle() {
        let colored = Theme {
            orange: false,
            agent: None,
            truecolor: true,
            colors_enabled: true,
            bright_colors_enabled: true,
            light_background: Some(false),
        };
        let monochrome = Theme {
            colors_enabled: false,
            bright_colors_enabled: false,
            truecolor: false,
            ..colored
        };
        let chats = [
            ("pending-codex-1", Color::Rgb(115, 226, 184)),
            ("claude-chat", Color::Rgb(217, 119, 87)),
        ];
        for (codex, (_, color)) in [true, false].into_iter().zip(chats) {
            assert_eq!(colored.agent(codex).fg, Some(color));
            assert_eq!(monochrome.agent(codex), Style::default());
        }
        for accent_toggle in [false, true] {
            let chatless = colored.with_orange(accent_toggle).for_chat(None);
            for (id, color) in chats {
                let theme = chatless.for_chat(Some(id));
                assert_eq!(theme.focused_border(true).fg, Some(color));
                assert_eq!(theme.focused_title(true).fg, Some(color));
                assert_eq!(theme.focused_border(false).fg, Some(Color::DarkGray));
                assert_eq!(theme.panel_border(), chatless.panel_border());

                let plain = monochrome.with_orange(accent_toggle).for_chat(Some(id));
                assert_eq!(plain.focused_border(true).fg, Some(Color::Reset));
                assert_eq!(plain.focused_title(true).fg, Some(Color::Reset));
                assert_eq!(plain.selected_row(), monochrome.selected_row());
            }
        }
        for (id, _) in chats {
            assert_eq!(
                colored.for_chat(Some(id)).selected_row(),
                colored.selected_row()
            );
        }
        assert_eq!(colored.focused_border(true).fg, Some(Color::LightMagenta));
        assert_eq!(
            colored.with_orange(true).focused_border(true).fg,
            Some(Color::Rgb(217, 119, 87))
        );
    }
}
