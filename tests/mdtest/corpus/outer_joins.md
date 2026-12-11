# Corpus: outer joins

An outer join null-extends its optional side, whatever the constraints, until a condition NULL
cannot satisfy brings it back. Inner joins keep the declared nullability.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE workflows (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE steps (
    id BIGSERIAL PRIMARY KEY,
    workflow_id BIGINT NOT NULL REFERENCES workflows(id),
    position INT NOT NULL,
    title TEXT NOT NULL
);
CREATE TABLE employees (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    manager_id BIGINT REFERENCES employees(id)
);
CREATE TYPE channel AS ENUM ('online', 'offline');
CREATE TABLE books (id UUID PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE purchases (
    id UUID PRIMARY KEY,
    book_id UUID NOT NULL REFERENCES books(id),
    channel channel NOT NULL,
    created_at TIMESTAMPTZ
);
CREATE TABLE directory_entries (uuid UUID PRIMARY KEY, name TEXT, logo TEXT NOT NULL, archived_at TIMESTAMPTZ);
CREATE TABLE applications (id BIGSERIAL PRIMARY KEY, directory_id UUID);
CREATE TABLE providers (id BIGINT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE sources (id BIGINT PRIMARY KEY, provider_id BIGINT REFERENCES providers(id));
CREATE TABLE member (id SERIAL PRIMARY KEY, first_name TEXT NOT NULL);
CREATE TABLE member_team (
    id SERIAL PRIMARY KEY,
    member_id INTEGER NOT NULL REFERENCES member(id),
    team_id INTEGER NOT NULL
);
CREATE VIEW visible_member AS SELECT id FROM member;
CREATE TABLE songs (id SERIAL PRIMARY KEY, artist TEXT NOT NULL, title TEXT NOT NULL);
CREATE TABLE top50 (
    id SERIAL PRIMARY KEY,
    week INTEGER NOT NULL,
    song_id INTEGER NOT NULL REFERENCES songs(id),
    position INTEGER NOT NULL
);
CREATE TABLE workspace (id UUID PRIMARY KEY, title TEXT NOT NULL);
CREATE TABLE data_set_metadata (
    data_set_id UUID PRIMARY KEY,
    owner_id UUID,
    workspace_id UUID NOT NULL REFERENCES workspace(id)
);
CREATE TABLE container_data_set_bridge (
    container_id UUID NOT NULL,
    data_set_id UUID NOT NULL,
    PRIMARY KEY (container_id, data_set_id)
);
CREATE TABLE platform (id UUID PRIMARY KEY, data_set_id UUID);
CREATE TABLE prompt_item (id INTEGER PRIMARY KEY, model TEXT NOT NULL);
CREATE TABLE category (id INTEGER PRIMARY KEY, name TEXT NOT NULL, slug TEXT);
CREATE TABLE prompt_categories (
    prompt_id INTEGER NOT NULL REFERENCES prompt_item(id),
    category_id INTEGER NOT NULL REFERENCES category(id)
);
```

## Which side is null-extended

`LEFT JOIN` null-extends the right relation, `RIGHT JOIN` the left one and `FULL JOIN` both; inner
and cross joins null-extend nothing. A relation the query does not have is unknown.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL);
CREATE TABLE tags (post_id INTEGER NOT NULL, tag TEXT NOT NULL);
```

```sql
SELECT u.id, u.name, p.id, p.title FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str, int | None, str | None]

SELECT u.id, p.id FROM users u RIGHT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int]

SELECT u.id, p.id FROM users u FULL JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int | None]

SELECT u.id, p.id FROM users u JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, int]

SELECT u.id, p.id FROM users u CROSS JOIN posts p
-- inferred: tuple[int, int]

-- An alias, a column or a table the query does not have gives no type.
SELECT x.id FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: None

SELECT u.id, p.nope FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: None

SELECT u.id, p.id FROM users u LEFT JOIN missing p ON p.user_id = u.id
-- inferred: None
```

### Nested outer joins

Each outer join extends the relation it adds; the earlier ones stay as they were.

```sql
SELECT u.id, p.id, t.tag
FROM users u
LEFT JOIN posts p ON p.user_id = u.id
LEFT JOIN tags t ON t.post_id = p.id
-- inferred: tuple[int, int | None, str | None]

-- An outer join to a parenthesised group null-extends all of the group.
SELECT u.id, p.id, t.tag
FROM users u
LEFT JOIN (posts p JOIN tags t ON t.post_id = p.id) ON p.user_id = u.id
-- inferred: tuple[int, int | None, str | None]

-- An inner join after a `RIGHT JOIN` keeps the null-extension of the left side.
SELECT u.id, p.id, t.tag
FROM users u
RIGHT JOIN posts p ON p.user_id = u.id
JOIN tags t ON t.post_id = p.id
-- inferred: tuple[int | None, int, str]
```

## Null-extension by outer joins

```sql
-- The left side being a derived table changes nothing: an unmatched row still has NULL in every
-- column of `steps`.
SELECT wf.id, wf.name, s.id AS step_id, s.position, s.title
FROM (SELECT * FROM workflows w WHERE w.id = $1 LIMIT 1) wf
LEFT JOIN steps s ON s.workflow_id = wf.id
-- inferred: tuple[int, str, int | None, int | None, str | None]

-- The aliased copy is the optional side, and `COALESCE` with a non-null fallback is never NULL.
SELECT e.id, m.name AS manager_name, COALESCE(m.name, '') AS manager_name_or_empty
FROM employees e
LEFT JOIN employees m ON m.id = e.manager_id
-- inferred: tuple[int, str | None, str]

-- An enum column is null-extended like any other.
SELECT b.id, b.name, lp.channel, lp.created_at
FROM books b
LEFT JOIN (
    SELECT pe.book_id, pe.channel, pe.created_at
    FROM purchases pe
    WHERE pe.created_at = (SELECT max(p2.created_at) FROM purchases p2 WHERE p2.book_id = pe.book_id)
) lp ON lp.book_id = b.id
-- inferred: tuple[uuid.UUID, str, typing.Literal['online', 'offline'] | None, datetime.datetime | None]

-- Unmatched rows form a group whose key is NULL, so grouping keeps the columns nullable.
SELECT ad.name AS directory_name, ad.logo AS directory_logo, ad.uuid AS directory_uuid
FROM applications a
LEFT JOIN (SELECT name, logo, uuid FROM directory_entries WHERE archived_at IS NULL) ad ON ad.uuid = a.directory_id
GROUP BY ad.name, ad.logo, ad.uuid
-- inferred: tuple[str | None, str | None, uuid.UUID | None]

-- Grouping by the key of the optional side gives the unmatched rows a NULL key and NULL
-- dependent columns, while `count(*)` is never NULL.
SELECT count(*) AS n, providers.id, providers.name
FROM sources
LEFT JOIN providers ON providers.id = sources.provider_id
GROUP BY providers.id
-- inferred: tuple[int, int | None, str | None]

-- The inner join's condition is false for a NULL `member_team.member_id`, so it drops the
-- null-extended rows and `member_team` is back to its schema.
SELECT visible_member.id AS member_id, member_team.team_id
FROM member
LEFT JOIN member_team ON member_team.member_id = member.id
JOIN visible_member ON visible_member.id = member_team.member_id
-- inferred: tuple[int, int]

-- `(SELECT 1 AS id)` is the preserved side, and `member` can still miss.
SELECT subselect1.id, member.first_name
FROM (SELECT 1 AS id) AS subselect1
LEFT JOIN member ON subselect1.id = member.id
-- inferred: tuple[int, str | None]

-- Subtraction is strict, so it is NULL wherever `prev_week` was null-extended.
SELECT this_week.week AS cur_week,
       this_week.position AS cur_position,
       prev_week.position AS prev_position,
       (prev_week.position - this_week.position) AS delta,
       songs.artist, songs.title
FROM top50 AS this_week
JOIN songs ON songs.id = this_week.song_id
LEFT JOIN top50 AS prev_week
  ON prev_week.song_id = this_week.song_id AND prev_week.week = this_week.week - 1
WHERE this_week.week = 15
ORDER BY this_week.week, this_week.position
-- inferred: tuple[int, int, int | None, int | None, str, str]

-- Both branches read optional relations, so the `CASE` can be NULL; columns reached through
-- inner joins stay non-null.
SELECT m.data_set_id,
       CASE WHEN b.container_id IS NOT NULL THEN b.container_id ELSE p.id END AS reference_id,
       w.title AS workspace_name
FROM data_set_metadata m
JOIN workspace w ON w.id = m.workspace_id
LEFT JOIN container_data_set_bridge b ON b.data_set_id = m.data_set_id
LEFT JOIN platform p ON p.data_set_id = m.data_set_id
-- inferred: tuple[uuid.UUID, uuid.UUID | None, str]

-- `DISTINCT` and inner joins keep each column's declared nullability.
SELECT DISTINCT pi.model, c.name AS category_name, c.slug AS category_slug
FROM prompt_item pi
JOIN prompt_categories pc ON pi.id = pc.prompt_id
JOIN category c ON pc.category_id = c.id
ORDER BY pi.model ASC, c.name
-- inferred: tuple[str, str, str | None]
```

## LEFT JOIN to a filtered derived table

`WHERE title IS NOT NULL` holds inside the derived table, but the outer join still adds rows
where all of its columns are NULL.

`schema.sql`:

```sql
CREATE TABLE users (id UUID PRIMARY KEY, name TEXT);
CREATE TABLE posts (id UUID PRIMARY KEY, user_id UUID NOT NULL REFERENCES users(id), title TEXT);
```

```sql
SELECT u.id, u.name, p.id AS post_id, p.user_id, p.title
FROM users u
LEFT JOIN (SELECT * FROM posts WHERE posts.title IS NOT NULL) p ON p.user_id = u.id
-- inferred: tuple[uuid.UUID, str | None, uuid.UUID | None, uuid.UUID | None, str | None]
```

## Inner and left joins in either order

A later inner join that does not reference the left-joined table leaves it optional.

`schema.sql`:

```sql
CREATE TABLE users (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE posts (id BIGSERIAL PRIMARY KEY, title TEXT NOT NULL, user_id BIGINT NOT NULL REFERENCES users(id));
CREATE TABLE profiles (id BIGSERIAL PRIMARY KEY, bio TEXT NOT NULL, user_id BIGINT NOT NULL REFERENCES users(id));
```

```sql
SELECT u.name, p.title, pr.bio
FROM posts p
INNER JOIN users u ON p.user_id = u.id
LEFT JOIN profiles pr ON pr.user_id = u.id
-- inferred: tuple[str, str, str | None]

SELECT u.name, p.title, pr.bio
FROM posts p
LEFT JOIN profiles pr ON pr.user_id = p.user_id
INNER JOIN users u ON u.id = p.user_id
-- inferred: tuple[str, str, str | None]
```

## Conditions on the optional side

A `LEFT JOIN` makes the joined relation optional. A `WHERE` that NULL cannot satisfy on one of its columns drops the null-extended rows and brings the relation back to its schema; the `ON` of an outer join drops nothing.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nick TEXT, age INTEGER, prefs JSONB NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC(10, 2), note TEXT);
```

### A non-null column proves the row is there

```sql
SELECT users.id, orders.id, orders.total FROM users LEFT JOIN orders ON orders.user_id = users.id
-- inferred: tuple[int, int | None, decimal.Decimal | None]

SELECT users.id, orders.id, orders.total FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id IS NOT NULL
-- inferred: tuple[int, int, decimal.Decimal | None]

SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.total > 100
-- inferred: tuple[int, int]

-- `IS NULL` is the anti-join: the relation stays optional, and the column tested is `None`.
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id IS NULL
-- inferred: tuple[int, None]

-- An `OR` keeps the join optional unless both sides prove the relation.
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE users.id = 1 OR orders.id = 1
-- inferred: tuple[int, int | None]

SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id = 1 OR orders.total > 1
-- inferred: tuple[int, int]
```

`RIGHT` and `FULL` joins null-extend the other side, and a condition on the preserved
side proves nothing about it.

```sql
SELECT users.id, orders.id FROM users RIGHT JOIN orders ON orders.user_id = users.id WHERE users.id = 1
-- inferred: tuple[int, int]

SELECT users.id, orders.id FROM users FULL JOIN orders ON orders.user_id = users.id WHERE users.id = 1
-- inferred: tuple[int, int | None]
```

### The ON of a join and the rows it keeps

```sql
-- The ON of an outer join filters nothing
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id AND orders.total IS NOT NULL
-- inferred: tuple[int, int | None]

-- The ON of an inner join narrows earlier outer joins
SELECT users.id, orders.id, o2.id FROM users LEFT JOIN orders ON orders.user_id = users.id JOIN orders o2 ON o2.id = orders.id
-- inferred: tuple[int, int, int]

-- An inner join inside the group that a `LEFT JOIN` null-extends narrows only the group:
SELECT users.id, orders.id, o2.id FROM users LEFT JOIN (orders JOIN orders o2 ON o2.id = orders.id) ON orders.user_id = users.id
-- inferred: tuple[int, int | None, int | None]
```

### Outer joins to one row are never null-extended

An aggregate without `GROUP BY` returns exactly one row, so `LEFT JOIN ... ON TRUE` to it
always matches.

```sql
SELECT c.n, c.total FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n, sum(orders.total) AS total FROM orders WHERE orders.user_id = users.id) c ON TRUE
-- inferred: tuple[int, decimal.Decimal | None]

SELECT c.n FROM users LEFT JOIN (SELECT count(*) AS n FROM orders) c ON TRUE
-- inferred: tuple[int]

SELECT jsonb_build_object('n', c.n) AS doc FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders WHERE orders.user_id = users.id) c ON TRUE
-- json: doc: {n: integer}

