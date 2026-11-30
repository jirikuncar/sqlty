package badconfig

import "github.com/jirikuncar/sqlty/go"

var Get = sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("DELETE FROM users") // want "\\[internal-error\\]"
