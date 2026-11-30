# 0013. Real databases and libraries as oracles

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

A test that compares sqlty with sqlty only proves consistency. The ground truth for a type or an accepted input is what the server, the driver or CPython does. Each oracle has its own layer of conversion, so the harness must say which layer it compares.

## Decisions

- The Django comparison takes the expected Python type from Django, above the driver, after its converters ran. A mismatch is therefore a converter difference to document, unless sqlty's type differs from the driver's. [scripts/compat/django_rows.py:1](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/compat/django_rows.py#L1)
- sqlglot's expected types are sqlglot's, not the database's. With a PostgreSQL or MySQL server configured each row runs on the server and the type returned by the reference driver is the expected one, with sqlglot's type kept as provenance. Rows the server rejects are not comparable; without a server the SQL type is mapped to Python as sqlty maps it. [scripts/compat/sqlglot_rows.py:1](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/compat/sqlglot_rows.py#L1)
- MySQL nullability is reported by `scripts/compat/mysql_nullability.py` rather than asserted in the describe test, because the server reports nullable for many expressions that sqlty proves non-null. [tests/test_server_describe.py:1](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_server_describe.py#L1)
- The PostgreSQL driver value test fetches with `prepare=False`, because each case recreates table `t` with a different column type, which would invalidate a statement psycopg prepared automatically. [tests/test_driver_values.py:103](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_driver_values.py#L103)
- Each PostgreSQL input check accepts at least what the server accepts. Date, time and interval text is rejected only when it cannot hold a value or is an out-of-range ISO value. [rust/crates/sqlty-python/src/input.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/input.rs#L1)
- The Rust text-rejection cases mirror `tests/test_param_text.py`, which checks them against a real server, so every case rejected here is one the server rejects too. [rust/crates/sqlty-python/tests/input.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/tests/input.rs#L1)
- The unparse fuzzer draws only characters assigned in every Unicode version both Rust and CPython may carry, because newer characters may print escaped on one side only and cause false mismatches. [tests/test_rust_unparse.py:25](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_rust_unparse.py#L25)

## Consequences

A new input check or type mapping gets a case that runs on a server. An input check never rejects what the server accepts. A known disagreement with an oracle is reported and documented, not asserted away.