-- A condition other than `TRUE` can fail, and a grouped query can return no row.
SELECT c.n FROM users LEFT JOIN (SELECT count(*) AS n FROM orders) c ON c.n > 0
-- inferred: tuple[int | None]

SELECT c.n FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders WHERE orders.user_id = users.id GROUP BY orders.user_id) c ON TRUE
-- inferred: tuple[int | None]

SELECT c.n FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders HAVING count(*) > 1) c ON TRUE
-- inferred: tuple[int | None]
```

## Outer joins through a foreign key

A `NOT NULL` foreign key always references a row, so a `LEFT JOIN` from the
referencing table to the referenced one on exactly the key's columns always matches.
The referenced table's own nullable columns stay nullable.

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL, motto TEXT, region TEXT, code TEXT, UNIQUE (region, code));
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL REFERENCES teams (id),
    coach_id INTEGER REFERENCES teams (id),
    region TEXT NOT NULL,
    code TEXT NOT NULL,
    FOREIGN KEY (region, code) REFERENCES teams (region, code)
);
CREATE TABLE fans (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL);
ALTER TABLE fans ADD CONSTRAINT fans_team FOREIGN KEY (team_id) REFERENCES teams;
```

```sql
SELECT t.name, t.motto FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str, str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON p.region = t.region AND p.code = t.code
-- inferred: tuple[str]

SELECT t.name FROM teams t RIGHT JOIN fans f ON f.team_id = t.id
-- inferred: tuple[str]
```

