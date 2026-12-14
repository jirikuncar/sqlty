package named

import (
	"context"
	"database/sql"

	"github.com/georgysavva/scany/v2/pgxscan"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

var Rename = sqlty.SQL[sqlty.NoRows, func(name string, email string)]("UPDATE users SET name = @name WHERE email = @email")

var Search = sqlty.SQL[int64, func(q string)]("SELECT id FROM users WHERE to_tsvector(email) @@to_tsquery($1)")

var ColonAt = sqlty.SQL[int64, func(email string)]("SELECT id FROM users WHERE email = :email AND name <> '@'")

var Colon = sqlty.SQL[int64, func(email string)]("SELECT id FROM users WHERE email = :email AND name <> 'x'")

var Abs = sqlty.SQL[int64, sqlty.NoParams]("SELECT @id FROM users")

var Typo = sqlty.SQL[sqlty.NoRows, func(email string)]("DELETE FROM users WHERE emial = @email") // want "\\[unknown-column\\] column `emial`"

var Broken = sqlty.SQL[sqlty.NoRows, func(a string)]("SELECT @a \xff") // want "\\[internal-error\\]"

type Untagged struct {
	Name  int
	Email string `db:",omitempty"`
}

type Mistyped struct {
	Name  string `db:"name"`
	Email int    `db:"email"`
}

type Base struct{ ID int64 }

type WithPtr struct {
	*Base
	Email string `db:"email"`
}

type Rewriter struct{}

func (Rewriter) RewriteQuery(ctx context.Context, conn *pgx.Conn, sql string, args []any) (string, []any, error) {
	return sql, args, nil
}

type Unrelated struct{}

func (Unrelated) RewriteQuery(sql string) string { return sql }

type Lookalike struct{}

func (Lookalike) RewriteQuery(ctx context.Context, conn pgx.Conn, sql string, args []any) (string, []any, error) {
	return sql, args, nil
}

type Mismatched struct{}

func (Mismatched) RewriteQuery(ctx context.Context, conn *pgx.Conn, sql string) string { return sql }

type Renamed struct {
	Name  string `db:"name"`
	Email string `db:"email"`
}

type Contact struct {
	Name  string
	Email string `db:"email,omitempty"`
	Note  string `db:"-"`
	id    int64
}

func Pgx(ctx context.Context, conn *pgx.Conn, pool *pgxpool.Pool, email string) {
	_, _ = conn.Exec(ctx, "SELECT oops FROM users WHERE email = @email", pgx.NamedArgs{"email": email})              // want "\\[unknown-column\\]"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.NamedArgs{"emial": email})                // want "\\[param-count-mismatch\\] `@email` has no value in pgx\\.NamedArgs \\(pgx binds NULL\\)"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictNamedArgs{"email": email, "id": 1}) // want "`id` of pgx\\.StrictNamedArgs is not a placeholder of the query: pgx fails"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email::text", pgx.NamedArgs{"email": nil})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email AND name = $1", pgx.NamedArgs{"email": email})                        // want "numbered placeholders take the named values"
	_ = pool.QueryRow(ctx, "SELECT id FROM users WHERE email = @email", pgx.QueryExecModeSimpleProtocol, pgx.NamedArgs{"email": email}, 1) // want "pgx drops the 1 arguments after pgx\\.NamedArgs"
	args := pgx.NamedArgs{}
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", args)
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.NamedArgs{}) // want "`@email` has no value in pgx\\.NamedArgs"
	_, _ = conn.Exec(ctx, "UPDATE users SET name = @Name WHERE email = @email", pgx.StrictStructArgs(Contact{}))
	_, _ = conn.Exec(ctx, "UPDATE users SET name = @nme WHERE email = @email", pgx.StructArgs(&Contact{})) // want "`@nme` has no value in pgx\\.StructArgs"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictNamedArgs{"email": email})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictNamedArgs{})          // want "`@email` has no value in pgx\\.StrictNamedArgs: pgx fails"
	_, _ = conn.Exec(ctx, "SELECT id -- @id\r FROM users WHERE email = @email", pgx.StrictNamedArgs{}) // want "`@email` has no value in pgx\\.StrictNamedArgs: pgx fails"
	_ = pool.QueryRow(ctx, "SELECT id FROM users WHERE email = @email", pgx.QueryExecModeSimpleProtocol, pgx.NamedArgs{"email": email})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE to_tsvector(email) @@ to_tsquery(@q) AND id > 0", pgx.NamedArgs{"q": email})
	_, _ = conn.Exec(ctx, "UPDATE users SET name = @Name WHERE email = @Note", pgx.StrictStructArgs(Contact{})) // want "`@Note` has no value in pgx\\.StrictStructArgs: pgx fails" "`email` of pgx\\.StrictStructArgs is not a placeholder of the query: pgx fails"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE id = @id", pgx.StructArgs(Contact{}))                     // want "`@id` has no value in pgx\\.StructArgs \\(pgx binds NULL\\)"
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictStructArgs(WithPtr{}))
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", Rewriter{})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = $1", Unrelated{})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = $1", Lookalike{})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = $1", Mismatched{})
	var u struct{ ID int64 }
	_ = pgxscan.Get(ctx, pool, &u, "SELECT id FROM users WHERE email = @email", pgx.NamedArgs{"email": email})
	_ = pgxscan.Get(ctx, pool, &u, "SELECT id FROM userz WHERE email = @email", pgx.NamedArgs{"email": email}) // want "\\[unknown-table\\]"
}

