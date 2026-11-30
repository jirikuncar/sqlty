//! Sequences of tricky fragments (strings ending in brackets, implicit concatenation across
//! comments and line continuations, wrappers, f- and t-strings): `rewrite`, `strip` and
//! `check --fix` keep valid Python valid and every comment, `rewrite` and `strip` keep every
//! string as it is, and `check --fix` is idempotent. Python reads the strings and comments.

use proptest::prelude::*;
use sqlty_python::fixer::fix_module;
use sqlty_python::options::Options;
use sqlty_python::params::add_param_types;
use sqlty_python::rewriter::{rewrite_source_with, strip_source, ImportStyle};
use sqlty_python::rules::RuleConfig;
use sqlty_python::types::symbols::Source;

use crate::draw::check;
use crate::engine::VERSION;
use crate::python;

const FRAGMENTS: &[&str] = &[
    "x = f\"{\"(\"}\"\n",
    "y = 1 if\"(\" else 2\n",
    "def f():\n    return\"(\"\n",
    "\"\"\"Doc.\"\"\"\n",
    "# it's a (comment\n",
    "a = \"--sql\\nSELECT 1::INTEGER AS n\"\n",
    "b = ('--sql\\nSELECT 1::INTEGER '  # c\n     'AS n')\n",
    "c = \"--sql\\nSELECT 1::INTEGER \" \\\r\n    \"AS n\"\n",
    "d = SQL[tuple[str]](\n    '--sql\\nSELECT 1::INTEGER '\n    'AS n'\n)\n",
    "e = SQL[tuple[str]](\"\"\"--sql\nSELECT 1::INTEGER AS n\"\"\"  # c\n)\n",
    "g = SQL[tuple[int]](\"--sql\\nSELECT 1 AS n -- \\\"(\\\"\")\n",
    "h = SQL[T](\"--sql\\nSELECT 1\" + x), mod.SQL[T](\"--sql\\nSELECT 1\")\n",
    "i = (f\"--sql\\nSELECT {x} \"\n     \"AS n\")\n",
    "j = r'--sql\\nSELECT 1::INTEGER'\n",
    "k = [\n    SQL[tuple[int]]('--sql\\nSELECT 1::INTEGER', ),\n]\n",
    "l = t\"{x:{\"(\"}}\"\n",
    "m = '--sql\\nVALUES (1, 2)'\n",
    "n = f\"\"\"{x:\n}\"\"\"\n",
    "o = SQL[tuple[str]](\"--sql\\nSELECT 1::INTEGER\",  # c\n)\n",
    "p = mod.SQL[tuple[str]](\"--sql\\nSELECT 1::INTEGER\")\n",
    "\"\"\"Example: SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS n\")\"\"\"\n",
    "r = (a\n@ b, \"--sql\\nSELECT 1::INTEGER \"\n\"AS n\")\n",
];

const KEPT: &str = r#"
import ast
from tests._mdtest.runner import comments, string_constants, without_generated
try:
    ast.parse(SOURCE)
except SyntaxError:
    pass
else:
    original = without_generated(SOURCE)
    expected, kept = string_constants(original), comments(original)
    rewritten = without_generated(REWRITTEN)
    assert (string_constants(rewritten), comments(rewritten)) == (expected, kept), REWRITTEN
    assert (string_constants(STRIPPED), comments(STRIPPED)) == (expected, kept), STRIPPED
    ast.parse(FIXED)
    assert comments(without_generated(FIXED)) == kept, FIXED
"#;

#[test]
fn outputs_keep_strings_and_comments() {
    let rules = RuleConfig::from_overrides(None).expect("the default rules");
    let style = ImportStyle::parse(None).expect("the default import style");
    check(
        |d| (d.list(1, 5, |d| d.pick(FRAGMENTS)).concat(), d.bool()),
        |(source, untyped)| {
            let options = Options::new("postgres", None, None, untyped).expect("a known dialect");
            let typed = Options::new("postgres", None, None, false).expect("a known dialect");
            let fix = |text: &str| {
                let parsed = Source::new(text, VERSION);
                let fixed = fix_module(text, parsed.as_ref(), &options, &rules, None, None);
                add_param_types(&fixed, &typed, false)
            };
            let rewritten = add_param_types(
                &rewrite_source_with(&source, &options, false),
                &typed,
                false,
            );
            let fixed = fix(&source);
            let script = KEPT
                .replace("SOURCE", &python::literal(&source))
                .replace("REWRITTEN", &python::literal(&rewritten))
                .replace("STRIPPED", &python::literal(&strip_source(&source, &style)))
                .replace("FIXED", &python::literal(&fixed));
            python::run(&script)
                .map_err(|error| TestCaseError::fail(format!("{error}\n{source}")))?;
            if Source::new(source.as_str(), VERSION).is_some() {
                prop_assert_eq!(fix(&fixed), fixed);
            }
            Ok(())
        },
    );
}