### An action with a column list

PostgreSQL 15's `ON DELETE SET NULL | DEFAULT (cols)` names the columns the action
sets. The foreign key is read in `CREATE TABLE` and in `ALTER TABLE ... ADD CONSTRAINT`,
the form `pg_dump` writes.

`schema.sql`:

```sql
CREATE TABLE teams (region TEXT, code TEXT, name TEXT NOT NULL, PRIMARY KEY (region, code));
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    region TEXT NOT NULL,
    code TEXT NOT NULL DEFAULT 'free',
    FOREIGN KEY (region, code) REFERENCES teams (region, code) ON DELETE SET DEFAULT (code)
);
CREATE TABLE fans (id INTEGER PRIMARY KEY, region TEXT NOT NULL, code TEXT NOT NULL DEFAULT 'free');
ALTER TABLE fans
    ADD CONSTRAINT fans_team
    FOREIGN KEY (region, code) REFERENCES teams (region, code) ON DELETE SET DEFAULT (code);
```

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.region = p.region AND t.code = p.code
-- inferred: tuple[str]

SELECT t.name FROM fans f LEFT JOIN teams t ON t.region = f.region AND t.code = f.code
-- inferred: tuple[str]
```

### Joins that can miss and scalar subqueries

A nullable key, a condition that is not exactly the key, another referenced relation, or a
null-extended referencing row can leave the joined row NULL.

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.coach_id
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id AND t.motto IS NOT NULL
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON p.region = t.region
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN (SELECT * FROM teams WHERE motto IS NOT NULL) t ON t.id = p.team_id
-- inferred: tuple[str | None]

WITH teams AS (SELECT * FROM teams WHERE motto IS NOT NULL)
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]

SELECT t.name FROM fans f LEFT JOIN players p ON p.id = f.id LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]
```

