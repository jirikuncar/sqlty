package badconfig

import "database/sql"

func Plain(db *sql.DB) {
	_, _ = db.Exec("DELETE FROM users") // want "\\[internal-error\\]"
}
