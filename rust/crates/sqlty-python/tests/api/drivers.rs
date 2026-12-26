use sqlty_python::drivers::*;
use sqlty_python::module::facts;

fn calls(source: &str) -> Vec<DriverCall> {
    facts(source, (3, 14)).unwrap().driver_calls
}

#[test]
fn sqlite_tuple() {
    let found =
        calls("import sqlite3\nconn = sqlite3.connect('db')\nconn.execute('SELECT ?', (1,))\n");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].line, 3);
    assert_eq!(
        found[0].params,
        Some(vec![Param {
            key: Key::Index(1),
            kind: Some("int".into()),
            non_null: true,
            texts: Vec::new(),
            items: None,
            class: None,
        }])
    );
}

#[test]
fn cursor_of_awaited_connection() {
    let found = calls(
        "import psycopg\nasync def f():\n    conn = await psycopg.AsyncConnection.connect('')\n    cur = conn.cursor()\n    q = 'SELECT %(a)s'\n    await cur.execute(q, {'a': -1.5})\n",
    );
    assert_eq!(found[0].driver, "psycopg");
    assert_eq!(found[0].query, "SELECT %(a)s");
    assert_eq!(
        found[0].params,
        Some(vec![Param {
            key: Key::Name("a".into()),
            kind: Some("float".into()),
            non_null: true,
            texts: Vec::new(),
            items: None,
            class: None,
        }])
    );
}

#[test]
fn annotations_through_aliases_and_newtypes() {
    let header = "import psycopg\nfrom typing import NewType, TypeAlias\n";
    let receiver = |aliases: &str| {
        let source = format!("{header}{aliases}\ndef f(c: C):\n    c.execute('SELECT %s', (1,))\n");
        calls(&source).first().map(|call| call.driver)
    };
    assert_eq!(
        receiver("B = psycopg.Connection\nC = NewType('C', B)"),
        Some("psycopg")
    );
    assert_eq!(receiver("C: TypeAlias = psycopg.Cursor"), Some("psycopg"));
    assert_eq!(receiver("C = D\nD = C"), None);
    assert_eq!(receiver("C = NewType('C')"), None);
    assert_eq!(receiver("C = psycopg.Connection | None"), None);
    assert_eq!(receiver("C: object = psycopg.Connection"), None);
}

#[test]
fn rebound_receiver_is_unknown() {
    assert!(calls(
        "import sqlite3\nc = sqlite3.connect('')\nfor c in x: pass\nc.execute('SELECT 1')\n"
    )
    .is_empty());
}

#[test]
fn bundled_helpers_and_the_names_a_function_binds() {
    let cases: [(&str, &[&str]); 5] = [
        (
            "import psycopg\nfrom sqlty import SQL\ndef f(cur: psycopg.Cursor):\n    Row = tuple[int]\n    R = Row\n    cur.execute(SQL[R]('SELECT 1'))\n    A = B\n    B = A\n    cur.execute(SQL[A]('SELECT 2'))\n",
            &["6 psycopg \"SELECT 1\" Some(0) None None", "9 psycopg \"SELECT 2\" Some(0) Some(\"A\") None"],
        ),
        (
            "import psycopg\nfrom sqlty import SQL as S, SQL\ntype Row = tuple[int]\ntype A = B\ntype B = A\ndef f(cur: psycopg.Cursor):\n    try:\n        pass\n    except E:\n        pass\n    cur.execute(S[int]('SELECT 1'))\n    cur.execute(SQL[Row]('SELECT 1'))\n    cur.execute(SQL[A]('SELECT 1'))\n",
            &["12 psycopg \"SELECT 1\" Some(0) None None", "13 psycopg \"SELECT 1\" Some(0) Some(\"A\") None"],
        ),
        (
            "import sqlty.drivers.asyncpg as d\nasync def f(conn, q):\n    await d.fetch(conn, q, 1)\n    await d.fetch(conn, 'SELECT $1', 1)\n",
            &["4 asyncpg \"SELECT $1\" Some(1) None Some(\"fetch\")"],
        ),
        (
            "import sqlty.drivers.psycopg as d\ndef f(conn):\n    d.fetch(conn, 'SELECT 1')\n    d.scalar(conn, 'SELECT %s', 1)\n    d.scalar(conn, 'SELECT %s', x)\n",
            &["4 psycopg \"SELECT %s\" Some(0) None Some(\"scalar\")"],
        ),
        (
            "import psycopg\nfrom typing_extensions import Any\nfrom sqlty import SQL\nRow = tuple[int]\n@deco\ndef f(cur: psycopg.Cursor, x):\n    a, b = 1, 2\n    with open('x'):\n        pass\n    try:\n        pass\n    except E as e:\n        pass\n    q = Other[int]('SELECT 1')\n    cur.execute(q)\n    cur.execute(SQL[Any]('SELECT 1'))\n    cur.execute(SQL[Row]('SELECT 1'))\n    cur.execute(SQL[Nope]('SELECT 1'))\n",
            &["16 psycopg \"SELECT 1\" Some(0) None None", "17 psycopg \"SELECT 1\" Some(0) None None", "18 psycopg \"SELECT 1\" Some(0) Some(\"Nope\") None"],
        ),
    ];
    for (source, expected) in cases {
        let found: Vec<String> = calls(source)
            .iter()
            .map(|c| {
                format!(
                    "{} {} {:?} {:?} {:?} {:?}",
                    c.line,
                    c.driver,
                    c.query,
                    c.params.as_ref().map(Vec::len),
                    c.row_class,
                    c.reads_rows
                )
            })
            .collect();
        assert_eq!(found, expected, "{source}");
    }
}
