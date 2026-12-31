//! What the analyzer's public API reads: a query's diagnostics, rule by rule, the type of
//! each column, its parameters and inference rules, and what a schema defines or skips.

use sqlty_sql::analyzer::{self, Schema};
use sqlty_sql::diagnostics::Rule;

const SCHEMA: &str = "
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers, note TEXT);
CREATE TABLE order_items (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
CREATE TABLE payments (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT UNIQUE, name TEXT NOT NULL);
CREATE TABLE tags (order_id INTEGER, label TEXT);
CREATE TABLE docs (id INTEGER PRIMARY KEY, body JSONB NOT NULL CHECK (jsonb_typeof(body) = 'object'), meta JSON);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, area CIRCLE);
CREATE TABLE states (id INTEGER PRIMARY KEY, status TEXT CHECK (status IN ('open', 'shut')), level INT CHECK (level IN (1)));
CREATE TABLE flags (id INTEGER PRIMARY KEY, code CHAR(2) CHECK (code IN ('a ', 'bc')));
CREATE TABLE dues (id INTEGER PRIMARY KEY, state CHAR(8) CHECK (state IN ('pending', 'paid')));
CREATE TABLE tagged (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, a TEXT, CHECK (kind = 'a' AND a IS NOT NULL OR kind = 'b'), CHECK (kind IN ('a', 'b') AND tagged.a IS NULL OR kind = 'c'));
CREATE VIEW tagged_view AS SELECT * FROM tagged;
CREATE FUNCTION order_count() RETURNS INT LANGUAGE sql AS 'SELECT 1';
CREATE TABLE pairs (a INTEGER REFERENCES orders, b INTEGER REFERENCES customers, PRIMARY KEY (a, b));
CREATE TABLE pair_notes (a INTEGER, b INTEGER, FOREIGN KEY (a, b) REFERENCES pairs (a, b));
CREATE TABLE warehouses (region TEXT, code TEXT, PRIMARY KEY (region, code));
CREATE TABLE shipments (from_region TEXT, from_code TEXT, to_region TEXT, to_code TEXT, FOREIGN KEY (from_region, from_code) REFERENCES warehouses, FOREIGN KEY (to_region, to_code) REFERENCES warehouses);
CREATE FUNCTION tag_count(x INT, y nope) RETURNS INT LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION all_orders() RETURNS SETOF orders LANGUAGE sql AS 'SELECT * FROM orders';
CREATE VIEW lost AS SELECT * FROM nowhere;
CREATE VIEW order_totals AS SELECT order_id, SUM(amount) AS total, unknown_fn(order_id) AS doc FROM order_items GROUP BY order_id;
CREATE TABLE audited (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE FUNCTION fill() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
CREATE TRIGGER fill BEFORE INSERT OR UPDATE ON audited FOR EACH ROW EXECUTE FUNCTION fill();
";

type Case = (&'static str, &'static str, &'static [&'static str]);

