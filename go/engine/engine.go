//go:build !js

// Package engine asks the sqlty executable on PATH, started as sqlty service, which answers
// as the engine of sqlty check.
package engine

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os/exec"
	"strings"
	"sync"
	"unicode/utf8"
)

// Version is the sqlty release this module asks for (scripts/bump_version.py).
const Version = "0.10.0"

var errInvalid = errors.New("invalid utf-8")

type service struct {
	sync.Mutex
	in  io.Writer
	out *bufio.Reader
}

var start = sync.OnceValues(launch)

func launch() (*service, error) {
	cmd := exec.Command("sqlty", "service", Version)
	in, _ := cmd.StdinPipe()
	out, _ := cmd.StdoutPipe()
	if cmd.Start() != nil {
		return nil, needed("none")
	}
	s := &service{in: in, out: bufio.NewReader(out)}
	var d Drivers
	if s.ask(map[string]any{"op": "drivers"}, &d) != nil {
		found, _ := exec.Command(cmd.Path, "version").Output()
		return nil, needed(strings.TrimPrefix(strings.TrimSpace(string(found)), "sqlty "))
	}
	return s, nil
}

// Ready starts sqlty service once per process; its error names the sqlty to install.
func Ready() error {
	_, err := start()
	return err
}

func needed(found string) error {
	return fmt.Errorf("sqlty-vet %[1]s needs the sqlty executable %[1]s on PATH, found %[2]s (npm i -g @sqlty/cli@%[1]s, brew install jirikuncar/sqlty/sqlty, uv tool install sqlty==%[1]s)", Version, found)
}

func (s *service) ask(request map[string]any, v interface{ err() error }) error {
	line, _ := json.Marshal(request)
	s.Lock()
	defer s.Unlock()
	_, _ = s.in.Write(append(line, '\n'))
	answer, err := s.out.ReadBytes('\n')
	if err != nil {
		return err
	}
	return errors.Join(json.Unmarshal(answer, v), v.err())
}

// Project is the configuration and schemas under a directory, read as sqlty check reads
// them: the nearest sqlty.toml or pyproject.toml [tool.sqlty] of each file.
type Project struct {
	root string
}

// Open is the project under root.
func Open(root string) *Project { return &Project{root} }

func (p *Project) ask(path string, request map[string]any, v interface{ err() error }) error {
	s, err := start()
	if err != nil {
		return err
	}
	sql, _ := request["sql"].(string)
	if !utf8.ValidString(path + sql) {
		return errInvalid
	}
	request["root"], request["path"] = p.root, path
	return s.ask(request, v)
}

type settings struct {
	Severities map[string]string `json:"severities"`
	Functions  []Function        `json:"functions"`
	Warnings   []string          `json:"warnings"`
	failure
}

// Severities are those of every rule in the settings of the file at path, by name, and
// warnings what the configuration and schemas could not read, as a Query answers them.
func (p *Project) Severities(path string) (map[string]string, []string, error) {
	var s settings
	err := p.ask(path, map[string]any{"op": "severities"}, &s)
	return s.Severities, s.Warnings, err
}

// Functions are the [[functions]] of the settings of the file at path: the Go functions and
// methods that take a query, as Severities reads them.
func (p *Project) Functions(path string) []Function {
	var s settings
	_ = p.ask(path, map[string]any{"op": "severities"}, &s)
	return s.Functions
}

// Suppress is what the sqlty: ignore comments of the file at path suppress of found, with
// the settings of that file.
func (p *Project) Suppress(path string, comments []Comment, found []Found) (*Suppressed, error) {
	var s Suppressed
	err := p.ask(path, map[string]any{"op": "suppress", "comments": comments, "found": found}, &s)
	return &s, err
}

// LoadDrivers is the engine's Go driver definitions, read once per process.
var LoadDrivers = sync.OnceValue(func() *Drivers {
	var d Drivers
	if s, err := start(); err == nil {
		_ = s.ask(map[string]any{"op": "drivers"}, &d)
	}
	return &d
})
