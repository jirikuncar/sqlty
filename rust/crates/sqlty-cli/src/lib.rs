//! The `sqlty` command line, written once against a [`Host`] so the native executable and
//! the Python package run the same commands.

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

mod args;
mod baseline;
mod breaking;
mod color;
mod complete;
mod full;
mod host;
pub mod native;
mod open;
mod output;
pub mod server;
mod stdin;
mod watch;

pub use host::{Changes, Host, EXIT_ERROR, EXIT_FOUND, EXIT_INTERRUPTED};
pub use watch::Changes as FileChanges;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::error::ErrorKind;
use clap::parser::ValueSource;
use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use sqlty_project::{FileSettings, Shared, Workspace};
use sqlty_python::checker::Diagnostic;
use sqlty_python::project::Read;
use sqlty_python::report;
use sqlty_python::rules::{Rule, Severity};

use crate::args::{Change, CheckArgs, Common, OutputFormat};
use crate::baseline::Baseline;
use crate::color::Palette;
use crate::host::{report_unreadable, warn_all, DOCS_URL};
use crate::open::{open_workspace, pure, Opening};
use crate::output::{
    github_annotation, gitlab_report, json_diagnostic, pretty, sarif_log, statistics, unified_diff,
    JsonDiagnostic, Lines,
};

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

