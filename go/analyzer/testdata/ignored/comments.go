package ignored

import "github.com/jirikuncar/sqlty/go"

var Named = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM fooo WHERE id = 1`) // sqlty: ignore[unknown-table]

var Bare = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM fooo WHERE id = 1`) // sqlty: ignore

var Other = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM fooo WHERE id = 1`) // sqlty: ignore[unknown-column] // want "\\[unknown-table\\] table `fooo`" "\\[unused-ignore\\] '// sqlty: ignore\\[unknown-column\\]' suppresses no diagnostic"

var Clean = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM users WHERE id = 1`) // sqlty: ignore // want "\\[unused-ignore\\] '// sqlty: ignore' suppresses no diagnostic"

// sqlty: ignore[unknown-table] // want "\\[unused-ignore\\] '// sqlty: ignore\\[unknown-table\\]' suppresses no diagnostic"
var Above = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM fooo WHERE id = 1`) // want "\\[unknown-table\\] table `fooo`"

var Multi = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`
	DELETE FROM users WHERE fooo = 1
	AND id = 2`) // sqlty: ignore[unknown-column]
