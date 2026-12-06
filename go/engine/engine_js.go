//go:build js

package engine

import (
	"encoding/json"
	"errors"
	"syscall/js"
)

// Project asks the engine of the page that runs this module, js.Global().sqltyGo.engine,
// which answers requests as the sqlty wasm engine does, with the page's schema and settings.
type Project struct{}

// Open is the project of the page; root is not read.
func Open(string) *Project { return &Project{} }

// Close does nothing: the page owns the engine.
func (*Project) Close() {}

// Query types sql with the page's settings.
func (*Project) Query(_, sql string) (*Query, error) {
	var q Query
	if err := ask(map[string]any{"op": "query", "sql": sql, "language": "go"}, &q); err != nil {
		return nil, err
	}
	q.inBytes(sql)
	return &q, nil
}

// Severities are those of every rule in the page's settings, by name.
func (*Project) Severities(string) (map[string]string, []string, error) {
	var s struct {
		Severities map[string]string `json:"severities"`
		failure
	}
	err := ask(map[string]any{"op": "severities"}, &s)
	return s.Severities, nil, err
}

func ask(request map[string]any, v interface{ err() error }) error {
	answer := js.Global().Get("sqltyGo").Call("engine", request).String()
	return errors.Join(json.Unmarshal([]byte(answer), v), v.err())
}
