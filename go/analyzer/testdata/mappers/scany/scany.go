package scany

import (
	"context"
	"strings"

	"github.com/georgysavva/scany/v2/dbscan"
	"github.com/georgysavva/scany/v2/pgxscan"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/jirikuncar/sqlty/go"
)

type Account struct {
	UserID int64 `json:"id"`
	Email  string
}

type Tagged struct {
	UserID int64 `db:"id"`
}

var GetAccount = sqlty.SQL[struct {
	ID    int64
	Email string
}, func(id int64)](`SELECT id, email FROM users WHERE id = $1`)

var dbAPI, _ = pgxscan.NewDBScanAPI(dbscan.WithStructTagKey("json"), dbscan.WithFieldNameMapper(strings.ToUpper))

var shared, _ = pgxscan.NewAPI(dbAPI)

type held struct{ api *pgxscan.API }

func use(ctx context.Context, pool *pgxpool.Pool, given *pgxscan.API, h held, key string, custom func(string) string, options []dbscan.APIOption) {
	var a Account
	_ = shared.Get(ctx, pool, &a, `SELECT id, email AS "EMAIL" FROM users`)
	_ = shared.Get(ctx, pool, &a, string(GetAccount), "1") // want "argument `id` is string" "column `email` has no field in scany\\.Account, as scany names fields \\(`FIELDNAME`\\)"
	var many []Account
	_ = shared.Select(ctx, pool, &many, `SELECT id, name FROM users`) // want "column `name` has no field in scany\\.Account"
	plain, _ := dbscan.NewAPI()
	api, _ := pgxscan.NewAPI(plain)
	_ = api.Get(ctx, pool, &a, `SELECT id, email FROM users`) // want "column `id` has no field in scany\\.Account, as scany names fields \\(`field_name`\\)"

	_ = given.Get(ctx, pool, &a, `SELECT name FROM users`)
	_ = h.api.Get(ctx, pool, &a, `SELECT name FROM users`)
	keyed, _ := dbscan.NewAPI(dbscan.WithStructTagKey(key))
	unkeyed, _ := pgxscan.NewAPI(keyed)
	_ = unkeyed.Get(ctx, pool, &a, `SELECT name FROM users`)
	separated, _ := dbscan.NewAPI(dbscan.WithColumnSeparator("_"))
	apart, _ := pgxscan.NewAPI(separated)
	_ = apart.Get(ctx, pool, &a, `SELECT name FROM users`)
	spread, _ := dbscan.NewAPI(options...)
	unread, _ := pgxscan.NewAPI(spread)
	_ = unread.Get(ctx, pool, &a, `SELECT name FROM users`)
	mapped, _ := dbscan.NewAPI(dbscan.WithFieldNameMapper(custom))
	tagged, _ := pgxscan.NewAPI(mapped)
	_ = tagged.Get(ctx, pool, &a, `SELECT name FROM users`)
	var t Tagged
	_ = tagged.Get(ctx, pool, &t, `SELECT id, name FROM users`) // want "column `name` has no field in scany\\.Tagged, as scany names fields \\(by tag\\)"
	var loop *dbscan.API
	loop, _ = dbscan.NewAPI(dbscan.WithStructTagKey("json"), wrap(loop))
	looped, _ := pgxscan.NewAPI(loop)
	_ = looped.Get(ctx, pool, &a, `SELECT name FROM users`)
	var self *pgxscan.API
	self, _ = pgxscan.NewAPI(unwrap(self))
	_ = self.Get(ctx, pool, &a, `SELECT name FROM users`)
	var option dbscan.APIOption
	option = option
	circular, _ := dbscan.NewAPI(option)
	round, _ := pgxscan.NewAPI(circular)
	_ = round.Get(ctx, pool, &a, `SELECT name FROM users`)
}

func wrap(*dbscan.API) dbscan.APIOption { return nil }

func unwrap(*pgxscan.API) *dbscan.API { return nil }
