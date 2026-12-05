use anstyle::{AnsiColor, Style};
use clap::ValueEnum;
use sqlty_rules::Severity;

use crate::args::OutputFormat;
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
    pub fn new(host: &dyn Host, choice: ColorChoice, format: OutputFormat) -> Self {
        let set = |name| host.env(name).is_some_and(|value| !value.is_empty());
        let terminal =
            || host.is_terminal() && anstyle_query::windows::enable_ansi_colors().unwrap_or(true);
        let on = match (format, choice) {
            (OutputFormat::Text, ColorChoice::Always) => true,
            (OutputFormat::Text, ColorChoice::Auto) if !set("NO_COLOR") => {
                set("FORCE_COLOR") || terminal()
            }
            _ => false,
        };
        Palette { on }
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
            Severity::Warn | Severity::Ignore => AnsiColor::Yellow,
        };
        self.paint(
            Style::new().fg_color(Some(color.into())).bold(),
            &format!("[{rule}]"),
        )
    }

    /// A summary line: red for an error, yellow for a warning, green when `None` was found.
    pub fn summary(self, text: &str, worst: Option<Severity>) -> String {
        let color = match worst {
            Some(Severity::Error) => AnsiColor::Red,
            Some(Severity::Warn | Severity::Ignore) => AnsiColor::Yellow,
            None => AnsiColor::Green,
        };
        self.paint(Style::new().fg_color(Some(color.into())).bold(), text)
    }
}
