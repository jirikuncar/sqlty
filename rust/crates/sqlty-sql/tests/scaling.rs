//! Editor and check work grows at worst linearly with the parts of a query: 16 times the
//! CTEs, `WHEN`s or nesting may cost at most 32 times, far from the 256 of a quadratic pass.

use std::cell::Cell;
use std::hint::black_box;
use std::sync::LazyLock;
use std::time::Duration;

use sqlty_sql::analyzer::{
    analyze_params, analyze_with_diagnostics, complete, definition, hover,
    load_schema_with_skipped, parse, signature_help, SchemaData,
};
use sqlty_sql::highlight::highlight;
use sqlty_sql::migrations;

fn schema() -> String {
    let columns: Vec<String> = (0..2048).map(|i| format!("c{i} INT")).collect();
    format!(
        "CREATE TABLE users (id INT PRIMARY KEY, name TEXT, active BOOLEAN); CREATE TABLE wide ({});",
        columns.join(", ")
    )
}

#[cfg(unix)]
fn thread_time() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid `timespec` for the call to write.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut now) },
        0
    );
    Duration::new(now.tv_sec.unsigned_abs(), now.tv_nsec.unsigned_abs() as u32)
}

#[cfg(not(unix))]
fn thread_time() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

thread_local! {
    static RUNS: Cell<usize> = const { Cell::new(3) };
}

fn best<T>(run: impl Fn() -> T) -> Duration {
    (0..RUNS.get())
        .map(|_| {
            let start = thread_time();
            black_box(run());
            thread_time() - start
        })
        .min()
        .unwrap_or_default()
}

