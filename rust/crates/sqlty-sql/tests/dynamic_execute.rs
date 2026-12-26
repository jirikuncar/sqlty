//! Which PL/pgSQL functions `dynamic-execute` reports.

use sqlty_sql::migrations::{check, Rule};

fn reported(sql: &str) -> Vec<String> {
    check("", &[sql])
        .remove(0)
        .into_iter()
        .filter(|finding| finding.rule == Rule::DynamicExecute)
        .filter_map(|finding| Some(finding.message.split('`').nth(5)?.to_string()))
        .collect()
}

fn plpgsql(parameters: &str, body: &str) -> Vec<String> {
    reported(&format!(
        "CREATE FUNCTION s.f({parameters}) RETURNS void LANGUAGE plpgsql AS $x$ {body} $x$"
    ))
}

fn executes(expression: &str) -> Vec<String> {
    plpgsql(
        "t text, u text, n int, r regclass",
        &format!("BEGIN EXECUTE {expression}; END"),
    )
}

#[test]
fn expressions_that_reach_execute() {
    for (expression, expected) in [
        ("t", &["t"][..]),
        ("$1", &["t"]),
        ("f.t", &["t"]),
        ("g.t", &[]),
        ("s.f.t", &[]),
        ("(('a' || (t)))", &["t"]),
        ("'a' || T || u", &["t", "u"]),
        ("t::text || u::varchar(3)", &["t", "u"]),
        ("t::regclass || n || r || r::text", &[]),
        ("quote_ident(t) || quote_literal(u)", &[]),
        ("trim(t) || substring(u from 1 for 3)", &["t", "u"]),
        ("concat_ws(',', t, quote_ident(u))", &["t"]),
        ("CASE WHEN u = 'a' THEN 'b' ELSE t END", &["t"]),
        ("CASE u WHEN 'a' THEN 'b' END", &[]),
        ("(SELECT t)", &[]),
        ("nullif(t, u)", &["t"]),
        ("replace(t, u, '')", &["t"]),
        ("replace('a', 'b', u)", &["u"]),
        ("t COLLATE \"C\"", &["t"]),
        ("array_to_string(ARRAY['a', t], ',')", &["t"]),
        ("t::text_align", &[]),
        ("t || ) (", &[]),
        ("", &[]),
        ("*", &[]),
        ("current_user || now()", &[]),
        ("'SELECT 1' USING t", &[]),
        ("'SELECT 1' INTO t USING u", &[]),
    ] {
        assert_eq!(executes(expression), expected, "{expression}");
    }
}

#[test]
fn only_raw_format_arguments_reach_execute() {
    for (expression, expected) in [
        ("format('%s %I', t, u)", &["t"][..]),
        ("format('%I %s', t, u)", &["u"]),
        ("format('%L%%s', t)", &[]),
        ("format('%2$s', t, u)", &["u"]),
        ("format('%2$I %1$s %s', t, u)", &["t", "u"]),
        ("format('%-10s', t)", &["t"]),
        ("format('%*s', n, t)", &["t"]),
        ("format(E'%s' || $a$ %I$a$, t, u)", &["t"]),
        ("format(('%s'), t)", &["t"]),
        ("format(t, u)", &["t"]),
        ("format(quote_ident(u) || '%s', t)", &[]),
        ("format('%s')", &[]),
        (
            "format('%99999999999999999999999$s %18446744073709551615$s %s %', t)",
            &[],
        ),
        ("format(1, t)", &[]),
        ("format(*)", &[]),
        ("format('100%% %s %I', t, u)", &["t"]),
        ("'a' UNION SELECT t", &[]),
        ("format('%1$*2$s', t, n)", &["t"]),
        ("format('%*2$s', u, n, t)", &["t"]),
        ("format('%*z')", &[]),
    ] {
        assert_eq!(executes(expression), expected, "{expression}");
    }
}

#[test]
fn text_parameters_are_followed() {
    for (parameters, expected) in [
        ("t text", &["t"][..]),
        ("IN t pg_catalog.varchar", &["t"]),
        ("INOUT t character varying(10) DEFAULT 'a, b'", &["t"]),
        ("IN OUT t text = 'x'", &["t"]),
        ("VARIADIC t text[]", &["t"]),
        ("OUT t text", &[]),
        ("t OUT text", &[]),
        ("t IN text", &["t"]),
        ("t INOUT text", &["t"]),
        ("t text_align", &[]),
        ("t int", &[]),
        ("t json", &[]),
        ("\"t\" name", &["t"]),
        ("\"T\" text", &[]),
        ("", &[]),
        ("int, t", &[]),
    ] {
        assert_eq!(
            plpgsql(parameters, "BEGIN EXECUTE t; END"),
            expected,
            "{parameters}"
        );
    }
    for parameters in [
        "int, character varying",
        "OUT int, text DEFAULT ''",
        "n int, bpchar",
    ] {
        assert_eq!(
            plpgsql(parameters, "BEGIN EXECUTE $2; END"),
            ["$2"],
            "{parameters}"
        );
    }
    let many = "int, ".repeat(130) + "t text";
    assert!(plpgsql(&many, "BEGIN EXECUTE t; END").is_empty());
}

