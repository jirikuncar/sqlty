use std::path::PathBuf;

use clap::{Args, ValueEnum};

#[derive(Args)]
pub struct Common {
    /// Files or directories (default: .); each file uses its nearest sqlty.toml,
    /// pyproject.toml or Cargo.toml. A project's config or schema file stands for the whole
    /// project
    pub paths: Vec<PathBuf>,
    /// SQL dialect: postgres, mysql, sqlite, or another sqlparser dialect such as duckdb
    ///
    /// Default: [tool.sqlty] dialect, else postgres
    #[arg(long, value_name = "DIALECT", value_parser = dialect)]
    pub dialect: Option<String>,
    /// Schema .sql file, directory or glob for every path; repeat for several
    ///
    /// Default: [tool.sqlty] schema per project
    #[arg(long)]
    pub schema: Vec<String>,
    /// Use this file for every path instead of the nearest config file. Env: SQLTY_CONFIG_FILE
    ///
    /// The file is [tool.sqlty] of a pyproject.toml, [package.metadata.sqlty] or
    /// [workspace.metadata.sqlty] of a Cargo.toml, or top-level keys of another file such
    /// as sqlty.toml; its relative paths are relative to the current directory
    #[arg(long, value_name = "PATH", conflicts_with = "isolated")]
    pub config_file: Option<PathBuf>,
    /// Ignore every configuration file; use the defaults and command-line flags
    #[arg(long)]
    pub isolated: bool,
    /// Override a configuration key with a TOML assignment; repeat for several
    ///
    /// For example `-c 'dialect = "mysql"'` or `-c 'rules.select-star = "ignore"'`. Paths
    /// are relative to the current directory
    #[arg(short = 'c', long = "config", value_name = "KEY=VALUE")]
    pub config: Vec<String>,
    /// Treat RULE as severity error; repeat for several, the last flag for a rule wins
    #[arg(long, value_name = "RULE")]
    pub error: Vec<String>,
    /// Treat RULE as severity warn; repeat for several, the last flag for a rule wins
    #[arg(long, value_name = "RULE")]
    pub warn: Vec<String>,
    /// Treat RULE as severity ignore; repeat for several, the last flag for a rule wins
    #[arg(long, value_name = "RULE")]
    pub ignore: Vec<String>,
    /// Skip this glob while walking directories, replacing the other excludes
    ///
    /// It replaces [tool.sqlty] exclude and the default excludes; repeat for several.
    /// Relative to the current directory
    #[arg(long, value_name = "GLOB")]
    pub exclude: Option<Vec<String>>,
    /// Skip this glob in addition to the other excludes
    ///
    /// Repeat for several. Relative to the current directory
    #[arg(long, value_name = "GLOB")]
    pub extend_exclude: Vec<String>,
    /// Apply the excludes to files and directories named on the command line too
    #[arg(long)]
    pub force_exclude: bool,
    /// Skip the files .gitignore ignores while walking directories
    ///
    /// Default: [tool.sqlty] respect-gitignore, else true
    #[arg(long, overrides_with = "no_respect_gitignore")]
    pub respect_gitignore: bool,
    /// Walk the files .gitignore ignores too
    #[arg(long, overrides_with = "respect_gitignore")]
    pub no_respect_gitignore: bool,
    /// Print each file that rewrite, strip or check --fix changes
    ///
    /// With check, also the types of each named query of a query file
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,
    /// Suppress non-error output
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Args)]
pub struct Change {
    /// Do not modify files; print what would change and exit 1 if any file would
    #[arg(long)]
    pub check: bool,
    /// Print a unified diff instead of modifying files; exit 1 if any file would change
    #[arg(long)]
    pub diff: bool,
}

#[derive(Args)]
pub struct CheckArgs {
    /// Apply the fixable rules (see `sqlty rule`), write the files, then report what remains
    #[arg(long)]
    pub fix: bool,
    /// Exit 0 even when an error-severity diagnostic is reported
    #[arg(long)]
    pub exit_zero: bool,
    /// Exit 0 when no diagnostic has severity error (the default)
    ///
    /// Cannot be combined with --error-on-warning
    #[arg(long)]
    pub exit_zero_on_warning: bool,
    /// Exit 1 when any diagnostic has severity warn
    ///
    /// Cannot be combined with --exit-zero or --exit-zero-on-warning
    #[arg(long)]
    pub error_on_warning: bool,
    /// After the summary, print how many queries were typed, partially typed, unparsed
    /// and skipped
    #[arg(long)]
    pub statistics: bool,
    /// Under a type diagnostic, print the inference rule behind each column's type
    ///
    /// The rule's id, reference and reasoning, for the type and the nullability
    #[arg(long)]
    pub explain: bool,
    /// How diagnostics are printed
    ///
    /// text: file:line: [rule] message (the default); json: an array of objects with file,
    /// line, rule, severity, message, the start and end of what it underlines, the fix
    /// edits and the related locations; github: GitHub Actions annotations; sarif: a SARIF 2.1.0 log, for GitHub code
    /// scanning. Summaries, --statistics and --explain are text only. Env: SQLTY_OUTPUT_FORMAT
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub output_format: OutputFormat,
    /// Print the files sqlty would check, and exit
    #[arg(long, conflicts_with = "show_settings")]
    pub show_files: bool,
    /// Print the settings of the first file sqlty would check, and exit
    #[arg(long)]
    pub show_settings: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    Github,
    Sarif,
}

pub fn dialect(name: &str) -> Result<String, String> {
    use sqlty_sql::Dialect;
    match name.parse::<Dialect>() {
        Ok(_) => Ok(name.to_lowercase()),
        Err(_) => Err(format!(
            "unknown dialect '{name}'{}; expected one of: {}",
            sqlty_python::config::suggest(name, &Dialect::NAMES),
            Dialect::NAMES.join(", ")
        )),
    }
}