#[rustfmt::skip]
const CASES: &[Case] = &[
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id IS DISTINCT FROM NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id IS NOT DISTINCT FROM 1", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id IS NOT DISTINCT FROM NULL", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id = 1) IS NOT UNKNOWN", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.label SIMILAR TO 'a'", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.label || 'a' = 'ba'", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id = 1 OR t.label = 'a') AND (n.a = 1 OR n.a = 2)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id = 1 OR n.b = 1 OR t.label = 'a') AND (n.a = 1 OR n.a = 2)", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT (t.order_id = 1 AND t.label = 'a')", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN (SELECT order_id FROM tags) t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id IS NOT NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN (SELECT order_id FROM tags) t ON t.order_id > n.a AND p.b = n.b WHERE order_id IS NOT NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (NOT (t.order_id = 1))", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT (NOT (t.order_id > 1))", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id > 1) IS TRUE", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT ((t.order_id > 1) IS NOT TRUE)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id > 1) IS FALSE", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT ((t.order_id > 1) IS NOT FALSE)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT (t.order_id IS NULL OR t.order_id = 1)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (true AND t.order_id = 1) IS TRUE", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id = ANY (ARRAY[1])", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id BETWEEN 1 AND 2", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id NOT BETWEEN 1 AND 2", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id NOT IN (1, 2)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.order_id::text = '1'", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE -t.order_id = 1", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE lower(t.label) = 'a'", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE t.label LIKE 'a%'", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id, t.label) = (1, 'a')", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id, t.label) IS NOT NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE NOT (t.order_id = 1 AND n.a = 1)", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE (t.order_id = 1) IS NOT TRUE", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a LEFT JOIN tags t ON t.order_id > n.a AND p.b = n.b WHERE coalesce(t.order_id, 1) = 1", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("sqlite", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM tags t WHERE t.order_id = max(o.id))", &["[rejected-query] SQLite rejects aggregate functions in WHERE"]),
    ("sqlite", "SELECT o.id, (SELECT count(*) FROM tags t WHERE t.order_id < max(o.id)) AS n FROM orders o GROUP BY o.id", &[]),
    ("sqlite", "SELECT id FROM orders o WHERE EXISTS (SELECT max(o.id) FROM tags t)", &[]),
    ("sqlite", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM tags t GROUP BY t.label HAVING count(o.id) = 1)", &["[rejected-query] SQLite rejects aggregate functions in WHERE"]),
    ("sqlite", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM (SELECT label FROM tags) t GROUP BY t.label HAVING count(o.id) = 1)", &[]),
    ("sqlite", "SELECT o.id FROM orders o GROUP BY o.id HAVING EXISTS (SELECT 1 FROM tags t WHERE t.order_id = max(o.id))", &["[rejected-query] SQLite rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders WHERE EXISTS (SELECT 1 FROM tags WHERE order_id = max(customer_id))", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM tags t WHERE t.order_id = max((SELECT o.id FROM tags LIMIT 1)))", &[]),
    ("postgres", "SELECT 1 FROM payments p JOIN customers c ON NOT (p.order_id = c.id)", &["[foreign-key-mismatch] payments.order_id references orders.id, not customers.id", "[entity-mismatch] payments.order_id holds orders keys, customers.id holds customers keys"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON NOT (p.a = n.a AND lower(p.b::text) = 'x')", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a AND lower(p.b::text) = n.b::text", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a AND n.b IS NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n WHERE n.a IN (SELECT p.a FROM pairs p WHERE 3 = p.b)", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM shipments s JOIN warehouses w ON w.region = s.from_region AND w.code = s.to_code", &["[foreign-key-mismatch] shipments (from_region, from_code) and (to_region, to_code) mixed: from_region = w.region, to_code = w.code"]),
    ("postgres", "SELECT 1 FROM shipments s JOIN warehouses w ON w.region = s.from_region AND w.code = s.from_code AND w.code = s.to_code", &[]),
    ("postgres", "SELECT 1 FROM payments p JOIN tags t ON t.order_id = p.order_id", &[]),
    ("postgres", "SELECT 1 FROM orders o JOIN payments p ON o.customer_id IN (p.id)", &["[foreign-key-mismatch] orders.customer_id references customers.id, not payments.id", "[entity-mismatch] orders.customer_id holds customers keys, payments.id holds payments keys"]),
    ("postgres", "SELECT 1 FROM orders o, payments p WHERE NOT (o.customer_id IN (p.id, 3))", &["[foreign-key-mismatch] orders.customer_id references customers.id, not payments.id", "[entity-mismatch] orders.customer_id holds customers keys, payments.id holds payments keys"]),
    ("postgres", "SELECT * FROM tags JOIN payments USING (order_id) GROUP BY order_id", &["[ungrouped-column] column `tags.label` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `payments.id` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `payments.amount` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT * FROM tags JOIN (SELECT 1 AS order_id, 2 AS extra) s USING (order_id) GROUP BY order_id", &["[ungrouped-column] column `tags.label` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `s.extra` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT * FROM tags GROUP BY 3", &["[ungrouped-column] column `tags.order_id` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `tags.label` must appear in GROUP BY or be used in an aggregate function", "[position-out-of-range] GROUP BY position 3 is not in the select list (2 columns)"]),
    ("postgres", "SELECT (SELECT count(*) FROM tags t HAVING o.note IS NULL) FROM orders o", &[]),
    ("postgres", "SELECT id FROM orders, (SELECT 1 AS id)", &["[ambiguous-column] column reference `id` is ambiguous: `orders`, the subquery all have it"]),
    ("postgres", "SELECT nope FROM orders WHERE note IS NULL", &["[unknown-column] column `nope` does not exist in `orders`; did you mean `note`?"]),
    ("sqlite", "WITH a AS (SELECT 1 AS x), c AS (TABLE main.a) SELECT * FROM c", &["[unsupported-syntax] a TABLE query is not typed", "[unused-cte] CTE `a` is never read"]),
    ("sqlite", "UPDATE states SET level = 1 FROM tags WHERE tags.order_id = states.id RETURNING nope", &["[unsupported-syntax] column `nope` may come from tables joined to the target with FROM or USING, which sqlty does not read the columns of"]),
    ("postgres", "SELECT id FROM orders WHERE nope = 1 OR nope = 2", &["[unknown-column] column `nope` does not exist in `orders`; did you mean `note`?"]),
    ("postgres", "SELECT id FROM orders WHERE nope = (SELECT (1).x)", &["[unknown-column] column `nope` does not exist in `orders`; did you mean `note`?"]),
    ("postgres", "UPDATE states SET status = 'gone', level = 2 WHERE id = 1", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'", "[literal-write] `states.level` is 1, not 2"]),
    ("sqlite", "INSERT INTO states VALUES (1, 'gone', 1)", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'"]),
    ("postgres", "INSERT INTO states (id, status) VALUES (1, 'open') ON CONFLICT (id) DO UPDATE SET status = 'gone', (level) = (2)", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'", "[literal-write] `states.level` is 1, not 2"]),
    ("postgres", "UPDATE states SET (status, level) = ('gone', '7') WHERE id = 1", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'"]),
    ("sqlite", "INSERT INTO states (id, status) SELECT 1, 'gone' UNION ALL SELECT 2, 'open' EXCEPT SELECT 3, 'lost'", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'"]),
    ("postgres", "SELECT s.id FROM states s WHERE s.status IN ('gone', 'lost') AND level = 1", &["[unmatched-literal] `s.status` is never 'gone' or 'lost', so this WHERE matches no row"]),
    ("postgres", "DELETE FROM states WHERE 2 = level", &["[unmatched-literal] `states.level` is never 2, so this WHERE matches no row"]),
    ("postgres", "DELETE FROM states WHERE id = $1 OR status = $1 OR id = $2", &["[rejected-query] PostgreSQL cannot match parameter 1 types INT and TEXT"]),
    ("postgres", "DELETE FROM states WHERE id = :x OR status = :x", &["[rejected-query] PostgreSQL cannot match parameter `x` types INT and TEXT"]),
    ("postgres", "DELETE FROM states WHERE id = $1 OR level = $1", &[]),
    ("postgres", "INSERT INTO states (id, status) VALUES ($1, coalesce($1, ''))", &["[rejected-query] PostgreSQL cannot match parameter 1 types INT and TEXT"]),
    ("postgres", "INSERT INTO states (id, status) VALUES ($1, upper($1))", &["[rejected-query] PostgreSQL cannot match parameter 1 types INT and TEXT"]),
    ("postgres", "INSERT INTO states (id, status) SELECT $1, 'open' FROM orders WHERE id = $1 AND $1 = '5'", &[]),
    ("postgres", "DELETE FROM states WHERE status = $1 AND id > $3", &["[rejected-query] PostgreSQL rejects a query that skips parameter $2"]),
    ("postgres", "SELECT $2::int, $6::int, $2::int", &["[rejected-query] PostgreSQL rejects a query that skips parameters $1, $3-$5"]),
    ("duckdb", "SELECT ?1::int, ?3::int", &["[rejected-query] DuckDB rejects a query that skips parameter $2"]),
    ("sqlite", "SELECT ?1, ?3", &[]),
    ("postgres", "SELECT %s::int, $3::int", &[]),
    ("postgres", "PREPARE p(int, int) AS SELECT $2", &[]),
    ("postgres", "UPDATE flags SET code = 'a', id = 2 WHERE code IN ('bc ', 'x')", &[]),
    ("postgres", "UPDATE flags SET code = 1 WHERE true", &[]),
    ("postgres", "DELETE FROM flags WHERE code = 'b'", &["[unmatched-literal] `flags.code` is never 'b', so this WHERE matches no row"]),
    ("sqlite", "UPDATE flags SET code = 'a' WHERE true", &["[literal-write] `flags.code` is 'a ' or 'bc', not 'a'"]),
    ("postgres", "UPDATE states SET id = 2 WHERE status = 'gone' OR status IN ('open', 'lost') OR level = '2'", &[]),
    ("mysql", "SELECT id FROM states WHERE status = 'gone'", &[]),
    ("postgres", "UPDATE states SET (status, level) = (SELECT 'gone', 2) WHERE id = 1", &[]),
    ("postgres", "INSERT INTO states SELECT 1, 'gone', 1 UNION TABLE states", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'"]),
    ("postgres", "INSERT INTO states (id, status) (SELECT 1, 'gone')", &["[literal-write] `states.status` is 'open' or 'shut', not 'gone'"]),
    ("postgres", "WITH RECURSIVE t(id, s) AS (SELECT 1, 'open' UNION ALL SELECT 2, 'shut' UNION ALL SELECT id + 1, s FROM t WHERE s = 'shut' AND id < 9) SELECT id FROM t", &[]),
    ("sqlite", "SELECT id FROM states WHERE status = 'gone' AND level IN ()", &["[unmatched-literal] `states.status` is never 'gone', so this WHERE matches no row"]),
    ("postgres", "UPDATE customers SET name = NULL WHERE id = 1", &["[null-write] `customers.name` is NOT NULL, but NULL is written to it"]),
    ("postgres", "UPDATE customers SET (name, email) = (email, NULL), (name) = (SELECT 'a', 'b') WHERE id = 1", &["[rejected-query] PostgreSQL rejects column `name` set more than once", "[nullable-write] `customers.name` is NOT NULL, but `email` can be NULL", "[rejected-query] PostgreSQL rejects a subquery of 2 columns where 1 is expected"]),
    ("postgres", "UPDATE customers SET name = email WHERE email IS NOT NULL", &[]),
    ("postgres", "INSERT INTO customers (id, name) VALUES (1, (NULL)), (2, $1), (3, 'a')", &["[null-write] `customers.name` is NOT NULL, but NULL is written to it"]),
    ("postgres", "INSERT INTO order_items VALUES (1, 2, NULL::NUMERIC)", &["[null-write] `order_items.amount` is NOT NULL, but NULL is written to it"]),
    ("postgres", "INSERT INTO customers (id, name) SELECT o.id, o.note FROM orders o", &["[nullable-write] `customers.name` is NOT NULL, but `o.note` can be NULL"]),
    ("postgres", "INSERT INTO customers (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET name = excluded.name", &[]),
    ("postgres", "INSERT INTO customers (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET name = customers.email", &["[nullable-write] `customers.name` is NOT NULL, but `customers.email` can be NULL"]),
    ("postgres", "MERGE INTO customers c USING orders o ON c.id = o.id WHEN MATCHED AND o.note IS NULL THEN DELETE WHEN MATCHED THEN UPDATE SET name = o.note WHEN NOT MATCHED THEN INSERT (id, name) VALUES (o.id, NULL)", &["[null-write] `customers.name` is NOT NULL, but NULL is written to it"]),
    ("postgres", "MERGE INTO customers c USING orders o ON c.id = o.id WHEN MATCHED AND o.note IS NOT NULL THEN UPDATE SET name = o.note WHEN NOT MATCHED AND o.note IS NOT NULL THEN INSERT (id, name) VALUES (o.id, o.note) WHEN NOT MATCHED THEN INSERT (id, name) VALUES (o.id, o.note)", &["[nullable-write] `customers.name` is NOT NULL, but `o.note` can be NULL"]),
    ("postgres", "WITH s AS (SELECT * FROM unnest(%s::int[], %s::text[]) AS i(id, v)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT id, note, nullif(%s::text, 'x') AS v FROM orders) UPDATE customers c SET name = s.note FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.note` can be NULL"]),
    ("postgres", "WITH s AS (SELECT id, note, nullif(%s::text, 'x') AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT CASE WHEN id = %s THEN 'x' END AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT (SELECT note FROM orders WHERE id = %s) AS v) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT nullif(%s::text, 'x') AS v, max(id) AS n FROM orders) UPDATE customers c SET name = s.v, id = s.n FROM s WHERE c.id = 1", &["[nullable-write] `customers.id` is NOT NULL, but `s.n` can be NULL"]),
    ("postgres", "WITH s AS (SELECT %s IN (SELECT note FROM orders) AS v) UPDATE customers c SET name = s.v::text FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v::TEXT` can be NULL"]),
    ("postgres", "INSERT INTO customers (id, name) (WITH s AS (SELECT id, note FROM orders) SELECT 1, %s UNION SELECT s.id, s.note FROM s)", &["[nullable-write] `customers.name` is NOT NULL, but `s.note` can be NULL"]),
    ("postgres", "INSERT INTO customers (id, name) SELECT id, name FROM customers UNION ALL VALUES (1, nullif('a', 'a')) UNION ALL TABLE audited", &["[nullable-write] `customers.name` is NOT NULL, but `nullif('a', 'a')` can be NULL"]),
    ("postgres", "UPDATE customers SET name = email || %s WHERE id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `email || %s` can be NULL"]),
    ("postgres", "UPDATE customers c SET name = (SELECT max(n) FROM unnest(string_to_array(c.name, %s)) AS n) WHERE id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `(SELECT max(n) FROM UNNEST(string_to_array(c.name, %s)) AS n)` can be NULL"]),
    ("postgres", "WITH t AS (SELECT 1), s AS (SELECT CASE WHEN EXISTS (SELECT note FROM orders WHERE note = 'x') THEN nullif(%s::text, 'x') ELSE 'a' END AS v) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[unused-cte] CTE `t` is never read"]),
    ("postgres", "WITH s AS (SELECT %s IN (SELECT name FROM customers) AS v) UPDATE customers c SET name = s.v::text FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT (%s::text[])[1] AS v FROM customers) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT (%s::text[])[customer_id] AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT (ARRAY['a'])[%s] AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT (%s::text[])[length(note)] AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT jsonb_extract_path_text(%s::jsonb, note) AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT jsonb_extract_path_text(%s::jsonb, 'a') AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT %s::jsonb ->> 'a' AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT to_jsonb(id) ->> %s AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT e.value ->> 'a' AS v FROM jsonb_array_elements(%s::jsonb) AS e) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT nullif(e.value ->> 'a', '') AS v FROM jsonb_array_elements(%s::jsonb) AS e WHERE e.value ->> 'a' IS NOT NULL) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT nullif(lower(note), '') AS v FROM orders WHERE lower(note) IS NOT NULL AND id = %s) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT (ARRAY(SELECT %s::text))[1] AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT jsonb_build_object('a', %s::text) ->> 'a' AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT coalesce(%s::jsonb, '{}') ->> 'a' AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT jsonb_agg(e.value) ->> 0 AS v FROM jsonb_each(%s::jsonb) AS e GROUP BY e.key) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT nullif(note IS NULL OR %s, true)::text AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT nullif(unk(note), '') AS v FROM orders WHERE id = %s) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[unknown-function] function `unk` is not known to sqlty, so its result is untyped", "[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT nullif(unk(%s), '') AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[unknown-function] function `unk` is not known to sqlty, so its result is untyped"]),
    ("postgres", "WITH s AS (SELECT j.n::text AS v FROM JSON_TABLE(%s::jsonb, '$[*]' COLUMNS (n FOR ORDINALITY)) AS j) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "UPDATE customers c SET name = o.note FROM orders o JOIN orders x ON o.id = x.id AND o.note = %s WHERE c.id = o.id", &[]),
    ("postgres", "WITH s AS (SELECT u.v FROM unnest(ARRAY[%s::text[]]) AS u(v)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT u.v FROM unnest(ARRAY[ARRAY['a'], %s]) AS u(v)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "UPDATE customers c SET name = to_jsonb(o) ->> 'note' FROM orders o WHERE c.id = o.customer_id AND o.id = %s", &["[nullable-write] `customers.name` is NOT NULL, but `to_jsonb(o) ->> 'note'` can be NULL"]),
    ("postgres", "WITH s AS (SELECT nullif(coalesce(note, 'a'), 'a') AS v FROM orders WHERE id = %s) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT %s::jsonb ->> note AS v FROM orders) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT u.v AS v FROM unnest(ARRAY['a'], %s::int[]) AS u(v, n)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT u.v AS v FROM unnest(ARRAY['a', NULL], %s::int[]) AS u(v, n)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &["[nullable-write] `customers.name` is NOT NULL, but `s.v` can be NULL"]),
    ("postgres", "WITH s AS (SELECT j.v AS v FROM JSON_TABLE(%s::jsonb, '$[*]' COLUMNS (v text PATH '$.v')) AS j) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT x.v AS v FROM XMLTABLE('/r' PASSING %s::xml COLUMNS v text PATH 'v') AS x) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT r.v AS v FROM LATERAL jsonb_to_record(%s::jsonb) AS r(v text)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "WITH s AS (SELECT r.v AS v FROM jsonb_to_record(%s::jsonb) AS r(v text)) UPDATE customers c SET name = s.v FROM s WHERE c.id = 1", &[]),
    ("postgres", "INSERT INTO customers (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET name = customers.email WHERE customers.email IS NOT NULL", &[]),
    ("postgres", "INSERT INTO customers (id, name) SELECT id, name FROM customers UNION ALL SELECT 2, 'a' UNION ALL SELECT 3, NULL", &["[null-write] `customers.name` is NOT NULL, but NULL is written to it"]),
    ("postgres", "UPDATE customers SET name = s.n FROM (VALUES ($1, $2)) AS s(id, n) WHERE s.id = customers.id", &[]),
    ("postgres", "MERGE INTO customers c USING (VALUES ($1, $2)) AS s(id, n) ON c.id = s.id WHEN MATCHED THEN UPDATE SET name = s.n", &[]),
    ("postgres", "INSERT INTO customers (id, name) SELECT id, n FROM unnest($1::int[], $2::text[]) AS s(id, n)", &[]),
    ("postgres", "UPDATE audited SET name = NULL WHERE id = 1", &[]),
    ("postgres", "INSERT INTO audited VALUES (1, NULL) ON CONFLICT (id) DO UPDATE SET name = NULL", &[]),
    ("postgres", "MERGE INTO audited a USING orders o ON a.id = o.id WHEN MATCHED THEN UPDATE SET name = NULL WHEN NOT MATCHED THEN INSERT VALUES (o.id, NULL)", &[]),
    ("sqlite", "UPDATE customers SET name = NULL WHERE id = 1", &[]),
    ("sqlite", "WITH a AS (SELECT label FROM c), b AS (SELECT label FROM c), c AS (SELECT label FROM tags) SELECT a.label FROM a CROSS JOIN b", &[]),
    ("sqlite", "WITH a AS (SELECT x FROM b), b AS (SELECT x FROM a) SELECT x FROM a", &["[unknown-table] table `a` is not defined in the schema"]),
    ("postgres", "UPDATE states SET status = 'shut', level = level, id = 2 WHERE id = 1", &[]),
    ("mysql", "UPDATE states SET status = 'gone' WHERE id = 1", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount), SUM(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[fanout-aggregate] SUM(p.amount) aggregates payments, whose rows repeat once per order_items row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT SUM(LENGTH(t.label)) FROM orders o JOIN tags t ON t.order_id = o.id JOIN tags u ON u.label = t.label", &["[unproven-join] the join of t and u matches no primary or unique key, so how often it repeats their rows is unknown"]),
    ("postgres", "SELECT COUNT(*) FROM orders o JOIN order_items i USING (id) GROUP BY ALL", &["[entity-mismatch] orders.id holds orders keys, order_items.id holds order_items keys"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o, order_items i, payments p WHERE (i.order_id = o.id AND p.order_id = o.id) AND 1 = o.id GROUP BY 1", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, MAX(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id, i.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = (SELECT MAX(id) FROM payments) GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON o.id = i.order_id JOIN payments p ON p.id = o.customer_id + 1 GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.total) FROM orders o JOIN (SELECT DISTINCT order_id, amount AS total FROM payments) d ON d.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.total) FROM orders o JOIN (SELECT DISTINCT ON (order_id) order_id, amount AS total FROM payments) d ON d.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.total) FROM orders o JOIN (SELECT order_id, SUM(amount) AS total FROM payments GROUP BY 1) d ON d.order_id = o.id JOIN order_items i ON i.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.total) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.total) FROM orders o JOIN (SELECT order_id AS oid, SUM(amount) AS total FROM payments GROUP BY oid) d ON d.oid = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN (SELECT p.id, p.amount FROM payments p) d ON d.id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.total) FROM orders o JOIN (SELECT order_id, SUM(amount) AS total FROM payments GROUP BY ROLLUP (order_id)) d ON d.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(t.total) FROM orders o JOIN order_totals t ON t.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN orders o2 ON o2.id = i.order_id GROUP BY o.id", &[]),
    ("postgres", "SELECT * FROM orders o JOIN customers o ON o.id = o.id", &["[duplicate-alias] table name `o` is specified more than once"]),
    ("postgres", "SELECT *", &["[rejected-query] PostgreSQL rejects `SELECT *` with no FROM: it selects no columns"]),
    ("sqlite", "SELECT EXTRACT(YEAR FROM '2024-01-01')", &["[rejected-query] SQLite has no EXTRACT; use strftime"]),
    ("postgres", "SELECT (o).* FROM orders o", &[]),
    ("postgres", "VALUES (1, 2) UNION ALL VALUES (3, 4)", &[]),
    ("postgres", "TABLE orders UNION TABLE orders", &[]),
    ("postgres", "SELECT * FROM order_totals", &["[unsupported-syntax] view column `order_totals.doc` is not typed by the view's query"]),
    ("postgres", "SELECT * FROM shapes", &[]),
    ("postgres", "SELECT o.* FROM orders o GROUP BY o.id", &[]),
    ("postgres", "SELECT o FROM orders o GROUP BY o.note", &["[ungrouped-column] column `o.*` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT * FROM orders GROUP BY note", &["[ungrouped-column] column `orders.id` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `orders.customer_id` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT c.* FROM orders o JOIN customers c ON c.id = o.customer_id GROUP BY o.id", &["[ungrouped-column] column `c.id` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `c.email` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `c.name` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "INSERT INTO tags VALUES (1, 'a', 2)", &["[insert-value-count] INSERT into `tags` gives 3 values for 2 columns"]),
    ("postgres", "INSERT INTO tags (order_id) VALUES (1, 2)", &["[insert-value-count] INSERT into `tags` gives 2 values for 1 column"]),
    ("postgres", "INSERT INTO tags (order_id, label) SELECT id FROM orders", &["[insert-value-count] INSERT into `tags` gives 1 value for 2 columns"]),
    ("postgres", "UPDATE orders SET (note, customer_id) = ('x', 1) WHERE id = 1 RETURNING *", &[]),
    ("postgres", "UPDATE orders o SET note = c.name FROM customers c WHERE c.id = o.customer_id AND c.nope = 1", &["[unknown-column] column `nope` does not exist in `c`"]),
    ("postgres", "DELETE FROM orders o USING customers c WHERE c.id = o.customer_id RETURNING o.*", &[]),
    ("postgres", "INSERT INTO orders (id, customer_id) VALUES (1, 2) ON CONFLICT (id) DO UPDATE SET (note, customer_id) = (EXCLUDED.note, 3)", &[]),
    ("postgres", "SELECT * FROM orders o JOIN customers c ON c.id = o.id", &["[entity-mismatch] customers.id holds customers keys, orders.id holds orders keys"]),
    ("postgres", "SELECT * FROM orders o JOIN payments p ON p.order_id = o.customer_id", &["[foreign-key-mismatch] payments.order_id references orders.id, not orders.customer_id", "[entity-mismatch] payments.order_id holds orders keys, orders.customer_id holds customers keys"]),
    ("postgres", "SELECT * FROM orders o WHERE o.customer_id IN (SELECT id FROM payments)", &["[foreign-key-mismatch] orders.customer_id references customers.id, not payments.id", "[entity-mismatch] orders.customer_id holds customers keys, payments.id holds payments keys"]),
    ("duckdb", "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 3) SELECT n FROM t", &["[unsupported-syntax] a VALUES list is not typed"]),
    ("postgres", "WITH RECURSIVE t(n) AS ((SELECT 1 UNION SELECT 2) UNION ALL SELECT n + 1 FROM t WHERE n < 3) SELECT n FROM t", &[]),
    ("postgres", "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 3) SELECT n FROM t", &[]),
    ("duckdb", "SELECT 1 AS n UNION ALL VALUES (2)", &["[unsupported-syntax] a VALUES list is not typed"]),
    ("postgres", "SELECT 1 AS n UNION ALL (SELECT 2)", &[]),
    ("postgres", "SELECT id FROM orders UNION TABLE orders", &["[set-column-count] each UNION branch must return 1 column, this one returns 3"]),
    ("postgres", "SELECT o.note FROM orders o ORDER BY note, nope", &["[unknown-column] column `nope` does not exist in `o`; did you mean `note`?"]),
    ("postgres", "SELECT note AS n FROM orders ORDER BY n, 1", &[]),
    ("postgres", "SELECT unknown_fn(1).* FROM orders", &["[unknown-function] function `unknown_fn` is not known to sqlty, so its result is untyped"]),
    ("mysql", "UPDATE orders o JOIN customers c ON c.id = o.customer_id SET o.note = c.name, nope = 1", &["[unknown-column] column `nope` does not exist in `o`, `c`; did you mean `note`?", "[missing-where] `UPDATE` without `WHERE` changes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("mysql", "DELETE o, c FROM orders o JOIN customers c ON c.id = o.customer_id WHERE c.nope = 1", &["[unknown-column] column `nope` does not exist in `c`"]),
    ("mysql", "INSERT INTO tags (order_id, label) VALUES (1, 'a') ON DUPLICATE KEY UPDATE label = VALUES(label)", &[]),
    ("mysql", "INSERT INTO tags SET order_id = 1, nope = 2", &["[unknown-column] column `nope` does not exist in `tags`"]),
    ("mysql", "INSERT INTO tags VALUES (1)", &["[insert-value-count] INSERT into `tags` gives 1 value for 2 columns"]),
    ("sqlite", "INSERT INTO tags VALUES (1, 'a'), (2)", &["[rejected-query] SQLite rejects VALUES rows of different lengths", "[insert-value-count] INSERT into `tags` gives 1 value for 2 columns"]),
    ("postgres", "SELECT id, note FROM orders UNION SELECT id FROM customers", &["[set-column-count] each UNION branch must return 2 columns, this one returns 1"]),
    ("postgres", "SELECT (SELECT id FROM orders EXCEPT SELECT id, name FROM customers)", &["[set-column-count] each EXCEPT branch must return 1 column, this one returns 2"]),
    ("postgres", "SELECT * FROM tags UNION SELECT order_id, label FROM tags UNION SELECT * FROM nowhere", &["[unknown-table] table `nowhere` is not defined in the schema"]),
    ("postgres", "INSERT INTO tags (nope) VALUES (1)", &["[unknown-column] column `nope` does not exist in `tags`"]),
    ("postgres", "INSERT INTO orders AS o (id, customer_id) VALUES (1, 2) ON CONFLICT (id) DO UPDATE SET note = EXCLUDED.note WHERE o.nope = 1 RETURNING o.id", &["[unknown-column] column `nope` does not exist in `o`; did you mean `note`?"]),
    ("postgres", "INSERT INTO orders (id, customer_id, note) VALUES (1, 2, 'x') ON CONFLICT DO NOTHING RETURNING note", &[]),
    ("postgres", "INSERT INTO orders (id, customer_id) SELECT 1, 2 RETURNING *", &[]),
    ("postgres", "WITH a AS (SELECT 1 AS x) TABLE a", &[]),
    ("postgres", "WITH a AS (SELECT 1 AS x) SELECT 1 UNION TABLE a", &[]),
    ("postgres", "WITH a AS (SELECT 1 AS x) SELECT x FROM a UNION TABLE public.a", &["[unknown-table] table `public.a` is not defined in the schema"]),
    ("postgres", "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r WHERE n < 3) SELECT 1", &["[unused-cte] CTE `r` is never read"]),
    ("postgres", "WITH gone AS (DELETE FROM tags RETURNING order_id) SELECT 1", &["[missing-where] `DELETE` without `WHERE` removes every row of `tags`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("postgres", "WITH c AS (SELECT 1 AS x) SELECT (WITH c AS (SELECT 2 AS x) SELECT x FROM c)", &["[unused-cte] CTE `c` is never read"]),
    ("postgres", "WITH generate_series AS (SELECT 1 AS n) SELECT * FROM generate_series(1, 3)", &["[unused-cte] CTE `generate_series` is never read"]),
    ("postgres", "WITH a AS (SELECT 1 AS x) SELECT x FROM public.a", &["[unknown-table] table `public.a` is not defined in the schema", "[unused-cte] CTE `a` is never read"]),
    ("postgres", "WITH v AS (SELECT 1) INSERT INTO tags (order_id) VALUES (1) RETURNING *", &["[unused-cte] CTE `v` is never read"]),
    ("postgres", "MERGE INTO orders o USING customers c ON c.id = o.customer_id WHEN MATCHED THEN UPDATE SET note = c.name", &[]),
    ("postgres", "UPDATE orders SET note = 'x' WHERE note IS NOT NULL RETURNING note", &[]),
    ("postgres", "DELETE FROM orders WHERE note IS NOT NULL RETURNING note", &[]),
    ("postgres", "SELECT * FROM orders o JOIN customers c ON o.customer_id = c.id AND c.id = o.id", &["[entity-mismatch] customers.id holds customers keys, orders.id holds orders keys"]),
    ("postgres", "SELECT * FROM orders o, customers c WHERE c.id = o.id", &["[entity-mismatch] customers.id holds customers keys, orders.id holds orders keys"]),
    ("postgres", "SELECT * FROM orders o JOIN payments p ON (p.id = o.id)", &["[entity-mismatch] payments.id holds payments keys, orders.id holds orders keys"]),
    ("postgres", "SELECT * FROM order_items i JOIN payments p USING (order_id)", &[]),
    ("postgres", "SELECT * FROM orders o JOIN payments p ON p.order_id = o.id WHERE p.id IN (SELECT o.customer_id FROM orders)", &["[foreign-key-mismatch] orders.customer_id references customers.id, not payments.id", "[entity-mismatch] payments.id holds payments keys, orders.customer_id holds customers keys"]),
    ("postgres", "SELECT o.id, MAX(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id, p.id", &[]),
    ("postgres", "SELECT o.id, MAX(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id, p.order_id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.amount > 0 AND p.id = 5 GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND 5 = p.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = (SELECT MAX(x.id) FROM payments x WHERE x.order_id = o.id) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = (SELECT MAX(x.id) FROM payments x WHERE x.order_id = p.order_id) GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = abs(-1) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = abs(o.customer_id) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = abs(i.id) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = o.customer_id + i.id GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = COALESCE(o.id, (SELECT MAX(x.id) FROM payments x WHERE x.order_id = o.id)) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = random() GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND 1 = 1 GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("mysql", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = RAND() GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("mysql", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = UUID() GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("sqlite", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = randomblob(8) GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = to_jsonb(p.*)::text::int GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = abs(p.order_id) GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = COALESCE(o.id, (SELECT MAX(id) FROM customers)) GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = COALESCE(o.id, o.nope) GROUP BY o.id", &["[unknown-column] column `nope` does not exist in `o`; did you mean `note`?", "[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id AND p.id = abs(nope) GROUP BY o.id", &["[unknown-column] column `nope` does not exist in `o`, `i`, `p`; did you mean `note`?", "[fanout-aggregate] SUM(i.amount) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT (SELECT COUNT(o.id) FROM orders o JOIN payments p ON p.order_id = o.id AND p.id = abs(c.id)) FROM customers c", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount + (SELECT 1)), SUM((p.amount)) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount + (SELECT 1)) aggregates order_items, whose rows repeat once per payments row", "[fanout-aggregate] SUM((p.amount)) aggregates payments, whose rows repeat once per order_items row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON (i.order_id) = o.id JOIN (SELECT order_id FROM payments) USING (order_id) GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p USING (amount) GROUP BY o.id", &["[unproven-join] the join of order_items and payments matches no primary or unique key, so how often it repeats their rows is unknown"]),
    ("postgres", "SELECT o.id, SUM(d.t) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT order_id, SUM(amount) t FROM payments GROUP BY ALL) d ON d.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.t) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT p.order_id, p.amount FROM payments p JOIN orders x ON x.id = p.order_id) d ON d.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.amount) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.t) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT p.order_id, SUM(p.amount) AS t FROM payments p GROUP BY order_id) d ON d.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.t) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT count(o.id) FROM (SELECT id, customer_id FROM orders) o JOIN (SELECT id FROM customers) c ON c.id = o.customer_id CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id) p", &["[fanout-aggregate] count(o.id) aggregates o, whose rows repeat once per p row"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id AND y.id = abs(o.id)) p", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id) p CROSS JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id AND x.id > p.amount LIMIT 1) l", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT x.id AS item FROM order_items x WHERE x.order_id = o.id LIMIT 1) t JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT customer_id AS item FROM orders x WHERE o.id = x.id) t JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN (SELECT id AS item FROM order_items LIMIT 1) t JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT count(c.id) FROM customers c CROSS JOIN orders o CROSS JOIN LATERAL (SELECT to_jsonb(o)::text AS code LIMIT 1) t JOIN warehouses w ON w.region = c.name AND w.code = t.code", &["[unproven-join] the join of customers and warehouses matches no primary or unique key, so how often it repeats their rows is unknown", "[unproven-join] the join of t and warehouses matches no primary or unique key, so how often it repeats their rows is unknown"]),
    ("postgres", "SELECT o.id, avg(t.total) FROM orders o CROSS JOIN LATERAL (SELECT sum(p.amount) AS total FROM payments p WHERE p.order_id = o.id) t JOIN order_items i ON i.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT sum(t.total) FROM orders o CROSS JOIN LATERAL (SELECT sum(p.amount) AS total FROM payments p WHERE p.order_id = o.id) t", &[]),
    ("postgres", "SELECT sum(t.total) FROM orders o CROSS JOIN LATERAL (SELECT sum(p.amount) AS total FROM payments p WHERE p.order_id = o.id) t JOIN order_items i ON i.order_id = o.id", &["[fanout-aggregate] sum(t.total) aggregates t, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT count(c.id) FROM orders o JOIN customers c ON c.id = o.customer_id CROSS JOIN LATERAL (SELECT md5(to_jsonb(o.*)::text) AS code LIMIT 1) t", &["[fanout-aggregate] count(c.id) aggregates customers, whose rows repeat once per orders row"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT x.* FROM order_items x WHERE x.order_id = o.id UNION ALL SELECT y.* FROM payments y WHERE y.order_id = o.id LIMIT 1) t JOIN order_items i ON i.order_id = o.id AND i.id = t.id", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (VALUES (o.customer_id)) t (item) JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT t.name FROM orders o JOIN customers c0 ON c0.id = o.customer_id JOIN customers c1 ON c1.id = o.customer_id JOIN customers c2 ON c2.id = o.customer_id JOIN customers c3 ON c3.id = o.customer_id JOIN customers c4 ON c4.id = o.customer_id JOIN customers c5 ON c5.id = o.customer_id JOIN customers c6 ON c6.id = o.customer_id JOIN customers c7 ON c7.id = o.customer_id JOIN customers c8 ON c8.id = o.customer_id CROSS JOIN LATERAL (SELECT c44.name) t", &["[unknown-table] `c44` is not a table or alias in the FROM clause; did you mean `c4`?"]),
    ("postgres", "SELECT t.nope FROM orders o JOIN customers c0 ON c0.id = o.customer_id JOIN customers c1 ON c1.id = o.customer_id JOIN customers c2 ON c2.id = o.customer_id JOIN customers c3 ON c3.id = o.customer_id JOIN customers c4 ON c4.id = o.customer_id JOIN customers c5 ON c5.id = o.customer_id JOIN customers c6 ON c6.id = o.customer_id JOIN customers c7 ON c7.id = o.customer_id JOIN customers c8 ON c8.id = o.customer_id CROSS JOIN LATERAL (SELECT nope) t", &["[unknown-column] column `nope` does not exist in `o`, `c0`, `c1`, `c2`, `c3`, `c4`, `c5`, `c6`, `c7`, `c8`; did you mean `note`?"]),
    ("postgres", "SELECT a.id FROM audited a WHERE EXISTS (SELECT 1 FROM orders o JOIN customers c0 ON c0.id = o.customer_id JOIN customers c1 ON c1.id = o.customer_id JOIN customers c2 ON c2.id = o.customer_id JOIN customers c3 ON c3.id = o.customer_id JOIN customers c4 ON c4.id = o.customer_id JOIN customers c5 ON c5.id = o.customer_id JOIN customers c6 ON c6.id = o.customer_id JOIN customers c7 ON c7.id = o.customer_id JOIN customers c8 ON c8.id = o.customer_id CROSS JOIN LATERAL (SELECT a.name) t WHERE t.name = o.note)", &[]),
    ("postgres", "SELECT z.note FROM orders o CROSS JOIN LATERAL (SELECT o.*) z", &[]),
    ("postgres", "SELECT orders.id FROM orders WHERE EXISTS (SELECT orders.* FROM tags t GROUP BY t.label)", &[]),
    ("postgres", "SELECT z.id FROM orders o CROSS JOIN (SELECT o.*) z", &["[unknown-table] `o` in `o.*` is not a table or alias in the FROM clause"]),
    ("sqlite", "SELECT o.id FROM orders o WHERE EXISTS (SELECT o.* FROM tags t)", &["[unknown-table] `o` in `o.*` is not a table or alias in the FROM clause"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT z.item FROM (SELECT customer_id AS item FROM orders x WHERE x.id = o.id) z) t JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT id AS item FROM order_items WHERE amount < customer_id AND current_date IS NOT NULL LIMIT 1) t JOIN order_items i ON i.order_id = o.id AND i.id = t.item", &[]),
    ("postgres", "SELECT sum(t.top) FROM orders o JOIN order_items i ON i.order_id = o.id CROSS JOIN LATERAL (SELECT max(amount) AS top FROM payments WHERE order_id = o.id) t", &["[fanout-aggregate] sum(t.top) aggregates t, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT count(n.a) FROM pair_notes n JOIN pairs p ON (p.a, p.b) = (n.a, n.b)", &[]),
    ("postgres", "SELECT count(p.a) FROM pair_notes n JOIN pairs p ON (p.a, p.b) = (n.a, n.b)", &["[fanout-aggregate] count(p.a) aggregates pairs, whose rows repeat once per pair_notes row"]),
    ("postgres", "SELECT o.id, p.a FROM orders o JOIN pairs p ON (p.a, p.b) = (1, 2)", &[]),
    ("postgres", "WITH p AS (SELECT a FROM pairs WHERE (a, b) = (1, 2)) SELECT o.id, p.a FROM orders o, p", &[]),
    ("postgres", "SELECT sum(t.top) FROM orders o CROSS JOIN LATERAL (SELECT max(amount) AS top FROM payments) t", &["[fanout-aggregate] sum(t.top) aggregates t, whose rows repeat once per orders row"]),
    ("postgres", "SELECT sum(t.top) FROM orders o CROSS JOIN LATERAL (SELECT max(id) AS top FROM (SELECT id FROM payments WHERE amount > 3) z) t", &["[fanout-aggregate] sum(t.top) aggregates t, whose rows repeat once per orders row"]),
    ("postgres", "SELECT sum(t.top) FROM orders o CROSS JOIN LATERAL (WITH z AS (SELECT id FROM payments WHERE amount > 3) SELECT max(id) AS top FROM z) t", &["[fanout-aggregate] sum(t.top) aggregates t, whose rows repeat once per orders row"]),
    ("postgres", "SELECT sum(t.top) FROM orders o CROSS JOIN LATERAL (SELECT max(note) AS top FROM payments AS z (note, a, b)) t", &["[fanout-aggregate] sum(t.top) aggregates t, whose rows repeat once per orders row"]),
    ("postgres", "SELECT o.id, j.id FROM orders o, (customers c JOIN LATERAL (SELECT c.name) x ON true) AS j", &["[cross-join] `j` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("postgres", "SELECT o.id, j.id FROM orders o, (customers c JOIN LATERAL (SELECT c.*, to_jsonb(c.*) AS doc) x ON true) AS j", &["[cross-join] `j` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("postgres", "SELECT o.id, j.id FROM orders o, (customers c JOIN generate_series(1, c.id) x ON true) AS j", &["[cross-join] `j` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("postgres", "SELECT o.id, j.id FROM orders o, (customers c JOIN LATERAL (SELECT o.note) x ON true) AS j", &[]),
    ("postgres", "SELECT c.id, j.label FROM customers c, (tags t JOIN LATERAL (SELECT email) x ON true) AS j", &[]),
    ("postgres", "SELECT sum(x.customer_id) FROM customers c CROSS JOIN LATERAL (SELECT o.id AS latest FROM orders o WHERE o.customer_id = c.id ORDER BY o.id DESC LIMIT 1) t JOIN orders x ON x.id = t.latest", &[]),
    ("postgres", "SELECT o.id, avg(t.top) FROM orders o CROSS JOIN LATERAL (SELECT max(p.amount) AS top FROM payments p WHERE p.order_id = o.id) s CROSS JOIN LATERAL (SELECT max(p.amount) AS top FROM payments p WHERE p.amount < s.top) t JOIN order_items i ON i.order_id = o.id GROUP BY o.id", &[]),
    ("postgres", "SELECT id FROM orders ORDER BY (5)", &["[position-out-of-range] ORDER BY position 5 is not in the select list (1 column)"]),
    ("postgres", "SELECT id FROM orders ORDER BY -1", &["[position-out-of-range] ORDER BY position -1 is not in the select list (1 column)"]),
    ("postgres", "SELECT id FROM orders ORDER BY 3000000000", &["[rejected-query] PostgreSQL rejects a constant in ORDER BY"]),
    ("postgres", "SELECT id FROM orders UNION SELECT id FROM customers ORDER BY 2", &["[position-out-of-range] ORDER BY position 2 is not in the select list (1 column)"]),
    ("postgres", "SELECT id, note FROM orders GROUP BY ROLLUP(id, 5)", &["[position-out-of-range] GROUP BY position 5 is not in the select list (2 columns)"]),
    ("postgres", "SELECT * FROM missing ORDER BY 9", &["[unknown-table] table `missing` is not defined in the schema"]),
    ("sqlite", "SELECT id FROM orders ORDER BY +5", &["[position-out-of-range] ORDER BY position 5 is not in the select list (1 column)"]),
    ("duckdb", "SELECT id FROM orders ORDER BY 3000000000", &["[position-out-of-range] ORDER BY position 3000000000 is not in the select list (1 column)"]),
    ("mysql", "SELECT id FROM orders ORDER BY -1", &[]),
    ("postgres", "SELECT 1 FROM (SELECT 1) AS x(a, b)", &["[column-alias-count] `x` has 1 column but 2 aliases"]),
    ("postgres", "SELECT 1 FROM (SELECT 1, 2) AS x(a)", &[]),
    ("postgres", "WITH t(a, b) AS (SELECT 1) SELECT a FROM t", &["[column-alias-count] `t` has 1 column but 2 aliases"]),
    ("postgres", "SELECT 1 FROM tags AS t(a, b, c)", &["[column-alias-count] `t` has 2 columns but 3 aliases"]),
    ("postgres", "SELECT t.a, label FROM tags AS t(a)", &[]),
    ("postgres", "SELECT order_id FROM tags AS t(a)", &["[unknown-column] column `order_id` does not exist in `t`"]),
    ("postgres", "SELECT x FROM tagged_view AS v(x)", &[]),
    ("postgres", "SELECT labl FROM tags AS t(a, lbl)", &["[unknown-column] column `labl` does not exist in `t`; did you mean `lbl`?"]),
    ("postgres", "SELECT t.* FROM tags AS t(a)", &[]),
    ("postgres", "SELECT label FROM tags AS t(label)", &["[ambiguous-column] column reference `label` is ambiguous: `t` has more than one column of that name"]),
    ("postgres", "SELECT t.a FROM tags AS t(a, a)", &["[ambiguous-column] column reference `a` is ambiguous: `t` has more than one column of that name"]),
    ("postgres", "SELECT 1 FROM tagged_view AS t(a, b, c, d)", &["[column-alias-count] `t` has 3 columns but 4 aliases"]),
    ("postgres", "SELECT 1 FROM missing AS m(a)", &["[unknown-table] table `missing` is not defined in the schema"]),
    ("postgres", "SELECT 1 FROM generate_series(1, 3) AS g(a, b)", &["[column-alias-count] `g` has 1 column but 2 aliases"]),
    ("postgres", "SELECT 1 FROM order_count() AS c(a, b)", &["[column-alias-count] `c` has 1 column but 2 aliases"]),
    ("postgres", "SELECT 1 FROM (SELECT * FROM missing) AS x(a, b)", &["[unknown-table] table `missing` is not defined in the schema"]),
    ("mysql", "SELECT 1 FROM (SELECT 1, 2) AS x(a)", &["[column-alias-count] `x` has 2 columns but 1 alias"]),
    ("sqlite", "WITH t(a) AS (SELECT 1, 2) SELECT a FROM t", &["[column-alias-count] `t` has 2 columns but 1 alias"]),
    ("duckdb", "WITH t(a, b) AS (SELECT 1) SELECT a FROM t", &[]),
    ("duckdb", "SELECT 1 FROM tags AS t(a, b, c)", &["[column-alias-count] `t` has 2 columns but 3 aliases"]),
    ("generic", "SELECT 1 FROM (SELECT 1) AS x(a, b)", &[]),
    ("postgres", "SELECT o.id, SUM(d.t) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT order_id, SUM(amount) AS t FROM payments GROUP BY 9) d ON d.order_id = o.id GROUP BY o.id", &["[position-out-of-range] GROUP BY position 9 is not in the select list (2 columns)", "[fanout-aggregate] SUM(d.t) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.t) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT order_id, SUM(amount) AS t FROM payments GROUP BY $1) d ON d.order_id = o.id GROUP BY o.id", &["[ungrouped-column] column `payments.order_id` must appear in GROUP BY or be used in an aggregate function", "[fanout-aggregate] SUM(d.t) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT DISTINCT * FROM payments) d ON d.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.amount) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN order_items i ON i.order_id = o.id CROSS JOIN (SELECT amount FROM unnest(ARRAY[1]) AS amount) d GROUP BY o.id", &[]),
    ("postgres", "SELECT o.id, SUM(d.n) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT COUNT(*) AS n FROM payments) d ON true GROUP BY o.id", &["[fanout-aggregate] SUM(d.n) aggregates d, whose rows repeat once per orders row"]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (WITH x AS (SELECT 1) SELECT id, amount FROM payments) d ON d.id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.amount) aggregates d, whose rows repeat once per order_items row", "[unused-cte] CTE `x` is never read"]),
    ("postgres", "SELECT o.id, SUM(d.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN (SELECT id, amount FROM payments UNION SELECT 1, 2) d ON d.id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(d.amount) aggregates d, whose rows repeat once per order_items row"]),
    ("postgres", "WITH c AS (SELECT DISTINCT ON (order_id) order_id, amount FROM payments) SELECT o.id, SUM(c.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN c ON c.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(c.amount) aggregates c, whose rows repeat once per order_items row"]),
    ("postgres", "SELECT o.id, SUM(o2.customer_id) FROM orders o JOIN orders o2 ON o2.customer_id = o.customer_id JOIN order_items i ON i.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(o2.customer_id) aggregates o2, whose rows repeat once per order_items row", "[unproven-join] the join of o and o2 matches no primary or unique key, so how often it repeats their rows is unknown"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id) l", &["[fanout-aggregate] count(o.id) aggregates orders, whose rows repeat once per l row"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id) p", &["[fanout-aggregate] count(o.id) aggregates orders, whose rows repeat once per p row"]),
    ("postgres", "SELECT count(o.id) FROM orders o CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id) p WHERE p.amount = 1", &[]),
    ("postgres", "SELECT count(l.id) FROM orders o CROSS JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id) l", &[]),
    ("postgres", "SELECT count(l.id) FROM orders o CROSS JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id) l CROSS JOIN LATERAL (SELECT y.amount FROM payments y WHERE y.order_id = o.id) p", &["[fanout-aggregate] count(l.id) aggregates l, whose rows repeat once per p row", "[chasm-join] orders joins l and p one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT count(c.id) FROM customers c JOIN orders o ON o.customer_id = c.id LEFT JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id) cur ON cur.id = c.id", &["[fanout-aggregate] count(c.id) aggregates customers, whose rows repeat once per orders row"]),
    ("postgres", "SELECT count(i.id) FROM orders o CROSS JOIN LATERAL (SELECT x.id FROM order_items x WHERE x.order_id = o.id) cur JOIN order_items i ON i.id = cur.id JOIN pairs p ON p.a = i.id AND p.b = o.id JOIN payments z ON z.amount = p.b JOIN pairs w ON w.a = z.id", &["[fanout-aggregate] count(i.id) aggregates order_items, whose rows repeat once per w row", "[unproven-join] the join of p and payments matches no primary or unique key, so how often it repeats their rows is unknown", "[foreign-key-mismatch] pairs.a references orders.id, not order_items.id", "[entity-mismatch] pairs.a holds orders keys, order_items.id holds order_items keys", "[foreign-key-mismatch] pairs.b references customers.id, not orders.id", "[entity-mismatch] pairs.b holds customers keys, orders.id holds orders keys", "[foreign-key-mismatch] pairs.b references customers.id, not payments.amount", "[foreign-key-mismatch] pairs.a references orders.id, not payments.id", "[entity-mismatch] pairs.a holds orders keys, payments.id holds payments keys"]),
    ("postgres", "SELECT o.id, AVG(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id, p.id", &["[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, AVG(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id, i.id", &["[fanout-aggregate] AVG(p.amount) aggregates payments, whose rows repeat once per order_items row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"]),
    ("postgres", "SELECT o.id, AVG(o.customer_id) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.id = i.id GROUP BY i.order_id", &["[ungrouped-column] column `o.id` must appear in GROUP BY or be used in an aggregate function", "[entity-mismatch] payments.id holds payments keys, order_items.id holds order_items keys"]),
    ("postgres", "SELECT o.id, SUM(i.amount + nope) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id", &["[fanout-aggregate] SUM(i.amount + nope) aggregates order_items, whose rows repeat once per payments row", "[chasm-join] orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other", "[unknown-column] column `nope` does not exist in `o`, `i`, `p`; did you mean `note`?"]),
    ("postgres", "SELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p USING (nope) GROUP BY o.id", &[]),
    ("mysql", "TABLE orders UNION TABLE orders", &[]),
    ("sqlite", "VALUES (1) UNION ALL VALUES (2)", &[]),
    ("postgres", "SELECT \"MyFn\"(1)", &["[unknown-function] function `\"MyFn\"` is not known to sqlty, so its result is untyped"]),
    ("postgres", "SELECT akeys(note::hstore) FROM orders", &["[unknown-function] function `akeys` is not known to sqlty, so its result is untyped; it comes with `CREATE EXTENSION hstore`, which the schema lacks"]),
    ("mysql", "SELECT akeys(note) FROM orders", &["[unknown-function] function `akeys` is not known to sqlty, so its result is untyped"]),
    ("mysql", "UPDATE orders SET note = 'x' WHERE akeys(note) IS NULL", &["[unknown-function] function `akeys` is not known to sqlty, so its result is untyped"]),
    ("mysql", "UPDATE orders SET note = 'x' WHERE to_tsvector(note) IS NULL", &[]),
    ("mysql", "SELECT MyFn(1)", &["[unknown-function] function `myfn` is not known to sqlty, so its result is untyped"]),
    ("postgres", "SELECT * FROM lost", &["[unsupported-syntax] `*` reads view `lost`, whose columns are not typed"]),
    ("postgres", "SELECT 1 FROM orders o WHERE (o).* IS NOT NULL", &[]),
    ("postgres", "SELECT CASE WHEN true THEN true ELSE 1 END", &["[rejected-query] PostgreSQL cannot match CASE types BOOLEAN and INT"]),
    ("postgres", "SELECT CASE WHEN true THEN now()::date ELSE 1 END", &["[rejected-query] PostgreSQL cannot match CASE types DATE and INT"]),
    ("postgres", "SELECT CASE WHEN true THEN INTERVAL '1 day' ELSE 1 END", &["[rejected-query] PostgreSQL cannot match CASE types INTERVAL and INT"]),
    ("postgres", "SELECT CASE WHEN true THEN '{}'::json ELSE 1 END", &["[rejected-query] PostgreSQL cannot match CASE types JSON and INT"]),
    ("postgres", "SELECT CASE WHEN true THEN gen_random_uuid() ELSE 1 END", &["[rejected-query] PostgreSQL cannot match CASE types UUID and INT"]),
    ("postgres", "SELECT CASE WHEN true THEN '1.2.3.4'::inet ELSE 1 END", &[]),
    ("postgres", "SELECT CASE WHEN true THEN 1 = 1 ELSE 'a' END", &[]),
    ("mysql", "SELECT \"nope\", @x, @@version, NoTe FROM orders", &[]),
    ("sqlite", "SELECT \"nope\" FROM orders", &[]),
    ("postgres", "SELECT 1 FROM orders o WHERE o IS NOT NULL", &[]),
    ("postgres", "INSERT INTO orders VALUES (DEFAULT, 1, 'x')", &[]),
    ("postgres", "SELECT o.id FROM orders o, customers o", &["[duplicate-alias] table name `o` is specified more than once"]),
    ("postgres", "UPDATE orders SET note = 'x' RETURNING old.note, new.note", &["[missing-where] `UPDATE` without `WHERE` changes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("postgres", "DELETE FROM orders USING customers", &["[missing-where] `DELETE` without `WHERE` removes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("postgres", "DELETE FROM orders WHERE id = $1 OR 1 = 1", &["[missing-where] `WHERE id = $1 OR 1 = 1` always holds, so `DELETE` removes every row of `orders`: fix the `WHERE`, or write `WHERE true` to mean it"]),
    ("postgres", "DELETE FROM orders WHERE $1 = $1", &[]),
    ("mysql", "DELETE o FROM orders AS o JOIN customers AS c ON c.id = o.customer_id", &["[missing-where] `DELETE` without `WHERE` removes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("mysql", "DELETE orders FROM orders JOIN customers AS c ON c.id = orders.customer_id", &["[missing-where] `DELETE` without `WHERE` removes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("mysql", "DELETE FROM orders ORDER BY id LIMIT 10", &[]),
    ("mysql", "DELETE `o` FROM orders AS `o`", &["[missing-where] `DELETE` without `WHERE` removes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("postgres", "EXPLAIN DELETE FROM orders", &[]),
    ("postgres", "EXPLAIN ANALYZE DELETE FROM orders", &["[missing-where] `DELETE` without `WHERE` removes every row of `orders`: add a `WHERE`, or `WHERE true` to mean it"]),
    ("postgres", "UPDATE orders SET note = 'x' WHERE true", &[]),
    ("postgres", "SELECT * FROM (SELECT * FROM nowhere) x", &["[unknown-table] table `nowhere` is not defined in the schema"]),
    ("postgres", "INSERT INTO orders (id, customer_id) VALUES (1, 2) ON CONFLICT (id) DO UPDATE SET (note, customer_id) = ('a', 3) RETURNING *", &[]),
    ("postgres", "INSERT INTO orders (id, customer_id) VALUES (1, 2) ON CONFLICT DO NOTHING RETURNING *", &[]),
    ("postgres", "INSERT INTO nope VALUES (1)", &["[unknown-table] table `nope` is not defined in the schema"]),
    ("postgres", "INSERT INTO tags SELECT * FROM nowhere", &["[unknown-table] table `nowhere` is not defined in the schema"]),
    ("clickhouse", "INSERT INTO FUNCTION remote('h', 'db.t') VALUES (1)", &[]),
    ("postgres", "UPDATE (SELECT 1) SET x = 1", &[]),
    ("postgres", "SELECT * FROM pg_class c", &[]),
    ("postgres", "SELECT * FROM (orders o JOIN customers c ON c.id = o.customer_id) AS j", &[]),
    ("postgres", "SELECT * FROM generate_series(1, 2) CROSS JOIN unnest(ARRAY[1]) CROSS JOIN xmltable('/a' PASSING '<a/>' COLUMNS x INT)", &[]),
    ("postgres", "SELECT * FROM LATERAL (SELECT * FROM nowhere) AS x", &["[unknown-table] table `nowhere` is not defined in the schema"]),
    ("mysql", "SELECT * FROM JSON_TABLE('[]', '$[*]' COLUMNS (n FOR ORDINALITY, NESTED PATH '$.a' COLUMNS (x INT PATH '$'))) AS j", &[]),
    ("postgres", "SELECT * FROM json_array_elements('[1]') CROSS JOIN json_each('{}') CROSS JOIN jsonb_populate_record(NULL, '{}')", &["[unsupported-syntax] `*` reads table function jsonb_populate_record, which sqlty does not read the columns of"]),
    ("postgres", "SELECT * FROM order_count() CROSS JOIN order_count() AS c", &[]),
    ("postgres", "SELECT 1 FROM orders o WHERE o.customer_id IN (SELECT id FROM payments UNION SELECT 1)", &[]),
    ("postgres", "SELECT 1 FROM orders o WHERE o.customer_id IN (SELECT o2.id FROM orders o2)", &["[foreign-key-mismatch] orders.customer_id references customers.id, not orders.id", "[entity-mismatch] orders.customer_id holds customers keys, orders.id holds orders keys"]),
    ("postgres", "SELECT g.*, COUNT(*) FROM generate_series(1, 2) g GROUP BY 1", &["[ungrouped-column] column `g.g` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "WITH c AS (SELECT id FROM orders) SELECT c.*, COUNT(*) FROM c GROUP BY id", &[]),
    ("postgres", "SELECT row_to_json(o) FROM orders o GROUP BY o.id", &[]),
    ("postgres", "SELECT row_to_json(o) FROM orders o GROUP BY o.note", &["[ungrouped-column] column `o.*` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT o.id, (SELECT o.note FROM customers c LIMIT 1) FROM orders o GROUP BY o.id", &[]),
    ("bigquery", "SELECT STRUCT(1 AS a).*, COUNT(*) FROM orders GROUP BY id", &["[unsupported-syntax] `<expression>.*` is not expanded"]),
    ("generic", "TABLE orders UNION TABLE orders", &[]),
    ("generic", "SELECT 1 UNION VALUES (2)", &["[unsupported-syntax] a VALUES list is not typed"]),
    ("postgres", "SELECT n.a FROM pair_notes n WHERE EXISTS (SELECT p.*, p.b FROM pairs p WHERE p.a = n.a)", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n, pairs p WHERE ((n.a, n.b + 1) IN ((p.a, p.b), (p.a, p.b + 1))) IS NOT NULL", &[]),
    ("postgres", "SELECT 1 FROM pair_notes n, pairs p WHERE ((n.a, 1) IN ((p.a, 1), (p.a, 2))) IS NOT NULL", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a JOIN pairs q ON q.b = n.b", &["[foreign-key-mismatch] pair_notes (a, b) references one pairs row, compared with p.a and q.b"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON p.a = n.a AND p.b = n.a", &["[foreign-key-mismatch] pairs.b references customers.id, not pair_notes.a", "[entity-mismatch] pairs.b holds customers keys, pair_notes.a holds orders keys", "[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p ON (p.a, p.b) = (n.a, n.a)", &["[foreign-key-mismatch] pairs.b references customers.id, not pair_notes.a", "[entity-mismatch] pairs.b holds customers keys, pair_notes.a holds orders keys", "[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n JOIN pairs p USING (a)", &["[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM orders o WHERE EXISTS (SELECT 1 FROM payments p WHERE p.order_id = o.customer_id)", &["[foreign-key-mismatch] payments.order_id references orders.id, not orders.customer_id", "[entity-mismatch] payments.order_id holds orders keys, orders.customer_id holds customers keys"]),
    ("postgres", "SELECT 1 FROM orders o WHERE o.id = 1 AND (SELECT p.order_id FROM payments p WHERE p.id = o.customer_id) = 2", &["[foreign-key-mismatch] orders.customer_id references customers.id, not payments.id", "[entity-mismatch] payments.id holds payments keys, orders.customer_id holds customers keys"]),
    ("postgres", "SELECT 1 FROM pair_notes n WHERE (n.a, n.b) IN (SELECT p.a, p.a FROM pairs p)", &["[foreign-key-mismatch] pair_notes.b references pairs.b, not pairs.a", "[entity-mismatch] pair_notes.b holds customers keys, pairs.a holds orders keys", "[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT 1 FROM pair_notes n WHERE n.a IN (SELECT p.a FROM pairs p WHERE p.b = n.a)", &["[foreign-key-mismatch] pairs.b references customers.id, not pair_notes.a", "[entity-mismatch] pairs.b holds customers keys, pair_notes.a holds orders keys", "[foreign-key-mismatch] pair_notes (a, b) references pairs (a, b), compared with p on a only"]),
    ("postgres", "SELECT * FROM orders o JOIN pairs q ON o.id = q.a JOIN pairs p ON p.a = q.b", &["[foreign-key-mismatch] pairs.a references orders.id, not pairs.b", "[entity-mismatch] pairs.a holds orders keys, pairs.b holds customers keys"]),
    ("postgres", "SELECT 1 FROM orders o WHERE o.id IN (SELECT p.id FROM payments p) AND o.id IN (SELECT id, order_id FROM payments)", &["[rejected-query] PostgreSQL rejects a subquery of 2 columns where 1 is expected", "[entity-mismatch] orders.id holds orders keys, payments.id holds payments keys"]),
    ("databricks", "SELECT stack(1, 2, 3) AS (a, b) FROM orders GROUP BY id", &["[unknown-function] function `stack` is not known to sqlty, so its result is untyped"]),
    ("postgres", "SELECT *, COUNT(*) FROM unnest(ARRAY[1]) GROUP BY 1", &["[ungrouped-column] column `unnest.unnest` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT (SELECT c.name FROM customers c WHERE c.id = o.id GROUP BY c.id) FROM orders o", &["[entity-mismatch] customers.id holds customers keys, orders.id holds orders keys"]),
    ("postgres", "SELECT * FROM orders JOIN customers USING (nope)", &["[unsupported-syntax] `*` could not be expanded into columns"]),
    ("postgres", "SELECT o.nope FROM orders o, customers o", &["[duplicate-alias] table name `o` is specified more than once"]),
    ("mysql", "SELECT custumer_ID FROM orders", &["[unknown-column] column `custumer_ID` does not exist in `orders`; did you mean `customer_id`?"]),
    ("postgres", "SELECT z.* FROM orders o", &["[unknown-table] `z` in `z.*` is not a table or alias in the FROM clause"]),
    ("postgres", "SELECT * FROM information_schema.tables", &[]),
    ("postgres", "SELECT * FROM orders, LATERAL generate_series(1, id) g", &[]),
    ("generic", "SELECT * FROM (VALUES (1)) v", &["[unsupported-syntax] a VALUES list is not typed"]),
    ("postgres", "SELECT 0o9, 0x1_2", &[]),
    ("postgres", "SELECT o.id FROM orders o, (VALUES (1)) v (n), (SELECT count(*) AS c FROM tags) t, (VALUES (1), (2)) w (n) WHERE w.n = o.id", &[]),
    ("postgres", "SELECT a.n FROM (SELECT count(*) AS n FROM tags) a, (SELECT 1 AS n) b, (SELECT t.label FROM tags t FETCH FIRST 1 ROW ONLY) c, orders o", &[]),
    ("postgres", "SELECT a.n FROM (SELECT count(*) AS n FROM tags) a, (SELECT 1 AS n) b", &[]),
    ("postgres", "SELECT o.id FROM orders o, (SELECT 1 AS n UNION SELECT 2) u", &["[cross-join] `u` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("postgres", "SELECT o.id FROM orders o, (SELECT id FROM customers FETCH FIRST 1 PERCENT ROWS ONLY) c", &["[cross-join] `c` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("mssql", "SELECT o.id FROM orders o, (SELECT TOP 1 id FROM customers) c", &[]),
    ("postgres", "WITH c AS (SELECT d.id FROM (SELECT id FROM customers) d WHERE d.id = 1) SELECT o.id FROM orders o, c", &["[cross-join] `c` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"]),
    ("postgres", "SELECT o.id FROM orders o LEFT JOIN tags t ON true", &["[cross-join] `t` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"]),
    ("postgres", "SELECT id FROM orders WHERE id NOT IN (SELECT order_id FROM tags WHERE label = $1)", &[]),
    ("postgres", "SELECT id FROM orders WHERE id NOT IN (SELECT order_id FROM tags) OR note NOT IN (note, (NULL))", &["[nullable-not-in] `NOT IN` over `order_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`", "[nullable-not-in] `NOT IN` a list holding NULL is never true: drop the NULL"]),
    ("postgres", "SELECT id FROM orders o WHERE o.id NOT IN (SELECT order_id FROM tags) OR o.id NOT IN (SELECT t.order_id FROM tags t JOIN orders o ON o.id = t.order_id) OR o.id NOT IN (SELECT order_id FROM tags GROUP BY order_id) OR o.id NOT IN (SELECT order_id FROM unnest(ARRAY[o.id]) AS order_id)", &["[nullable-not-in] `NOT IN` over `order_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"]),
    ("postgres", "SELECT id FROM orders WHERE id NOT IN (SELECT order_id FROM payments) AND (id, customer_id) NOT IN (SELECT a, b FROM pairs) AND id NOT IN (SELECT * FROM nowhere) AND id NOT IN (1, 2)", &["[unknown-table] table `nowhere` is not defined in the schema"]),
    ("postgres", "INSERT INTO tags (order_id, label) VALUES ('a', 'x'), ('b', 'y'), ('1', 'z')", &["[rejected-query] `'a'` is not valid input for PostgreSQL `integer`"]),
    ("postgres", "INSERT INTO tags (order_id) VALUES ('1.5'), (1.5) LIMIT 2", &[]),
    ("postgres", "SELECT ARRAY[o.id] = o.note, o.id / o.note, o.id = '1.5', o.note = 1, o.id::numeric = 'nan', o.id::numeric = '-1.5e3', o.id::numeric = 'x', TRUE = 'of', TRUE = '', TRUE = 1, gen_random_uuid() = 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11', '{}'::jsonb = 1 FROM orders o", &["[rejected-query] PostgreSQL has no operator ARRAY<INT> = TEXT", "[rejected-query] PostgreSQL has no operator INT / TEXT", "[rejected-query] `'1.5'` is not valid input for PostgreSQL `integer`", "[rejected-query] PostgreSQL has no operator TEXT = INT", "[rejected-query] `'x'` is not valid input for PostgreSQL `numeric`", "[rejected-query] `''` is not valid input for PostgreSQL `boolean`", "[rejected-query] PostgreSQL has no operator BOOLEAN = INT", "[rejected-query] PostgreSQL has no operator JSONB = INT"]),
    ("generic", "WITH RECURSIVE r AS (TABLE orders UNION ALL SELECT * FROM r) SELECT * FROM r", &["[unsupported-syntax] a TABLE query is not typed"]),
    ("duckdb", "SELECT id FROM orders ORDER BY ALL", &[]),
    ("postgres", "SELECT 1 UNION (WITH c AS (SELECT 2) SELECT * FROM c)", &[]),
    ("postgres", "SELECT l.* FROM lost l", &["[unsupported-syntax] `*` reads view `lost`, whose columns are not typed"]),
    ("generic", "SELECT 1 UNION TABLE orders", &["[unsupported-syntax] a TABLE query is not typed"]),
    ("sqlite", "SELECT * FROM generate_series(1, 3)", &["[unsupported-syntax] `*` reads table function generate_series, which sqlty does not read the columns of"]),
    ("duckdb", "SELECT * FROM range(3)", &["[unsupported-syntax] `*` reads table function range, which sqlty does not read the columns of"]),
    ("postgres", "SELECT all_orders()", &[]),
    ("postgres", "SELECT id FROM orders WHERE note LIKE 5 OR id ILIKE 'a%' OR note LIKE 'a%' OR note LIKE %s OR note LIKE ANY(ARRAY['a'])", &["[rejected-query] PostgreSQL has no operator TEXT LIKE INT", "[rejected-query] PostgreSQL has no operator INT ILIKE TEXT"]),
    ("postgres", "SELECT id FROM orders WHERE id = ANY(ARRAY['a']) OR id = ALL(ARRAY[ARRAY[1]]) OR id = ANY(%s) OR id = ANY('{1}') OR id = ANY(SELECT 1)", &["[rejected-query] PostgreSQL has no operator INT = TEXT"]),
    ("postgres", "SELECT id FROM orders LIMIT 'a' OFFSET (SELECT note FROM orders LIMIT 1)", &["[rejected-query] `'a'` is not valid input for PostgreSQL `bigint`", "[rejected-query] PostgreSQL takes a bigint for OFFSET, not TEXT"]),
    ("postgres", "SELECT id FROM orders OFFSET note FETCH FIRST %s ROWS ONLY", &["[rejected-query] PostgreSQL rejects column `note` in OFFSET"]),
    ("postgres", "SELECT 1 UNION SELECT 2 LIMIT (SELECT note FROM orders LIMIT 1)", &["[rejected-query] PostgreSQL takes a bigint for LIMIT, not TEXT"]),
    ("postgres", "SELECT id FROM orders OFFSET 1.5 FETCH FIRST (SELECT nope()) ROWS ONLY", &[]),
    ("postgres", "SELECT id FROM orders LIMIT '5' OFFSET 1.5", &[]),
    ("mysql", "SELECT id FROM orders WHERE note LIKE 5 LIMIT 1, 2", &[]),
    ("postgres", "INSERT INTO tags (label, label) VALUES ('a', 'b')", &["[rejected-query] PostgreSQL rejects column `label` set more than once"]),
    ("sqlite", "UPDATE tags SET label = 'a', label = 'b' WHERE order_id = 1", &[]),
    ("postgres", "SELECT DISTINCT ON (note) id FROM orders ORDER BY id", &["[rejected-query] PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions"]),
    ("postgres", "SELECT DISTINCT ON (2) id, note FROM orders o ORDER BY o.id", &["[rejected-query] PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions"]),
    ("postgres", "SELECT DISTINCT ON (n, id) id, (note) AS n FROM orders ORDER BY id, 2, customer_id", &[]),
    ("postgres", "SELECT DISTINCT ON (id) id FROM orders ORDER BY id, note", &[]),
    ("postgres", "SELECT DISTINCT ON (note) id FROM orders", &[]),
    ("postgres", "SELECT DISTINCT ON (lower(note)) id FROM orders ORDER BY id", &[]),
    ("postgres", "SELECT DISTINCT ON (note) id FROM orders ORDER BY lower(note)", &[]),
    ("postgres", "SELECT DISTINCT ON (note) * FROM orders ORDER BY id", &[]),
    ("postgres", "SELECT DISTINCT ON (note) *, id FROM orders ORDER BY 2", &[]),
    ("postgres", "SELECT DISTINCT ON (9) id FROM orders ORDER BY id", &[]),
    ("postgres", "SELECT DISTINCT ON (1) lower(note) FROM orders ORDER BY id", &[]),
    ("postgres", "SELECT DISTINCT ON (note) id FROM orders UNION SELECT 1 ORDER BY 1", &[]),
    ("sqlite", "SELECT DISTINCT id FROM orders ORDER BY note", &[]),
    ("duckdb", "SELECT DISTINCT ON (note) id FROM orders ORDER BY id", &[]),
    ("postgres", "SELECT sum(id) OVER w, sum(id) OVER (v ORDER BY id) FROM orders WHERE id > 0 HAVING count(*) > 0 WINDOW v AS (PARTITION BY note), u AS (x), s AS (w ORDER BY nope)", &["[rejected-query] PostgreSQL rejects window `w`, which no WINDOW clause defines", "[rejected-query] PostgreSQL rejects window `x`, which no WINDOW clause defines", "[unknown-column] column `nope` does not exist in `orders`; did you mean `note`?"]),
    ("sqlite", "SELECT sum(id) OVER w FROM orders WINDOW u AS (x)", &["[rejected-query] SQLite rejects window `w`, which no WINDOW clause defines"]),
    ("mysql", "SELECT sum(id) OVER w FROM orders", &[]),
    ("generic", "SELECT sum(id) OVER v FROM orders WINDOW w AS (PARTITION BY id), v AS w", &[]),
    ("postgres", "SELECT customer_id FROM orders GROUP BY customer_id HAVING note = 'x' ORDER BY note, customer_id, 1, count(*)", &["[ungrouped-column] column `orders.note` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT customer_id, * FROM orders GROUP BY customer_id ORDER BY note", &["[ungrouped-column] column `orders.note` must appear in GROUP BY or be used in an aggregate function", "[ungrouped-column] column `orders.id` must appear in GROUP BY or be used in an aggregate function"]),
    ("postgres", "SELECT id FROM orders WHERE count(*) > 1", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT o.id FROM orders o JOIN payments p ON p.order_id = o.id AND sum(p.amount) > 1", &["[rejected-query] PostgreSQL rejects aggregate functions in JOIN conditions"]),
    ("postgres", "SELECT count(*) AS n FROM orders GROUP BY n", &["[rejected-query] PostgreSQL rejects aggregate functions in GROUP BY"]),
    ("postgres", "SELECT max(coalesce(count(*), 0)) FROM orders", &["[rejected-query] PostgreSQL rejects aggregate functions in aggregate arguments"]),
    ("postgres", "SELECT string_agg(note, ',' ORDER BY max(id)) FILTER (WHERE row_number() OVER () > 1) FROM orders", &["[rejected-query] PostgreSQL rejects aggregate functions in aggregate arguments", "[rejected-query] PostgreSQL rejects window functions in FILTER"]),
    ("postgres", "SELECT row_number() FROM orders", &["[rejected-query] PostgreSQL rejects window function `row_number` without OVER"]),
    ("postgres", "SELECT note FROM orders GROUP BY note HAVING count(*) OVER () > 1", &["[rejected-query] PostgreSQL rejects window functions in HAVING"]),
    ("postgres", "SELECT rank(1) WITHIN GROUP (ORDER BY id), sum(count(*)) OVER () FROM orders GROUP BY id", &[]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM payments p WHERE p.order_id = max(o.id))", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM payments p WHERE count(p.id + o.id) > 1)", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM payments p WHERE sum(amount) > 1)", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM payments WHERE count(*) > 1)", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders o WHERE EXISTS (SELECT 1 FROM payments WHERE count((SELECT o.id)) > 1)", &["[rejected-query] PostgreSQL rejects aggregate functions in WHERE"]),
    ("postgres", "SELECT id FROM orders WHERE pg_catalog.count(*) > 1 AND order_count() > 0", &[]),
    ("sqlite", "SELECT id FROM orders WHERE max(id, 1) > 0 AND json_group_array(id) IS NOT NULL", &["[rejected-query] SQLite rejects aggregate functions in WHERE"]),
    ("mysql", "SELECT id FROM orders WHERE count(*) > 1", &[]),
    ("postgres", "SELECT DISTINCT ON (1) *, id FROM orders ORDER BY id", &[]),
    ("postgres", "INSERT INTO tags (tags.label, label) VALUES ('a', 'b')", &[]),
    ("postgres", "SELECT (SELECT id, note FROM orders LIMIT 1) AS a", &["[rejected-query] PostgreSQL rejects a subquery of 2 columns where 1 is expected"]),
    ("postgres", "SELECT id FROM orders WHERE ((id, note)) = (SELECT id FROM orders LIMIT 1)", &["[rejected-query] PostgreSQL rejects a subquery of 1 column where 2 are expected"]),
    ("postgres", "SELECT id FROM orders WHERE ROW(id, note) IN (SELECT id, note FROM orders) AND id = ANY (SELECT * FROM orders)", &["[rejected-query] PostgreSQL rejects a subquery of 3 columns where 1 is expected"]),
    ("postgres", "SELECT id FROM orders WHERE ROW(id, note) = ANY (SELECT id, note FROM orders) AND EXISTS (SELECT id, note FROM orders)", &[]),
    ("postgres", "SELECT id FROM orders WHERE id IN (SELECT * FROM lost)", &[]),
    ("sqlite", "SELECT id FROM orders WHERE (SELECT id FROM orders LIMIT 1) = (id, note)", &["[rejected-query] SQLite rejects a subquery of 1 column where 2 are expected"]),
    ("sqlite", "SELECT (SELECT 1, 2) = (SELECT 1, 2), (SELECT 1, 2) IN (SELECT id, note FROM orders)", &[]),
    ("sqlite", "SELECT id FROM orders WHERE (SELECT 1, 2) IS (SELECT 1)", &["[rejected-query] SQLite rejects a subquery of 1 column where 2 are expected"]),
    ("mysql", "SELECT id FROM orders WHERE (id, note) <=> (SELECT id, note FROM orders LIMIT 1)", &[]),
    ("duckdb", "SELECT (SELECT id, note FROM orders LIMIT 1) AS a", &[]),
    ("duckdb", "UPDATE orders SET (id, note) = (SELECT 1) WHERE id = 1", &[]),
    ("sqlite", "SELECT id FROM orders WHERE (SELECT * FROM lost) = (SELECT 1, 2)", &[]),
];

#[rustfmt::skip]
const COLUMNS: &[Case] = &[
    ("postgres", "SELECT (SELECT n FROM (SELECT coalesce(max(note), '') AS n FROM customers WHERE false) q) AS a, (SELECT n FROM (SELECT count(c) AS n FROM customers c WHERE false) q) AS b, (SELECT n FROM (SELECT coalesce(max(o.id), 0) AS n FROM generate_series(1, 0) g) q) AS c FROM orders o", &["a: str | None (TEXT)", "b: int (BIGINT)", "c: int | None (INT)"]),
    ("postgres", "SELECT (SELECT coalesce(max((SELECT 1 FROM tags)), 0) FROM customers WHERE false) AS a, u.v AS b FROM unnest(ARRAY[ARRAY[1], '{NULL}']) AS u(v)", &["a: int (INT)", "b: int | None (INT)"]),
    ("postgres", "SELECT (SELECT n FROM generate_series(1, 0) AS n) AS a", &["a: int | None (INT)"]),
    ("postgres", "SELECT g FROM orders t0, orders t1, orders t2, orders t3, orders t4, orders t5, orders t6, orders t7, orders t8, generate_series(t0.id, 3) g, orders z", &["g: int (INT)"]),
    ("postgres", "SELECT t.a, (SELECT a FROM tagged WHERE kind = 'a' LIMIT 1) AS b FROM tagged t, generate_series(1, 2) AS g WHERE t.kind = 'a'", &["a: str (TEXT)", "b: str | None (TEXT)"]),
    ("postgres", "SELECT a FROM tagged_view WHERE kind = 'a'", &["a: str | None (TEXT)"]),
    ("postgres", "SELECT t.a FROM tagged t, (SELECT 1) WHERE t.kind = 'a'", &["a: str (TEXT)"]),
    ("postgres", "SELECT t.a FROM tagged t, nowhere n WHERE t.kind = 'a' AND n.x = 1", &["a: str (TEXT)"]),
    ("clickhouse", "SELECT CAST(1 AS Nullable(Int32)) AS a, CAST('x' AS LowCardinality(String)) AS b, CAST(tuple(1, 'a') AS Tuple(a Int32, b String)) AS t, CAST(map('a', 1) AS Map(String, Int32)) AS m, CAST([1] AS Array(Int32)) AS arr", &["a: int (INT)", "b: str (TEXT)", "t: tuple[int, str] (ROW(a INT, b TEXT))", "m: dict[str, int] (MAP(TEXT, INT))", "arr: list[int] (ARRAY<INT>)"]),
    ("mysql", "SELECT CAST(1 AS UNSIGNED) AS u, CAST('x' AS CHAR) COLLATE utf8mb4_bin AS c", &["u: int (UBIGINT)", "c: str (CHAR)"]),
    ("duckdb", "SELECT [1, 2]::INTEGER[2] AS fixed, []::INTEGER[] AS l, {'a': 1}::STRUCT(a INTEGER) AS s, MAP {'a': 1}::MAP(VARCHAR, INTEGER) AS m, 1::UNION(n INTEGER, s VARCHAR) AS u", &["fixed: tuple[int, ...] (ARRAY<INT>[2])", "l: list[int] (ARRAY<INT>)", "s: dict[str, int] (STRUCT(a INT))", "m: dict[str, int] (MAP(VARCHAR, INT))", "u: int | str (UNION(n INT, s VARCHAR))"]),
    ("duckdb", "SELECT 1::UINT8 AS a, 1::UINT16 AS b, 1::UINT32 AS c, 1::INT1 AS d, 1::FLOAT8 AS e, 1::DOUBLE PRECISION AS f, [[1]]::INTEGER[][] AS g", &["a: int (UTINYINT)", "b: int (USMALLINT)", "c: int (UINT)", "d: int (TINYINT)", "e: float (DOUBLE)", "f: float (DOUBLE)", "g: list[list[int]] (ARRAY<ARRAY<INT>>)"]),
    ("postgres", "SELECT ARRAY[]::INT[] AS a, ROW(1, 'a') AS r, NULL::BIT(3) AS b, INTERVAL '1 day' AS i, '1:00'::TIME WITHOUT TIME ZONE AS t, now()::TIMESTAMP WITHOUT TIME ZONE AS ts, 1::INT4 AS n", &["a: list[int] (ARRAY<INT>)", "r: tuple[typing.Any, ...] (RECORD)", "b: str | None (BIT(3))", "i: datetime.timedelta (INTERVAL)", "t: datetime.time (TIME)", "ts: datetime.datetime (TIMESTAMP)", "n: int (INT)"]),
    ("bigquery", "SELECT STRUCT(1 AS a, 'x' AS b) AS s, [1, 2] AS l, CAST(NULL AS ARRAY<STRUCT<a INT64>>) AS n", &["s: None (None)", "l: list[int] (ARRAY<INT>)", "n: list[dict[str, int]] | None (ARRAY<STRUCT(a BIGINT)>)"]),
    ("postgres", "SELECT '{\"a\": {\"b\": [1, 2]}, \"m\": null}'::jsonb AS j", &["j: typing.Any (JSONB) {\"object\":[{\"name\":\"a\",\"value\":{\"shape\":{\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]},\"nullable\":false},\"optional\":false},{\"name\":\"m\",\"value\":{\"shape\":\"any\",\"nullable\":true},\"optional\":false}]}"]),
    ("postgres", "SELECT j -> 'a' -> 'b' -> 0 AS first, j -> 'a' -> 'b' -> -1 AS last, j #> '{a,b}' AS b, j #>> ARRAY['a', 'x'] AS x, j #> '{}' AS whole, j -> 'm' -> 'z' AS z, j -> ('a') AS a FROM (SELECT '{\"a\": {\"b\": [1, 2]}, \"m\": null}'::jsonb AS j) s", &["first: typing.Any (JSONB) \"integer\"", "last: typing.Any (JSONB) \"integer\"", "b: typing.Any (JSONB) {\"array\":{\"shape\":\"integer\",\"nullable\":false}}", "x: str | None (TEXT)", "whole: typing.Any (JSONB) {\"object\":[{\"name\":\"a\",\"value\":{\"shape\":{\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]},\"nullable\":false},\"optional\":false},{\"name\":\"m\",\"value\":{\"shape\":\"any\",\"nullable\":true},\"optional\":false}]}", "z: typing.Any (JSONB)", "a: typing.Any (JSONB) {\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]}"]),
    ("postgres", "SELECT jsonb_build_object('k', 1) -> 'k' AS k, jsonb_build_object('k', NULL) -> 'k' AS n, jsonb_build_array(1, 'a') -> (0) AS e, NULLIF('[1]'::jsonb, 'null') -> 0 AS f", &["k: typing.Any (JSONB) \"integer\"", "n: typing.Any (JSONB)", "e: typing.Any (JSONB)", "f: typing.Any (JSONB) \"integer\""]),
    ("postgres", "SELECT body -> 'x' AS x, meta -> 'y' AS y FROM docs WHERE body ? 'x' AND (meta IS NOT NULL OR meta -> 'y' IS NOT NULL)", &["x: typing.Any (JSONB)", "y: typing.Any (JSON)"]),
    ("postgres", "SELECT jsonb_object_agg(label, order_id) -> 'k' AS m, json_agg(label) -> 0 AS a FROM tags", &["m: typing.Any (JSONB) \"integer\"", "a: typing.Any (JSON) \"string\""]),
    ("mysql", "SELECT JSON_EXTRACT('{\"a\": true}', '$.a') AS a, JSON_OBJECT('k', TRUE) AS o, JSON_ARRAY(1, 2) AS l", &["a: typing.Any (JSON)", "o: typing.Any (JSON) {\"object\":[{\"name\":\"k\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false}]}", "l: typing.Any (JSON) {\"array\":{\"shape\":\"integer\",\"nullable\":false}}"]),
    ("sqlite", "SELECT json_extract('{\"a\": [1]}', '$.a[0]') AS a, '{\"a\": 1}' -> '$.a' AS b, json('[1]') ->> 0 AS c", &["a: typing.Any (None)", "b: str | None (TEXT)", "c: typing.Any (None)"]),
    ("postgres", "SELECT '[1, \"a\"]'::json -> 5 AS e, '\"s\"'::jsonb -> 'k' AS s, '{\"a\": 1}'::jsonb -> 'nope' AS n, CASE WHEN true THEN '{\"a\": 1}'::jsonb ELSE NULL END -> 'a' AS c", &["e: typing.Any (JSON)", "s: typing.Any (JSONB)", "n: typing.Any (JSONB)", "c: typing.Any (JSONB) \"integer\""]),
    ("postgres", "SELECT COALESCE(1, 'a') AS a, COALESCE((NULL), note) AS b, COALESCE(NULL, ?) AS c FROM orders", &["a: int (INT)", "b: str | None (TEXT)", "c: None (None)"]),
    ("mysql", "SELECT STR_TO_DATE('x', note) AS a, STR_TO_DATE('x', NULL) AS b, CEIL(CAST(1 AS DECIMAL(30, 2))) AS c, CEIL(CAST(1 AS DECIMAL(30))) AS d FROM orders", &["a: None (None)", "b: None (None)", "c: decimal.Decimal (DECIMAL(30, 2))", "d: decimal.Decimal (DECIMAL(30))"]),
    ("duckdb", "SELECT date_part(note, now()) AS a, date_part(NULL, now()) AS b FROM orders", &["a: None (None)", "b: None (None)"]),
    ("postgres", "SELECT range_merge(1) AS a, lower(NULL) AS b, lower(?) AS c, AVG(INTERVAL '1 day') AS d, AVG(NULL) AS e, sqrt(note) AS f, timezone('UTC', 1) AS g, date_trunc('day', note) AS h, substr(B'1010', 1, 2) AS i, random(note, note) AS j FROM orders", &["a: None (None)", "b: None (None)", "c: None (None)", "d: datetime.timedelta | None (INTERVAL)", "e: None (None)", "f: None (None)", "g: None (None)", "h: None (None)", "i: str (BIT)", "j: None (None)"]),
    ("postgres", "SELECT SUM(t.doc) AS a FROM order_totals t", &["a: decimal.Decimal | None (NUMERIC)"]),
    ("postgres", "SELECT (note).x AS a, public.lower('a') AS b, \"Lower\"('a') AS c, 1e3 AS d, 99999999999999999999 AS e, CASE WHEN true THEN 'a' ELSE ? END AS f, percentile_disc(ARRAY[0.5]) WITHIN GROUP (ORDER BY NULL) AS g, note::ENUM('X', 'Y') AS h FROM orders ORDER BY id", &["a: None (None)", "b: None (None)", "c: None (None)", "d: decimal.Decimal (DECIMAL)", "e: decimal.Decimal (DECIMAL)", "f: typing.Literal['a'] (None)", "g: None (None)", "h: str | None (ENUM('X', 'Y'))"]),
    ("mysql", "SELECT db.f(1) AS a, 1e3 AS b, 99999999999999999999 AS c, 0xFFFFFFFFFFFFFFFFFFFF AS d, CAST(note AS ENUM('X', 'Y')) AS e FROM orders", &["a: None (None)", "b: float (None)", "c: decimal.Decimal (None)", "d: bytes (VARBINARY)", "e: str | None (ENUM('X', 'Y'))"]),
    ("clickhouse", "SELECT 1.5 AS a", &["a: float (None)"]),
    ("duckdb", "SELECT NVL(note, 'x') AS a, NVL(note, note) AS b FROM orders", &["a: None (None)", "b: None (None)"]),
    ("duckdb", "SELECT {'a': 1}.*", &[]),
    ("bigquery", "SELECT STRUCT(1 AS a).*", &["*: None (None)"]),
    ("postgres", "WITH RECURSIVE r(n) AS ((SELECT 1) UNION ALL SELECT n + 1 FROM r) SELECT * FROM r", &["n: int (INT)"]),
    ("postgres", "WITH RECURSIVE r AS (TABLE orders UNION ALL SELECT * FROM r) SELECT * FROM r", &["id: int (INT)", "customer_id: int (INT)", "note: str | None (TEXT)"]),
    ("postgres", "(SELECT 1 AS a) UNION SELECT 2", &["a: int (INT)"]),
    ("postgres", "SELECT SUM(id) OVER w AS a FROM orders WINDOW w AS (ORDER BY id)", &["a: int | None (BIGINT)"]),
    ("postgres", "SELECT id + 1 AS a, COUNT(*) AS b FROM orders GROUP BY ROLLUP (id + 1)", &["a: int | None (INT)", "b: int (BIGINT)"]),
    ("postgres", "SELECT u AS a FROM unnest((ARRAY[1, 2])) AS u", &["a: int (INT)"]),
    ("postgres", "SELECT u AS a FROM unnest((SELECT ARRAY[1])) AS u", &["a: int | None (INT)"]),
    ("postgres", "SELECT p.c AS a FROM orders o LEFT JOIN (SELECT COUNT(*) AS c FROM payments) p ON (TRUE)", &["a: int (BIGINT)"]),
    ("postgres", "SELECT (SELECT c.name FROM customers c WHERE (c.id = (o.customer_id))) AS a, (SELECT c.name FROM customers c WHERE c.id = o.customer_id AND c.name = 'x') AS b, (SELECT c.name FROM customers c WHERE c.id > o.customer_id) AS c, (SELECT c.name FROM customers c JOIN orders x ON x.id = c.id WHERE c.id = o.customer_id) AS d, (SELECT c.name FROM customers c WHERE c.id = o.id) AS e, (SELECT c.name FROM customers c WHERE o.id = o.customer_id) AS f FROM orders o", &["a: str | None (TEXT)", "b: str | None (TEXT)", "c: str | None (TEXT)", "d: str | None (TEXT)", "e: str | None (TEXT)", "f: str | None (TEXT)"]),
    ("postgres", "SELECT c.name AS a FROM orders o LEFT JOIN customers c ON (o.customer_id = c.id AND (c.id = o.customer_id))", &["a: str | None (TEXT)"]),
    ("postgres", "SELECT c.name AS a FROM orders o LEFT JOIN customers c ON o.customer_id = o.id", &["a: str | None (TEXT)"]),
    ("postgres", "SELECT x.id AS a FROM orders o LEFT JOIN LATERAL (SELECT id FROM orders LIMIT (1)) x ON true", &["a: int | None (INT)"]),
    ("postgres", "SELECT j #> ARRAY['a', 'b'] AS a, j #> ('{a}') AS b, j -> 'a'::text AS c, j -> t AS d, j #> '{a,b,0}' AS e, j -> 'a' -> 'b' -> 'c' AS f, jsonb_build_object('k') AS g, jsonb_build_object('k', j -> 'm', 'n', (NULL)) AS h, to_jsonb(s) AS i FROM (SELECT '{\"a\": {\"b\": [1, 2]}, \"m\": null}'::jsonb AS j, 1 AS t) s", &["a: typing.Any (JSONB) {\"array\":{\"shape\":\"integer\",\"nullable\":false}}", "b: typing.Any (JSONB) {\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]}", "c: typing.Any (JSONB) {\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]}", "d: typing.Any (JSONB)", "e: typing.Any (JSONB) \"integer\"", "f: typing.Any (JSONB)", "g: typing.Any (JSONB)", "h: typing.Any (JSONB) {\"object\":[{\"name\":\"k\",\"value\":{\"shape\":\"any\",\"nullable\":true},\"optional\":false},{\"name\":\"n\",\"value\":{\"shape\":\"any\",\"nullable\":true},\"optional\":false}]}", "i: typing.Any (JSONB) {\"object\":[{\"name\":\"j\",\"value\":{\"shape\":{\"object\":[{\"name\":\"a\",\"value\":{\"shape\":{\"object\":[{\"name\":\"b\",\"value\":{\"shape\":{\"array\":{\"shape\":\"integer\",\"nullable\":false}},\"nullable\":false},\"optional\":false}]},\"nullable\":false},\"optional\":false},{\"name\":\"m\",\"value\":{\"shape\":\"any\",\"nullable\":true},\"optional\":false}]},\"nullable\":false},\"optional\":false},{\"name\":\"t\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false}]}"]),
    ("postgres", "SELECT jsonb_build_object('k', note) AS a FROM orders note", &["a: typing.Any (JSONB) {\"object\":[{\"name\":\"k\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false}]}"]),
    ("postgres", "SELECT to_jsonb(o) AS a, to_jsonb(c) AS b FROM orders o LEFT JOIN customers c ON c.id = o.customer_id WHERE c IS NOT NULL AND (o IS NOT NULL) AND c.* IS NOT NULL AND (1 + 1) IS NOT NULL", &["a: typing.Any (JSONB) {\"object\":[{\"name\":\"id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"customer_id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"note\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false}]}", "b: typing.Any (JSONB) {\"object\":[{\"name\":\"id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"email\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false},{\"name\":\"name\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false}]}"]),
    ("mysql", "SELECT JSON_OBJECT('k', 1 = 1, 'b', TRUE) AS a", &["a: typing.Any (JSON) {\"object\":[{\"name\":\"k\",\"value\":{\"shape\":\"any\",\"nullable\":false},\"optional\":false},{\"name\":\"b\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false}]}"]),
    ("postgres", "SELECT note::TRIGGER AS a FROM orders", &["a: None (TRIGGER)"]),
    ("postgres", "SELECT '{1}'::INT[] AS d", &["d: list[int] (ARRAY<INT>)"]),
    ("mysql", "SELECT CAST(1 AS INT ZEROFILL) AS a, CAST(1 AS INTEGER(11)) AS b", &["a: int (INT)", "b: int (INT(11))"]),
    ("clickhouse", "SELECT CAST(1 AS Nested(a Int32)) AS a", &["a: None (NESTED(A INT32))"]),
    ("mysql", "SELECT note AS a FROM orders WHERE (note <=> 'x' = true) IS NOT NULL", &["a: str | None (TEXT)"]),
    ("mysql", "SELECT note AS a FROM orders WHERE (note = 'x' = true) IS NOT NULL", &["a: str (TEXT)"]),
    ("mysql", "SELECT id + INTERVAL 1 DAY AS a, ADDDATE(1, 2) AS b, TIMESTAMPADD(DAY, 1, 5) AS c, id <=> 1 AS d, CASE WHEN true THEN TRUE ELSE 1 END AS e, IF(true, POINT(1, 2), 1) AS f, IF(true, CAST(1 AS UNSIGNED), CAST(2 AS UNSIGNED)) AS g, IF(true, 1, CAST(1 AS UNSIGNED)) AS h, IF(true, CAST(1 AS UNSIGNED), 1) AS i, IF(true, 1, 2) AS j FROM orders", &["a: None (None)", "b: None (None)", "c: None (None)", "d: bool (BOOLEAN)", "e: int (INT)", "f: bytes (POINT)", "g: int (UBIGINT)", "h: decimal.Decimal (DECIMAL)", "i: decimal.Decimal (DECIMAL)", "j: typing.Literal[1, 2] (None)"]),
    ("postgres", "SELECT -note AS a, note ~ 'a' AS b, @ id AS c FROM orders", &["a: str | None (TEXT)", "b: bool | None (BOOLEAN)", "c: int (INT)"]),
    ("sqlite", "SELECT CASE WHEN id THEN 1 ELSE 'a' END AS a, CASE WHEN id THEN 1 ELSE 1.5 END AS b FROM orders", &["a: int | str (None)", "b: float (DOUBLE)"]),
    ("snowflake", "SELECT CAST(NULL AS ARRAY) AS a", &["a: list | None (ARRAY)"]),
    ("postgres", "SELECT 0xFFFFFFFFFFFFFFFFFFFF AS a", &["a: decimal.Decimal (DECIMAL)"]),
    ("sqlite", "SELECT 0xFFFFFFFFFFFFFFFFFFFF AS a", &["a: None (None)"]),
    ("mysql", "SELECT ADDDATE(CURRENT_DATE) AS a, CEIL(NULL) AS b, IF(true, 1 = 1, 2) AS c, IF(true, id, CAST(1 AS UNSIGNED)) AS d, IF(true, CAST(1 AS UNSIGNED), CAST(id AS UNSIGNED)) AS e, IF(true, id, CAST(1 AS SIGNED)) AS f FROM orders", &["a: None (None)", "b: None (None)", "c: int (INT)", "d: decimal.Decimal (DECIMAL)", "e: int (UBIGINT)", "f: int (BIGINT)"]),
    ("postgres", "SELECT SUBSTRING(B'1010' FROM 1 FOR 2) AS a, ~ note AS b, note @@ 'a' AS c, id / (2) AS d, id / '2' AS e, 1 = ANY((ARRAY[1])) AS f, 1 = ANY((SELECT ARRAY[id] FROM orders)) AS g FROM orders", &["a: str (BIT)", "b: str | None (TEXT)", "c: bool | None (BOOLEAN)", "d: int (INT)", "e: None (None)", "f: bool (BOOLEAN)", "g: bool (BOOLEAN)"]),
    ("sqlite", "SELECT CASE WHEN id THEN CASE WHEN id THEN 1 ELSE 'a' END ELSE 'b' END AS a FROM orders", &["a: int | str (None)"]),
    ("postgres", "SELECT (SELECT x.id FROM (SELECT id FROM customers) x WHERE x.id = o.customer_id) AS a, (SELECT c.name FROM customers c WHERE c.id = public.o.customer_id) AS b FROM orders o", &["a: int | None (INT)", "b: str | None (TEXT)"]),
    ("postgres", "SELECT CASE WHEN NULL IS DISTINCT FROM note THEN note END AS a, CASE WHEN (note = 'a') THEN 1 WHEN 'b' = note THEN 2 ELSE 3 END AS b FROM orders", &["a: str | None (TEXT)", "b: typing.Literal[1, 2, 3] (INT)"]),
    ("postgres", "SELECT o.note AS a FROM orders o WHERE EXISTS (SELECT 1 UNION SELECT 2) AND EXISTS (SELECT 1 FROM customers c WHERE c.id = o.customer_id AND o.note = 'x')", &["a: str (TEXT)"]),
    ("postgres", "SELECT jsonb_build_array(1) -> 'k' AS a, to_jsonb(c) AS b FROM orders o LEFT JOIN customers c ON c.id = o.customer_id WHERE (c IS NOT NULL AND (o IS NOT NULL)) AND z.* IS NOT NULL", &["a: typing.Any (JSONB)", "b: typing.Any (JSONB) {\"object\":[{\"name\":\"id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"email\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false},{\"name\":\"name\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false}]}"]),
    ("databricks", "SELECT stack(1, 2, 3) AS (a, b), 1 AS (c)", &["a: None (None)", "c: int (None)"]),
    ("mssql", "SELECT x.c FROM orders o OUTER APPLY (SELECT COUNT(*) AS c FROM payments) x", &["c: int (BIGINT)"]),
    ("postgres", "SELECT 1 AS a UNION (SELECT 2 ORDER BY 1)", &["a: int (INT)"]),
    ("mysql", "SELECT CASE WHEN true THEN 'a' ELSE CURRENT_DATE END AS a, COALESCE('a', CURRENT_DATE) AS b, id / (2) AS c, id / 'x' AS d FROM orders", &["a: str (TEXT)", "b: str (TEXT)", "c: decimal.Decimal (DECIMAL)", "d: float | None (DOUBLE)"]),
    ("postgres", "SELECT TRIM(B'1010') AS a, OVERLAY(B'1010' PLACING B'1' FROM 1) AS b, - 'a'::date AS c, note ^@ 'a' AS d, id <-> 1 AS e, CASE WHEN note = 'a' AND note = 'b' THEN 1 END AS f FROM orders", &["a: str (BIT)", "b: str (BIT)", "c: datetime.date (DATE)", "d: bool | None (BOOLEAN)", "e: None (None)", "f: typing.Literal[1] | None (INT)"]),
    ("postgres", "SELECT CASE WHEN (c IS NOT NULL AND o IS NOT NULL) THEN to_jsonb(c) END AS a, jsonb_agg(c) FILTER (WHERE (c IS NOT NULL AND z.* IS NOT NULL)) AS b, to_jsonb(x) AS d FROM orders o LEFT JOIN customers c ON c.id = o.customer_id, pg_class x GROUP BY o.id", &["a: typing.Any (JSONB) {\"object\":[{\"name\":\"id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"email\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false},{\"name\":\"name\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false}]}", "b: typing.Any (JSONB) {\"array\":{\"shape\":{\"object\":[{\"name\":\"id\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"email\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false},{\"name\":\"name\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false}]},\"nullable\":false}}", "d: typing.Any (JSONB) {\"object\":[{\"name\":\"oid\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relname\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relnamespace\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"reltype\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"reloftype\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relowner\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relam\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relfilenode\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"reltablespace\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relpages\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"reltuples\",\"value\":{\"shape\":\"number\",\"nullable\":false},\"optional\":false},{\"name\":\"relallvisible\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"reltoastrelid\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relhasindex\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relisshared\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relpersistence\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relkind\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relnatts\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relchecks\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relhasrules\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relhastriggers\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relhassubclass\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relrowsecurity\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relforcerowsecurity\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relispopulated\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relreplident\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relispartition\",\"value\":{\"shape\":\"boolean\",\"nullable\":false},\"optional\":false},{\"name\":\"relrewrite\",\"value\":{\"shape\":\"integer\",\"nullable\":false},\"optional\":false},{\"name\":\"relfrozenxid\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relminmxid\",\"value\":{\"shape\":\"string\",\"nullable\":false},\"optional\":false},{\"name\":\"relacl\",\"value\":{\"shape\":{\"array\":{\"shape\":\"string\",\"nullable\":false}},\"nullable\":true},\"optional\":false},{\"name\":\"reloptions\",\"value\":{\"shape\":{\"array\":{\"shape\":\"string\",\"nullable\":false}},\"nullable\":true},\"optional\":false},{\"name\":\"relpartbound\",\"value\":{\"shape\":\"string\",\"nullable\":true},\"optional\":false}]}"]),
    ("postgres", "WITH s AS (SELECT CASE WHEN id = 1 THEN 'a' ELSE 'b' END AS k, note FROM orders) SELECT k FROM s WHERE note = 'x'", &["k: typing.Literal['a', 'b'] (TEXT)"]),
    ("sqlite", "INSERT INTO orders (id, customer_id) VALUES (1, 2) ON CONFLICT DO NOTHING RETURNING *", &["id: int (INT)", "customer_id: int (INT)", "note: str | None (TEXT)"]),
    ("mysql", "INSERT INTO orders (id, customer_id) VALUES (1, 2) ON DUPLICATE KEY UPDATE note = 'x' RETURNING *", &["id: int (INT)", "customer_id: int (INT)", "note: str | None (TEXT)"]),
    ("mysql", "SELECT 1.5, N'x', \"dq\", 'sq'", &["1.5: decimal.Decimal (None)", "x: str (None)", "dq: str (None)", "sq: typing.Literal['sq'] (None)"]),
];

#[rustfmt::skip]
const SCHEMAS: &[Case] = &[
    ("sqlite", "CREATE VIRTUAL TABLE t USING fts5(title, body)", &["title: None ()", "body: None ()"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING nope(a)", &["*: None (None)", "skipped table t"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING rtree(id, x0, x1)", &["id: int (INT)", "x0: float (FLOAT)", "x1: float (FLOAT)"]),
    ("postgres", "CREATE TABLE IF NOT EXISTS t (a INT PRIMARY KEY, b INT, c INT, CONSTRAINT nn NOT NULL b, NOT NULL c NO INHERIT, NOT NULL a)", &["a: int (INT)", "b: int (INT)", "c: int (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT, NOT NULL a NOT VALID)", &["a: int (INT)", "b: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT); ALTER TABLE t ADD CONSTRAINT na NOT NULL a NOT VALID, ADD NOT NULL b", &["a: int | None (INT)", "b: int (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT); ALTER TABLE t ADD CONSTRAINT na NOT NULL a NOT VALID; ALTER TABLE t VALIDATE CONSTRAINT na", &["a: int (INT)", "b: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT, c INT); ALTER TABLE t ADD COLUMN d INT, ADD NOT NULL a, ADD NOT NULL b; ALTER TABLE t DROP CONSTRAINT t_a_not_null, ALTER COLUMN b DROP NOT NULL; ALTER TABLE t DROP CONSTRAINT t_b_not_null", &["a: int | None (INT)", "b: int | None (INT)", "c: int | None (INT)", "d: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT, c INT); ALTER TABLE t ADD CONSTRAINT na NOT NULL a NOT VALID, ADD CONSTRAINT nb NOT NULL b NOT VALID, ADD CONSTRAINT nc NOT NULL c NOT VALID; ALTER TABLE t ALTER COLUMN a SET NOT NULL, RENAME COLUMN b TO bb, DROP COLUMN c; ALTER TABLE t VALIDATE CONSTRAINT nb, DROP CONSTRAINT na", &["a: int | None (INT)", "bb: int (INT)"]),
    ("postgres", "ALTER TABLE t ADD CONSTRAINT nn NOT NULL a; ALTER TABLE t ADD NOT NULL missing; CREATE TABLE t (a INT, b INT NOT NULL); ALTER TABLE t ADD CONSTRAINT nb NOT NULL b; ALTER TABLE t DROP CONSTRAINT nb", &["a: int (INT)", "b: int (INT)"]),
    ("postgres", "CREATE TABLE p (a INT, b INT, c INT); CREATE TABLE t (d INT) INHERITS (p); ALTER TABLE p ADD NOT NULL a, ADD NOT NULL b NO INHERIT; ALTER TABLE IF EXISTS ONLY p ADD NOT NULL c", &["a: int (INT)", "b: int | None (INT)", "c: int | None (INT)", "d: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, b INT); ALTER TABLE t ADD NOT NULL a, ALTER COLUMN a DROP NOT NULL; ALTER TABLE IF EXISTS ONLY t ADD NOT NULL b, DROP CONSTRAINT t_b_not_null, ADD COLUMN c INT", &["a: int | None (INT)", "b: int | None (INT)", "c: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT); CREATE TABLE IF NOT EXISTS t (a INT, NOT NULL a)", &["a: int | None (INT)"]),
    ("postgres", "CREATE TABLE p (a INT, b INT, c INT, NOT NULL b NO INHERIT); ALTER TABLE p ADD CONSTRAINT na NOT NULL a, ADD CONSTRAINT nc NOT NULL c NOT VALID; CREATE TABLE t (x INT) INHERITS (p); ALTER TABLE p DROP CONSTRAINT na", &["a: int | None (INT)", "b: int | None (INT)", "c: int | None (INT)", "x: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT NOT NULL, b INT CONSTRAINT bn NOT NULL, c INT, \"D\" INT, CONSTRAINT \"Cn\" NOT NULL c, NOT NULL \"D\"); ALTER TABLE t ADD COLUMN e INT CONSTRAINT en NOT NULL; ALTER TABLE t DROP CONSTRAINT t_a_not_null, DROP CONSTRAINT bn, DROP CONSTRAINT other_not_null, DROP CONSTRAINT en", &["a: int | None (INT)", "b: int | None (INT)", "c: int (INT)", "D: int (INT)", "e: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (a INT, c INT, \"D\" INT, CONSTRAINT \"Cn\" NOT NULL c); ALTER TABLE t ADD CONSTRAINT na NOT NULL a; ALTER TABLE t RENAME CONSTRAINT na TO nb; ALTER TABLE t DROP CONSTRAINT nb, DROP CONSTRAINT \"Cn\"", &["a: int | None (INT)", "c: int | None (INT)", "D: int | None (INT)"]),
    ("postgres", "CREATE DOMAIN d AS INT; ALTER DOMAIN d SET NOT NULL; CREATE TABLE t (a d)", &["a: int | None (INT)"]),
    ("postgres", "CREATE TABLE p (id INT); CREATE TABLE t (LIKE p INCLUDING ALL, extra TEXT CHECK (length(extra) > 0) NOT VALID)", &["*: None (None)", "skipped table t"]),
    ("postgres", "CREATE TABLE t (id INT, owner INT REFERENCES users ON DELETE SET NULL (owner))", &["id: int | None (INT)", "owner: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT, at DATE) PARTITION BY RANGE (at) WITH (fillfactor = 70) TABLESPACE fast", &["id: int | None (INT)", "at: datetime.date | None (DATE)"]),
    ("mysql", "CREATE TABLE t (id INT UNSIGNED ZEROFILL, name TEXT COLLATE utf8mb4_bin) PARTITION BY HASH(id) PARTITIONS 4", &["id: int | None (UINT)", "name: str | None (TEXT)"]),
    ("mysql", "CREATE TABLE t AS SELECT 1 AS n", &["n: int (None)"]),
    ("postgres", "CREATE TABLE t (n SERIAL, s SMALLSERIAL, b BIGSERIAL, s2 SERIAL2)", &["n: int (INT)", "s: int (SMALLINT)", "b: int (BIGINT)", "s2: int (SMALLINT)"]),
    ("mysql", "CREATE TABLE t (n SERIAL)", &["n: int (UBIGINT)"]),
    ("postgres", "CREATE DOMAIN pos AS INT COLLATE \"C\" CHECK (VALUE > 0); CREATE TABLE t (n pos)", &["n: int | None (INT)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE TYPE pair AS (a INT, b TEXT); CREATE TYPE r AS RANGE (subtype = int4); CREATE TABLE t (m mood, p pair, x r)", &["m: typing.Literal['sad', 'ok'] | None (MOOD)", "p: tuple[int | None, str | None] | None (PAIR)", "x: None (R)"]),
    ("postgres", "CREATE TYPE broken AS NOPE; CREATE TABLE t (id INT)", &["id: int | None (INT)", "skipped statement CREATE TYPE broken AS NOPE"]),
    ("postgres", "CREATE TABLE u (id INT); CREATE VIEW t AS SELECT id FROM u WITH LOCAL CHECK OPTION", &["id: int | None (INT)"]),
    ("postgres", "CREATE VIEW t AS SELECT FROM WHERE", &["*: None (None)", "skipped view t"]),
    ("postgres", "CREATE TABLE u (id INT); CREATE FUNCTION f() RETURNS SETOF u LANGUAGE sql AS 'SELECT * FROM u'; CREATE FUNCTION g( RETURNS INT; CREATE VIEW t AS SELECT * FROM f()", &["id: int | None (INT)", "skipped function g"]),
    ("postgres", "CREATE TABLE t (id INT, email TEXT); CREATE UNIQUE INDEX t_email ON t (lower(email)); CREATE UNIQUE INDEX t_id ON t (id) WHERE id > 0", &["id: int | None (INT)", "email: str | None (TEXT)"]),
    ("mysql", "CREATE TABLE a (id INT); CREATE TABLE b (id INT); RENAME TABLE a TO t, b TO c", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER TABLE t ALTER COLUMN id TYPE BIGINT USING id::bigint, ALTER COLUMN id SET DEFAULT 1, ALTER COLUMN id OPTIONS (ADD x 'y')", &["id: int | None (BIGINT)"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER TABLE t ADD COLUMN IF NOT EXISTS x INT, RENAME COLUMN x TO y, DISABLE ROW LEVEL SECURITY", &["id: int | None (INT)", "y: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER TABLE t SET NOPE", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER TABLE t ADD PRIMARY KEY USING INDEX nope DEFERRABLE", &["id: int | None (INT)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('sad'); ALTER TYPE mood ADD VALUE 'ok'; ALTER TYPE mood RENAME VALUE 'sad' TO 'blue'; ALTER TYPE mood OWNER TO x; CREATE TABLE t (m mood)", &["m: typing.Literal['blue', 'ok'] | None (MOOD)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('sad'); ALTER TYPE mood SET SCHEMA other; CREATE TABLE t (m mood)", &["m: None (MOOD)", "skipped type mood"]),
    ("postgres", "CREATE DOMAIN pos AS INT; ALTER DOMAIN pos ADD CONSTRAINT p CHECK (VALUE > 0); CREATE TABLE t (n pos)", &["n: None (POS)", "skipped type pos"]),
    ("postgres", "CREATE TABLE u (id INT); CREATE VIEW v AS SELECT id FROM u; ALTER VIEW v RENAME TO t", &["*: None (None)", "skipped table v"]),
    ("postgres", "CREATE TABLE t (id INT); CREATE FUNCTION f() RETURNS INT LANGUAGE sql AS 'SELECT 1'; ALTER FUNCTION f() RENAME TO g", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); CREATE TABLE u (id INT); DROP TABLE u CASCADE; DROP VIEW IF EXISTS nope; DROP MATERIALIZED VIEW m; DROP TYPE IF EXISTS x; DROP SEQUENCE s", &["id: int | None (INT)"]),
    ("mysql", "CREATE TABLE t (id INT, k INT, UNIQUE KEY uk (k), CONSTRAINT fk FOREIGN KEY (id) REFERENCES u (id)); ALTER TABLE t DROP INDEX uk, DROP FOREIGN KEY fk", &["id: int | None (INT)", "k: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT GENERATED ALWAYS AS (1) STORED, x INT GENERATED ALWAYS AS (t.id + 1) STORED)", &["id: int | None (INT)", "x: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT, x INT GENERATED ALWAYS AS ())", &["*: None (None)", "skipped table t"]),
    ("postgres", "CREATE TABLE t (id INT, x INT GENERATED ALWAYS AS (id id))", &["*: None (None)", "skipped table t"]),
    ("duckdb", "CREATE TABLE t (a INTEGER[3], b UNION(n INT, s TEXT), c STRUCT(x INT, y TEXT)[], d MAP(TEXT, INT), e INT[])", &["a: tuple[int, ...] | None (ARRAY<INT>[3])", "b: int | str | None (UNION(n INT, s TEXT))", "c: list[dict[str, int | str]] | None (ARRAY<STRUCT(x INT, y TEXT)>)", "d: dict[str, int] | None (MAP(TEXT, INT))", "e: list[int] | None (ARRAY<INT>)"]),
    ("bigquery", "CREATE TABLE t (a ARRAY<INT64>, b STRUCT<x INT64, y STRING>, c ARRAY<STRUCT<z BOOL>>)", &["a: list[int] | None (ARRAY<BIGINT>)", "b: dict[str, int | str] | None (STRUCT(x BIGINT, y TEXT))", "c: list[dict[str, bool]] | None (ARRAY<STRUCT(z BOOLEAN)>)"]),
    ("postgres", "CREATE TABLE t (a INT ARRAY, b int4[3], c TEXT COLLATE \"C\", d INTEGER)", &["a: list[int] | None (ARRAY<INT>)", "b: list[int] | None (ARRAY<INT>[3])", "c: str | None (TEXT)", "d: int | None (INT)"]),
    ("clickhouse", "CREATE TABLE t (a Array(Int32), b Map(String, Array(Nullable(Int64))), c Tuple(x Int32, String)) ENGINE = Memory", &["a: list[int] | None (ARRAY<INT>)", "b: dict[str, list[int]] | None (MAP(TEXT, ARRAY<BIGINT>))", "c: tuple[int, str] | None (ROW(x INT, TEXT))"]),
    ("postgres", "CREATE TABLE t (a STRUCT(x INT, y TEXT), b UNION(n INT, m TEXT), c MAP(TEXT, INT))", &["a: dict[str, int | str] | None (STRUCT(x INT, y TEXT))", "b: int | str | None (UNION(n INT, m TEXT))", "c: dict[str, int] | None (MAP(TEXT, INT))"]),
    ("postgres", "CREATE TABLE t (d ROW(x INT), e MAP(TEXT), h INT4(4))", &["d: tuple[int] | None (ROW(x INT))", "e: None (MAP(TEXT))", "h: int | None (INT(4))"]),
    ("postgres", "CREATE TABLE t (f STRUCT(x NOPE, y INT))", &["f: dict[str, typing.Any | int] | None (STRUCT(x NOPE, y INT))"]),
    ("sqlite", "CREATE TABLE t (a STRUCT(x INT), b INT4, c MAP(TEXT, INT, INT))", &["a: dict[str, int] | None (STRUCT(x INT))", "b: int | None (INT)", "c: float | None (MAP(TEXT, INT, INT))"]),
    ("duckdb", "CREATE TABLE u (a INTEGER[3], b INT, c STRUCT(x INT, y TEXT)); CREATE VIEW t AS SELECT a, b, c, CAST(NULL AS MAP(TEXT, INT)) AS d FROM u", &["a: tuple[int, ...] | None (ARRAY<INT>[3])", "b: int | None (INT)", "c: dict[str, int | str] | None (STRUCT(x INT, y TEXT))", "d: dict[str, int] | None (MAP(TEXT, INT))"]),
    ("postgres", "CREATE TABLE u (id INT PRIMARY KEY); CREATE TABLE t (id INT, x INT); ALTER TABLE nope ADD COLUMN x INT; ALTER TABLE t ADD CONSTRAINT f FOREIGN KEY (nope) REFERENCES u (id), RENAME COLUMN id TO \"Id\", ALTER COLUMN x ADD GENERATED ALWAYS AS IDENTITY", &["Id: int | None (INT)", "x: int | None (INT)"]),
    ("postgres", "CREATE TABLE p (id INT); CREATE TABLE c (x INT) INHERITS (p); CREATE TABLE t (y INT) INHERITS (c); ALTER TABLE p RENAME TO q; ALTER TABLE q ADD COLUMN z INT", &["id: int | None (INT)", "x: int | None (INT)", "y: int | None (INT)", "z: int | None (INT)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('sad'); ALTER TYPE mood RENAME VALUE 'nope' TO 'x'; ALTER TYPE mood RENAME TO m2; ALTER TYPE m2 RENAME TO m3; CREATE TYPE pair AS (a INT); ALTER TYPE pair ADD VALUE 'x'; ALTER TYPE nope SET SCHEMA x; ALTER FUNCTION nope(int) OWNER TO x; CREATE TABLE t (a mood, b m3, c pair)", &["a: typing.Literal['sad'] | None (M3)", "b: typing.Literal['sad'] | None (M3)", "c: None (PAIR)", "skipped type pair"]),
    ("mysql", "CREATE TABLE u (id INT); CREATE TABLE t (id INT, k INT, FOREIGN KEY (id) REFERENCES u (id)); ALTER TABLE t ADD COLUMN x INT AFTER nope; ALTER TABLE t CHANGE nope y INT; ALTER TABLE t DROP FOREIGN KEY x", &["id: int | None (INT)", "k: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER TABLE t OF pair", &["*: None (None)", "skipped table t"]),
    ("postgres", "CREATE TABLE t (id INT); CREATE TRIGGER tr BEFORE INSERT ON nope FOR EACH ROW EXECUTE FUNCTION f()", &["id: int | None (INT)"]),
    ("mysql", "CREATE TABLE t (id INT NOT NULL); CREATE VIEW v AS SELECT 1 AS a; CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW SET NEW.id = 1; DROP TRIGGER tr", &["id: int (INT)"]),
    ("sqlite", "CREATE TABLE t (id INTEGER, x TEXT, PRIMARY KEY (id))", &["id: int (INT)", "x: str | None (TEXT)"]),
    ("sqlite", "CREATE VIEW t AS SELECT 1 AS n, 'a' AS s", &["n: int (INT)", "s: typing.Literal['a'] (None)"]),
    ("postgres", "CREATE TABLE u (id INT); CREATE VIEW t AS WITH c AS (SELECT id FROM u) SELECT id FROM c", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE t (id INT); CREATE UNIQUE INDEX i ON t (id); DROP INDEX i; CREATE TYPE x AS ENUM ('a'); DROP TYPE x; CREATE SCHEMA s; CREATE TABLE s.u (id INT); DROP SCHEMA s CASCADE; CREATE DOMAIN d AS INT; DROP DOMAIN d; CREATE FUNCTION f(a INT) RETURNS INT LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION f(INT); DROP FUNCTION nope", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE t ()", &["*: None (None)"]),
    ("postgres", "CREATE TABLE t (id INT); CREATE TABLE u (id INT); DROP TABLE u RESTRICT CASCADE weird; DROP MATERIALIZED VIEW IF EXISTS m WITH x; DROP TYPE x WEIRD; DROP DOMAIN d WEIRD", &["id: int | None (INT)", "skipped table u"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING rtree(id, x0 weird(, x1)", &["*: None (None)", "skipped table t USING rtree"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING rtree(id)", &["id: int (INT)"]),
    ("snowflake", "CREATE TABLE u (a ARRAY, b INT); CREATE VIEW t AS SELECT a, b FROM u", &["a: list | None (ARRAY)", "b: int | None (INT)"]),
    ("generic", "CREATE VIEW t AS VALUES (1)", &["*: None (None)"]),
    ("mysql", "CREATE TABLE u (a TINYINT UNSIGNED, b INT UNSIGNED); CREATE VIEW t AS SELECT IF(true, a, b) AS c FROM u", &["c: int | None (UINT)"]),
    ("mysql", "CREATE TABLE t2 ENGINE = InnoDB; CREATE VIEW v AS SELECT FROM WHERE; CREATE TABLE t (id INT); CREATE INDEX i ON t (id)", &["id: int | None (INT)", "skipped view v"]),
    ("postgres", "CREATE TABLE t (id INT); ALTER FUNCTION nope RENAME TO g; ALTER TABLE nope ADD CONSTRAINT c CHECK (true)", &["id: int | None (INT)", "skipped function nope"]),
    ("mysql", "CREATE TABLE t (id INT NOT NULL); CREATE TABLE z (id INT); CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW SET NEW.id = 1; DROP TRIGGER tr", &["id: int (INT)"]),
    ("postgres", "CREATE TABLE p (id INT); CREATE TABLE o (k INT); CREATE TABLE a () INHERITS (p); CREATE TABLE t () INHERITS (p, a); CREATE TABLE b () INHERITS (o); ALTER TABLE p RENAME TO q; ALTER TABLE q ADD COLUMN z INT", &["id: int | None (INT)", "z: int | None (INT)"]),
    ("postgres", "CREATE TABLE u (id INT PRIMARY KEY); CREATE TABLE t (id INT, x INT); CREATE VIEW v AS SELECT 1 AS n; CREATE UNIQUE INDEX i ON t (id); DROP INDEX i; ALTER TABLE t ADD CONSTRAINT f FOREIGN KEY (x) REFERENCES u (id), DROP COLUMN IF EXISTS nope, ALTER COLUMN nope SET DEFAULT 1", &["id: int | None (INT)", "x: int | None (INT)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('a'); CREATE TYPE other AS ENUM ('o'); ALTER TYPE mood RENAME TO m2; ALTER TYPE other RENAME TO o2; CREATE TYPE mood AS ENUM ('b'); CREATE TYPE pair AS (a INT); ALTER TYPE pair RENAME TO p2; CREATE TYPE pair AS (b TEXT); CREATE TABLE t (a mood, b m2, c pair, d p2)", &["a: typing.Literal['b'] | None (MOOD)", "b: typing.Literal['a'] | None (M2)", "c: tuple[str | None] | None (PAIR)", "d: tuple[int | None] | None (P2)"]),
    ("sqlite", "CREATE TABLE t (id INTEGER, x TEXT, PRIMARY KEY (id COLLATE nocase))", &["id: int | None (INT)", "x: str | None (TEXT)"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING fts5", &[]),
    ("duckdb", "CREATE TABLE t (a STRUCT(x INT, y INT))", &["a: dict[str, int] | None (STRUCT(x INT, y INT))"]),
    ("postgres", "CREATE TABLE c AS SELECT 1 AS n; ALTER TABLE c ADD CONSTRAINT k CHECK (n > 0); CREATE TABLE t (id INT); ALTER TABLE t ADD CONSTRAINT f FOREIGN KEY (id) REFERENCES nowhere (id)", &["id: int | None (INT)"]),
    ("postgres", "CREATE TABLE p (id INT); CREATE VIEW v AS SELECT 1 AS n; CREATE TABLE t () INHERITS (p); ALTER TABLE p RENAME TO q", &["id: int | None (INT)"]),
    ("postgres", "CREATE TYPE mood AS ENUM ('a'); ALTER TYPE mood RENAME TO m2; DROP TYPE m2; CREATE TABLE t (a mood)", &["a: None (MOOD)"]),
    ("sqlite", "CREATE TABLE u (a INT); CREATE TABLE t (id INTEGER, x TEXT, PRIMARY KEY (nope)); CREATE TABLE z (id INTEGER, x TEXT, PRIMARY KEY (id, x))", &["id: int | None (INT)", "x: str | None (TEXT)"]),
    ("postgres", "CREATE TABLE t AS SELECT 1 AS n, 'a' AS s", &["n: int | None (INT)", "s: str | None (TEXT)"]),
    ("postgres", "CREATE TABLE u (id INT); CREATE VIEW t AS SELECT id FROM u; DROP TABLE u", &["id: int | None (INT)"]),
];

#[rustfmt::skip]
const PARAMS: &[Case] = &[
    ("postgres", "SELECT GREATEST($1, 2)", &["1: int (INT) Unknown"]),
    ("postgres", "DELETE FROM states WHERE id = %(x)s OR status = %(x)s OR level = %(x)s", &["1 x: int (INT) Unknown conflicts INT and TEXT"]),
    ("sqlite", "DELETE FROM states WHERE id = :x OR status = :x", &["1 x: int (INT) Unknown"]),
    ("postgres", "DELETE FROM states WHERE $1::text IS NULL OR id = $1", &["1: str (TEXT) Unknown cast conflicts TEXT and INT"]),
    ("postgres", "DELETE FROM states WHERE id = $1 OR status || $1 = 'x'", &["1: int (INT) Unknown"]),
    ("postgres", "DELETE FROM states WHERE status = $1 AND id > $3", &[]),
    ("postgres", "SELECT $$%s$$, $2::int", &["1: None (None) Unknown", "2: int (INT) Unknown cast"]),
    ("postgres", "DELETE FROM states WHERE $1 = TIME '10:00' OR $1 = INTERVAL '1 hour'", &["1: datetime.time (TIME) Unknown"]),
    ("postgres", "UPDATE states SET status = $1 WHERE id = $1", &["1: int (INT) Nullable"]),
    ("postgres", "UPDATE states SET status = $1, level = $1", &["1: str (TEXT) Nullable"]),
    ("postgres", "UPDATE dues SET state = %s WHERE state = %s AND id = %s", &["1: str (CHAR(8)) Nullable of typing.Literal['pending', 'paid']", "2: str (CHAR(8)) Unknown of typing.Literal['pending', 'paid']", "3: int (INT) Unknown"]),
    ("postgres", "WITH d AS (SELECT state FROM dues) SELECT 1 FROM d WHERE state = %s", &["1: str (CHAR(8)) Unknown"]),
    ("mysql", "WITH c AS (SELECT id + 1 FROM orders) SELECT * FROM c WHERE `id + 1` = %s", &["1: None (None) Unknown"]),
    ("sqlite", "WITH c AS (SELECT id + 1 FROM orders) SELECT * FROM c WHERE \"id + 1\" = ?", &["1: None (None) Unknown"]),
    ("postgres", "WITH RECURSIVE r(n, s) AS (SELECT 1, status FROM states UNION ALL SELECT n + 1, s || %s FROM r WHERE n < %s) SELECT s FROM r WHERE s = %s", &["1: str (TEXT) Unknown", "2: int (INT) Unknown", "3: str (TEXT) Unknown"]),
    ("postgres", "SELECT p.id FROM dues p, states s WHERE p.state = %s AND s.status = %s AND p.state = s.status", &["1: str (CHAR(8)) Unknown of typing.Literal['pending', 'paid']", "2: str (TEXT) Unknown of typing.Literal['open', 'shut']"]),
    ("postgres", "UPDATE states SET level = %s WHERE status = %s", &["1: int (INT) Nullable of typing.Literal[1]", "2: str (TEXT) Unknown of typing.Literal['open', 'shut']"]),
    ("postgres", "SELECT id FROM states WHERE status IN (%s, 'open') AND (%s = 'all' OR status = %s) AND status > %s AND status NOT IN (%s)", &["1: str (TEXT) Unknown of typing.Literal['open', 'shut']", "2: str (None) Unknown", "3: str (TEXT) Unknown of typing.Literal['open', 'shut']", "4: str (TEXT) Unknown", "5: str (TEXT) Unknown"]),
    ("postgres", "SELECT id FROM states s JOIN states t ON t.id = s.id WHERE s.status = %(v)s OR t.status = %(v)s OR s.id::text = %(v)s", &["1 v: str (TEXT) Unknown"]),
    ("postgres", "SELECT COALESCE(status, %s) FROM states WHERE status = %s AND status = %s::text", &["1: str (TEXT) Unknown", "2: str (TEXT) Unknown of typing.Literal['open', 'shut']", "3: str (TEXT) Unknown cast"]),
    ("postgres", "UPDATE orders o SET note = %s FROM customers c WHERE c.id = o.customer_id AND c.name = %s", &["1: str (TEXT) Nullable", "2: str (TEXT) Unknown"]),
    ("mysql", "UPDATE orders, customers SET orders.note = ? WHERE customers.name = ?", &["1: str (TEXT) Nullable", "2: str (TEXT) Unknown"]),
    ("postgres", "SELECT %s UNION SELECT id FROM orders WHERE id = %s", &["1: None (None) Unknown", "2: int (INT) Unknown"]),
    ("postgres", "VALUES (%s::int, %s)", &["1: int (INT) Unknown cast", "2: None (None) Unknown"]),
    ("postgres", "INSERT INTO nope (a) VALUES (%s)", &["1: None (None) Unknown"]),
    ("postgres", "INSERT INTO orders (nope, note) VALUES (%s, %s)", &["1: None (None) Unknown", "2: str (TEXT) Nullable"]),
    ("postgres", "SELECT 1 FROM tags WHERE label LIKE ANY (%s) AND label LIKE ANY (ARRAY['a', %s]) AND label LIKE %s", &["1: list[str] (ARRAY<TEXT>) Unknown", "2: str (TEXT) Unknown", "3: str (TEXT) Unknown"]),
    ("postgres", "SELECT 1 FROM tags WHERE ARRAY[order_id] @> %s AND ARRAY[order_id] || %s IS NOT NULL AND ARRAY[order_id] && %s", &["1: list[int] (ARRAY<INT>) Unknown", "2: list[int] (ARRAY<INT>) Unknown", "3: list[int] (ARRAY<INT>) Unknown"]),
    ("postgres", "SELECT 1 FROM orders WHERE ANY(%s) = id AND %s = ANY(ARRAY[id]) AND id = ALL(ARRAY[%s])", &["1: list[int] (ARRAY<INT>) Unknown", "2: int (INT) Unknown", "3: int (INT) Unknown"]),
    ("postgres", "SELECT COALESCE(%s, %s, note), lower(%s), my_fn(%s) FROM orders", &["1: str (TEXT) Nullable", "2: str (TEXT) Nullable", "3: str (TEXT) Unknown", "4: None (None) Unknown"]),
    ("postgres", "SELECT now() + %s, %s - INTERVAL '1 day', INTERVAL '1 day' * %s, %s / 2 * INTERVAL '1 day', '1.2.3.4'::inet << %s, '1.2.3.4'::inet <<= %s", &["1: datetime.timedelta (INTERVAL) Unknown", "2: None (None) Unknown untyped INTERVAL", "3: float (DOUBLE) Unknown", "4: int (INT) Unknown", "5: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET) Unknown", "6: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET) Unknown"]),
    ("postgres", "SELECT 1 FROM orders WHERE (id, note) = (%s, %s)", &["1: int (INT) Unknown", "2: str (TEXT) Unknown"]),
    ("postgres", "DELETE FROM orders WHERE id = %s", &["1: int (INT) Unknown"]),
    ("mysql", "DELETE FROM orders WHERE id = ? LIMIT ?", &["1: int (INT) Unknown", "2: int (BIGINT) Unknown"]),
    ("postgres", "WITH x AS (UPDATE orders SET note = %s RETURNING id) SELECT * FROM x", &["1: str (TEXT) Nullable"]),
    ("postgres", "SELECT $1::int + $1::text", &["1: int (INT) Unknown cast"]),
    ("mysql", "DELETE FROM orders LIMIT ?", &["1: int (BIGINT) Unknown"]),
    ("postgres", "SELECT %s UNION TABLE orders", &["1: None (None) Unknown"]),
    ("clickhouse", "INSERT INTO FUNCTION remote('h', 'db.t') VALUES (?)", &["1: None (None) Unknown"]),
    ("snowflake", "SELECT 1 FROM tags WHERE label LIKE ANY (?, ?) AND label LIKE ANY ('a', ?)", &["1: str (TEXT) Unknown", "2: str (TEXT) Unknown", "3: str (TEXT) Unknown"]),
    ("postgres", "SELECT 1 FROM orders WHERE ANY(%s) = NULL", &["1: None (None) Unknown"]),
    ("postgres", "SELECT 1 FROM orders WHERE %s = ANY(note)", &["1: None (None) Unknown"]),
    ("postgres", "SELECT 1 FROM orders WHERE ANY(%s, %s) = id", &["1: None (None) Unknown", "2: None (None) Unknown"]),
    ("postgres", "SELECT COALESCE(note, %s, 'x'), tag_count(%s, %s), tag_count(1, 2) FROM orders", &["1: str (TEXT) Nullable", "2: int (INT) Unknown", "3: None (None) Unknown"]),
];

#[rustfmt::skip]
const EXPLAINED: &[Case] = &[
    ("postgres", "WITH x AS (SELECT 1) INSERT INTO tags VALUES (1, 'a') RETURNING label", &["label: -, -"]),
    ("postgres", "SELECT (id + 1), -id, SUM(id), id, (o).*, 1 FROM orders o", &["?column?: common.arithmetic.numbers, common.arithmetic.numbers", "?column?: -, -", "sum: postgres.aggregate.sum-integers, postgres.aggregate.sum-integers", "id: -, -", "id: -, -", "customer_id: -, -", "note: -, -", "?column?: -, -"]),
    ("postgres", "(SELECT SUM(id) FROM orders)", &["sum: postgres.aggregate.sum-integers, postgres.aggregate.sum-integers"]),
    ("postgres", "SELECT 1 UNION SELECT 2", &["?column?: -, -"]),
    ("mysql", "SELECT created + INTERVAL 1 DAY, id + 1 FROM (SELECT CURRENT_DATE AS created, 1 AS id) d", &["created + INTERVAL 1 DAY: -, -", "id + 1: common.arithmetic.numbers, common.arithmetic.numbers"]),
    ("postgres", "UPDATE orders SET note = 'x' RETURNING id + 1, *", &["?column?: common.arithmetic.numbers, common.arithmetic.numbers", "id: -, -", "customer_id: -, -", "note: -, -"]),
    ("postgres", "SELECT o.* FROM orders o", &["id: -, -", "customer_id: -, -", "note: -, -"]),
    ("postgres", "SELECT * FROM orders o, customers c", &["id: -, -", "customer_id: -, -", "note: -, -", "id: -, -", "email: -, -", "name: -, -"]),
    ("bigquery", "SELECT STRUCT(2 AS b).*", &["*: -, -"]),
    ("postgres", "DELETE FROM orders", &[]),
    ("postgres", "SELECT unknown_fn(1), lower('a')", &["unknown_fn: -, -", "lower: postgres.string.bound, postgres.string.bound"]),
    ("postgres", "SELECT id FROM orders ORDER BY id", &["id: -, -"]),
];

fn schema(dialect: &str) -> Schema {
    analyzer::load_schema_with_skipped(SCHEMA, dialect).0
}

fn check(cases: &[Case], read: fn(&str, &str) -> Vec<String>) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|&(dialect, sql, expected)| {
            let actual = read(dialect, sql);
            (actual != expected).then(|| format!("    ({dialect:?}, {sql:?}, &{actual:?}),"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} case(s) differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn found(dialect: &str, sql: &str) -> Vec<String> {
    let schema = schema(dialect);
    let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
    found
        .into_iter()
        .map(|d| format!("[{}] {}", d.rule.name(), d.message))
        .collect()
}

#[test]
fn each_query_reports_what_it_breaks() {
    check(CASES, found);
}

#[rustfmt::skip]
const LATERAL_BODIES: &[&str] = &[
    "SELECT c4.name",
    "SELECT note FROM tags WHERE order_id = o.id",
    "SELECT note FROM tags AS x (note_id, tag)",
    "SELECT c4.name FROM customers c4 WHERE c4.id = 1 UNION ALL SELECT c4.name",
    "SELECT note FROM orders WHERE id = 1 UNION ALL SELECT note",
    "SELECT z.note FROM tags q, (SELECT note) z",
    "SELECT z.name FROM customers c4, (SELECT c4.name) z",
    "SELECT max(total) FROM (SELECT amount AS total FROM payments WHERE order_id = o.id) z",
    "WITH x AS (SELECT c4.name) SELECT name FROM x",
    "WITH audited AS (SELECT o.note AS label) SELECT (SELECT name FROM audited)",
    "SELECT 1 WHERE EXISTS (SELECT 1 FROM tags WHERE label = c4.name AND order_id = o.id)",
    "SELECT to_jsonb(c4.*) FROM tags",
];

fn joined(body: &str, customers: std::ops::Range<usize>) -> String {
    let joins: String = customers
        .map(|n| format!(" JOIN customers c{n} ON c{n}.id = o.customer_id"))
        .collect();
    format!("SELECT t.* FROM orders o{joins} CROSS JOIN LATERAL ({body}) t")
}

const TIED_BODIES: &[&str] = &[
    "SELECT x.id FROM order_items x WHERE x.order_id = o.id AND x.id > c.id",
    "SELECT x.id, x.id AS again FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x JOIN orders y ON y.id = x.order_id WHERE x.order_id = o.id",
    "SELECT x.id FROM orders y JOIN order_items x ON y.id = x.order_id AND x.order_id = o.id",
    "SELECT x.id FROM order_items x LEFT JOIN orders y ON y.id = x.order_id WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x WHERE o.id = x.order_id AND x.amount > 1",
    "SELECT x.id FROM order_items x WHERE (x.order_id, x.amount) = ROW(o.id, 1)",
];

const UNTIED_BODIES: &[&str] = &[
    "SELECT x.id FROM order_items x WHERE x.order_id = o.id ORDER BY generate_series(1, 2)",
    "SELECT x.id FROM order_items x WHERE x.order_id = c.id AND x.id > o.id",
    "SELECT x.id FROM order_items x CROSS JOIN (SELECT 1 AS id LIMIT 1) o WHERE x.order_id = o.id",
    "SELECT x.id FROM (order_items x CROSS JOIN orders y) LEFT JOIN (SELECT 1 AS one LIMIT 1) z ON y.id = x.order_id WHERE x.order_id = o.id",
    "SELECT x.id, generate_series(1, 2) FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.* FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x JOIN customers z ON z.id = o.id",
    "SELECT x.id FROM order_items x JOIN tags t ON o.id = t.order_id",
    "SELECT x.id FROM order_items x, tags t WHERE x.order_id = o.id",
    "SELECT DISTINCT x.amount AS id FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.amount AS id FROM order_items x WHERE x.order_id = o.id GROUP BY x.amount",
    "SELECT x.order_id AS id FROM order_items x WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x WHERE x.order_id > o.id",
    "SELECT x.id FROM order_items x WHERE x.order_id = o.customer_id",
    "SELECT x.id FROM order_items x WHERE o.id = 1 AND o.id = c.id AND x.id = x.order_id",
    "SELECT x.id FROM order_items x LEFT JOIN tags t ON t.order_id = o.id",
    "WITH x AS (SELECT id, order_id FROM order_items) SELECT x.id FROM x WHERE x.order_id = o.id",
    "SELECT x.id FROM (SELECT id, order_id FROM order_items) x WHERE x.order_id = o.id",
    "SELECT x.id FROM order_items x WHERE x.order_id = o.id UNION SELECT 1",
];

fn repeats(body: &str) -> bool {
    let sql = format!(
        "SELECT count(i.id) FROM orders o JOIN customers c ON c.id = o.customer_id \
         CROSS JOIN LATERAL ({body}) cur JOIN order_items i ON i.id = cur.id \
         CROSS JOIN LATERAL (SELECT z.id AS b FROM customers z WHERE z.id > c.id AND z.id > i.id LIMIT 1) l \
         JOIN pairs p ON p.a = i.id AND p.b = l.b"
    );
    let found = found("postgres", &sql);
    found.iter().any(|d| d.starts_with("[fanout-aggregate]"))
}

#[test]
fn a_lateral_side_is_tied_to_the_table_whose_key_it_equates() {
    for body in TIED_BODIES {
        assert!(!repeats(body), "{body}");
    }
    for body in UNTIED_BODIES {
        assert!(repeats(body), "{body}");
    }
}

#[test]
fn a_lateral_side_reads_the_same_from_few_tables_as_from_many() {
    for body in LATERAL_BODIES {
        for customers in [4..5, 0..9] {
            let sql = joined(body, customers);
            assert_eq!(found("postgres", &sql), [""; 0], "{sql}");
        }
    }
}

fn column(c: analyzer::Column) -> String {
    let python = c.display_type().unwrap_or_else(|| "None".into());
    let json = c
        .json
        .map(|shape| format!(" {}", shape.to_json()))
        .unwrap_or_default();
    let sql = c.sql_type.unwrap_or_else(|| "None".into());
    format!("{}: {python} ({sql}){json}", c.name)
}

fn columns(dialect: &str, sql: &str) -> Vec<String> {
    let schema = schema(dialect);
    analyzer::analyze_select(sql, dialect, Some(&schema))
        .unwrap_or_default()
        .into_iter()
        .map(column)
        .collect()
}

#[test]
fn each_column_has_its_type() {
    check(COLUMNS, columns);
}

fn params(dialect: &str, sql: &str) -> Vec<String> {
    let schema = schema(dialect);
    let (columns, params) = analyzer::analyze_query(sql, dialect, Some(&schema));
    assert_eq!(
        columns,
        analyzer::analyze_select(sql, dialect, Some(&schema)),
        "{sql}"
    );
    assert_eq!(
        params,
        analyzer::analyze_params(sql, dialect, Some(&schema)),
        "{sql}"
    );
    params
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let name = p.name.map(|name| format!(" {name}")).unwrap_or_default();
            let python = p.python_type.unwrap_or_else(|| "None".into());
            let sql = p.sql_type.unwrap_or_else(|| "None".into());
            let cast = if p.cast { " cast" } else { "" };
            let untyped = p
                .untyped_sql_type
                .map(|t| format!(" untyped {t}"))
                .unwrap_or_default();
            let literal = p.literal.map(|t| format!(" of {t}")).unwrap_or_default();
            let conflict = p
                .conflict
                .map(|(a, b)| format!(" conflicts {a} and {b}"))
                .unwrap_or_default();
            format!(
                "{}{name}: {python} ({sql}) {:?}{cast}{untyped}{literal}{conflict}",
                p.index, p.nullability
            )
        })
        .collect()
}

#[test]
fn each_parameter_has_its_type() {
    check(PARAMS, params);
}

fn explained(dialect: &str, sql: &str) -> Vec<String> {
    let schema = schema(dialect);
    let id = |rule: Option<analyzer::RuleRef>| rule.map_or("-", |rule| rule.id);
    analyzer::explain_select(sql, dialect, Some(&schema))
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            format!(
                "{}: {}, {}",
                c.name,
                id(c.type_rule),
                id(c.nullability_rule)
            )
        })
        .collect()
}

#[test]
fn each_column_names_its_rules() {
    check(EXPLAINED, explained);
}

#[test]
fn a_rule_cites_the_documentation_of_the_dialect() {
    let reference = |dialect: &str| {
        let columns = analyzer::explain_select("SELECT 1 + 2 AS s", dialect, None).unwrap();
        columns[0].type_rule.unwrap().reference
    };
    assert_eq!(
        reference("postgres"),
        "PostgreSQL 17 documentation, 9.3, Table 9.4 Mathematical Operators"
    );
    assert_eq!(
        reference("mysql"),
        "MySQL 8.4 Reference Manual, 14.6.1 Arithmetic Operators"
    );
    let uncited = reference("clickhouse");
    assert!(
        uncited.contains("PostgreSQL 17") && uncited.contains("MySQL 8.4"),
        "{uncited}"
    );
}

fn defined(dialect: &str, ddl: &str) -> Vec<String> {
    let (schema, skipped) = analyzer::load_schema_with_skipped(ddl, dialect);
    analyzer::analyze_select("SELECT * FROM t", dialect, Some(&schema))
        .unwrap_or_default()
        .into_iter()
        .map(column)
        .chain(
            skipped
                .into_iter()
                .map(|(kind, name)| format!("skipped {kind} {name}")),
        )
        .collect()
}

#[test]
fn each_schema_defines_its_table() {
    check(SCHEMAS, defined);
}

#[test]
fn a_table_is_suggested_only_when_every_candidate_is_compared() {
    let suggested = |fillers: usize| {
        let ddl: String = ["abca", "abcz"]
            .into_iter()
            .map(str::to_string)
            .chain((0..fillers).map(|i| format!("abcb{i:02}")))
            .map(|table| format!("CREATE TABLE {table} (id INT);"))
            .collect();
        let schema = analyzer::load_schema_with_skipped(&ddl, "postgres").0;
        let (_, found) =
            analyzer::analyze_with_diagnostics("SELECT 1 FROM abcd", "postgres", Some(&schema));
        found[0].message.contains("did you mean")
    };
    assert!(!suggested(0), "abca and abcz tie");
    assert!(!suggested(70), "the tie lies past the names compared");
}

#[test]
fn a_quoted_table_is_fixed_in_its_quotes_and_a_cte_is_suggested() {
    let replaced = |sql: &str, dialect: &str| {
        let schema = analyzer::load_schema_with_skipped("CREATE TABLE users (id INT);", dialect).0;
        let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
        (found[0].message.clone(), found[0].replacement.clone())
    };
    assert_eq!(
        replaced("SELECT 1 FROM \"userz\"", "postgres").1.as_deref(),
        Some("\"users\"")
    );
    assert_eq!(
        replaced("SELECT 1 FROM [userz]", "sqlite").1.as_deref(),
        Some("[users]")
    );
    let (message, replacement) =
        replaced("WITH recent AS (SELECT 1) SELECT 1 FROM recnt", "postgres");
    assert!(message.ends_with("did you mean `recent`?"), "{message}");
    assert_eq!(replacement.as_deref(), Some("recent"));
}

#[test]
fn a_nullable_not_in_is_fixed_as_not_exists_up_to_its_closing_parenthesis() {
    let schema = schema("postgres");
    let fixed = |sql: &str| {
        let (_, found) = analyzer::analyze_with_diagnostics(sql, "postgres", Some(&schema));
        let found = found
            .iter()
            .find(|found| found.rule == Rule::NullableNotIn)
            .expect("reported");
        let span = found.span.clone().expect("a span");
        found
            .replacement
            .as_ref()
            .map(|with| format!("{}{with}{}", &sql[..span.start], &sql[span.end..]))
    };
    assert_eq!(
        fixed("SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t WHERE t.label = 'a')").as_deref(),
        Some("SELECT id FROM orders o WHERE NOT EXISTS (SELECT 1 FROM tags t WHERE (t.label = 'a') AND t.order_id = o.id)")
    );
    assert_eq!(
        fixed("SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t, customers c WHERE NOT t.label = c.name)").as_deref(),
        Some("SELECT id FROM orders o WHERE NOT EXISTS (SELECT 1 FROM tags t, customers c WHERE (NOT t.label = c.name) AND t.order_id = o.id)")
    );
    assert_eq!(
        fixed("SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t CROSS JOIN customers c)").as_deref(),
        Some("SELECT id FROM orders o WHERE NOT EXISTS (SELECT 1 FROM tags t CROSS JOIN customers c WHERE t.order_id = o.id)")
    );
    for unfixed in [
        "SELECT id FROM orders WHERE id NOT IN (SELECT order_id FROM tags)",
        "SELECT id FROM orders o WHERE o.note NOT IN (SELECT 'x' || order_id FROM tags)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT order_id FROM tags UNION SELECT NULL)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t WHERE t.label IS NOT NULL OR t.label IS NULL)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t JOIN orders x ON x.note = t.label)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t ORDER BY 1)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT DISTINCT t.order_id FROM tags t)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t GROUP BY t.order_id)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT t.order_id FROM tags t, LATERAL (SELECT 1) l)",
        "SELECT id FROM orders o WHERE o.id NOT IN (SELECT o.note)",
        "SELECT id FROM orders o WHERE o.note NOT IN (SELECT t.label FROM tags t)",
    ] {
        assert_eq!(fixed(unfixed), None, "{unfixed}");
    }
}

#[test]
fn a_column_after_an_in_list_parameter_is_underlined_where_written() {
    let schema = schema("postgres");
    let sql = "SELECT id FROM orders WHERE id NOT IN :ids AND totl = :total";
    let (_, found) = analyzer::analyze_with_diagnostics(sql, "postgres", Some(&schema));
    let span = found[0].span.clone().expect("a span");
    assert_eq!(&sql[span], "totl");
}

#[rustfmt::skip]
const SECURITY: &[Case] = &[
    ("postgres", "SELECT pg_read_file('/etc/passwd')", &["server-access"]),
    ("postgres", "SELECT * FROM dblink('dbname=x', 'SELECT 1') AS t(a int)", &["server-access"]),
    ("postgres", "COPY orders FROM PROGRAM 'curl x'", &["server-access"]),
    ("postgres", "COPY orders TO '/tmp/out'", &["server-access"]),
    ("postgres", "COPY (SELECT 'to' FROM orders) TO '/tmp/out'", &["server-access"]),
    ("postgres", "COPY (SELECT id FROM orders) TO STDOUT", &[]),
    ("postgres", "SELECT * FROM orders, LATERAL pg_ls_dir(path) AS f", &["server-access"]),
    ("postgres", "SET ROLE NONE", &[]),
    ("postgres", "SET role = $1", &["set-role"]),
    ("postgres", "SET role = E'admin'", &["set-role"]),
    ("postgres", "SET app.role = 'admin'", &[]),
    ("postgres", "COPY orders TO STDOUT", &[]),
    ("postgres", "SET ROLE admin", &["set-role"]),
    ("postgres", "SET LOCAL ROLE admin", &[]),
    ("postgres", "SET role = admin", &["set-role"]),
    ("postgres", "SET LOCAL role = admin", &[]),
    ("postgres", "SET SESSION AUTHORIZATION admin", &["set-role"]),
    ("postgres", "SET SESSION AUTHORIZATION DEFAULT", &[]),
    ("postgres", "SELECT set_config('role', 'admin', false)", &["set-role"]),
    ("postgres", "SELECT set_config('role', 'admin', true)", &[]),
    ("postgres", "SELECT set_config(current_setting('x'), 'admin', false)", &[]),
    ("postgres", "SELECT id FROM customers AS c WHERE c.password = md5($1)", &["weak-credential-hash"]),
    ("postgres", "SELECT id FROM customers WHERE sha1($1) = password", &["weak-credential-hash"]),
    ("postgres", "SELECT id FROM customers WHERE password = digest($1, 'sha256')", &[]),
    ("postgres", "SELECT id FROM customers WHERE password = digest($1, 2)", &[]),
    ("postgres", "SELECT id FROM customers WHERE password = digest($1, $$md5$$)", &[]),
    ("postgres", "SELECT id FROM customers WHERE password = digest(VARIADIC $1)", &[]),
    ("postgres", "SELECT id FROM customers WHERE md5(name) = md5($1)", &[]),
    ("postgres", "UPDATE customers SET passwd = encode(digest($1, 'MD5'), 'hex') WHERE id = 1", &["weak-credential-hash"]),
    ("postgres", "INSERT INTO customers (id, password) VALUES (1, md5($1))", &["weak-credential-hash"]),
    ("postgres", "INSERT INTO customers SELECT 1, md5($1)", &[]),
    ("postgres", "UPDATE customers SET name = md5($1) WHERE id = 1", &[]),
    ("postgres", "SELECT id FROM customers WHERE password < md5($1)", &[]),
    ("postgres", "SELECT id FROM customers WHERE password <> md5($1)", &["weak-credential-hash"]),
    ("postgres", "SELECT id FROM customers WHERE password = md5(sha1($1) || md5($1))", &["weak-credential-hash"]),
    ("postgres", "SELECT id FROM customers WHERE (password = md5($1)) = passwd", &["weak-credential-hash", "weak-credential-hash"]),
    ("postgres", "SELECT lo_import FROM orders", &[]),
    ("postgres", "SELECT id FROM customers WHERE password = digest(name, algo => 'md5') || current_user", &[]),
    ("postgres", "SELECT id FROM customers WHERE password = digest(name, upper('md5'))", &[]),
    ("postgres", "SELECT set_config(r => 'role', 'admin', false)", &[]),
    ("mysql", "SELECT md5(password) FROM customers WHERE password = md5(?)", &[]),
];

fn security(dialect: &str, sql: &str) -> Vec<String> {
    let schema = schema(dialect);
    let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
    found
        .into_iter()
        .filter(|d| d.rule.group() == sqlty_rules::Group::Security)
        .map(|d| d.rule.name().to_string())
        .collect()
}

#[test]
fn each_query_reports_what_reaches_past_the_database() {
    check(SECURITY, security);
}

const VIEWS: &str = "
CREATE TABLE src (id INT, n INT);
CREATE VIEW agg AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE VIEW expr AS SELECT id, n + 1 AS plus FROM src;
CREATE MATERIALIZED VIEW mat AS SELECT id FROM src;
CREATE VIEW ok AS SELECT id, n FROM src;
CREATE VIEW star AS SELECT *, n * 2 AS \"Twice\", (SELECT max(n) FROM src) AS top FROM src;
CREATE VIEW onv AS SELECT id FROM ok;
CREATE VIEW onmat AS SELECT id FROM mat;
CREATE VIEW paren AS (SELECT id FROM src);
CREATE VIEW paren_limit AS (SELECT id FROM src) LIMIT 1;
CREATE VIEW tab AS TABLE src;
CREATE VIEW ptab AS (TABLE src);
CREATE VIEW grouped AS SELECT 1 AS one FROM src GROUP BY ();
CREATE VIEW ranked AS SELECT id, row_number() OVER () AS r FROM src;
CREATE TABLE ct AS SELECT id FROM src;
CREATE VIEW unioned AS SELECT id FROM src UNION SELECT id FROM src;
CREATE VIEW nested AS SELECT (id), (n) + 1 AS more FROM src;
CREATE TRIGGER late INSTEAD OF DELETE ON main.later FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW later AS SELECT id FROM src;
CREATE TRIGGER early INSTEAD OF DELETE ON trig FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW trig AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t INSTEAD OF INSERT OR UPDATE ON trig FOR EACH ROW EXECUTE FUNCTION f();
CREATE OR REPLACE TRIGGER t INSTEAD OF INSERT OR UPDATE ON trig FOR EACH ROW EXECUTE FUNCTION f();
CREATE TRIGGER IF NOT EXISTS gone INSTEAD OF UPDATE ON trig FOR EACH ROW EXECUTE FUNCTION f();
CREATE TRIGGER other INSTEAD OF UPDATE ON public.ruled FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW ruled AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE RULE r AS ON DELETE TO ruled DO INSTEAD NOTHING;
CREATE RULE c AS ON INSERT TO ruled WHERE new.id > 1 DO INSTEAD NOTHING;
CREATE RULE a AS ON UPDATE TO ruled DO ALSO NOTHING;
CREATE TRIGGER after_insert AFTER INSERT ON ruled FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW dropped AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t2 INSTEAD OF INSERT ON dropped FOR EACH ROW EXECUTE FUNCTION f();
CREATE RULE r2 AS ON DELETE TO dropped DO INSTEAD NOTHING;
DROP TRIGGER t2 ON dropped;
DROP RULE r2 ON dropped;
DROP TRIGGER gone;
CREATE VIEW again AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t3 INSTEAD OF INSERT ON again FOR EACH ROW EXECUTE FUNCTION f();
DROP VIEW again;
CREATE VIEW again AS SELECT id, count(*) AS n FROM src GROUP BY id;
";

#[rustfmt::skip]
const VIEW_WRITES: &[Case] = &[
    ("postgres", "INSERT INTO agg (id) VALUES (1)", &["[rejected-query] PostgreSQL cannot insert into view `agg`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "UPDATE expr SET plus = 2, id = 1", &["[rejected-query] PostgreSQL cannot update column `plus` of view `expr`: it is an expression, not a column of `src`"]),
    ("postgres", "UPDATE expr SET (id, plus) = (1, 2)", &["[rejected-query] PostgreSQL cannot update column `plus` of view `expr`: it is an expression, not a column of `src`"]),
    ("postgres", "DELETE FROM mat", &["[rejected-query] PostgreSQL cannot change materialized view `mat`"]),
    ("postgres", "UPDATE star SET \"Twice\" = 1", &["[rejected-query] PostgreSQL cannot update column `Twice` of view `star`: it is an expression, not a column of `src`"]),
    ("postgres", "UPDATE star SET top = 1", &["[rejected-query] PostgreSQL cannot update column `top` of view `star`: it is an expression, not a column of `src`"]),
    ("postgres", "INSERT INTO onmat VALUES (1)", &["[rejected-query] PostgreSQL cannot insert into view `onmat`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "DELETE FROM paren_limit", &["[rejected-query] PostgreSQL cannot delete from view `paren_limit`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "DELETE FROM grouped", &["[rejected-query] PostgreSQL cannot delete from view `grouped`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "DELETE FROM ranked", &["[rejected-query] PostgreSQL cannot delete from view `ranked`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "UPDATE agg SET id = 1 FROM src WHERE agg.id = src.id", &["[rejected-query] PostgreSQL cannot update view `agg`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger"]),
    ("postgres", "DELETE FROM agg USING src WHERE agg.id = src.id", &["[rejected-query] PostgreSQL cannot delete from view `agg`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "MERGE INTO agg USING src ON agg.id = src.id WHEN MATCHED THEN UPDATE SET id = 1 WHEN NOT MATCHED THEN INSERT (id) VALUES (1)", &["[rejected-query] PostgreSQL cannot update view `agg`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger", "[rejected-query] PostgreSQL cannot insert into view `agg`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "MERGE INTO expr USING src ON expr.id = src.id WHEN MATCHED THEN UPDATE SET plus = 1", &["[rejected-query] PostgreSQL cannot update column `plus` of view `expr`: it is an expression, not a column of `src`"]),
    ("postgres", "MERGE INTO ruled USING src ON ruled.id = src.id WHEN MATCHED THEN DELETE", &["[rejected-query] PostgreSQL cannot delete from view `ruled`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "MERGE INTO ok USING src ON ok.id = src.id WHEN MATCHED THEN DO NOTHING", &[]),
    ("postgres", "INSERT INTO trig (id) VALUES (1)", &[]),
    ("postgres", "UPDATE trig SET id = 1", &[]),
    ("postgres", "DELETE FROM trig", &[]),
    ("postgres", "DELETE FROM ruled", &[]),
    ("postgres", "UPDATE ruled SET id = 1", &[]),
    ("postgres", "INSERT INTO ruled (id) VALUES (1)", &["[rejected-query] PostgreSQL cannot insert into view `ruled`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "INSERT INTO dropped (id) VALUES (1)", &["[rejected-query] PostgreSQL cannot insert into view `dropped`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "DELETE FROM dropped", &["[rejected-query] PostgreSQL cannot delete from view `dropped`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "INSERT INTO again (id) VALUES (1)", &["[rejected-query] PostgreSQL cannot insert into view `again`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"]),
    ("postgres", "INSERT INTO ok VALUES (1, 2)", &[]),
    ("postgres", "INSERT INTO onv VALUES (1)", &[]),
    ("postgres", "INSERT INTO paren VALUES (1)", &[]),
    ("postgres", "INSERT INTO tab VALUES (1, 2)", &[]),
    ("postgres", "INSERT INTO ptab VALUES (1, 2)", &[]),
    ("postgres", "INSERT INTO ct VALUES (1)", &[]),
    ("postgres", "INSERT INTO src VALUES (1, 2)", &[]),
    ("postgres", "UPDATE agg AS a SET id = 1 FROM agg AS b JOIN src ON true", &["[rejected-query] PostgreSQL cannot update view `agg`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger"]),
    ("postgres", "DELETE FROM (SELECT 1) AS s", &[]),
    ("postgres", "SELECT id FROM agg", &[]),
    ("postgres", "DELETE FROM unioned", &["[rejected-query] PostgreSQL cannot delete from view `unioned`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"]),
    ("postgres", "UPDATE nested SET id = 1", &[]),
    ("postgres", "UPDATE nested SET more = 1", &["[rejected-query] PostgreSQL cannot update column `more` of view `nested`: it is an expression, not a column of `src`"]),
    ("postgres", "INSERT INTO FUNCTION f() VALUES (1)", &[]),
    ("sqlite", "DELETE FROM later", &[]),
    ("sqlite", "DELETE FROM ok", &["[rejected-query] SQLite cannot delete from view `ok`: it has no `INSTEAD OF DELETE` trigger"]),
    ("sqlite", "UPDATE onv SET id = 1", &["[rejected-query] SQLite cannot update view `onv`: it has no `INSTEAD OF UPDATE` trigger"]),
    ("sqlite", "INSERT INTO trig (id) VALUES (1)", &[]),
    ("sqlite", "DELETE FROM a, b USING a JOIN b", &[]),
    ("mysql", "DELETE FROM ok", &[]),
];

fn view_writes(dialect: &str, sql: &str) -> Vec<String> {
    let schema = analyzer::load_schema_with_skipped(VIEWS, dialect).0;
    let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
    found
        .into_iter()
        .filter(|d| d.rule == Rule::RejectedQuery)
        .map(|d| format!("[{}] {}", d.rule.name(), d.message))
        .collect()
}

#[test]
fn each_write_to_a_view_is_judged_as_the_database_does() {
    check(VIEW_WRITES, view_writes);
}

const FLAVORED: &str = "
CREATE TABLE users (id INT, name TEXT, doc JSON, CONSTRAINT users_pkey PRIMARY KEY (id));
CREATE TABLE notes (body TEXT, seen TIMESTAMPTZ);
CREATE TABLE copied AS SELECT lower('a') AS name;
CREATE SEQUENCE shop.ids;
CREATE INDEX notes_body ON notes (body);
";

#[rustfmt::skip]
const FLAVORS: &[Case] = &[
    ("mariadb", "INSERT INTO users (id) VALUES (1) RETURNING id", &[]),
    ("mysql", "INSERT INTO users (id) VALUES (1) RETURNING id", &["[rejected-query] MySQL has no `RETURNING`; MariaDB has it with dialect = \"mariadb\""]),
    ("mysql", "UPDATE users SET id = 1 WHERE id = 2 RETURNING id", &["[rejected-query] MySQL has no `RETURNING`; MariaDB has it with dialect = \"mariadb\""]),
    ("mariadb", "UPDATE users SET id = 1 WHERE id = 2 RETURNING id", &["[rejected-query] MariaDB has no `UPDATE ... RETURNING`"]),
    ("mariadb", "VALUES ROW(1), ROW(2)", &["[rejected-query] MariaDB has no `VALUES ROW(...)`"]),
    ("mariadb", "SELECT 1 FROM users u, LATERAL (SELECT u.id) d", &["[rejected-query] MariaDB has no `LATERAL`"]),
    ("mariadb", "SELECT doc -> '$.a' FROM users", &["[rejected-query] MariaDB has no `->` operator; use JSON_EXTRACT(...)"]),
    ("mariadb", "SELECT doc ->> '$.a' FROM users", &["[rejected-query] MariaDB has no `->>` operator; use JSON_UNQUOTE(JSON_EXTRACT(...))"]),
    ("mariadb", "SELECT CAST(name AS JSON) FROM users", &["[rejected-query] MariaDB has no `CAST(... AS JSON)`"]),
    ("mariadb", "SELECT JSON_VALUE(doc, '$.a' RETURNING SIGNED) FROM users", &["[rejected-query] MariaDB has no `JSON_VALUE(... RETURNING type)`"]),
    ("mariadb", "SELECT JSON_VALUE(doc, '$.a'), CURRENT_TIMESTAMP FROM users", &[]),
    ("mariadb", "SELECT NEXT VALUE FOR shop.ids, NEXTVAL(shop.ids)", &[]),
    ("mariadb", "SELECT NEXTVAL(1), NEXTVAL(shop.*)", &["[unsupported-syntax] expression `NEXTVAL(1)` is not typed", "[unsupported-syntax] expression `NEXTVAL(shop.*)` is not typed"]),
    ("mariadb", "SELECT NEXT VALUE FOR lost", &["[unknown-table] sequence `lost` is not defined in the schema"]),
    ("mariadb", "SELECT NEXT VALUE FOR (1)", &[]),
    ("mariadb", "SELECT name VALUE FOR UPDATE", &["[unknown-column] column `name` does not exist: the query has no FROM"]),
    ("cockroachdb", "MERGE INTO users USING notes ON true WHEN MATCHED THEN DELETE", &["[rejected-query] CockroachDB has no `MERGE`; use UPSERT or INSERT ... ON CONFLICT"]),
    ("cockroachdb", "SELECT 1 FROM JSON_TABLE('[]', '$' COLUMNS (a INT PATH '$')) t", &["[rejected-query] CockroachDB has no `JSON_TABLE`"]),
    ("cockroachdb", "SELECT id FROM users TABLESAMPLE SYSTEM (10)", &["[rejected-query] CockroachDB has no `TABLESAMPLE`"]),
    ("cockroachdb", "UPSERT INTO users (id, name) VALUES (1, 'a')", &[]),
    ("cockroachdb", "UPSERT INTO public.users AS u (id) VALUES (1) RETURNING u.id", &[]),
    ("cockroachdb", "UPSERT INTO users VALUES (1, 'a', NULL)", &[]),
    ("cockroachdb", "DELETE FROM users WHERE id = 1 RETURNING NOTHING", &[]),
    ("cockroachdb", "SELECT rowid FROM users", &["[unknown-column] column `rowid` does not exist in `users`"]),
    ("cockroachdb", "SELECT rowid FROM notes", &[]),
    ("cockroachdb", "INSERT INTO notes (seen) VALUES ($1 + interval '1 day')", &[]),
];

fn flavored(dialect: &str, sql: &str) -> Vec<String> {
    let schema = analyzer::load_schema_with_skipped(FLAVORED, dialect).0;
    let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
    found
        .into_iter()
        .map(|d| format!("[{}] {}", d.rule.name(), d.message))
        .collect()
}

#[test]
fn each_flavor_rejects_what_its_server_does() {
    check(FLAVORS, flavored);
}

#[test]
fn a_sequence_is_unknown_only_to_a_schema() {
    let sql = "SELECT NEXT VALUE FOR lost";
    let (_, found) = analyzer::analyze_with_diagnostics(sql, "mariadb", None);
    assert!(found.iter().all(|d| d.rule != Rule::UnknownTable));
}

#[test]
fn cockroachdb_types_an_untyped_parameter_as_the_column() {
    let params = analyzer::analyze_params(
        "INSERT INTO notes (seen) VALUES ($1 + interval '1 day')",
        "cockroachdb",
        Some(&analyzer::load_schema_with_skipped(FLAVORED, "cockroachdb").0),
    );
    let untyped = params.map(|params| params[0].untyped_sql_type.clone());
    assert_eq!(untyped, Some(None));
}

#[test]
fn a_dialect_is_named_as_its_database() {
    let names = ["mariadb", "cockroachdb", "clickhouse", "snowflake"]
        .map(|dialect| analyzer::parse("SELECT 1", dialect).dialect().database());
    assert_eq!(names, ["MariaDB", "CockroachDB", "ClickHouse", "snowflake"]);
}

#[test]
fn values_that_differ_past_the_cut_are_reported_apart() {
    let (schema, _) = analyzer::load_schema_with_skipped(
        "CREATE TABLE t (id INT NOT NULL, st TEXT NOT NULL CHECK (st IN ('on', 'off')), n TEXT);",
        "postgres",
    );
    let long = "a".repeat(210);
    let found = |sql: &str| {
        let sql = sql.replace("LONG", &long);
        let found = analyzer::analyze_with_diagnostics(&sql, "postgres", Some(&schema)).1;
        let cut = found.iter().filter(|item| item.message.contains('…'));
        cut.count()
    };
    let cases = [
        ("INSERT INTO t (id, st) VALUES (1, 'LONG1'), (2, 'LONG2')", 2),
        ("INSERT INTO t (id, st) VALUES (1, 'LONG1'), (2, 'LONG1')", 1),
        ("SELECT id FROM t WHERE st = 'LONG1' AND st = 'LONG2'", 2),
        ("MERGE INTO t USING t u ON t.id = u.id WHEN MATCHED THEN UPDATE SET st = lower(u.n || 'LONG1') WHEN NOT MATCHED THEN INSERT (id, st) VALUES (1, lower(u.n || 'LONG2'))", 2),
    ];
    for (sql, expected) in cases {
        assert_eq!(found(sql), expected, "{sql}");
    }
}
