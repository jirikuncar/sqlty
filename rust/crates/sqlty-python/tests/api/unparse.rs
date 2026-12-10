use sqlty_python::unparse::*;

fn round(source: &str) -> String {
    let parsed = sqlty_python::parse::expression(source).unwrap();
    unparse(&parsed.syntax().body, source)
}

#[test]
fn expressions() {
    for (source, expected) in [
        ("dict[str,list[int|None]]", "dict[str, list[int | None]]"),
        ("Literal[\"a\",'b\"',1]", "Literal['a', 'b\"', 1]"),
        ("(a,)", "(a,)"),
        ("x[(a,b)]", "x[a, b]"),
        ("x[()]", "x[()]"),
        ("-(-a)**-b", "-(-a) ** (-b)"),
        ("(a+b)*c-d", "(a + b) * c - d"),
        ("not a and (b or c)", "not a and (b or c)"),
        ("a if b else(c if d else e)", "a if b else c if d else e"),
        (
            "lambda a,/,b=1,*c,d,**e:0",
            "lambda a, /, b=1, *c, d, **e: 0",
        ),
        ("f(x for x in y)", "f((x for x in y))"),
        ("{**a,'b':1}", "{**a, 'b': 1}"),
        (
            "1e100+1.5+1e16+1e-5+2j+0x10",
            "1e+100 + 1.5 + 1e+16 + 1e-05 + 2j + 16",
        ),
        ("0xffffffffffffffffffff", "1208925819614629174706175"),
        ("3 .real", "3 .real"),
        ("f'{a!r:>{w}} {b=}'", "f'{a!r:>{w}} b={b!r}'"),
        ("b'a\\x00\\''", "b\"a\\x00'\""),
        ("'a\\n\\u00e9\\x7f'", "'a\\né\\x7f'"),
        ("'\\r\\t\\\\'", "'\\r\\t\\\\'"),
        ("(a\r\n+b)", "a + b"),
        ("[x async for x in y if x]", "[x async for x in y if x]"),
        ("(yield)", "(yield)"),
        ("(yield x)", "(yield x)"),
        ("(yield from x)", "(yield from x)"),
        (
            "a != b < c <= d > e >= f in g not in h",
            "a != b < c <= d > e >= f in g not in h",
        ),
        ("f(**k)", "f(**k)"),
        ("lambda *, d=1: 0", "lambda *, d=1: 0"),
        (
            "f'''a'b\"c\\'\\'\\'d\\\"\\\"\\\"{x}'''",
            "f'a\\'b\"c\\'\\'\\'d\"\"\"{x}'",
        ),
        ("t'''{a +\nb}'''", "t\"\"\"{a +\nb}\"\"\""),
        ("t'{a}'", "t'{a}'"),
        ("f'{ {1} }'", "f'{ {1}}'"),
        ("f'{a!s}{b!a}'", "f'{a!s}{b!a}'"),
        ("'\\u200b\\U000e0001'", "'\\u200b\\U000e0001'"),
        ("f'\\u200b{x}'", "f'\\u200b{x}'"),
        ("f'{x}\\''", "f\"{x}'\""),
        ("f'\\'\"{x}'", "f''''\"{x}'''"),
        ("\"a'b\\\"c\"", "'a\\'b\"c'"),
        ("b'\\\\\\t\\n\\r\\x01'", "b'\\\\\\t\\n\\r\\x01'"),
        ("b'\\''", "b\"'\""),
        ("b'\\'\"'", "b'\\'\"'"),
        ("1e309", "1e309"),
        ("-1e309", "-1e309"),
        ("0.0001", "0.0001"),
        ("1.5e20", "1.5e+20"),
        ("0o17", "15"),
        ("0b101", "5"),
        ("1e22", "1e+22"),
        ("123456789012345680.0", "1.2345678901234568e+17"),
        (
            "t'{a[\"\"\"y\"\"\"]}\\'\\'\\''",
            "t'''{a[\"\"\"y\"\"\"]}\\'\\'\\''''",
        ),
        (
            "t'{a['''x'''] + b[\"\"\"y\"\"\"]}'",
            "t'{a['''x'''] + b[\"\"\"y\"\"\"]}'",
        ),
        ("t'{a[\"\"\"k\"\"\"]}b\\''", "t'''{a[\"\"\"k\"\"\"]}b\\''''"),
        ("f'{x=!s}{y=:>3}'", "f'x={x!s}y={y:>3}'"),
        ("\"it's\"", "\"it's\""),
        ("0o7777777777777777777777777", "37778931862957161709567"),
        (
            "0b11111111111111111111111111111111111111111111111111111111111111111111",
            "295147905179352825855",
        ),
        ("t'''{\"'\" # c\n}'''", "t\"\"\"{\"'\" \n}\"\"\""),
    ] {
        assert_eq!(round(source), expected, "{source}");
    }
}
