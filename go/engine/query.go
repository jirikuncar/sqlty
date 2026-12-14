package engine

import (
	"encoding/json"
	"errors"
	"unicode/utf8"
)

// Column is a result column of a query. Configured is the type the types table of the configuration gives it, such as
// github.com/google/uuid.UUID. Types are the Go types its driver scans it into, best first,
// and Type the type a field scanning it is declared as, "" when sqlty knows none. Fields are the fields of a
// composite type, or of the element of an array of one, in declaration order.
type Column struct {
	Name       string   `json:"name"`
	SQLType    *string  `json:"sql_type"`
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

// Edit replaces the bytes from Start to End of the query with Replacement; Title names
// the edit of a Judged problem, whose offsets are positions in the host's files.
type Edit struct {
	Start       int    `json:"start"`
	End         int    `json:"end"`
	Replacement string `json:"replacement"`
	Title       string `json:"title"`
}

// Declared is the row type and the parameters of P a query is declared with, which the
// engine judges against it, or the Call that passes it as a plain string.
type Declared struct {
	Row       *Row       `json:"row,omitempty"`
	Signature *Signature `json:"signature,omitempty"`
	Call      *Call      `json:"call,omitempty"`
}

// Function is a [[functions]] entry: ImportPath names a Go function or method, such as
// example.com/app/db.Store.Run, and QueryParam its parameter that takes the query.
type Function struct {
	ImportPath string `json:"import_path"`
	QueryParam string `json:"query_param"`
}

// Call is a driver call given a constant query string: the engine checks it only with a
// schema, and compares its placeholders with Args, the number of arguments after it (nil
// when unknown), or with sqlx's :name binding when Named.
type Call struct {
	Args   *int   `json:"args,omitempty"`
	Named  bool   `json:"named"`
	Typed  bool   `json:"typed,omitempty"`
	Driver string `json:"driver,omitempty"`
	Bound  *Bound `json:"bound,omitempty"`
}

// Bound is the named arguments of a call: By "pgx" for pgx's NamedArgs, StructArgs and their
// Strict forms (Of names it, Names its keys when known, After the arguments that follow it),
// or "sql-named" for database/sql's sql.Named values.
type Bound struct {
	By     string   `json:"by"`
	Of     string   `json:"of,omitempty"`
	Strict bool     `json:"strict,omitempty"`
	Names  []string `json:"names"`
	After  int      `json:"after,omitempty"`
}

// Row is a row type: sqlty.NoRows, one Value, or struct Fields matched to columns by name.
// With Library, that library scans the rows and each field's Column is its name for it.
type Row struct {
	Name    string   `json:"name"`
	None    bool     `json:"none"`
	Value   *Type    `json:"value,omitempty"`
	Fields  []Type   `json:"fields,omitempty"`
	Library *Library `json:"library,omitempty"`
}

// Library scans rows by field name, as Example shows; Slice is false for a Select into
// something other than a slice, and Judged whether field types are judged.
type Library struct {
	Name    string `json:"name"`
	Example string `json:"example"`
	Slice   *bool  `json:"slice,omitempty"`
	Judged  bool   `json:"judged"`
}

// Type is a Go type as the analyzer reads it, named Name where it is a field or parameter.
// Names are the canonical spellings of Base, its type without a pointer or SQL null wrapper,
// and of its underlying type; Full is Base with its package path. Custom is whether it scans
// or encodes itself, Whole whether it scans as one value; Elem is the element of a slice and
// Exported the exported fields of a struct. At and Star are where a field's declaration
// takes or drops its `*`.
type Type struct {
	Name      string   `json:"name"`
	Column    string   `json:"column"`
	Tagged    bool     `json:"tagged"`
	Type      string   `json:"type"`
	Base      string   `json:"base"`
	Names     []string `json:"names"`
	Full      string   `json:"full"`
	Interface bool     `json:"interface"`
	Custom    bool     `json:"custom"`
	Nullable  bool     `json:"nullable"`
	Pointer   bool     `json:"pointer"`
	Whole     bool     `json:"whole"`
	Elem      *Type    `json:"elem,omitempty"`
	Exported  []Type   `json:"exported"`
	At        *int     `json:"at,omitempty"`
	Star      *[2]int  `json:"star,omitempty"`
}

// Signature is P: Params nil when it is not a func type.
type Signature struct {
	Name   string `json:"name"`
	Params []Type `json:"params"`
}

// Judged is a problem of what a query is declared with.
type Judged struct {
	Rule    string `json:"rule"`
	Message string `json:"message"`
	Fix     []Edit `json:"fix"`
}

// Scanned is a struct field of a Row matched to a column that can be NULL or not.
type Scanned struct {
	Field    int  `json:"field"`
	Nullable bool `json:"nullable"`
}

// Query is what one parse of a query tells: Columns is nil when they are unknown.
// Dialect is the canonical name of the dialect it is read in, such as mysql, and Database
// the name of its database, such as MySQL.
// Warnings are what the configuration and schemas could not read, each once per project.
// For a Typed Call, Bound is what is wrong with how it binds the placeholders, and Unbound
// says it cannot bind them, so the row is not judged. For a Call's Bound names, Binds is
// the number of the parameter each name binds, nil when none.
type Query struct {
	ReturnsRows bool         `json:"returns_rows"`
	Columns     []Column     `json:"columns"`
	Params      []Param      `json:"params"`
	Diagnostics []Diagnostic `json:"diagnostics"`
	Dialect     string       `json:"dialect"`
	Database    string       `json:"database"`
	Warnings    []string     `json:"warnings"`
	Judged      []Judged     `json:"judged"`
	Bound       []Judged     `json:"bound"`
	Unbound     bool         `json:"unbound"`
	Binds       []*int       `json:"binds"`
	Scanned     []Scanned    `json:"scanned"`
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

// Query types sql, a query of the file at path, with the settings of that file, and judges
// what it is declared with.
func (p *Project) Query(path, sql string, declared Declared) (*Query, error) {
	request := map[string]any{}
	judged, _ := json.Marshal(declared)
	_ = json.Unmarshal(judged, &request)
	request["op"], request["sql"], request["language"] = "query", sql, "go"
	var q Query
	if err := p.ask(path, request, &q); err != nil {
		return nil, err
	}
	q.inBytes(sql)
	return &q, nil
}