fn work(sql: &str, schema: &SchemaData) -> [(&'static str, Duration); 6] {
    let at = sql.rfind("u.id").map_or(0, |at| at + 2);
    let dialect = "postgres";
    [
        (
            "check",
            best(|| analyze_with_diagnostics(sql, dialect, Some(schema))),
        ),
        (
            "complete",
            best(|| complete(sql, at, dialect, Some(schema), 50)),
        ),
        ("hover", best(|| hover(sql, at, dialect, Some(schema)))),
        (
            "definition",
            best(|| definition(sql, at, dialect, Some(schema), None)),
        ),
        (
            "signature",
            best(|| signature_help(sql, at, dialect, Some(schema))),
        ),
        ("highlight", best(|| highlight(sql, dialect, Some(schema)))),
    ]
}

type Measured = Vec<(&'static str, Duration)>;

struct Case {
    name: &'static str,
    small: usize,
    large: usize,
    measure: fn(usize) -> Measured,
}

static EDITOR_SCHEMA: LazyLock<sqlty_sql::analyzer::Schema> =
    LazyLock::new(|| load_schema_with_skipped(&schema(), "postgres").0);

fn editor(query: &str) -> Measured {
    work(query, &EDITOR_SCHEMA).to_vec()
}

fn checked(sql: &str, schema: &SchemaData) -> Measured {
    vec![(
        "check",
        best(|| analyze_with_diagnostics(sql, "postgres", Some(schema))),
    )]
}

fn loaded(ddl: &str) -> Measured {
    vec![("load", best(|| load_schema_with_skipped(ddl, "postgres")))]
}

fn actions(n: usize, action: impl Fn(usize) -> String) -> String {
    let actions: Vec<String> = (0..n).map(action).collect();
    format!("ALTER TABLE t {}", actions.join(", "))
}

fn views_over_many_types(n: usize) -> Measured {
    let each =
        |form: &str| -> String { (0..n).map(|i| form.replace('#', &i.to_string())).collect() };
    let (types, columns) = (each("CREATE TYPE p# AS (x int);"), each(", f# p#"));
    let views = each("CREATE VIEW v# AS SELECT id FROM t;");
    loaded(&format!(
        "{types} CREATE TYPE e AS ENUM ('a'); CREATE TABLE t (id int{columns});
        CREATE VIEW w AS SELECT id FROM t; ALTER TYPE e ADD VALUE 'b'; {views}"
    ))
}

fn steps_between_views(n: usize) -> Measured {
    let steps = [
        ("types", "CREATE TYPE pair# AS (l int, r text);"),
        ("domains", "CREATE DOMAIN d# AS text; DROP DOMAIN d#;"),
        ("paths", "CREATE SCHEMA s#; SET search_path TO s#, public;"),
        ("indexes", "CREATE INDEX i# ON t (id); DROP INDEX i#;"),
        (
            "renames",
            "CREATE TABLE a# (id int); ALTER TABLE a# RENAME TO b#;",
        ),
        ("sequences", "DROP SEQUENCE IF EXISTS q#;"),
        ("extensions", "DROP EXTENSION IF EXISTS q#;"),
        (
            "enum values",
            "ALTER TYPE e ADD VALUE 'x#'; CREATE TABLE public.r# (k public.e);",
        ),
        (
            "values of a nested enum",
            "ALTER TYPE nested ADD VALUE 'x#'; CREATE TABLE public.r# (k holder);",
        ),
    ];
    let script = |step: &str| {
        let each = format!("{step} CREATE VIEW public.v# AS SELECT id FROM t;");
        let steps: String = (0..n).map(|i| each.replace('#', &i.to_string())).collect();
        format!(
            "CREATE TABLE t (id int); CREATE TYPE e AS ENUM ('a');
            CREATE TYPE nested AS ENUM ('a'); CREATE TYPE holder AS (k nested); {steps}"
        )
    };
    (steps.iter())
        .flat_map(|(name, step)| {
            loaded(&script(step))
                .into_iter()
                .map(|(_, time)| (*name, time))
        })
        .collect()
}

fn migrated(n: usize) -> Measured {
    let columns: Vec<String> = (0..n)
        .map(|i| format!("c{i} TIMESTAMP(3) CHECK (true)"))
        .collect();
    let options = "SECURITY INVOKER ".repeat(n);
    let grantees: Vec<String> = (0..n).map(|i| format!("r{i}")).collect();
    let statements = [
        (
            "columns",
            format!("CREATE TABLE t ({})", columns.join(", ")),
        ),
        (
            "words",
            format!("CREATE FUNCTION f() {options} SECURITY DEFINER"),
        ),
        (
            "privileges",
            format!("CREATE ROLE r {}", "SUPERUSER ".repeat(n)),
        ),
        (
            "grantees",
            format!("GRANT ALL ON t TO {}", grantees.join(", ")),
        ),
        (
            "actions",
            actions(n, |i| format!("ADD c{i} INT NOT NULL DEFAULT f({i})")),
        ),
        (
            "unparsed actions",
            actions(n, |i| format!("ALTER c{i} TYPE TEXT COLLATE x")),
        ),
        (
            "referenced",
            actions(n, |i| format!("ADD FOREIGN KEY (c) REFERENCES r{i} (id)")),
        ),
        (
            "options",
            format!("REINDEX ({}) TABLE t", "CONCURRENTLY off, ".repeat(n)),
        ),
    ];
    let time = |sql: &str| best(|| migrations::check("", &[sql]));
    statements.map(|(name, sql)| (name, time(&sql))).to_vec()
}

fn within_linear(small: Duration, large: Duration) -> bool {
    large < small * 32 + Duration::from_millis(20)
}

fn ctes(n: usize) -> Measured {
    let ctes: Vec<String> = (0..n)
        .map(|i| format!("c{i} AS (SELECT id, name FROM users)"))
        .collect();
    editor(&format!("WITH {} SELECT u.id FROM c0 u", ctes.join(", ")))
}

fn starred_relations(n: usize) -> Measured {
    let each = |part: fn(usize) -> String, by: &str| (0..n).map(part).collect::<Vec<_>>().join(by);
    let named = each(|i| format!("c{i} AS (SELECT id FROM users)"), ", ");
    let stars = each(|i| format!("d{i}.*"), ", ");
    let derived = each(|i| format!("(SELECT * FROM c{i}) d{i}"), ", ");
    let parsed = parse(
        &format!("WITH {named}, r AS (SELECT {stars} FROM {derived}) SELECT 1 FROM r"),
        "postgres",
    );
    vec![("stars", best(|| parsed.result_stars()))]
}

fn whens(n: usize) -> Measured {
    let whens: Vec<String> = (0..n)
        .map(|i| format!("WHEN u.id = {i} THEN lower(u.name)"))
        .collect();
    editor(&format!(
        "SELECT CASE {} END, u.id FROM users u",
        whens.join(" ")
    ))
}

fn whens_on_distinct_columns(n: usize) -> Measured {
    let whens: Vec<String> = (0..n)
        .map(|i| format!("WHEN w.c{i} IS NULL THEN 0"))
        .collect();
    editor(&format!(
        "SELECT CASE {} ELSE 1 END, u.id FROM users u, wide w",
        whens.join(" ")
    ))
}

fn nested_subqueries(n: usize) -> Measured {
    let open = "(SELECT id, name FROM ".repeat(n);
    let close: String = (0..n).map(|i| format!(") AS s{i}")).collect();
    editor(&format!("SELECT u.id FROM {open}users{close} u"))
}

fn statements(n: usize) -> Measured {
    editor(&("SELECT a.id FROM users a; ".repeat(n) + "SELECT u.id FROM users u"))
}

fn operator_chains(n: usize) -> Measured {
    let sum = vec!["u.id"; n].join(" + ");
    let text = vec!["u.name"; n].join(" || ");
    editor(&format!("SELECT {sum}, {text}, u.id FROM users u"))
}

fn chain(first: &str, next: &str, n: usize) -> String {
    format!("{first}{}", next.repeat(n))
}

fn comparison_chains(n: usize) -> Measured {
    let equal = chain("u.id = 1", " = u.active", n);
    let any = chain("u.active", " = ANY(ARRAY[u.active])", n);
    let listed = chain("u.active", " IN (true, u.active)", n);
    checked(
        &format!("SELECT {equal}, {equal}, {any}, {listed} FROM users u"),
        &EDITOR_SCHEMA,
    )
}

fn comparison_chains_in_where(n: usize) -> Measured {
    let equal = chain("u.id = 1", " = u.active", n);
    let listed = chain("u.active", " IN (true, u.active)", n);
    let between = chain("u.active", " BETWEEN false AND u.active", n);
    checked(
        &format!("SELECT u.id FROM users u WHERE ({equal}) IS NOT NULL AND ({listed}) IS NOT NULL AND ({between}) IS NOT NULL"),
        &EDITOR_SCHEMA,
    )
}

fn placeholder_chains(n: usize) -> Measured {
    let params =
        |operator: &str| -> String { (1..=n).map(|i| format!(" {operator} ${i}")).collect() };
    let sql = format!(
        "SELECT u.id{}, u.name{}, u.active{}, COALESCE(u.id{}), GREATEST(u.id{}) FROM users u",
        params("+"),
        params("||"),
        params("="),
        params(","),
        params(",")
    );
    let schema = Some(&**EDITOR_SCHEMA);
    vec![("params", best(|| analyze_params(&sql, "postgres", schema)))]
}

fn syntax_chains(n: usize) -> Measured {
    let zones: String = (1..=n).map(|i| format!(" AT TIME ZONE ${i}")).collect();
    let trims = nested("trim(both $1 from ", "u.name", ")", n);
    let parts = nested("substring(", "u.name", " from $1 for 2)", n);
    let placed = nested("overlay(", "u.name", " placing $1 from 1)", n);
    let found = nested("(", "u.name", " LIKE $1)", n);
    let schema = Some(&**EDITOR_SCHEMA);
    let mut measured = Vec::new();
    for sql in [format!("now(){zones}"), trims, parts, placed, found] {
        let sql = format!("SELECT {sql} FROM users u");
        measured.push(("params", best(|| analyze_params(&sql, "postgres", schema))));
        measured.extend(checked(&sql, &EDITOR_SCHEMA));
    }
    measured
}

fn nested(open: &str, inner: &str, close: &str, n: usize) -> String {
    format!("{}{inner}{}", open.repeat(n), close.repeat(n))
}

fn proven_chains(n: usize) -> Measured {
    let text = chain("u.name", " || u.name", n);
    checked(
        &format!(
            "SELECT {text}, {text} FROM users u WHERE ({text}) IS NOT NULL AND ({text}) <> ''"
        ),
        &EDITOR_SCHEMA,
    )
}

fn boolean_chains(n: usize) -> Measured {
    let terms: Vec<String> = (0..n).map(|i| format!("w.c{i} = {i}")).collect();
    editor(&format!(
        "SELECT {}, {}, u.id FROM users u, wide w",
        terms.join(" OR "),
        terms.join(" AND ")
    ))
}

fn enum_narrowing(n: usize) -> Measured {
    let labels: Vec<String> = (0..n).map(|i| format!("'l{i}'")).collect();
    let labels = labels.join(", ");
    let (schema, _) = load_schema_with_skipped(
        &format!("CREATE TYPE e AS ENUM ({labels}); CREATE TABLE t (m e NOT NULL, k e NOT NULL);"),
        "postgres",
    );
    let sql =
        format!("SELECT m FROM t WHERE m IN ({labels}) AND m <> 'l0' AND (m = 'l1' OR m = k)");
    checked(&sql, &schema)
}

fn or_chains(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE users (id INT PRIMARY KEY, age INT);
         CREATE TABLE orders (id INT PRIMARY KEY, user_id INT REFERENCES users (id));",
        "postgres",
    );
    let ages: Vec<String> = (0..n).map(|i| format!("u.age = {i}")).collect();
    let exists: Vec<String> = (0..n)
        .map(|i| format!("EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND o.id = {i})"))
        .collect();
    let sql = format!(
        "SELECT u.id FROM users u WHERE ({}) AND ({})",
        ages.join(" OR "),
        exists.join(" OR ")
    );
    checked(&sql, &schema)
}

fn unread_statements(n: usize) -> Measured {
    let unread = "SELECT u.id FROM users u; ALTER SEQUENCE s OWNED BY users.id; ".repeat(n);
    checked(&format!("{unread} SELEC 1"), &EDITOR_SCHEMA)
}

fn row_locks(n: usize) -> Measured {
    let each =
        |part: &dyn Fn(usize) -> String, by: &str| (0..n).map(part).collect::<Vec<_>>().join(by);
    checked(
        &format!(
            "SELECT u.id FROM users u {} WHERE {} FOR UPDATE OF u, {}",
            each(&|i| format!("LEFT JOIN users j{i} ON j{i}.id = u.id"), " "),
            each(&|i| format!("j{i}.id = {i}"), " AND "),
            each(&|i| format!("j{i}"), ", ")
        ),
        &EDITOR_SCHEMA,
    )
}

const KEYED: &str = "CREATE TABLE projects (tenant_id INT, id INT, PRIMARY KEY (tenant_id, id));
    CREATE TABLE tasks (tenant_id INT, id INT, project_id INT,
        FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id));";