#[test]
fn variables_carry_parameters() {
    for (body, expected) in [
        ("DECLARE q CONSTANT text := t; BEGIN EXECUTE q; END", true),
        ("DECLARE q text = t; BEGIN EXECUTE q; END", true),
        ("DECLARE t text; BEGIN EXECUTE t; END", false),
        ("DECLARE c CURSOR FOR SELECT 1; BEGIN EXECUTE c; END", false),
        ("BEGIN f.q := t; EXECUTE f.q; END", true),
        ("BEGIN r.q := t; EXECUTE q; END", false),
        ("BEGIN q := t; q := ''; EXECUTE q; END", false),
        ("BEGIN PERFORM g(q := t); EXECUTE q; END", false),
        (
            "BEGIN IF a THEN q := t; ELSIF b THEN q := ''; ELSE q := ''; END IF; EXECUTE q; END",
            true,
        ),
        (
            "BEGIN CASE a WHEN 1 THEN q := t; WHEN 2 THEN q := ''; END CASE; EXECUTE q; END",
            true,
        ),
        (
            "BEGIN q := t; IF a THEN NULL; END IF; q := ''; EXECUTE q; END",
            false,
        ),
        (
            "BEGIN q := t; WHILE a LOOP q := ''; END LOOP; EXECUTE q; END",
            true,
        ),
        (
            "BEGIN q := t; <<l>> LOOP q := ''; EXIT; END LOOP; EXECUTE q; END",
            true,
        ),
        (
            "BEGIN q := t; FOR i IN 1..2 LOOP BEGIN q := ''; END; END LOOP; EXECUTE q; END",
            true,
        ),
        ("BEGIN q := t; BEGIN q := ''; END; EXECUTE q; END", false),
        (
            "BEGIN q := t; EXCEPTION WHEN OTHERS THEN q := ''; EXECUTE q; END",
            false,
        ),
        (
            "BEGIN FOREACH q SLICE 1 IN ARRAY t LOOP EXECUTE q; END LOOP; END",
            true,
        ),
        ("BEGIN FOREACH q IN t LOOP EXECUTE q; END LOOP; END", false),
        ("BEGIN q := CASE WHEN a THEN t END; EXECUTE q; END", true),
        ("BEGIN SELECT 'a' || t INTO q; EXECUTE q; END", true),
        ("BEGIN SELECT t INTO STRICT q; EXECUTE q; END", true),
        ("BEGIN SELECT quote_ident(t) INTO t; EXECUTE t; END", false),
        ("BEGIN SELECT a, b INTO q, t FROM c; EXECUTE t; END", false),
        ("BEGIN SELECT t INTO q FROM c; EXECUTE q; END", false),
        ("BEGIN EXECUTE 'a' INTO t USING t; EXECUTE t; END", false),
        ("BEGIN INSERT INTO t VALUES (1); EXECUTE t; END", true),
        ("BEGIN SELECT 1 INTO; EXECUTE t; END", true),
        ("BEGIN FOR t IN SELECT 'a' LOOP EXECUTE t; END LOOP; END", false),
        ("BEGIN FOR r IN EXECUTE 'a' LOOP EXECUTE t; END LOOP; END", true),
        ("BEGIN FOR r IN EXECUTE t LOOP NULL; END LOOP; END", true),
        ("BEGIN EXECUTE t[1]; END", true),
        ("BEGIN BEGIN DECLARE t text := 'x'; BEGIN t := 'y'; END; END; EXECUTE t; END", true),
        ("BEGIN LOOP DECLARE t text := 'x'; BEGIN EXECUTE t; END; END LOOP; END", false),
        ("DECLARE a int; DECLARE t text; BEGIN EXECUTE t; END", false),
        ("#variable_conflict use_variable\nDECLARE q text := t; BEGIN EXECUTE q; END", true),
        ("<<b>> DECLARE q text; BEGIN b.q := t; EXECUTE b.q; END", true),
        ("BEGIN IF a THEN t := quote_ident(t); EXECUTE t; END IF; END", false),
        ("BEGIN IF a THEN t := quote_ident(t); END IF; EXECUTE t; END", true),
        ("BEGIN IF a THEN q := t; ELSE EXECUTE q; END IF; END", false),
        ("BEGIN IF a THEN q := ''; ELSE EXECUTE t; END IF; END", true),
        ("BEGIN q := t; q := ''; BEGIN q := t; q := ''; END; EXECUTE q; END", false),
        ("BEGIN q := t; EXCEPTION WHEN a THEN EXECUTE q; END", true),
        ("BEGIN BEGIN q := ''; EXCEPTION WHEN a THEN q := t; WHEN b THEN q := ''; END; EXECUTE q; END", true),
        ("BEGIN LOOP EXECUTE q; q := t; END LOOP; END", false),
        ("DECLARE", false),
        ("DECLARE END; q text := t; BEGIN EXECUTE q; END", true),
        ("DECLARE q regclass := t; BEGIN EXECUTE q; END", false),
        ("DECLARE q CONSTANT pg_catalog.text := t; BEGIN EXECUTE q; END", true),
        ("DECLARE q int; BEGIN IF a THEN q := t; END IF; SELECT t INTO q; EXECUTE q; END", false),
        ("DECLARE q text := t; BEGIN INSERT INTO c VALUES (q) RETURNING quote_ident(c.a) INTO q; EXECUTE q; END", false),
        ("DECLARE q text := t; BEGIN SELECT 1, 'a' INTO r.a, q; EXECUTE q; END", false),
        ("<<b>> DECLARE q text; BEGIN SELECT t INTO b.q; EXECUTE q; END", true),
        ("BEGIN SELECT INTO q 'a' || t; EXECUTE q; END", true),
        ("BEGIN SELECT INTO STRICT q t WHERE a; EXECUTE q; END", true),
        ("BEGIN SELECT t INTO q WHERE a; EXECUTE q; END", true),
        ("BEGIN SELECT t FROM c INTO q; EXECUTE q; END", false),
        ("DECLARE exception text; q text := t; BEGIN q := ''; exception := 'x'; EXECUTE q; END", false),
        ("EXCEPTION WHEN a THEN EXECUTE t", true),
        ("ELSE EXECUTE t", true),
        ("<", false),
        ("", false),
        ("END; END; EXECUTE t", true),
    ] {
        assert_eq!(!plpgsql("t text", body).is_empty(), expected, "{body}");
    }
}

