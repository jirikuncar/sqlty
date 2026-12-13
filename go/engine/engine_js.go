//go:build js

package engine

import (
	"encoding/json"
	"errors"
	"sync"
	"syscall/js"
)

// Project asks the engine of the page that runs this module, js.Global().sqltyGo.engine,
// which answers requests as the sqlty wasm engine does, with the page's schema and settings.
type Project struct{}

// Open is the project of the page; root is not read.
func Open(string) *Project { return &Project{} }

// Close does nothing: the page owns the engine.
func (*Project) Close() {}

// Query types sql with the page's settings, and judges what it is declared with.
func (*Project) Query(_, sql string, declared Declared) (*Query, error) {
	var q Query
	request := map[string]any{}
	judged, _ := json.Marshal(declared)
	_ = json.Unmarshal(judged, &request)
	request["op"], request["sql"], request["language"] = "query", sql, "go"
	if err := ask(request, &q); err != nil {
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

// Functions are none: the page's settings register no Go functions.
func (*Project) Functions(string) []Function { return nil }

// Suppress is what the sqlty: ignore comments of a file suppress of found, with the page's
// settings.
func (*Project) Suppress(_ string, comments []Comment, found []Found) (*Suppressed, error) {
	var s Suppressed
	err := ask(map[string]any{"op": "suppress", "comments": comments, "found": found}, &s)
	return &s, err
}

// LoadDrivers is the engine's Go driver definitions, read once per process: static data of
// the engine, so the answer cannot fail.
var LoadDrivers = sync.OnceValue(func() *Drivers {
	var d Drivers
	_ = ask(map[string]any{"op": "drivers"}, &d)
	return &d
})

func ask(request map[string]any, v interface{ err() error }) error {
	answer := js.Global().Get("sqltyGo").Call("engine", request).String()
	return errors.Join(json.Unmarshal([]byte(answer), v), v.err())
}