fn correlated_keys(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(KEYED, "postgres");
    let pins =
        |count: usize| -> String { (0..count).map(|i| format!(" AND p.id = {i}")).collect() };
    let branches: Vec<String> = (0..n).map(|i| format!("t.tenant_id = {i}")).collect();
    let sql = format!(
        "SELECT p.id FROM projects p WHERE p.tenant_id = $1{} AND EXISTS (SELECT 1 FROM projects q WHERE q.id = p.id{} AND EXISTS (SELECT 1 FROM tasks t WHERE t.project_id = p.id AND ({})))",
        pins(n),
        pins(8),
        branches.join(" OR ")
    );
    checked(&sql, &schema)
}

fn rows_of_one_key(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(KEYED, "postgres");
    let query = |join: &str, rest: &str| {
        let joins: String = (0..n)
            .map(|i| {
                let rest = rest.replace("{i}", &i.to_string());
                format!(" {join} JOIN projects p{i} ON p{i}.tenant_id = t.tenant_id AND {rest}")
            })
            .collect();
        format!("SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id{joins}")
    };
    [
        ("", "p{i}.id = t.project_id"),
        ("", "p{i}.id <> t.id"),
        ("LEFT", "p{i}.id = t.project_id"),
        ("LEFT", "p{i}.id <> t.id"),
    ]
    .into_iter()
    .flat_map(|(join, rest)| checked(&query(join, rest), &schema))
    .collect()
}