#[test]
fn only_plpgsql_routines_with_a_body_are_read() {
    for (sql, expected) in [
        ("CREATE PROCEDURE p(t text) LANGUAGE \"plpgsql\" AS 'BEGIN EXECUTE ''x'' || t; END'", 1),
        ("CREATE OR REPLACE FUNCTION p(t text) RETURNS TABLE (a int) AS $$BEGIN EXECUTE t; END$$ LANGUAGE PLPGSQL", 1),
        ("CREATE FUNCTION p(t text) RETURNS int AS $$BEGIN EXECUTE t; END$$ LANGUAGE plpython3u", 0),
        ("CREATE FUNCTION p(t text) RETURNS int AS $$BEGIN EXECUTE t; END$$", 0),
        ("CREATE FUNCTION p(t text) RETURNS int LANGUAGE plpgsql", 0),
        ("CREATE FUNCTION p(t text) LANGUAGE plpgsql AS body", 0),
        ("CREATE FUNCTION p(t text", 0),
        ("CREATE FUNCTION )(", 0),
        ("CREATE FUNCTION p(t text) RETURNS TABLE (language text, \"as\" int) LANGUAGE plpgsql AS $$BEGIN EXECUTE t; END$$", 1),
        ("CREATE FUNCTION", 0),
        ("CREATE", 0),
        ("CREATE TABLE p (t text)", 0),
        ("CREATE FUNCTION p(t text) LANGUAGE plpgsql AS $$BEGIN EXECUTE t;", 1),
        ("DO $$ BEGIN EXECUTE 'x'; END $$", 0),
    ] {
        assert_eq!(reported(sql).len(), expected, "{sql}");
    }
}

#[test]
fn long_expressions_are_not_read() {
    let joined = format!("{}t", "'a' || ".repeat(100_000));
    assert!(executes(&joined).is_empty());
    let nested = format!("{}t{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(executes(&nested).is_empty());
    assert_eq!(executes(&format!("{}t", "'a' || ".repeat(400))), ["t"]);
    assert_eq!(
        plpgsql(
            "t text",
            &format!("{}EXECUTE t;", "IF a THEN NULL; ".repeat(90))
        ),
        ["t"]
    );
    assert!(plpgsql(
        "t text",
        &format!("{}EXECUTE t;", "IF a THEN NULL; ".repeat(200))
    )
    .is_empty());
}

#[test]
fn a_long_expression_needs_little_stack() {
    let long = format!("{}t", "'a' || ".repeat(400));
    let small = std::thread::Builder::new().stack_size(512 << 10);
    let found = small.spawn(move || executes(&long)).unwrap().join();
    assert_eq!(found.unwrap(), ["t"]);
}

#[test]
fn an_argument_used_many_times_is_read_once() {
    let nested = (0..30).fold("t".to_string(), |inner, _| {
        format!("format('%1$s %1$s', {inner})")
    });
    assert_eq!(executes(&nested), ["t"]);
}