#[derive(Parser)]
#[command(
    name = "sqlty",
    about = "Type-safe SQL queries for Python.",
    disable_version_flag = true
)]
struct Cli {
    /// Print version and exit
    #[arg(long)]
    version: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Rewrite "--sql\n..." strings into SQL[T]("--sql\n...") calls
    Rewrite {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        change: Change,
        /// Row-returning queries of unknown row type: leave unwrapped (skip, default) or wrap
        /// as `SQL[UNTYPED](...)` (sentinel). Config: untyped in [tool.sqlty]
        #[arg(long, value_parser = ["skip", "sentinel"])]
        untyped: Option<String>,
        /// With the path `-`, the file standard input stands for: its project's configuration
        /// and schema apply (default: stdin.py in the current directory)
        #[arg(long, value_name = "PATH")]
        stdin_filename: Option<PathBuf>,
        #[arg(long, hide = true)]
        keep_lines: bool,
    },
    /// Strip SQL[T]("--sql\n...") wrappers back to plain strings
    Strip {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        change: Change,
    },
    /// Lay out query strings with sqruff: one plain triple-quoted literal per query
    Format {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        change: Change,
    },
    /// Lint: validate SQL type annotations and detect issues
    Check {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// List the table, column and function names and the keywords that complete at FILE:LINE:COL in a query string
    /// (sqlty complete app.py:12:30), for scripts and agents
    Complete {
        /// The cursor: a Python file, a 1-based line and a 1-based column in characters
        #[arg(value_name = "FILE:LINE:COL", value_parser = complete::location)]
        location: complete::Location,
        #[command(flatten)]
        common: Common,
        /// Print a JSON object with the start and end the completion replaces, whether the
        /// list is incomplete, and the items with their label, kind, detail, SQL type and
        /// nullability, instead of one item per line
        #[arg(long)]
        json: bool,
    },
    /// Check the queries and schema of two revisions across, as during a rolling deploy:
    /// sqlty breaking --against origin/main
    Breaking(breaking::Args),
    /// Explain a lint rule (sqlty rule stale-type), or list all rules
    Rule {
        /// Rule name, for example select-star
        #[arg(value_parser = args::RuleName, hide_possible_values = true)]
        name: Option<String>,
    },
    /// Print an Agent Skill for coding agents, or install them all
    Skill {
        /// Skill to print (default: `sqlty`)
        #[arg(default_value = "sqlty")]
        name: String,
        /// Write every skill to DIR/NAME/ instead of printing one
        #[arg(long, value_name = "DIR", conflicts_with = "list")]
        install: Option<PathBuf>,
        /// List the skills and what each is for
        #[arg(long)]
        list: bool,
    },
    /// Run the language server on stdin and stdout, for editors (diagnostics and fixes as
    /// you type)
    Server {
        /// The Python environment the sources are read with: an interpreter, a virtual
        /// environment or a sys.prefix directory, relative to the current directory
        #[arg(long, value_name = "PATH", visible_alias = "venv")]
        python: Option<PathBuf>,
    },
    /// Print a completion script for SHELL: source it in the shell's startup file
    #[command(hide = true)]
    GenerateShellCompletion { shell: CompletionShell },
    /// Print version and exit
    Version {
        /// text: `sqlty VERSION`; json: the version, the commit it is built from and the target
        #[arg(long, value_enum, default_value_t = VersionFormat::Text)]
        output_format: VersionFormat,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CompletionShell {
    Bash,
    Elvish,
    Fish,
    Nushell,
    #[value(name = "powershell")]
    PowerShell,
    Zsh,
}

#[derive(Clone, Copy, ValueEnum)]
enum VersionFormat {
    Text,
    Json,
}

fn show_settings(
    path: &Path,
    settings: &FileSettings,
    (python, chosen_by): (PathBuf, &str),
) -> String {
    let quote = |text: &str| toml::Value::String(text.to_string()).to_string();
    let list = |items: Vec<String>| format!("[{}]", items.join(", "));
    let table = |pairs: Vec<(&String, &String)>| {
        let pairs: Vec<String> = pairs
            .into_iter()
            .map(|(key, value)| format!("{} = {}", quote(key), quote(value)))
            .collect();
        match pairs.is_empty() {
            true => "{}".to_string(),
            false => format!("{{ {} }}", pairs.join(", ")),
        }
    };
    let mut rules: Vec<_> = settings.rules.iter().collect();
    rules.sort();
    let types = settings
        .types
        .iter()
        .map(|(key, value)| (key, value))
        .collect();
    let mut coerce: Vec<String> = settings.coerce.iter().map(|name| quote(name)).collect();
    coerce.sort();
    let functions = settings
        .functions
        .iter()
        .map(|function| quote(&function.import_path))
        .collect();
    let mut lines = vec![format!("# {}", path.display())];
    if let Some(base) = &settings.base {
        lines.push(format!("base = {}", quote(&base.display().to_string())));
    }
    lines.push(format!("dialect = {}", quote(settings.dialect)));
    let python = quote(&python.display().to_string());
    lines.push(format!("python = {python}  # {chosen_by}"));
    let (major, minor) = settings.version;
    lines.push(format!(
        "python-version = {}  # {}",
        quote(&format!("{major}.{minor}")),
        settings.version_from
    ));
    lines.push(format!("schema = {}", settings.schema.is_some()));
    if let Some(style) = &settings.import_style {
        lines.push(format!("import-style = {}", quote(style)));
    }
    let untyped = if settings.untyped { "sentinel" } else { "skip" };
    lines.push(format!("untyped = {}", quote(untyped)));
    lines.push(format!("param-types = {}", settings.param_types));
    lines.push(format!("row-style = {}", quote(settings.row_style.name())));
    lines.push(format!("closed-params = {}", settings.closed_params));
    lines.push(format!("rules = {}", table(rules)));
    lines.push(format!("types = {}", table(types)));
    lines.push(format!("coerce-row-types = {}", list(coerce)));
    lines.push(format!("functions = {}", list(functions)));
    let queries = settings.queries.iter().map(|glob| quote(glob)).collect();
    lines.push(format!("queries = {}", list(queries)));
    let sqruff = sqlty_format::configuration(settings.dialect, settings.base.as_deref());
    let files = sqruff.files.iter().map(|file| quote(file)).collect();
    lines.push(format!(
        "sqruff = {{ files = {}, rules = {}, exclude_rules = {} }}",
        list(files),
        quote(&sqruff.rules),
        quote(&sqruff.exclude_rules)
    ));
    format!("{}\n", lines.join("\n"))
}

/// One command of [`reference`]: its name (`sqlty` for the root), usage and options.
pub struct Reference {
    /// `sqlty`, or the name of a command.
    pub name: String,
    /// The usage line, without `Usage: `.
    pub usage: String,
    /// `(invocation, help)` of each option and positional argument.
    pub options: Vec<(String, String)>,
}

/// The root and each command of `sqlty`, for `docs/reference/cli.md`.
pub fn reference() -> Vec<Reference> {
    let mut root = Cli::command().term_width(80);
    root.build();
    let mut commands = vec![&root];
    commands.extend(
        root.get_subcommands()
            .filter(|command| command.get_name() != "help" && !command.is_hide_set()),
    );
    commands
        .into_iter()
        .map(|command| Reference {
            name: command.get_name().to_string(),
            usage: command
                .clone()
                .render_usage()
                .to_string()
                .trim_start_matches("Usage: ")
                .to_string(),
            options: command
                .get_arguments()
                .filter(|arg| !arg.is_hide_set())
                .map(|arg| {
                    let help = arg.get_long_help().or(arg.get_help());
                    (
                        invocation(arg),
                        help.map(ToString::to_string).unwrap_or_default(),
                    )
                })
                .collect(),
        })
        .collect()
}

fn invocation(arg: &clap::Arg) -> String {
    let shown = !arg.is_hide_possible_values_set();
    let possible: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|_| shown)
        .map(|value| value.get_name().to_string())
        .collect();
    let value = match (possible.is_empty(), arg.get_value_names()) {
        (false, _) => format!("{{{}}}", possible.join(",")),
        (true, Some(names)) => names
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" "),
        (true, None) if arg.is_positional() => arg.get_id().to_string(),
        (true, None) => arg.get_id().as_str().to_uppercase(),
    };
    if arg.is_positional() {
        let many = matches!(arg.get_action(), clap::ArgAction::Append);
        return if many { format!("{value} ...") } else { value };
    }
    let mut names: Vec<String> = arg
        .get_short()
        .map(|short| format!("-{short}"))
        .into_iter()
        .collect();
    names.extend(arg.get_long().map(|long| format!("--{long}")));
    let names = names.join(", ");
    match arg.get_action().takes_values() {
        true => format!("{names} {value}"),
        false => names,
    }
}

/// Run `sqlty ARGS...` on `host`; the exit code. A panic is reported with a bug report link.
pub fn run(args: impl IntoIterator<Item = OsString>, host: &mut dyn Host) -> i32 {
    let args: Vec<OsString> = args.into_iter().collect();
    catch_unwind(AssertUnwindSafe(|| dispatch(&args, &mut *host))).unwrap_or_else(|payload| {
        let cause = report::cause(&*payload);
        host.err(&format!(
            "sqlty: crashed: {cause}\nThis is a bug in sqlty, please report it at {}\n",
            report::issue_url(cause)
        ));
        EXIT_ERROR
    })
}

fn dispatch(args: &[OsString], host: &mut dyn Host) -> i32 {
    let matches = match Cli::command().try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(error) => {
            let text = error.render().to_string();
            match error.use_stderr() {
                true => host.err(&text),
                false => host.out(&text),
            }
            return error.exit_code();
        }
    };
    #[expect(clippy::expect_used, reason = "the matches are of the same command")]
    let mut cli = Cli::from_arg_matches(&matches).expect("parsed by its own command");
    let output_format = match (&mut cli.command, matches.subcommand()) {
        (Some(Command::Check { check, .. }), Some((_, matches))) => {
            Some((&mut check.output_format, matches))
        }
        (Some(Command::Breaking(args)), Some((_, matches))) => {
            Some((&mut args.output_format, matches))
        }
        _ => None,
    };
    if let Some((format, matches)) = output_format {
        if let Err(error) = output_format_from_env(host, format, matches) {
            host.err(&error.render().to_string());
            return error.exit_code();
        }
    }
    let severities = matches
        .subcommand()
        .map(|(_, matches)| severities(matches))
        .unwrap_or_default();
    let result = match cli.command {
        _ if cli.version => version(host, VersionFormat::Text),
        None => {
            host.out(&format!("{}\n", Cli::command().render_help()));
            Ok(0)
        }
        Some(Command::GenerateShellCompletion { shell }) => Ok(completion(host, shell)),
        Some(Command::Version { output_format }) => version(host, output_format),
        Some(Command::Rule { name }) => Ok(rule(host, name.as_deref())),
        Some(Command::Skill {
            name,
            install,
            list,
        }) => skill(host, &name, install.as_deref(), list),
        Some(Command::Rewrite {
            common,
            untyped,
            stdin_filename,
            keep_lines,
            ..
        }) if stdin::named(&common) => stdin::rewrite(
            host,
            common,
            Opening {
                severities,
                untyped,
                parse: false,
                files: None,
            },
            stdin_filename.as_deref(),
            keep_lines,
        ),
        Some(Command::Rewrite {
            common,
            change,
            untyped,
            ..
        }) => transform(
            host,
            &common,
            &change,
            severities,
            untyped,
            Transform::Rewrite,
        ),
        Some(Command::Strip { common, change }) => {
            transform(host, &common, &change, severities, None, Transform::Strip)
        }
        Some(Command::Format { common, change }) => {
            transform(host, &common, &change, severities, None, Transform::Format)
        }
        Some(Command::Check { common, check }) => self::check(host, &common, &check, severities),
        Some(Command::Complete {
            location,
            common,
            json,
        }) => complete::run(host, &location, common, severities, json),
        Some(Command::Breaking(args)) => breaking::run(host, &args),
        Some(Command::Server { python }) => python
            .map_or(Ok(()), |python| host.use_environment(&python, "--python"))
            .and_then(|()| server::serve(host.python(), host.extra_roots()))
            .map(|()| 0),
    };
    result.unwrap_or_else(|error| {
        host.err(&format!("sqlty: error: {error}\n"));
        EXIT_ERROR
    })
}