fn outer_joins(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(KEYED, "postgres");
    let chain = |join: &str| {
        let joins: Vec<String> = (1..n)
            .map(|i| {
                format!(
                    "{join} JOIN tasks t{i} ON t{i}.project_id = p.id AND t{i}.id = t{}.id",
                    i - 1
                )
            })
            .collect();
        format!(
            "SELECT p.id FROM projects p JOIN tasks t0 ON t0.tenant_id = p.tenant_id {}",
            joins.join(" ")
        )
    };
    ["LEFT", "RIGHT", "FULL"]
        .into_iter()
        .flat_map(|join| checked(&chain(join), &schema))
        .collect()
}

fn outer_join_alternatives(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(KEYED, "postgres");
    let any = |row: &str| {
        let ids: Vec<String> = (0..n).map(|i| format!("{row}.id = {i}")).collect();
        ids.join(" OR ")
    };
    checked(
        &format!("SELECT p.id FROM projects p LEFT JOIN tasks t ON t.project_id = p.id WHERE ({}) AND ({})", any("t"), any("p")),
        &schema,
    )
}

fn joined_tables(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE t (id INT PRIMARY KEY, next INT NOT NULL)",
        "postgres",
    );
    let chain = |on: fn(usize) -> String| {
        let joins: String = (1..n)
            .map(|i| format!(" JOIN t t{i} ON t{i}.id = {}", on(i - 1)))
            .collect();
        checked(&format!("SELECT sum(t0.next) FROM t t0{joins}"), &schema)
    };
    let mut measured = chain(|i| format!("t{i}.next"));
    measured.extend(chain(|i| format!("abs(t{i}.next)")));
    let laterals: String = (1..n)
        .map(|i| {
            format!(
                " CROSS JOIN LATERAL (SELECT x.next FROM t x WHERE x.id = t{}.next) t{i}",
                i - 1
            )
        })
        .collect();
    let keys: String = (0..n).map(|i| format!("x{i}.id AS c{i}, ")).collect();
    let children: String = (1..n)
        .map(|i| format!(" JOIN t x{i} ON x{i}.next = x{}.next", i - 1))
        .collect();
    let side = format!("SELECT {keys}1 FROM t x0{children} WHERE x0.next = t0.id");
    measured.extend(checked(
        &format!("SELECT sum(m.next) FROM t t0 CROSS JOIN LATERAL ({side}) c JOIN t m ON m.id = c.c0 JOIN t y ON y.next = m.id"),
        &schema,
    ));
    measured.extend(checked(
        &format!("SELECT sum(t0.next) FROM t t0{laterals}"),
        &schema,
    ));
    measured
}

