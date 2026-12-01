# String values

Inside a string compared with a column or written to it, completion offers the strings
the column holds: an enum's labels, or the constants of a `CHECK (column IN (...))`.
Nothing else completes inside a string.

`schema.sql`:

```sql
CREATE TYPE status AS ENUM ('draft', 'sent', 'paid');
CREATE TABLE invoices (
    id INT,
    status status NOT NULL,
    kind TEXT CHECK (kind IN ('one-off', 'monthly')),
    note TEXT
);
CREATE TABLE payments (id INT, invoice_id INT, state status);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Compared

```python
q = "--sql\nSELECT id FROM invoices WHERE status = '<CURSOR>'"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

```python
q = "--sql\nSELECT id FROM invoices WHERE status <> '<CURSOR>"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

```python
q = "--sql\nSELECT id FROM invoices WHERE '<CURSOR>' = status"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

```python
q = "--sql\nSELECT id FROM invoices WHERE status IN ('draft', '<CURSOR>')"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

## Typed prefix

```python
q = "--sql\nSELECT id FROM invoices WHERE status = 'pa<CURSOR>'"
# completions: paid value -
```

## CHECK constants

```python
q = "--sql\nSELECT id FROM invoices WHERE kind = '<CURSOR>'"
# completions: one-off value -
# completions: monthly value -
```

## Qualified, joined

```python
q = "--sql\nSELECT i.id FROM invoices i JOIN payments p ON p.invoice_id = i.id AND p.state = '<CURSOR>'"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

## Through a CTE

```python
q = "--sql\nWITH open AS (SELECT id, status FROM invoices) SELECT id FROM open WHERE status = '<CURSOR>'"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

## Through a subquery

```python
q = "--sql\nSELECT s.id FROM (SELECT id, status FROM invoices) s WHERE s.status IN ('<CURSOR>"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

## Written

```python
q = "--sql\nINSERT INTO invoices (id, status) VALUES (1, '<CURSOR>')"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

```python
q = "--sql\nUPDATE invoices SET status = '<CURSOR>' WHERE id = 1"
# completions: draft value -
# completions: sent value -
# completions: paid value -
```

## No known values

```python
q = "--sql\nSELECT id FROM invoices WHERE note = '<CURSOR>'"
# completions: None
```

```python
q = "--sql\nSELECT id FROM invoices WHERE id = 1 AND '<CURSOR>"
# completions: None
```

## A quote in a value

A value is inserted as the string writes it, its quotes doubled.

`schema.sql`:

```sql
CREATE TYPE mood AS ENUM ('fine', 'it''s ok');
CREATE TABLE days (id INT, mood mood);
```

```python
q = "--sql\nSELECT id FROM days WHERE mood = 'it''<CURSOR>"
# completions: it''s ok value -
```