A scalar subquery that reads one table by exactly the columns a `NOT NULL` foreign
key of the outer row references finds that row, so it is NULL only when the column
it selects can be.

```sql
SELECT
    (SELECT t.name FROM teams t WHERE t.id = p.team_id),
    (SELECT t.motto FROM teams t WHERE t.id = p.team_id),
    (SELECT name FROM teams WHERE p.region = teams.region AND p.code = teams.code)
FROM players p
-- inferred: tuple[str, str | None, str]

-- A nullable key, another condition and a null-extended outer row can find no row.
SELECT
    (SELECT t.name FROM teams t WHERE t.id = p.coach_id),
    (SELECT t.name FROM teams t WHERE t.id = p.team_id AND t.motto IS NOT NULL),
    (SELECT t.name FROM teams t WHERE t.region = p.region)
FROM players p
-- inferred: tuple[str | None, str | None, str | None]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM fans f LEFT JOIN players p ON p.id = f.id
-- inferred: tuple[str | None]
```

The same holds for a lookup of the outer row's own key in its table: it finds the outer
row itself. The key's columns must be equal to themselves, not NULL in the outer row.

```sql
SELECT
    (SELECT t2.name FROM teams t2 WHERE t2.id = t.id),
    (SELECT t2.motto FROM teams t2 WHERE t2.id = t.id),
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region AND t2.code = t.code)
FROM teams t
-- inferred: tuple[str, str | None, str | None]

SELECT
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region AND t2.code = t.code),
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region),
    (SELECT t2.name FROM teams t2 WHERE t2.id = t.id + 1)
FROM teams t
WHERE t.region IS NOT NULL AND t.code IS NOT NULL
-- inferred: tuple[str, str | None, str | None]
```