fn check_arms(n: usize) -> Measured {
    let columns: Vec<String> = (0..n).map(|i| format!("c{i} TEXT")).collect();
    let arms: Vec<String> = (0..n)
        .map(|i| format!("(kind = 'k{i}' AND c{i} IS NOT NULL)"))
        .collect();
    let (schema, _) = load_schema_with_skipped(
        &format!(
            "CREATE TABLE wide (id INT PRIMARY KEY, kind TEXT NOT NULL, {}, CHECK ({}))",
            columns.join(", "),
            arms.join(" OR ")
        ),
        "postgres",
    );
    checked("SELECT kind, c0, c1 FROM wide WHERE kind = 'k0'", &schema)
}

fn unnamed_checks(n: usize) -> Measured {
    let checks: Vec<String> = (0..n)
        .map(|i| format!("CHECK (kind <> 'k{i}' OR note IS NOT NULL)"))
        .collect();
    loaded(&format!(
        "CREATE TABLE t (kind TEXT NOT NULL, note TEXT, {}); ALTER TABLE t DROP CONSTRAINT t_check1;",
        checks.join(", ")
    ))
}

fn nested_composites(n: usize) -> Measured {
    let types: Vec<String> = (1..n)
        .map(|i| format!("CREATE TYPE t{i} AS (x t{});", i - 1))
        .collect();
    loaded(&format!("CREATE TYPE t0 AS (x INT); {}", types.join(" ")))
}

fn inserted_passwords(n: usize) -> Measured {
    let column = "password".repeat(16 * n);
    let rows = vec!["(md5($1))"; n].join(", ");
    let sql = format!("INSERT INTO users (\"{column}\") VALUES {rows}");
    vec![(
        "check",
        best(|| analyze_with_diagnostics(&sql, "postgres", None)),
    )]
}