fn output_format_from_env(
    host: &dyn Host,
    format: &mut OutputFormat,
    matches: &ArgMatches,
) -> Result<(), clap::Error> {
    let Some(value) = host
        .env("SQLTY_OUTPUT_FORMAT")
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    if matches.value_source("output_format") != Some(ValueSource::DefaultValue) {
        return Ok(());
    }
    *format = OutputFormat::from_str(&value, false).map_err(|_| {
        clap::Error::raw(
            ErrorKind::InvalidValue,
            format!(
                "invalid value '{value}' for SQLTY_OUTPUT_FORMAT; expected one of: concise, full, json, github, sarif, gitlab\n"
            ),
        )
    })?;
    Ok(())
}

fn severities(matches: &ArgMatches) -> Vec<(String, String)> {
    let mut found: Vec<(usize, String, String)> = Vec::new();
    for severity in ["error", "warn", "ignore"] {
        let Ok(Some(rules)) = matches.try_get_many::<String>(severity) else {
            continue;
        };
        let indices = matches.indices_of(severity).into_iter().flatten();
        for (rule, at) in rules.zip(indices) {
            found.push((at, rule.clone(), severity.to_string()));
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|(_, rule, severity)| (rule, severity))
        .collect()
}

fn completion(host: &mut dyn Host, shell: CompletionShell) -> i32 {
    use clap_complete::{Generator, Shell};
    let generator: &dyn Generator = match shell {
        CompletionShell::Bash => &Shell::Bash,
        CompletionShell::Elvish => &Shell::Elvish,
        CompletionShell::Fish => &Shell::Fish,
        CompletionShell::Nushell => &clap_complete_nushell::Nushell,
        CompletionShell::PowerShell => &Shell::PowerShell,
        CompletionShell::Zsh => &Shell::Zsh,
    };
    let mut command = Cli::command().bin_name("sqlty");
    command.build();
    let mut script = Vec::new();
    generator.generate(&command, &mut script);
    host.out(&String::from_utf8_lossy(&script));
    0
}

fn version(host: &mut dyn Host, format: VersionFormat) -> Result<i32, String> {
    let version = host.version();
    match format {
        VersionFormat::Text => host.out(&format!("sqlty {version}\n")),
        VersionFormat::Json => host.out(&pretty(&serde_json::json!({
            "version": version,
            "commit_info": {
                "commit_hash": option_env!("SQLTY_COMMIT_HASH"),
                "commit_date": option_env!("SQLTY_COMMIT_DATE"),
            },
            "target": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "distribution": host.distribution(),
            },
        }))),
    }
    Ok(0)
}