### A key that may not hold

A `DEFERRABLE` key is checked at commit, so a transaction can see a row that
references nothing yet. A `NOT ENFORCED` key, declared so or turned off with
`ALTER CONSTRAINT ... NOT ENFORCED`, is never checked. A key added `NOT VALID` is not checked on the rows already
there until `VALIDATE CONSTRAINT`. A query may not see a row of a table with row-level
security, whatever references it.

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE secrets (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
ALTER TABLE secrets ENABLE ROW LEVEL SECURITY;
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL REFERENCES teams (id) DEFERRABLE INITIALLY DEFERRED,
    secret_id INTEGER NOT NULL REFERENCES secrets (id),
    former_id INTEGER NOT NULL,
    next_id INTEGER NOT NULL,
    rival_id INTEGER NOT NULL REFERENCES teams (id) NOT ENFORCED,
    home_id INTEGER NOT NULL,
    guest_id INTEGER NOT NULL REFERENCES teams (id),
    CONSTRAINT home FOREIGN KEY (home_id) REFERENCES teams (id)
);
ALTER TABLE players ADD CONSTRAINT former FOREIGN KEY (former_id) REFERENCES teams (id) NOT VALID;
ALTER TABLE players ADD CONSTRAINT next FOREIGN KEY (next_id) REFERENCES teams (id) NOT VALID;
ALTER TABLE players VALIDATE CONSTRAINT next;
ALTER TABLE players ALTER CONSTRAINT home NOT ENFORCED;
ALTER TABLE players ALTER CONSTRAINT players_guest_id_fkey NOT ENFORCED;
```

```sql
SELECT t.name, s.name, f.name, n.name, r.name, h.name, g.name FROM players p
LEFT JOIN teams t ON t.id = p.team_id
LEFT JOIN secrets s ON s.id = p.secret_id
LEFT JOIN teams f ON f.id = p.former_id
LEFT JOIN teams n ON n.id = p.next_id
LEFT JOIN teams r ON r.id = p.rival_id
LEFT JOIN teams h ON h.id = p.home_id
LEFT JOIN teams g ON g.id = p.guest_id
-- inferred: tuple[str | None, str | None, str | None, str, str | None, str | None, str | None]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM players p
-- inferred: tuple[str | None]
```

## The merged column of a full join

A row of `a FULL JOIN b USING (id)` has a row of `a`, of `b`, or of both, so its `id`,
`COALESCE(a.id, b.id)`, is not NULL when neither column is. A nullable key, or another outer join
that fills the group with NULLs, makes it nullable again.

`schema.sql`:

```sql
CREATE TABLE a (id INT NOT NULL, x INT);
CREATE TABLE b (id INT NOT NULL, y INT);
CREATE TABLE c (id INT, z INT);
```

```sql
SELECT * FROM a FULL JOIN b USING (id)
-- columns: id: int (INT)
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)

