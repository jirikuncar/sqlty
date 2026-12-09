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