fn nested_hashes(n: usize) -> Measured {
    let literal = "x".repeat(10_000);
    let value = format!("{}'{literal}'{}", "md5(".repeat(n), ")".repeat(n));
    let sql = format!("SELECT id FROM users WHERE password = {value}");
    let time = best(|| analyze_with_diagnostics(&sql, "postgres", None));
    vec![("check", time)]
}

fn rejected_values(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE t (id INT NOT NULL, st TEXT CHECK (st IN ('on', 'off')));",
        "postgres",
    );
    let rows = vec!["(NULL, 'gone')"; n].join(", ");
    let sql = format!("INSERT INTO t (id, st) VALUES {rows}");
    checked(&sql, &schema)
}

fn checked_in(dialect: &'static str, sql: &str) -> Measured {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE t (id INT NOT NULL, name TEXT NOT NULL, at TIMESTAMP NOT NULL);",
        dialect,
    );
    vec![(
        dialect,
        best(|| analyze_with_diagnostics(sql, dialect, Some(&schema))),
    )]
}

fn names_from_the_text(n: usize) -> Measured {
    let selects = vec!["SELECT count(*), id + 1 FROM t"; n].join(" UNION ALL ");
    let subqueries = vec!["(SELECT max(id) FROM t)"; n].join(", ");
    ["sqlite", "mysql"]
        .into_iter()
        .flat_map(|dialect| {
            let mut measured = checked_in(dialect, &selects);
            measured.extend(checked_in(dialect, &format!("SELECT {subqueries}")));
            measured
        })
        .collect()
}

fn literal_chains(n: usize) -> Measured {
    let sum = chain("id", " + '1'", n);
    let product = chain("id", " * '1'", n);
    let invalid = chain("id", " + 'x'", n);
    let zones = chain("at", " AT TIME ZONE '+00:00'", n);
    let mut measured = checked_in(
        "postgres",
        &format!("SELECT {sum}, {product}, {invalid} FROM t"),
    );
    measured.extend(checked_in("mysql", &format!("SELECT {zones} FROM t")));
    measured
}

fn word_operators(n: usize) -> Measured {
    let matched = chain("name", " GLOB 'a' LIKE 'b' REGEXP 'c'", n);
    let divided = chain("id", " DIV 2 * 3", 3 * n);
    let mut measured = checked_in("sqlite", &format!("SELECT {matched} FROM t"));
    measured.extend(checked_in("mysql", &format!("SELECT {divided} FROM t")));
    measured
}

fn cases_over_checks(n: usize) -> Measured {
    let each = |part: fn(usize) -> String, by: &str| (0..n).map(part).collect::<Vec<_>>().join(by);
    let columns = each(|i| format!("c{i} TEXT CHECK (c{i} IN ('a', 'b'))"), ", ");
    let (schema, _) = load_schema_with_skipped(&format!("CREATE TABLE w ({columns})"), "postgres");
    let whens = each(|i| format!("WHEN c{i} = 'a' THEN 0"), " ");
    checked(&format!("SELECT CASE {whens} END FROM w"), &schema)
}

fn sqlite_rewrites(n: usize) -> Measured {
    let is = vec!["id IS 1"; n].join(", ");
    let hex = vec!["0x1F"; n].join(", ");
    let mut measured = checked_in("sqlite", &format!("SELECT {is} FROM t"));
    measured.extend(checked_in("sqlite", &format!("SELECT {hex} FROM t")));
    measured
}

fn repeated_locks(n: usize) -> Measured {
    checked_in(
        "postgres",
        &format!("SELECT id FROM t{}", " FOR UPDATE".repeat(n)),
    )
}

fn bare_names_over_joins(n: usize) -> Measured {
    let tables: String = (0..n)
        .map(|i| format!("CREATE TABLE j{i} (k{i} INT, v{i} TEXT);"))
        .collect();
    let (schema, _) = load_schema_with_skipped(&tables, "postgres");
    let names: Vec<String> = (0..n).map(|i| format!("k{i}")).collect();
    let joins: String = (1..n).map(|i| format!(" JOIN j{i} ON true")).collect();
    checked(
        &format!("SELECT {} FROM j0{joins}", names.join(", ")),
        &schema,
    )
}

