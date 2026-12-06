package importer

import (
	"github.com/jmoiron/sqlx"

	"example.com/testdata/sqlxscany/queries"
)

type short struct {
	ID int32
}

func get(db *sqlx.DB) {
	var s short
	_ = db.Get(&s, string(queries.GetUser), 1) // want "column `id` is BIGINT in PostgreSQL, but importer\\.short\\.ID is int32" "column `email` has no field in importer\\.short"
	var u queries.User
	_ = db.Get(&u, string(queries.GetUser), 1)
}
