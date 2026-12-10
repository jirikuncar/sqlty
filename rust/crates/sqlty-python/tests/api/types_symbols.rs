use crate::common::*;
use sqlty_python::types::symbols::str_enum_members;
use sqlty_python::unparse::unparse;

#[test]
fn a_constant_is_a_name_the_module_binds_once_to_a_value() {
    let text = "import a.b, a.c\nfrom m import x, x as x\nn = n2 = 1\nd = d = 2\no.p = 3\nt: int = 4\nu: int\nv = 1\nv += 1\nw: int\nw = 2\nimport n2\no.q: int = 5\no.r += 1\n";
    let source = Source::new(text, (3, 14)).unwrap();
    let constants: Vec<(&str, Option<String>)> = ["a", "x", "n", "n2", "d", "t", "u", "v", "w"]
        .into_iter()
        .map(|name| {
            (
                name,
                source.constant(name).map(|value| unparse(value, text)),
            )
        })
        .collect();
    assert_eq!(
        constants,
        [
            ("a", None),
            ("x", None),
            ("n", Some("1".into())),
            ("n2", None),
            ("d", Some("2".into())),
            ("t", Some("4".into())),
            ("u", None),
            ("v", None),
            ("w", None)
        ]
    );
}

#[test]
fn classes_are_found_in_loops_and_a_surrogate_is_not_read() {
    let text = "for x in y:\n    class A: pass\nelse:\n    class B: pass\nwhile x:\n    class C: pass\nelse:\n    class D: pass\n";
    let source = Source::new(text, (3, 14)).unwrap();
    let names: Vec<&str> = source
        .classes()
        .iter()
        .map(|class| class.name.as_str())
        .collect();
    assert_eq!(names, ["A", "B", "C", "D"]);
    let typing = Source::new("import typing\nx = typing.List[int]\n", (3, 14)).unwrap();
    let Some(ruff_python_ast::Stmt::Assign(assign)) = typing.body().get(1) else {
        panic!()
    };
    assert_eq!(typing.typing_name(&assign.value), None);
    let parsed = sqlty_python::parse::expression("os.List").unwrap();
    assert_eq!(typing.typing_name(&parsed.syntax().body), None);
    assert!(Source::new("x = '\\ud800'\n", (3, 14)).is_none());
}

#[test]
fn a_str_enum_holds_only_string_members() {
    let text = "import enum\nclass A(enum.StrEnum):\n    x: str = 'a'\n";
    let source = Source::new(text, (3, 14)).unwrap();
    assert!(str_enum_members(source.classes()[0], &source.imports).is_none());
}