fn unknown_names_over_joins(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped("CREATE TABLE t (id INT, name TEXT)", "postgres");
    let each = |part: fn(usize) -> String| (1..n).map(part).collect::<String>();
    let joins = each(|i| format!(" JOIN t t{i} ON true"));
    let columns = each(|i| format!(", missing{i}"));
    let references = each(|i| format!(", missing{i}.id"));
    let mut measured = checked(&format!("SELECT 1{columns} FROM t{joins}"), &schema);
    measured.extend(checked(
        &format!("SELECT 1{references} FROM t{joins}"),
        &schema,
    ));
    measured
}

fn columns_added_between_views(n: usize) -> Measured {
    let steps: String = (0..n)
        .map(|i| {
            format!("ALTER TABLE t ADD COLUMN c{i} INT; CREATE VIEW v{i} AS SELECT id FROM t;")
        })
        .collect();
    loaded(&format!("CREATE TABLE t (id INT); {steps}"))
}

fn scripts_of_many_objects(n: usize) -> Measured {
    [
        ("unknown tables", "CREATE TABLE t# (id int); ALTER TABLE ext# ADD COLUMN x int;"),
        (
            "views over altered tables",
            "CREATE TABLE t# (id int); ALTER TABLE t# ADD COLUMN c int; CREATE VIEW v# AS SELECT * FROM t#;",
        ),
        ("a chain of views", "CREATE VIEW v# AS SELECT id FROM v<;"),
    ]
    .into_iter()
    .flat_map(|(name, step)| {
        let step = |i: usize| step.replace('#', &i.to_string()).replace('<', &(i - 1).to_string());
        let steps: String = (1..=n).map(step).collect();
        let measured = loaded(&format!("CREATE TABLE v0 (id int); {steps}"));
        measured.into_iter().map(move |(_, time)| (name, time))
    })
    .collect()
}

fn overloaded(n: usize) -> String {
    (0..n)
        .map(|i| format!("CREATE FUNCTION f(a t{i}) RETURNS INT LANGUAGE sql AS 'SELECT 1';"))
        .collect()
}

fn overloads(n: usize) -> Measured {
    loaded(&overloaded(n))
}

fn calls_of_overloads(n: usize) -> Measured {
    let (schema, _) = load_schema_with_skipped(&overloaded(n), "postgres");
    let calls: Vec<String> = (0..n).map(|i| format!("f({i})")).collect();
    checked(&format!("SELECT {}", calls.join(", ")), &schema)
}

#[rustfmt::skip]
const CASES: [Case; 43] = [
    Case { name: "ctes", small: 128, large: 2048, measure: ctes },
    Case { name: "whens", small: 128, large: 2048, measure: whens },
    Case { name: "whens on distinct columns", small: 128, large: 2048, measure: whens_on_distinct_columns },
    Case { name: "nested subqueries", small: 128, large: 2048, measure: nested_subqueries },
    Case { name: "statements", small: 128, large: 2048, measure: statements },
    Case { name: "unread statements", small: 128, large: 2048, measure: unread_statements },
    Case { name: "operator chains", small: 32, large: 512, measure: operator_chains },
    Case { name: "comparison chains", small: 32, large: 512, measure: comparison_chains },
    Case { name: "comparison chains in where", small: 32, large: 512, measure: comparison_chains_in_where },
    Case { name: "placeholder chains", small: 32, large: 512, measure: placeholder_chains },
    Case { name: "syntax chains", small: 2, large: 32, measure: syntax_chains },
    Case { name: "proven chains", small: 32, large: 512, measure: proven_chains },
    Case { name: "boolean chains", small: 16, large: 256, measure: boolean_chains },
    Case { name: "enum labels narrowed", small: 1024, large: 16384, measure: enum_narrowing },
    Case { name: "or chains in where", small: 48, large: 768, measure: or_chains },
    Case { name: "row locks on outer joins", small: 64, large: 1024, measure: row_locks },
    Case { name: "correlated partial keys", small: 16, large: 256, measure: correlated_keys },
    Case { name: "outer join alternatives", small: 32, large: 512, measure: outer_join_alternatives },
    Case { name: "rows of one key", small: 32, large: 512, measure: rows_of_one_key },
    Case { name: "outer joins", small: 32, large: 512, measure: outer_joins },
    Case { name: "joined tables", small: 64, large: 1024, measure: joined_tables },
    Case { name: "check arms", small: 16, large: 256, measure: check_arms },
    Case { name: "unnamed checks", small: 128, large: 2048, measure: unnamed_checks },
    Case { name: "nested composites", small: 128, large: 2048, measure: nested_composites },
    Case { name: "migrated", small: 1000, large: 16_000, measure: migrated },
    Case { name: "inserted passwords", small: 32, large: 512, measure: inserted_passwords },
    Case { name: "starred relations", small: 256, large: 4096, measure: starred_relations },
    Case { name: "nested hashes", small: 2, large: 32, measure: nested_hashes },
    Case { name: "rejected values", small: 256, large: 4096, measure: rejected_values },
    Case { name: "names from the text", small: 32, large: 512, measure: names_from_the_text },
    Case { name: "literal chains", small: 32, large: 512, measure: literal_chains },
    Case { name: "sqlite rewrites", small: 512, large: 8192, measure: sqlite_rewrites },
    Case { name: "repeated locks", small: 256, large: 4096, measure: repeated_locks },
    Case { name: "word operators", small: 20, large: 320, measure: word_operators },
    Case { name: "bare names over joins", small: 64, large: 1024, measure: bare_names_over_joins },
    Case { name: "unknown names over joins", small: 64, large: 1024, measure: unknown_names_over_joins },
    Case { name: "columns added between views", small: 128, large: 2048, measure: columns_added_between_views },
    Case { name: "scripts of many objects", small: 128, large: 2048, measure: scripts_of_many_objects },
    Case { name: "overloads", small: 1000, large: 16_000, measure: overloads },
    Case { name: "calls of overloads", small: 128, large: 2048, measure: calls_of_overloads },
    Case { name: "views over many types", small: 128, large: 2048, measure: views_over_many_types },
    Case { name: "steps between views", small: 64, large: 1024, measure: steps_between_views },
    Case { name: "cases over checks", small: 64, large: 1024, measure: cases_over_checks },
];

