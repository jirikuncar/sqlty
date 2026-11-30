//! `# sqlty: ignore` comments read in Rust (`sqlty_python::suppress`) are those Python's
//! `tokenize` finds: the same lines, rules and byte spans, in lines of every shape that holds
//! a comment, or a string spelling one.

use proptest::prelude::*;
use sqlty_python::suppress::{ignores, unparsed_ignores};
use sqlty_python::types::symbols::Source;

use crate::draw::{check, Draw};
use crate::engine::VERSION;
use crate::python;

const TOKENIZED: &str = r##"
import io, json, re, tokenize

IGNORE = re.compile(r"#\s*sqlty:\s*ignore\b(?:\[([^\]]*)\])?")

def tokenized(source):
    starts = [0]
    for line in source.encode().splitlines(keepends=True):
        starts.append(starts[-1] + len(line))
    found = []
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        if token.type != tokenize.COMMENT or (match := IGNORE.match(token.string)) is None:
            continue
        names = match.group(1)
        rules = None if names is None else [n.strip() for n in names.split(",") if n.strip()]
        line, column = token.start
        start = starts[line - 1] + len(token.line[:column].encode())
        found.append([line, rules, start, start + len(token.string.encode())])
    return found
"##;

const BLANK: &[&str] = &["", " ", "  ", "\t", "\x0c", "\x1f", "\u{a0}", "\u{2003}"];
const NAME: &[&str] = &[
    "a",
    "unknown-column",
    "é",
    "a b",
    "",
    " ",
    "x]",
    "[",
    "#",
    "'",
];
const TAIL: &[&str] = &[
    "",
    "d",
    "_",
    " more",
    "[",
    "]",
    "-x",
    "é",
    "# sqlty: ignore",
    ".",
    "0",
];
const SHAPES: &[&str] = &[
    "x = 1  {}",
    "{}",
    "    {}",
    "x = '{}'",
    "x = \"\"\"\n{}\n\"\"\"",
    "x = (\n    1,  {}\n    2,\n)",
    "x = f'{1  {}\n}'",
    "def f():\n    return 1  {}",
    "é = 'é'  {}",
    "x = 1 \\\n    + 2  {}",
    "x = [  {}\n    y for y in z]",
    "x = 1  # note {}",
];

fn comment(d: &mut Draw<'_>) -> String {
    let rules = if d.bool() {
        let names = d.list(0, 3, |d| d.pick(NAME)).join(",");
        format!("[{names}{}", d.pick(&["]", ""]))
    } else {
        String::new()
    };
    let word = d.pick(&["ignore", "ignore", "Ignore", "ignor"]);
    let (before, after) = (d.pick(BLANK), d.pick(BLANK));
    format!("#{before}sqlty:{after}{word}{rules}{}", d.pick(TAIL))
}

fn line(d: &mut Draw<'_>) -> String {
    let comment = comment(d);
    d.pick(SHAPES).replacen("{}", &comment, 1)
}

#[test]
fn ignore_comments_are_those_tokenize_finds() {
    let case = |d: &mut Draw<'_>| {
        let newline = d.pick(&["\n", "\r\n"]);
        (d.list(1, 6, line).join("\n") + "\n").replace('\n', newline)
    };
    check(case, |source| {
        let found = match Source::new(source.as_str(), VERSION) {
            Some(parsed) => ignores(&parsed),
            None => unparsed_ignores(&source),
        };
        let rust: Vec<_> = found
            .into_iter()
            .map(|i| (i.line, i.rules, i.span.0, i.span.1))
            .collect();
        let rust = serde_json::to_string(&rust).expect("JSON");
        // `tokenize` stops at what does not lex; Rust reads every comment the lexer finds.
        let script = format!(
            "{TOKENIZED}\nsource = {}\ntry:\n    compile(source, '<source>', 'exec')\n\
             except SyntaxError:\n    pass\nelse:\n    \
             assert json.loads({}) == tokenized(source), tokenized(source)\n",
            python::literal(&source),
            python::literal(&rust),
        );
        python::run(&script).map_err(|error| TestCaseError::fail(format!("{error}\nRust: {rust}")))
    });
}
