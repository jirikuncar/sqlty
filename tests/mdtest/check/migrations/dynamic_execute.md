# EXECUTE of a parameter

`dynamic-execute` reports a PL/pgSQL function that runs a text parameter as SQL.

```toml
[tool.sqlty.rules]
dynamic-execute = "warn"
```

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
```

## Joined text

```sql migration
-- error: [dynamic-execute] "function `joined` runs `EXECUTE` on SQL that contains its parameter `t` unquoted, so whoever chooses the value can add SQL: use `format` with `%I` for a name or `%L` for a value, or pass the value with `USING`"
CREATE FUNCTION joined(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'DELETE FROM ' || t; END $$;
-- error: [dynamic-execute] "procedure `app.whole` runs `EXECUTE` on SQL that contains its parameter `stmt` unquoted, so whoever chooses the value can add SQL: use `format` with `%I` for a name or `%L` for a value, or pass the value with `USING`"
CREATE OR REPLACE PROCEDURE app.whole(IN stmt varchar(100)) AS 'BEGIN EXECUTE stmt; END' LANGUAGE 'plpgsql';
-- error: [dynamic-execute] "its parameter `$2`"
CREATE FUNCTION unnamed(int, text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE concat('SELECT ', $1, $2); END $$;
-- error: [dynamic-execute] "its parameter `a` unquoted"
-- error: [dynamic-execute] "its parameter `b` unquoted"
CREATE FUNCTION two(a text, b text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'SELECT ' || lower(a) || coalesce(b, ''); END $$;
```

## Format placeholders

Only `%s` leaves its argument as it is, counted by position or named with `%n$s`.

```sql migration
-- error: [dynamic-execute] "its parameter `cond` unquoted"
CREATE FUNCTION f(tab text, cond text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE format('DELETE FROM %I WHERE %s', tab, cond); END $$;
-- error: [dynamic-execute] "its parameter `cond` unquoted"
CREATE FUNCTION g(tab text, cond text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE format('SELECT 100 %% 7 FROM %I WHERE %s', tab, cond); END $$;
-- error: [dynamic-execute] "its parameter `cond` unquoted"
CREATE FUNCTION numbered(cond text, tab text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE format('DELETE FROM %2$I WHERE %1$s', cond, tab); END $$;
CREATE FUNCTION h(tab text, val text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE format('DELETE FROM %I WHERE email = %L', tab, val); END $$;
```

## Every form of EXECUTE

```sql migration
-- error: [dynamic-execute] "its parameter `q` unquoted"
CREATE FUNCTION rows_of(q text) RETURNS SETOF users LANGUAGE plpgsql AS $$ BEGIN RETURN QUERY EXECUTE q; END $$;
-- error: [dynamic-execute] "its parameter `q` unquoted"
CREATE FUNCTION loops(q text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE r record; BEGIN FOR r IN EXECUTE q LOOP NULL; END LOOP; END $$;
-- error: [dynamic-execute] "its parameter `q` unquoted"
CREATE FUNCTION opens(q text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE c refcursor; BEGIN OPEN c FOR EXECUTE q USING 1; END $$;
-- error: [dynamic-execute] "its parameter `q` unquoted"
CREATE FUNCTION into_var(q text) RETURNS int LANGUAGE plpgsql AS $$ DECLARE n int; BEGIN IF true THEN EXECUTE q INTO n; END IF; RETURN n; END $$;
```

## Local variables

An assignment passes the parameter on, and one of quoted text ends it.

```sql migration
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION built(t text) RETURNS void LANGUAGE plpgsql AS $$
DECLARE q text := 'DELETE FROM ';
BEGIN
  q := q || t;
  q := q || ' WHERE true';
  EXECUTE q;
END $$;
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION declared(t text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE q text DEFAULT 'TABLE ' || t; BEGIN EXECUTE q; END $$;
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION equals(t text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE q text; BEGIN IF t = 'x' THEN q = 'TABLE ' || t; END IF; EXECUTE q; END $$;
-- error: [dynamic-execute] "its parameter `$1` unquoted"
CREATE FUNCTION aliased(text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE t ALIAS FOR $1; BEGIN EXECUTE t; END $$;
-- error: [dynamic-execute] "its parameter `tabs` unquoted"
CREATE FUNCTION each_of(tabs text[]) RETURNS void LANGUAGE plpgsql AS $$ DECLARE t text; BEGIN FOREACH t IN ARRAY tabs LOOP EXECUTE 'TRUNCATE ' || t; END LOOP; END $$;
CREATE FUNCTION requoted(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN t := quote_ident(t); EXECUTE 'DELETE FROM ' || t; END $$;
```

## A branch does not end it

A variable quoted in one branch only still carries the parameter.

```sql migration
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION branches(t text, raw boolean) RETURNS void LANGUAGE plpgsql AS $$
DECLARE q text;
BEGIN
  IF raw THEN q := 'TABLE ' || t; ELSE q := format('TABLE %I', t); END IF;
  EXECUTE q;
END $$;
```

Inside the branch, the quoted value is what runs.

```sql migration
CREATE FUNCTION in_branch(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN IF t <> '' THEN t := quote_ident(t); EXECUTE 'TABLE ' || t; END IF; END $$;
```

## A block ends its variables

```sql migration
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION shadowed(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN DECLARE t text := 'users'; BEGIN NULL; END; EXECUTE t; END $$;
CREATE FUNCTION inner_only(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN DECLARE t text := 'SELECT 1'; BEGIN EXECUTE t; END; END $$;
```

## SELECT INTO

```sql migration
-- error: [dynamic-execute] "its parameter `t` unquoted"
CREATE FUNCTION selected(t text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE q text; BEGIN SELECT 'TABLE ' || t INTO q; EXECUTE q; END $$;
CREATE FUNCTION selected_quoted(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN SELECT quote_ident(t) INTO t; EXECUTE 'TABLE ' || t; END $$;
```

## The type of a variable

Text that is not a table fails when it is assigned to a `regclass`.

```sql migration
CREATE FUNCTION resolved(t text) RETURNS void LANGUAGE plpgsql AS $$ DECLARE rel regclass := t; BEGIN EXECUTE 'TABLE ' || rel; END $$;
```

## Accepted

```sql migration
CREATE FUNCTION bound(v text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'DELETE FROM users WHERE email = $1' USING v; END $$;
CREATE FUNCTION quoted(t text, v text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'DELETE FROM ' || quote_ident(t) || ' WHERE email = ' || quote_literal(v); END $$;
CREATE FUNCTION nullable(v text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'UPDATE users SET email = ' || quote_nullable(v); END $$;
CREATE FUNCTION typed(t regclass, n int) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'SELECT * FROM ' || t || ' LIMIT ' || n; END $$;
CREATE FUNCTION casted(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'TABLE ' || t::regclass; END $$;
CREATE FUNCTION chosen(dir text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'SELECT 1 ORDER BY 1 ' || CASE WHEN dir = 'desc' THEN 'DESC' ELSE 'ASC' END; END $$;
CREATE FUNCTION output(OUT q text) LANGUAGE plpgsql AS $$ BEGIN q := 'SELECT 1'; EXECUTE q; END $$;
CREATE FUNCTION grants(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN GRANT EXECUTE ON FUNCTION now() TO app; END $$;
CREATE FUNCTION text_only(t text) RETURNS text LANGUAGE sql AS $$ SELECT 'EXECUTE ' || t $$;
CREATE FUNCTION commented(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN -- EXECUTE t;
  RAISE NOTICE 'EXECUTE %', t; END $$;
```

## Existing functions

`against.sql`:

```sql
CREATE FUNCTION old(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE t; END $$;
```

```sql migration
CREATE FUNCTION old(t text) RETURNS void LANGUAGE plpgsql AS $$ BEGIN EXECUTE t; END $$;
```