SELECT * FROM a NATURAL FULL JOIN b
-- columns: id: int (INT)
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)

-- A nullable key
SELECT * FROM a FULL JOIN c USING (id)
-- columns: id: int | None (INT)
-- columns: x: int | None (INT)
-- columns: z: int | None (INT)

-- Another outer join can still fill it with NULLs
SELECT * FROM c LEFT JOIN (a FULL JOIN b USING (id)) ON true
-- columns: id: int | None (INT)
-- columns: z: int | None (INT)
-- columns: id: int | None (INT)
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)

-- A left join keeps the key of its preserved side, and `USING` merges it once.
SELECT * FROM a LEFT JOIN b USING (id)
-- columns: id: int (INT)
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)
```

## Dialects

The rules are the same in every dialect; what differs is which foreign keys are enforced: SQLite
only after `PRAGMA foreign_keys = ON`, MySQL in InnoDB tables only.

### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT NOT NULL AUTO_INCREMENT PRIMARY KEY, name VARCHAR(50));
CREATE TABLE posts (id INT NOT NULL, user_id INT NOT NULL);
CREATE TABLE teams (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE players (id INT PRIMARY KEY, team_id INT NOT NULL, FOREIGN KEY (team_id) REFERENCES teams (id));
CREATE TABLE fans (id INT PRIMARY KEY, team_id INT NOT NULL, FOREIGN KEY (team_id) REFERENCES teams (id)) ENGINE = MyISAM;
```

```sql
SELECT u.id, u.name, p.id FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str | None, int | None]

SELECT u.id, p.id FROM users u RIGHT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int]

SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str]

SELECT t.name FROM fans f LEFT JOIN teams t ON t.id = f.team_id
-- inferred: tuple[str | None]
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE posts (id INTEGER NOT NULL, user_id INTEGER NOT NULL);
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE players (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams (id));
```

```sql
SELECT u.id, u.name, p.id FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str | None, int | None]

SELECT u.id, p.id FROM users u RIGHT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int]

SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM players p
-- inferred: tuple[str | None]
```
