use std::path::PathBuf;

use clap::builder::{PossibleValue, StringValueParser, TypedValueParser};
use clap::{Args, ValueEnum};
use sqlty_rules::Rule;

use crate::color::ColorChoice;

#[derive(Args)]
pub struct Common {
    /// Files or directories (default: .); each file uses its nearest sqlty.toml,
    /// pyproject.toml or Cargo.toml. A project's config or schema file stands for the whole
    /// project
    pub paths: Vec<PathBuf>,
    /// Check DIR when no path is named; the `sqlty` executable outside a Python environment
    /// looks for the project's .venv from DIR
    ///
    /// Paths on the command line, --config-file, -c and the excludes stay relative to the
    /// current directory, and so do the paths SQLTy prints
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// SQL dialect: postgres, mysql, sqlite, mariadb, cockroachdb, or another sqlparser dialect
    /// such as duckdb
    ///
    /// Default: [tool.sqlty] dialect, else postgres
    #[arg(long, value_name = "DIALECT", value_parser = DialectName, hide_possible_values = true)]
    pub dialect: Option<String>,
    /// Schema .sql file, directory or glob for every path; repeat for several
    ///
    /// Default: [tool.sqlty] schema per project
    #[arg(long)]
    pub schema: Vec<String>,
    /// Migration .sql file, directory or glob for every path, in the order they run; repeat
    /// for several. They give the types when no schema is set
    ///
    /// Default: [tool.sqlty] migrations per project
    #[arg(long)]
    pub migrations: Vec<String>,
    /// The Python environment imported helpers, row types and the Python version are read
    /// from: an interpreter (.venv/bin/python3), a virtual environment (.venv) or a
    /// sys.prefix directory (/usr)
    ///
    /// Default: [tool.sqlty] python, relative to its file, else VIRTUAL_ENV, a Conda
    /// environment, the nearest .venv, then python3 from PATH; the wheel uses the
    /// interpreter it runs in. Relative to the current directory
    #[arg(long, value_name = "PATH", visible_alias = "venv")]
    pub python: Option<PathBuf>,
    /// The Python version the sources are read as: which standard-library modules exist,
    /// and closed TypedDicts from 3.15
    ///
    /// Default: [tool.sqlty] python-version, else the lower bound of requires-python, else
    /// the Python environment's
    #[arg(long, value_name = "VERSION", value_parser = sqlty_python::config::PYTHON_VERSIONS)]
    pub python_version: Option<String>,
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
    #[arg(long, value_name = "RULE", value_parser = RuleName, hide_possible_values = true)]
    pub error: Vec<String>,
    /// Treat RULE as severity warn; repeat for several, the last flag for a rule wins
    #[arg(long, value_name = "RULE", value_parser = RuleName, hide_possible_values = true)]
    pub warn: Vec<String>,
    /// Treat RULE as severity ignore; repeat for several, the last flag for a rule wins
    #[arg(long, value_name = "RULE", value_parser = RuleName, hide_possible_values = true)]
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
    /// Add a sqlty: ignore[rule] comment for every diagnostic, then report what remains
    ///
    /// A comment goes on the line each diagnostic is reported on, merged into its
    /// sqlty: ignore[...] comment; a line inside a multi-line string or ended by a
    /// backslash takes none and stays reported
    #[arg(long, conflicts_with_all = ["fix", "show_files", "show_settings"])]
    pub add_ignore: bool,
    /// Report only the diagnostics this baseline file does not hold
    ///
    /// Relative to the current directory. Default: [tool.sqlty] baseline
    #[arg(long, value_name = "PATH")]
    pub baseline: Option<PathBuf>,
    /// Write every diagnostic to the baseline file, replacing it, then check against it
    #[arg(long, conflicts_with_all = ["fix", "add_ignore", "show_files", "show_settings"])]
    pub update_baseline: bool,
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
    /// After the summary, count every query: typed, partially typed, without rows,
    /// unparsed or skipped, and the variants of queries that have them
    #[arg(long)]
    pub statistics: bool,
    /// Under a type diagnostic, print the inference rule behind each column's type
    ///
    /// The rule's id, reference and reasoning, for the type and the nullability
    #[arg(long)]
    pub explain: bool,
    /// How diagnostics are printed
    ///
    /// concise: file:line: [rule] message (the default; text is an alias); full: concise,
    /// then the source lines with what it reports underlined, the related locations and the
    /// fix; json: an array of objects with file, line, rule, severity, message, the start and
    /// end of what it underlines, the fix edits and the related locations; github: GitHub
    /// Actions annotations; sarif: a SARIF 2.1.0 log, for GitHub code scanning; gitlab: a
    /// GitLab Code Quality report. Summaries, --statistics and --explain are concise and full
    /// only. Env: SQLTY_OUTPUT_FORMAT
    #[arg(long, value_enum, default_value_t = OutputFormat::Concise)]
    pub output_format: OutputFormat,
    /// Color concise and full output: auto (the default) colors a terminal, never with
    /// NO_COLOR and always with FORCE_COLOR; always; never. JSON, GitHub, SARIF and GitLab
    /// output is never colored
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,
    /// Print the files SQLTy would check, and exit
    #[arg(long, conflicts_with = "show_settings")]
    pub show_files: bool,
    /// Print the settings of the first file SQLTy would check, and exit
    #[arg(long)]
    pub show_settings: bool,
    /// Keep running: check again when a checked file, schema, query file or configuration
    /// changes
    ///
    /// Concise and full output clear the screen before each check; other formats print one
    /// document per check. Ctrl+C exits 130
    #[arg(
        long,
        short = 'W',
        conflicts_with_all = ["show_files", "show_settings", "add_ignore", "update_baseline"]
    )]
    pub watch: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    #[value(alias = "text")]
    Concise,
    Full,
    Json,
    Github,
    Sarif,
    Gitlab,
}

impl OutputFormat {
    /// Concise or full: the formats for a reader, with summaries and color.
    pub fn for_reader(self) -> bool {
        matches!(self, Self::Concise | Self::Full)
    }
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

/// A rule name: any text, with the rules offered to shell completion.
#[derive(Clone)]
pub struct RuleName;

impl TypedValueParser for RuleName {
    type Value = String;

    fn parse_ref(
        &self,
        command: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<String, clap::Error> {
        StringValueParser::new().parse_ref(command, arg, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(
            Rule::ALL
                .into_iter()
                .map(|rule| PossibleValue::new(rule.name())),
        ))
    }
}

/// A dialect name checked by [`dialect`], with the dialects offered to shell completion.
#[derive(Clone)]
pub struct DialectName;

impl TypedValueParser for DialectName {
    type Value = String;

    fn parse_ref(
        &self,
        command: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<String, clap::Error> {
        StringValueParser::new()
            .try_map(|name| dialect(&name))
            .parse_ref(command, arg, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(
            sqlty_sql::Dialect::NAMES
                .into_iter()
                .map(PossibleValue::new),
        ))
    }
}