fn over_bound(case: &Case) -> Vec<String> {
    let small = (case.measure)(case.small);
    let slow = |runs: usize| -> Vec<String> {
        RUNS.set(runs);
        let large = (case.measure)(case.large);
        let slow = small.iter().zip(&large);
        slow.filter(|((_, small), (_, large))| !within_linear(*small, *large))
            .map(|((name, small), (_, large))| {
                format!(
                    "{} {name}: {small:?} for {}, {large:?} for {}",
                    case.name, case.small, case.large
                )
            })
            .collect()
    };
    match slow(1) {
        once if once.is_empty() => once,
        _ => slow(3),
    }
}

#[test]
fn work_grows_linearly_with_the_parts_of_a_query() {
    let slow: Vec<String> = std::thread::scope(|scope| {
        let threads: Vec<_> = CASES
            .iter()
            .map(|case| {
                let segment = std::thread::Builder::new().stack_size(16 << 20);
                segment
                    .spawn_scoped(scope, || over_bound(case))
                    .expect("a thread")
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().expect("a measuring thread"))
            .collect()
    });
    assert!(slow.is_empty(), "{slow:#?}");
}

#[test]
fn a_quadratic_pass_is_over_the_bound_and_a_linear_one_is_not() {
    let small = Duration::from_millis(10);
    assert!(within_linear(small, small * 16));
    assert!(within_linear(small, small * 31));
    assert!(!within_linear(small, small * 256));
}

#[test]
fn a_chain_of_comparisons_reads_its_first_value_once() {
    let time = |comparisons: usize| {
        let first = format!("md5(concat($1, {}))", vec!["a"; 20_000].join(", "));
        let links = [" = password IS TRUE", " = password = ANY(b)"]
            .iter()
            .cycle();
        let links: String = links.take(comparisons).copied().collect();
        let sql = format!("SELECT {first}{links}");
        let found = analyze_with_diagnostics(&sql, "postgres", None).1;
        assert!(!found.is_empty());
        best(|| analyze_with_diagnostics(&sql, "postgres", None))
    };
    let segment = std::thread::Builder::new().stack_size(16 << 20);
    let measured = segment.spawn(move || (time(1), time(400)));
    let (one, many) = measured.expect("a thread").join().expect("a time");
    assert!(many < one * 2, "{one:?} for 1, {many:?} for 400");
}