fn rule(host: &mut dyn Host, name: Option<&str>) -> i32 {
    let Some(name) = name else {
        let width = Rule::ALL
            .iter()
            .map(|rule| rule.name().len())
            .max()
            .unwrap_or(0);
        for rule in Rule::ALL {
            let severity = rule.default_severity().as_str();
            host.out(&format!(
                "{:<width$}  {severity:<5}  {}\n",
                rule.name(),
                rule.summary()
            ));
        }
        return 0;
    };
    let page = sqlty_rules::PAGES
        .iter()
        .find(|(path, _)| *path == format!("{name}.md"));
    match page.filter(|_| Rule::parse(name).is_some()) {
        Some((_, text)) => {
            host.out(&rule_doc(text));
            0
        }
        None => {
            host.error(&format!(
                "Unknown rule {}; run `sqlty rule` for the list",
                sqlty_project::repr(name)
            ));
            EXIT_ERROR
        }
    }
}

fn rule_doc(text: &str) -> String {
    let link =
        sqlty_sql::regex(r"\]\((?P<up>(?:\.\./)*)(?P<page>[^)\s:]+)\.md(?P<anchor>#[^)\s]*)?\)");
    link.replace_all(text, |found: &regex::Captures<'_>| {
        let mut dir = vec!["reference", "rules"];
        dir.truncate(dir.len().saturating_sub(found["up"].len() / 3));
        dir.push(&found["page"]);
        let anchor = found.name("anchor").map_or("", |anchor| anchor.as_str());
        format!("]({DOCS_URL}{}/{anchor})", dir.join("/"))
    })
    .into_owned()
}

