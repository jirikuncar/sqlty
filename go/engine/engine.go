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
Answer *sqlty_query(const Project *project, const char *path, size_t path_len, const char *sql, size_t sql_len, const char *declared, size_t declared_len);
Answer *sqlty_severities(const Project *project, const char *path, size_t path_len);
Answer *sqlty_suppress(const Project *project, const char *path, size_t path_len, const char *request, size_t request_len);
Answer *sqlty_drivers(void);
const char *sqlty_answer_bytes(const Answer *answer, size_t *len);
void sqlty_answer_free(Answer *answer);
void sqlty_close(Project *project);
*/
import "C"

import (
	"encoding/json"
	"errors"
	"runtime"
	"sync"
	"unsafe"
)

// Project is the configuration and schemas under a directory, read as sqlty check reads
// them: the nearest sqlty.toml or pyproject.toml [tool.sqlty] of each file.
type Project struct {
	handle *C.Project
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

// Query types sql, a query of the file at path, with the settings of that file, and judges
// what it is declared with.
func (p *Project) Query(path, sql string, declared Declared) (*Query, error) {
	judged, _ := json.Marshal(declared)
	f, fn := bytes(path)
	s, sn := bytes(sql)
	d, dn := bytes(string(judged))
	answer := C.sqlty_query(p.handle, f, fn, s, sn, d, dn)
	runtime.KeepAlive(path)
	runtime.KeepAlive(sql)
	runtime.KeepAlive(judged)
	runtime.KeepAlive(p)
	var q Query
	if err := decode(answer, &q); err != nil {
		return nil, err
	}
	q.inBytes(sql)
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

// Functions are the [[functions]] of the settings of the file at path: the Go functions and
// methods that take a query, as Severities reads them.
func (p *Project) Functions(path string) []Function {
	f, fn := bytes(path)
	answer := C.sqlty_severities(p.handle, f, fn)
	runtime.KeepAlive(path)
	runtime.KeepAlive(p)
	var s struct {
		Functions []Function `json:"functions"`
		failure
	}
	_ = decode(answer, &s)
	return s.Functions
}

// Suppress is what the sqlty: ignore comments of the file at path suppress of found, with
// the settings of that file.
func (p *Project) Suppress(path string, comments []Comment, found []Found) (*Suppressed, error) {
	request, _ := json.Marshal(suppressRequest{comments, found})
	f, fn := bytes(path)
	r, rn := bytes(string(request))
	answer := C.sqlty_suppress(p.handle, f, fn, r, rn)
	runtime.KeepAlive(path)
	runtime.KeepAlive(request)
	runtime.KeepAlive(p)
	var s Suppressed
	return &s, decode(answer, &s)
}

// LoadDrivers is the engine's Go driver definitions, read once per process: static data of
// the engine, so the answer cannot fail.
var LoadDrivers = sync.OnceValue(func() *Drivers {
	var d Drivers
	_ = decode(C.sqlty_drivers(), &d)
	return &d
})

func decode(answer *C.Answer, v interface{ err() error }) error {
	defer C.sqlty_answer_free(answer)
	var size C.size_t
	data := C.sqlty_answer_bytes(answer, &size)
	return errors.Join(json.Unmarshal(unsafe.Slice((*byte)(unsafe.Pointer(data)), size), v), v.err())
}
