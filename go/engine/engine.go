// Package engine calls the sqlty engine, linked from rust/target/release/libsqlty_ffi.a
// (make go-lib builds it).
package engine

/*
#cgo LDFLAGS: ${SRCDIR}/../../rust/target/release/libsqlty_ffi.a -lm -ldl -lpthread
#include <stdint.h>
#include <stdlib.h>

typedef struct Project Project;
typedef struct Answer Answer;
Project *sqlty_open(const char *root, size_t len);
Answer *sqlty_query(const Project *project, const char *path, size_t path_len, const char *sql, size_t sql_len);
Answer *sqlty_severities(const Project *project, const char *path, size_t path_len);
const char *sqlty_answer_bytes(const Answer *answer, size_t *len);
void sqlty_answer_free(Answer *answer);
void sqlty_close(Project *project);
*/
import "C"

import (
	"encoding/json"
	"errors"
	"runtime"
	"unicode/utf8"
	"unsafe"
)

// Project is the configuration and schemas under a directory, read as sqlty check reads
// them: the nearest sqlty.toml or pyproject.toml [tool.sqlty] of each file.
type Project struct {
	handle *C.Project
}

// Column is a result column of a query; PythonType is the Python type sqlty writes for it, such as the Literal of an enum's labels.
type Column struct {
	Name       string  `json:"name"`
	SQLType    *string `json:"sql_type"`
	PythonType *string `json:"python_type"`
	Nullable   *bool   `json:"nullable"`
}

// Param is a placeholder of a query, $1 being Index 1.
type Param struct {
	Index    int     `json:"index"`
	Name     *string `json:"name"`
	SQLType  *string `json:"sql_type"`
	Nullable *bool   `json:"nullable"`
}

// Diagnostic is what sqlty check reports on a query; Start and End are byte offsets.
type Diagnostic struct {
	Rule     string `json:"rule"`
	Message  string `json:"message"`
	Severity string `json:"severity"`
	Start    int    `json:"start"`
	End      int    `json:"end"`
}

// Query is what one parse of a query tells: Columns is nil when they are unknown.
// Warnings are what the configuration and schemas could not read, each once per project.
type Query struct {
	ReturnsRows bool         `json:"returns_rows"`
	Columns     []Column     `json:"columns"`
	Params      []Param      `json:"params"`
	Diagnostics []Diagnostic `json:"diagnostics"`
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

func bytes(s string) (*C.char, C.size_t) {
	return (*C.char)(unsafe.Pointer(unsafe.StringData(s))), C.size_t(len(s))
}

// Open reads the project under root; Close frees it.
func Open(root string) *Project {
	r, n := bytes(root)
	p := &Project{C.sqlty_open(r, n)}
	runtime.KeepAlive(root)
	return p
}

// Close frees the project; it must not be used after.
func (p *Project) Close() {
	C.sqlty_close(p.handle)
}

// Query types sql, a query of the file at path, with the settings of that file.
func (p *Project) Query(path, sql string) (*Query, error) {
	f, fn := bytes(path)
	s, sn := bytes(sql)
	answer := C.sqlty_query(p.handle, f, fn, s, sn)
	runtime.KeepAlive(path)
	runtime.KeepAlive(sql)
	runtime.KeepAlive(p)
	var q Query
	if err := decode(answer, &q); err != nil {
		return nil, err
	}
	for i := range q.Diagnostics {
		d := &q.Diagnostics[i]
		d.Start, d.End = byteOffset(sql, d.Start), byteOffset(sql, d.End)
	}
	return &q, nil
}

// Severities are those of every rule in the settings of the file at path, by name, and
// warnings what the configuration and schemas could not read, as a Query answers them.
func (p *Project) Severities(path string) (severities map[string]string, warnings []string, err error) {
	f, fn := bytes(path)
	answer := C.sqlty_severities(p.handle, f, fn)
	runtime.KeepAlive(path)
	runtime.KeepAlive(p)
	var s struct {
		Severities map[string]string `json:"severities"`
		Warnings   []string          `json:"warnings"`
		failure
	}
	err = decode(answer, &s)
	return s.Severities, s.Warnings, err
}

// decode reads answer into v and frees it.
func decode(answer *C.Answer, v interface{ err() error }) error {
	defer C.sqlty_answer_free(answer)
	var size C.size_t
	data := C.sqlty_answer_bytes(answer, &size)
	return errors.Join(json.Unmarshal(unsafe.Slice((*byte)(unsafe.Pointer(data)), size), v), v.err())
}

// byteOffset is the byte of s at units UTF-16 code units, as the engine counts offsets.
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