func Typed(ctx context.Context, conn *pgx.Conn, pool *pgxpool.Pool, db *sql.DB, rw pgx.QueryRewriter) {
	_, _ = conn.Exec(ctx, string(ColonAt), "x")
	_, _ = conn.Exec(ctx, string(Colon), "x")
	_, _ = conn.Exec(ctx, string(Rename), rw)
	_, _ = conn.Exec(ctx, string(Rename), rw, 1) // want "pgx drops the 1 arguments after pgx\\.QueryRewriter"
	_, _ = conn.Exec(ctx, string(Rename), pgx.StrictStructArgs(Renamed{}))
	_, _ = pgxq.Exec(ctx, pool, Rename, pgx.NamedArgs{"name": "Ada", "email": "ada@example.com"})
	_, _ = db.Exec(string(Rename), sql.Named("name", "Ada"), sql.Named("email", "ada@example.com")) // want "the query has @name placeholders, which only pgx's NamedArgs bind"
	_, _ = conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada", "email": "ada@example.com"})
	_, _ = conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada", "email": 1}) // want "\\[param-type-mismatch\\] `email` is int, but func\\(name string, email string\\) expects string"
	_, _ = conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada"})             // want "`@email` has no value in pgx\\.NamedArgs"
	_, _ = conn.Exec(ctx, string(Rename), "Ada", "ada@example.com")                 // want "the query has @name placeholders, which only pgx's NamedArgs bind"
	_, _ = conn.Exec(ctx, string(Rename), "Ada")                                    // want "the query has @name placeholders, which only pgx's NamedArgs bind"
	_, _ = conn.Exec(ctx, string(Search), "ada")
	_, _ = conn.Exec(ctx, string(Broken), pgx.NamedArgs{"a": "x"})
	_, _ = conn.Exec(ctx, string(Rename), pgx.StructArgs(1))
	_, _ = conn.Exec(ctx, string(Rename), pgx.StructArgs(Untagged{}))
	_, _ = conn.Exec(ctx, string(Rename), pgx.StrictStructArgs(Mistyped{}))                // want "`email` is int, but func\\(name string, email string\\) expects string"
	_, _ = pgxq.Exec(ctx, pool, Rename, pgx.StrictNamedArgs{"name": "Ada", "email": true}) // want "`email` is bool, but func\\(name string, email string\\) expects string"
}
