//! Interpolation text as each CPython tokenizer reads it, alone in its process because it
//! sets the global switch between them.

use std::sync::atomic::Ordering;

use sqlty_python::unparse::{interpolation_text, LEGACY_FIELD_TEXT};

#[test]
fn interpolation_texts() {
    for (source, legacy, current) in [
        (
            "t'{f'{a!r:>{\"'\"}} {{'!s}'",
            "f'{a!r:>{\"'\"}} {{'",
            "f'{a!r:>{\"'\"}} {{'",
        ),
        ("t'{ x != y  !r }'", " x != y", " x != y  "),
        ("t'{a!r:{b!s}}'", "a", "a"),
        ("t'''{a +\r\n b}'''", "a +\n b", "a +\n b"),
        ("t'''{a # c\n}'''", "a", "a \n"),
        ("t'''{a +# c\n b}'''", "a +\n b", "a +\n b"),
        ("t'''{a + '#' # c\n}'''", "a + '#'", "a + '#' \n"),
        ("t'{x!=1:y}'", "x", "x!=1"),
        ("t'{a!=b!=c:y}'", "a!=b", "a!=b!=c"),
        ("t'{a if b!=c else d:>3}'", "a if b", "a if b!=c else d"),
        ("t'{x!=1}'", "x!=1", "x!=1"),
        ("t'{x!=1!r}'", "x!=1", "x!=1"),
        ("t'{a[b!=c]:y}'", "a[b!=c]", "a[b!=c]"),
        ("t'{\"!\":y}'", "\"!\"", "\"!\""),
        ("t'{ x = }'", " x", " x "),
        ("t'{x = !r}'", "x", "x "),
        ("t'{x=:y}'", "x", "x"),
        ("t'{x=!a}'", "x", "x"),
        ("t'''{x = \\\n}'''", "x = \\", "x "),
        ("t'{a + \"x!\" !r}'", "a + \"x!\"", "a + \"x!\" "),
        ("t'{(a!=b)!=c:y}'", "(a!=b)", "(a!=b)!=c"),
        ("t'{f'{'!'}'!=b:y}'", "f'{'!'}'", "f'{'!'}'!=b"),
        (
            "t'{f'{a:{b!r}>3}'!=c:y}'",
            "f'{a:{b!r}>3}'",
            "f'{a:{b!r}>3}'!=c",
        ),
        ("t'{f'{{!'!=b:y}'", "f'{{!'", "f'{{!'!=b"),
        (
            "t'{f'{(a)!r}\\'!'!=b:y}'",
            "f'{(a)!r}\\'!'",
            "f'{(a)!r}\\'!'!=b",
        ),
        (
            "t'''{a + '''\"'''!=b:y}'''",
            "a + '''\"'''",
            "a + '''\"'''!=b",
        ),
        (
            "t'{a + \"\\\\\" + b!=c:y}'",
            "a + \"\\\\\" + b",
            "a + \"\\\\\" + b!=c",
        ),
        (
            "t'''{a + \"\\\"#\" # c\n}'''",
            "a + \"\\\"",
            "a + \"\\\"#\" \n",
        ),
        ("t'''{a # c'\n + b}'''", "a \n + b", "a \n + b"),
        ("t'''{a # c\n=}'''", "a", "a \n"),
        ("t'''{a!=b # c!\n:y}'''", "a", "a!=b \n"),
        ("t'''{a # c!\n!r}'''", "a", "a \n"),
        ("t'{a != f'{'#'}' != a:y}'", "a != f'{'", "a != f'{'"),
        ("t'{a != f'{'#'}':y}'", "a", "a != f'{'"),
        ("t'''{'\\'' # !=\n!r}'''", "'\\'' # !", "'\\'' \n"),
    ] {
        let parsed = sqlty_python::parse::expression(source).unwrap();
        let e = parsed.syntax().body.as_t_string_expr().unwrap();
        let field = e.value.as_slice()[0]
            .elements
            .interpolations()
            .next()
            .unwrap();
        for (legacy_text, expected) in [(true, legacy), (false, current)] {
            LEGACY_FIELD_TEXT.store(legacy_text, Ordering::Relaxed);
            assert_eq!(interpolation_text(field, source), expected, "{source}");
        }
    }
}
