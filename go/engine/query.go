package engine

import (
	"errors"
	"unicode/utf8"
)

// Column is a result column of a query; PythonType is the Python type sqlty writes for it, such as the Literal of an enum's labels.
// Configured is the type the types table of the configuration gives it, such as
// github.com/google/uuid.UUID. Types are the Go types its driver scans it into, best first,
// and Type the type a field scanning it is declared as, "" when sqlty knows none. Fields are the fields of a
// composite type, or of the element of an array of one, in declaration order.
type Column struct {
	Name       string   `json:"name"`
	SQLType    *string  `json:"sql_type"`
	PythonType *string  `json:"python_type"`
	Nullable   *bool    `json:"nullable"`
	Configured *string  `json:"configured"`
	Types      []string `json:"types"`
	Type       string   `json:"type"`
	Fields     []Column `json:"fields"`
}

// Param is a placeholder of a query, $1 being Index 1; Types are the Go types its driver
// binds, and Placeholder how messages name it.
type Param struct {
	Index       int      `json:"index"`
	Name        *string  `json:"name"`
	SQLType     *string  `json:"sql_type"`
	Nullable    *bool    `json:"nullable"`
	Configured  *string  `json:"configured"`
	Types       []string `json:"types"`
	Placeholder string   `json:"placeholder"`
}

// Diagnostic is what sqlty check reports on a query; Start and End are byte offsets.
type Diagnostic struct {
	Rule     string `json:"rule"`
	Message  string `json:"message"`
	Severity string `json:"severity"`
	Start    int    `json:"start"`
	End      int    `json:"end"`
	Fix      []Edit `json:"fix"`
}

// Edit replaces the bytes from Start to End of the query with Replacement.
type Edit struct {
	Start       int    `json:"start"`
	End         int    `json:"end"`
	Replacement string `json:"replacement"`
}

// Query is what one parse of a query tells: Columns is nil when they are unknown.
// Dialect is the canonical name of the dialect it is read in, such as mysql, and Database
// the name of its database, such as MySQL.
// Warnings are what the configuration and schemas could not read, each once per project.
type Query struct {
	ReturnsRows bool         `json:"returns_rows"`
	Columns     []Column     `json:"columns"`
	Params      []Param      `json:"params"`
	Diagnostics []Diagnostic `json:"diagnostics"`
	Dialect     string       `json:"dialect"`
	Database    string       `json:"database"`
	Warnings    []string     `json:"warnings"`
	failure
}

type failure struct {
	Error string `json:"error"`
}

func (f failure) err() error {
	if f.Error == "" {
		return nil
	}
	return errors.New(f.Error)
}

func (q *Query) inBytes(sql string) {
	for i := range q.Diagnostics {
		d := &q.Diagnostics[i]
		d.Start, d.End = byteOffset(sql, d.Start), byteOffset(sql, d.End)
		for j := range d.Fix {
			e := &d.Fix[j]
			e.Start, e.End = byteOffset(sql, e.Start), byteOffset(sql, e.End)
		}
	}
}

func byteOffset(s string, units int) int {
	counted := 0
	for i, r := range s {
		if counted >= units {
			return i
		}
		counted += utf16Len(r)
	}
	return len(s)
}

func utf16Len(r rune) int {
	if r >= 0x10000 && utf8.ValidRune(r) {
		return 2
	}
	return 1
}
