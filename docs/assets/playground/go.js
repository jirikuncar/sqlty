// Go in the playground: the analyzer of sqlty-vet, built for WebAssembly by `make playground`
// (go/playground), on queries.go. It asks the page's engine about each query, as the
// cgo engine asks the native one; nothing downloads until Go is picked.

export const SOURCE = `package queries

import (
	"context"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

// go vet -vettool=sqlty-vet checks each sqlty.SQL[R, P] against schema.sql: R is a row,
// P a func type of the parameters. "Types" shows the Go type of each column.
type User struct {
	ID    int64
	Name  string
	Email *string
}

var GetUser = sqlty.SQL[User, func(name string)](\`
	SELECT id, name, email FROM users WHERE name = $1\`)

func Find(ctx context.Context, conn *pgx.Conn, name string) (User, error) {
	return pgxq.One(ctx, conn, GetUser, name)
}

// email can be NULL, but Contact.Email is a string.
type Contact struct {
	Name  string
	Email string
}

var Contacts = sqlty.SQL[Contact, sqlty.NoParams](\`SELECT name, email FROM users\`)

// A typo in a column name.
var Typo = sqlty.SQL[string, sqlty.NoParams](\`SELECT nme FROM users\`)

// Ctrl+Space in a query completes tables and columns; hovering a name shows its type.
var Spent = sqlty.SQL[*float64, func(userID int32)](\`
	SELECT SUM(o.total) FROM orders AS o WHERE o.user_id = $1\`)
`;

/** The queries `check` found whose text is that of the source, as typescript.js `queries`. */
export function queries(found) {
  return (found.queries ?? [])
    .filter((query) => query.value)
    .map(({ sql, value: [start, end] }) => ({
      sql,
      at: (offset) => (offset >= start && offset <= end ? offset - start : undefined),
      range: (from, to) => [start + from, start + to],
    }));
}

let module;

/**
 * The Go checker: `check(source, engine)`, where `engine` answers a request of the engine.
 * `wasm` is the response of sqlty_go.wasm, fetched next to this module by default.
 */
export function load(wasm = fetch(new URL("sqlty_go.wasm", import.meta.url))) {
  module ??= (async () => {
    await import("../vendor/go/wasm_exec.js");
    const go = new globalThis.Go();
    const { instance } = await WebAssembly.instantiateStreaming(wasm, go.importObject);
    globalThis.sqltyGo = {};
    go.run(instance);
    const checker = globalThis.sqltyGo;
    return (source, engine) => {
      checker.engine = (request) => JSON.stringify(engine({ ...request }));
      return JSON.parse(checker.check(source));
    };
  })();
  return module;
}