fn skill(
    host: &mut dyn Host,
    name: &str,
    install: Option<&Path>,
    list: bool,
) -> Result<i32, String> {
    if let Some(install) = install {
        for (path, text) in SKILLS {
            let target = install.join(path);
            host.write(&target, text.as_bytes())?;
            host.out(&format!("Wrote {}\n", pure(&target).display()));
        }
        return Ok(0);
    }
    let names: Vec<(&str, &str)> = SKILLS
        .iter()
        .filter_map(|(path, text)| Some((path.strip_suffix("/SKILL.md")?, *text)))
        .collect();
    if list {
        let width = names.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
        let description = sqlty_sql::regex(r"(?m)^description: (.*)$");
        for (skill, text) in &names {
            let summary = description.captures(text).map_or(String::new(), |found| {
                found[1]
                    .split(". ")
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('.')
                    .to_string()
            });
            host.out(&format!("{skill:<width$}  {summary}\n"));
        }
        return Ok(0);
    }
    match names.iter().find(|(skill, _)| *skill == name) {
        Some((_, text)) => {
            host.out(text);
            Ok(0)
        }
        None => {
            host.error(&format!(
                "Unknown skill {}; run `sqlty skill --list` for the list",
                sqlty_project::repr(name)
            ));
            Ok(EXIT_ERROR)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transform {
    Rewrite,
    Strip,
    Format,
}

impl Transform {
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Rewrite => ("rewrite", "Rewrote", "rewritten"),
            Self::Strip => ("strip", "Stripped", "stripped"),
            Self::Format => ("format", "Formatted", "formatted"),
        }
    }
}

fn transform(
    host: &mut dyn Host,
    common: &Common,
    change: &Change,
    severities: Vec<(String, String)>,
    untyped: Option<String>,
    kind: Transform,
) -> Result<i32, String> {
    let (verb, done, participle) = kind.words();
    let mut workspace = open_workspace(
        host,
        common,
        Opening {
            severities,
            untyped,
            parse: false,
            files: None,
        },
    )?;
    report_unreadable(host, &workspace);
    let files = workspace.files().to_vec();
    if files.is_empty() && workspace.unreadable().is_empty() {
        if !common.quiet {
            host.warn("No Python files found");
        }
        return Ok(0);
    }
    let mut settings: Vec<Arc<FileSettings>> = Vec::with_capacity(files.len());
    for path in &files {
        settings.push(workspace.settings(path)?);
    }
    let work: Vec<(&str, &FileSettings)> = files
        .iter()
        .zip(&settings)
        .map(|(path, settings)| (workspace.text(path).unwrap_or(""), &**settings))
        .collect();
    let quiet = common.quiet;
    let results = sqlty_project::par_map(&work, |(text, settings)| -> (String, Vec<Diagnostic>) {
        match kind {
            Transform::Rewrite => {
                let warnings = match quiet {
                    true => Vec::new(),
                    false => sqlty_project::skipped_strings(text, settings),
                };
                (sqlty_project::rewritten(text, settings), warnings)
            }
            Transform::Strip => (sqlty_project::stripped(text, settings), Vec::new()),
            Transform::Format => (sqlty_project::formatted(text, settings), Vec::new()),
        }
    });
    let mut changed = 0;
    for ((path, (original, settings)), result) in files.iter().zip(&work).zip(results) {
        let (result, warnings) = result;
        report_skipped(host, path, &warnings);
        if result == *original {
            continue;
        }
        changed += 1;
        if change.check {
            if !common.quiet {
                host.out(&format!("Would {verb} {}\n", path.display()));
            }
        } else if change.diff {
            let path = path.display().to_string();
            host.out(&unified_diff(&path, original, &result));
        } else {
            write_source(host, path, &result)?;
            if kind == Transform::Rewrite {
                format_command(host, path, &settings.format_command);
            }
            if common.verbose > 0 {
                host.out(&format!("{done} {}\n", path.display()));
            }
        }
    }
    warn_all(host, &workspace);
    let unreadable = !workspace.unreadable().is_empty();
    if change.check || change.diff {
        if changed > 0 {
            if change.check && !common.quiet {
                host.out(&format!("{changed} file(s) would be {participle}\n"));
            }
            return Ok(EXIT_FOUND);
        } else if change.check && !common.quiet && !unreadable {
            host.out("All files up to date\n");
        }
    }
    Ok(if unreadable { EXIT_ERROR } else { 0 })
}

pub(crate) fn report_skipped(host: &mut dyn Host, path: &Path, skipped: &[Diagnostic]) {
    for diag in skipped {
        let (rule, message) = (diag.rule.name(), &diag.message);
        host.err(&format!(
            "{}:{}: [{rule}] {message}\n",
            path.display(),
            diag.line
        ));
    }
}

fn write_source(host: &mut dyn Host, path: &Path, text: &str) -> Result<(), String> {
    let absolute = host.cwd().join(path);
    let raw = match host.files().read(&absolute) {
        Read::Text(raw) => raw,
        Read::Missing | Read::Unread => Vec::new(),
    };
    host.write(&absolute, encoded(&raw, text).as_bytes())
}

pub(crate) fn encoded(raw: &[u8], text: &str) -> String {
    let bom = raw.starts_with(b"\xef\xbb\xbf");
    let first = raw.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    let crlf = raw.contains(&b'\n') && first.ends_with(b"\r");
    let mut data = String::with_capacity(text.len() + 3);
    if bom {
        data.push('\u{feff}');
    }
    match crlf {
        true => data.push_str(&text.replace('\n', "\r\n")),
        false => data.push_str(text),
    }
    data
}

fn format_command(host: &mut dyn Host, path: &Path, command: &[String]) -> bool {
    let Some(program) = command.first() else {
        return false;
    };
    let mut full = command.to_vec();
    full.push(path.display().to_string());
    match host.run(&full) {
        Ok((true, _)) => true,
        Ok((false, stderr)) => {
            let why = stderr.trim();
            host.warn(&format!(
                "format-command {program} failed on {}: {why}",
                path.display()
            ));
            false
        }
        Err(error) => {
            host.warn(&format!(
                "format-command {program} failed on {}: {error}",
                path.display()
            ));
            false
        }
    }
}

type Report = (PathBuf, Diagnostic, Arc<str>);

fn push_reports(reports: &mut Vec<Report>, path: &Path, found: Vec<Diagnostic>, text: &Arc<str>) {
    reports.extend(
        found
            .into_iter()
            .map(|diag| (path.to_path_buf(), diag, Arc::clone(text))),
    );
}

fn add_ignores(
    host: &mut dyn Host,
    common: &Common,
    args: &CheckArgs,
    severities: Vec<(String, String)>,
) -> Result<(), String> {
    let mut workspace = open_workspace(host, common, Opening::parsed(severities))?;
    let files = workspace.files().to_vec();
    let query_files = workspace.query_files()?;
    let mut reports = module_reports(&mut workspace, &files)?;
    query_file_reports(host, &mut workspace, &query_files, &mut reports, false)?;
    for (path, found, text) in workspace.schema_diagnostics()? {
        push_reports(&mut reports, &path, found, &text);
    }
    let mut by_file: BTreeMap<&Path, (&str, BTreeMap<usize, BTreeSet<&str>>)> = BTreeMap::new();
    for (path, diag, text) in &reports {
        if matches!(diag.rule, Rule::InternalError | Rule::UnusedIgnore) {
            continue;
        }
        let (_, lines) = by_file.entry(path).or_insert((text, BTreeMap::new()));
        lines.entry(diag.line).or_default().insert(diag.rule.name());
    }
    let (mut added, mut changed) = (0, 0);
    for (path, (text, lines)) in by_file {
        let sql = path.extension().is_some_and(|extension| extension == "sql");
        let text = text.replace("\r\n", "\n");
        let (written, skipped) = sqlty_python::suppress::add_ignores(&text, &lines, sql);
        for line in &skipped {
            host.warn(&format!(
                "{}:{line}: no ignore comment fits here (the line ends inside a string or \
                 continues); not suppressed",
                path.display()
            ));
        }
        if written != text {
            write_source(host, path, &written)?;
            added += lines.len() - skipped.len();
            changed += 1;
        }
    }
    let summary = format!("Added {added} ignore comment(s) in {changed} file(s)\n");
    match (common.quiet, args.output_format.for_reader()) {
        (true, _) => {}
        (false, true) => host.out(&summary),
        (false, false) => host.err(&summary),
    }
    Ok(())
}

fn baseline(workspace: &Workspace, args: &CheckArgs) -> Result<Option<Baseline>, String> {
    let path = match &args.baseline {
        Some(path) => Some(path.clone()),
        None => workspace.configured_path("baseline")?,
    };
    match (path, args.update_baseline) {
        (Some(path), update) => Ok(Some(Baseline { path, update })),
        (None, true) => Err(
            "--update-baseline needs a baseline file: pass --baseline PATH or \
                             set baseline in [tool.sqlty]"
                .to_string(),
        ),
        (None, false) => Ok(None),
    }
}

fn reject_conflicting_exit_flags(args: &CheckArgs) -> Result<(), String> {
    if args.error_on_warning && (args.exit_zero || args.exit_zero_on_warning) {
        let other = if args.exit_zero {
            "--exit-zero"
        } else {
            "--exit-zero-on-warning"
        };
        return Err(format!("--error-on-warning cannot be used with {other}"));
    }
    Ok(())
}

fn show_files_or_settings(
    host: &mut dyn Host,
    workspace: &mut Workspace,
    files: &[PathBuf],
    query_files: &[PathBuf],
    args: &CheckArgs,
) -> Result<(), String> {
    let mut shown: Vec<&PathBuf> = files.iter().chain(query_files).collect();
    shown.sort();
    if args.show_files {
        for path in shown {
            host.out(&format!("{}\n", path.display()));
        }
    } else if let Some(path) = shown.first() {
        let settings = workspace.settings(path)?;
        host.out(&show_settings(path, &settings, host.environment()));
        warn_all(host, workspace);
    }
    Ok(())
}

fn fix_files(
    host: &mut dyn Host,
    workspace: &mut Workspace,
    files: &[PathBuf],
    announce: Option<fn(&mut dyn Host, &str)>,
) -> Result<usize, String> {
    let mut fixed_files = 0;
    for (path, fixed) in files.iter().zip(workspace.fix_all()?) {
        if workspace.text(path) == Some(fixed.as_str()) {
            continue;
        }
        write_source(host, path, &fixed)?;
        let settings = workspace.settings(path)?;
        let mut fixed = fixed;
        if format_command(host, path, &settings.format_command) {
            let absolute = host.cwd().join(path);
            let text = Shared(host.files()).text(&absolute);
            fixed = text.map_or(fixed, |text| text.replace("\r\n", "\n"));
        }
        workspace.update(path, &fixed);
        fixed_files += 1;
        if let Some(announce) = announce {
            announce(host, &format!("Fixed {}\n", path.display()));
        }
    }
    Ok(fixed_files)
}

fn module_reports(workspace: &mut Workspace, files: &[PathBuf]) -> Result<Vec<Report>, String> {
    let mut reports = Vec::new();
    for (path, found) in files.iter().zip(workspace.check_all()?) {
        let text: Arc<str> = Arc::from(workspace.text(path).unwrap_or(""));
        push_reports(&mut reports, path, found, &text);
    }
    Ok(reports)
}

fn query_file_reports(
    host: &mut dyn Host,
    workspace: &mut Workspace,
    query_files: &[PathBuf],
    reports: &mut Vec<Report>,
    show_types: bool,
) -> Result<(Vec<String>, bool), String> {
    let mut types = Vec::new();
    let mut unreadable = false;
    for path in query_files {
        let text = match Shared(host.files()).text(&host.cwd().join(path)) {
            Some(text) => text.replace("\r\n", "\n"),
            None => {
                host.error(&format!("{}: not UTF-8; skipped", path.display()));
                unreadable = true;
                continue;
            }
        };
        let found = workspace.check_queries(path, &text)?;
        if show_types {
            let shown = path.display();
            let found = workspace.query_types(path, &text)?;
            types.extend(found.into_iter().map(|line| format!("{shown}: {line}")));
        }
        let text: Arc<str> = Arc::from(text);
        push_reports(reports, path, found, &text);
    }
    Ok((types, unreadable))
}

fn print_reports(
    host: &mut dyn Host,
    workspace: &mut Workspace,
    args: &CheckArgs,
    (quiet, palette): (bool, Palette),
    (reports, baselined): (&[Report], Option<&[bool]>),
) -> Result<(usize, usize, Vec<JsonDiagnostic>), String> {
    let (mut errors, mut warnings) = (0, 0);
    let mut shown = Vec::new();
    let mut lines = std::collections::HashMap::new();
    for (at, (path, diag, text)) in reports.iter().enumerate() {
        let known = baselined.map(|baselined| baselined[at]);
        let keep = matches!(args.output_format, OutputFormat::Json | OutputFormat::Sarif);
        if known == Some(true) && !keep {
            continue;
        }
        if known != Some(true) {
            errors += usize::from(diag.severity == Severity::Error);
            warnings += usize::from(diag.severity == Severity::Warn);
        }
        match args.output_format {
            OutputFormat::Json | OutputFormat::Sarif | OutputFormat::Gitlab => {
                let lines = lines
                    .entry(text.as_ptr())
                    .or_insert_with(|| Lines::new(text));
                let mut row = json_diagnostic(path, diag, lines);
                row.baselined = known;
                shown.push(row);
            }
            OutputFormat::Github => host.out(&format!("{}\n", github_annotation(path, diag))),
            format if format.for_reader() && !quiet => {
                let (rule, message) = (diag.rule.name(), &diag.message);
                let header = format!(
                    "{} {} {message}",
                    palette.location(path, diag.line),
                    palette.rule(rule, diag.severity)
                );
                if format == OutputFormat::Full {
                    let lines = lines
                        .entry(text.as_ptr())
                        .or_insert_with(|| Lines::new(text));
                    host.out(&full::full(&header, path, diag, lines, palette));
                } else {
                    host.out(&format!("{header}\n"));
                    for related in &diag.related {
                        host.out(&format!(
                            "  {} note: {}\n",
                            palette.location(path, related.line),
                            related.message
                        ));
                    }
                }
                if args.explain && EXPLAINED_RULES.contains(&rule) {
                    for line in workspace.explain(path, diag.line)? {
                        host.out(&format!("{line}\n"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok((errors, warnings, shown))
}

fn print_summary(
    host: &mut dyn Host,
    palette: Palette,
    fixed_files: usize,
    (errors, warnings): (usize, usize),
) {
    if fixed_files > 0 {
        let fixed = format!("Fixed {fixed_files} file(s)");
        host.out(&format!("{}\n", palette.summary(&fixed, None)));
    }
    if errors > 0 || warnings > 0 {
        let mut parts = Vec::new();
        if errors > 0 {
            parts.push(format!("{errors} error(s)"));
        }
        if warnings > 0 {
            parts.push(format!("{warnings} warning(s)"));
        }
        let found = format!("Found {}", parts.join(", "));
        host.out(&format!(
            "{}\n",
            palette.summary(
                &found,
                Some(match errors > 0 {
                    true => Severity::Error,
                    false => Severity::Warn,
                })
            )
        ));
    }
}

fn check(
    host: &mut dyn Host,
    common: &Common,
    args: &CheckArgs,
    severities: Vec<(String, String)>,
) -> Result<i32, String> {
    reject_conflicting_exit_flags(args)?;
    if args.add_ignore {
        add_ignores(host, common, args, severities.clone())?;
    }
    let mut workspace = open_workspace(host, common, Opening::parsed(severities))?;
    if !args.watch {
        return check_workspace(host, common, args, workspace);
    }
    let roots = workspace.watched();
    let mut changes = host.watch(&roots)?;
    check_workspace_kept(host, common, args, &mut workspace)?;
    host.flush();
    for changed in &mut changes {
        let read = |workspace: &mut Workspace| -> Result<bool, String> {
            if let Some(changed) = workspace.reread(&changed) {
                return Ok(changed);
            }
            let schemas = workspace.read_files();
            let baseline = baseline(workspace, args)?.map(|known| known.path);
            Ok(workspace.changed()?
                || changed.iter().any(|path| {
                    schemas.contains(path)
                        || baseline.as_ref().is_some_and(|known| path.ends_with(known))
                        || configures(path)
                        || (is_sql(path) && !workspace.excluded(path))
                }))
        };
        let checked = read(&mut workspace).and_then(|changed| {
            if changed {
                if args.output_format.for_reader() && host.is_terminal() {
                    host.out("\x1b[2J\x1b[H");
                }
                check_workspace_kept(host, common, args, &mut workspace)?;
            }
            Ok(())
        });
        if let Err(why) = checked {
            host.err(&format!("sqlty: error: {why}\n"));
        }
        host.flush();
    }
    Ok(EXIT_INTERRUPTED)
}

fn configures(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    sqlty_config::CONFIG_FILES.contains(&name) || matches!(name, ".gitignore" | ".ignore")
}

fn is_sql(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "sql")
}

fn check_workspace(
    host: &mut dyn Host,
    common: &Common,
    args: &CheckArgs,
    mut workspace: Workspace,
) -> Result<i32, String> {
    let code = check_workspace_kept(host, common, args, &mut workspace)?;
    if host.exits() {
        #[expect(
            clippy::mem_forget,
            reason = "the process exits next, and freeing a large workspace delays it"
        )]
        std::mem::forget(workspace);
    }
    Ok(code)
}

fn check_workspace_kept(
    host: &mut dyn Host,
    common: &Common,
    args: &CheckArgs,
    workspace: &mut Workspace,
) -> Result<i32, String> {
    report_unreadable(host, workspace);
    let query_files = workspace.query_files()?;
    warn_all(host, workspace);
    let files = workspace.files().to_vec();
    if args.show_files || args.show_settings {
        show_files_or_settings(host, workspace, &files, &query_files, args)?;
        return Ok(0);
    }
    let mut unreadable = !workspace.unreadable().is_empty();
    let schema_files = workspace.schema_diagnostics()?;
    if files.is_empty() && query_files.is_empty() && schema_files.is_empty() && !unreadable {
        if !common.quiet {
            host.warn("No Python files found");
        }
        return Ok(0);
    }
    let text_output = args.output_format.for_reader();
    let fixed_files = match args.fix {
        true => {
            let stream: fn(&mut dyn Host, &str) = match text_output {
                true => |host, text| host.out(text),
                false => |host, text| host.err(text),
            };
            fix_files(
                host,
                workspace,
                &files,
                (common.verbose > 0).then_some(stream),
            )?
        }
        false => 0,
    };
    let palette = Palette::new(host, args.color, args.output_format);
    let mut reports = module_reports(workspace, &files)?;
    let show_types = common.verbose > 0 && text_output && !common.quiet;
    let (types, unreadable_queries) =
        query_file_reports(host, workspace, &query_files, &mut reports, show_types)?;
    unreadable |= unreadable_queries;
    for (path, found, text) in schema_files {
        push_reports(&mut reports, &path, found, &text);
    }
    warn_all(host, workspace);
    let baselined = match baseline(workspace, args)? {
        Some(baseline) => {
            let baselined = baseline.apply(host, &reports)?;
            if baseline.update && !common.quiet {
                let written = baselined.iter().filter(|known| **known).count();
                let shown = baseline.shown(host);
                let summary = format!("Wrote {written} diagnostic(s) to {shown}\n");
                match text_output {
                    true => host.out(&summary),
                    false => host.err(&summary),
                }
            }
            Some(baselined)
        }
        None => None,
    };
    let (errors, warnings, shown) = print_reports(
        host,
        workspace,
        args,
        (common.quiet, palette),
        (&reports, baselined.as_deref()),
    )?;
    for line in types {
        host.out(&format!("{line}\n"));
    }
    match args.output_format {
        OutputFormat::Json => host.out(&pretty(&shown)),
        OutputFormat::Sarif => host.out(&pretty(&sarif_log(&host.version(), &shown))),
        OutputFormat::Gitlab => host.out(&pretty(&gitlab_report(host, &shown))),
        _ => {}
    }
    let text = text_output && !common.quiet;
    if text {
        print_summary(host, palette, fixed_files, (errors, warnings));
    }
    if args.statistics && text {
        host.out(&format!("{}\n", statistics(&workspace.statistics_all()?)));
    }
    Ok(
        if !args.exit_zero && (errors > 0 || (args.error_on_warning && warnings > 0)) {
            EXIT_FOUND
        } else if unreadable {
            EXIT_ERROR
        } else {
            0
        },
    )
}

const EXPLAINED_RULES: [&str; 8] = [
    "stale-type",
    "narrow-type",
    "column-type-mismatch",
    "nullable-mismatch",
    "redundant-optional",
    "literal-mismatch",
    "redundant-literal",
    "json-shape-mismatch",
];
