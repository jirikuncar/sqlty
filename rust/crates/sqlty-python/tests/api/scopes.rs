use crate::common::Source;
use ruff_python_ast::Expr;
use ruff_python_parser::parse_module;
use sqlty_python::arg_types::ArgTypes;
use sqlty_python::scopes::*;

#[test]
fn one_walk_collects_calls_templates_strings_and_stacks() {
    let text = "class A:\n    def m(self):\n        f(lambda: g(1), [h(x) for x in y])\n\
                    k = f'a{b}' + 'c'\nt = t'd'\ndef n():\n    return 'e'\n";
    let parsed = parse_module(text).unwrap();
    let scan = Scan::new(&parsed.syntax().body);
    let names: Vec<(String, Scope)> = scan
        .calls
        .iter()
        .map(|(call, scope)| (dotted(&call.func).unwrap(), *scope))
        .collect();
    let expected = [("f", 2), ("g", 2), ("h", 2)].map(|(n, s)| (n.to_string(), s));
    assert_eq!(names, expected);
    assert_eq!(scan.stack(0), &[] as &[Scope]);
    assert_eq!(scan.stack(1), &[1]);
    assert_eq!(scan.stack(2), &[1, 2]);
    assert_eq!(scan.stack(3), &[3]);
    assert_eq!(scan.templates.len(), 1);
    assert_eq!(scan.templates[0].1, 0);
    let strings: Vec<bool> = scan.strings.iter().map(|(_, operand)| *operand).collect();
    assert_eq!(strings, [true, true, false, false]);
    assert!(matches!(scan.strings[2].0, Expr::TString(_)));
    assert!(matches!(scan.strings[3].0, Expr::StringLiteral(_)));
}

#[test]
fn lines_end_at_newline_carriage_return_or_both() {
    let lines = Lines::new("a\nb\r\nc\rd");
    let found: Vec<usize> = [0, 2, 5, 7].map(|offset| lines.line(offset)).into();
    assert_eq!(found, [1, 2, 3, 4]);
    assert_eq!(Lines::new("a\nb").into_starts(), [0, 2]);
    assert_eq!(Lines::first("a\nb\r\nc\rd", 2).into_starts(), [0, 2]);
}

#[test]
fn a_function_binds_imports_and_loop_targets_untyped() {
    let text = "os: int = 1\nd: int = 1\ndef f(a: int, z: int):\n    import os.path, json as a\n    \
                for (b, *c), d.e in []:\n        pass\n    g: int = 1\n    h(a, b, c, os, d, g, z)\n";
    let source = Source::new(text, (3, 14)).unwrap();
    let facts = sqlty_python::facts::ModuleFacts::new(&source);
    let types = facts.arg_types(None);
    let (call, scope) = facts.scan().calls[0];
    let found: Vec<Option<String>> = call
        .arguments
        .args
        .iter()
        .map(|arg| types.arg_type(arg, facts.scan().stack(scope)))
        .collect();
    let int = Some("int".to_string());
    assert_eq!(
        found,
        [None, None, None, None, int.clone(), int.clone(), int]
    );
}

#[test]
fn an_annotation_without_a_class_takes_the_class_its_value_calls() {
    let text = "import datetime\nfrom typing import Final\nx: Final = datetime.date(1, 1, 1)\ny: datetime.date | None = datetime.date(1, 1, 1)\nz: Final = 1\nh(x, y, z)\n";
    let source = Source::new(text, (3, 14)).unwrap();
    let facts = sqlty_python::facts::ModuleFacts::new(&source);
    let types = facts.arg_types(None);
    let (call, scope) = facts.scan().calls.last().copied().unwrap();
    let found: Vec<Option<String>> = call
        .arguments
        .args
        .iter()
        .map(|arg| types.arg_type(arg, facts.scan().stack(scope)))
        .collect();
    let date = Some("datetime.date".to_string());
    assert_eq!(found, [date.clone(), date, Some("int".to_string())]);
}

fn first_argument_type(text: &str) -> Option<String> {
    let source = Source::new(text, (3, 14)).unwrap();
    let facts = sqlty_python::facts::ModuleFacts::new(&source);
    let types = facts.arg_types(None);
    let (call, scope) = facts.scan().calls.first().copied().unwrap();
    types.arg_type(&call.arguments.args[0], facts.scan().stack(scope))
}

#[test]
fn a_comprehension_nested_in_the_first_iterable_hides_only_its_own_part() {
    let int = Some("int".to_string());
    let nested = |inner: &str| format!("def g(v: int):\n    [v for v in [{inner}]]\n");
    assert_eq!(first_argument_type(&nested("h(v) for w in []")), int);
    assert_eq!(first_argument_type(&nested("h(v) for v in []")), None);
    assert_eq!(first_argument_type(&nested("0 for v in h(v)")), int);
}

#[test]
fn a_nonlocal_without_an_owner_keeps_its_own_binding() {
    let text = "def f():\n    def g():\n        nonlocal v\n        v = 1\n        h(v)\n";
    assert_eq!(first_argument_type(text), Some("int".to_string()));
}
