use anstyle::{AnsiColor, Style};
use clap::ValueEnum;
use sqlty_rules::Severity;

use crate::host::Host;

/// When text output is colored.
#[derive(Clone, Copy, Default, ValueEnum)]
pub enum ColorChoice {
    /// On a terminal; never with `NO_COLOR`, always with `FORCE_COLOR`.
    #[default]
    Auto,
    Always,
    Never,
}

/// The styles of a text report: plain when color is off.
#[derive(Clone, Copy, Default)]
pub struct Palette {
    on: bool,
}

impl Palette {
    pub fn new(host: &dyn Host, choice: ColorChoice) -> Self {
        let set = |name| host.env(name).is_some_and(|value| !value.is_empty());
        let wanted = match choice {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto if set("NO_COLOR") => false,
            ColorChoice::Auto => set("FORCE_COLOR") || host.is_terminal(),
        };
        Palette {
            on: wanted && anstyle_query::windows::enable_ansi_colors().unwrap_or(true),
        }
    }

    fn paint(self, style: Style, text: &str) -> String {
        match self.on {
            true => format!("{style}{text}{style:#}"),
            false => text.to_string(),
        }
    }

    /// `PATH:LINE:` in bold.
    pub fn location(self, path: &std::path::Path, line: usize) -> String {
        self.paint(Style::new().bold(), &format!("{}:{line}:", path.display()))
    }

    /// `[RULE]`, red for an error and yellow for a warning.
    pub fn rule(self, rule: &str, severity: Severity) -> String {
        let color = match severity {
            Severity::Error => AnsiColor::Red,
            _ => AnsiColor::Yellow,
        };
        self.paint(
            Style::new().fg_color(Some(color.into())).bold(),
            &format!("[{rule}]"),
        )
    }

    /// A summary line: red when an error was found, yellow for warnings only, green otherwise.
    pub fn summary(self, text: &str, errors: bool, warnings: bool) -> String {
        let color = match (errors, warnings) {
            (true, _) => AnsiColor::Red,
            (false, true) => AnsiColor::Yellow,
            (false, false) => AnsiColor::Green,
        };
        self.paint(Style::new().fg_color(Some(color.into())).bold(), text)
    }
}
