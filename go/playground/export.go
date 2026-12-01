//go:build ignore

// Export writes the export data of packages, built for js/wasm, into dir for the playground
// to type-check against: go run export.go dir package...
package main

import (
	"bufio"
	"bytes"
	"io"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"strings"

	"golang.org/x/tools/go/gcexportdata"
)

func main() {
	dir, packages := os.Args[1], os.Args[2:]
	list := exec.Command("go", append([]string{"list", "-export", "-f", "{{.ImportPath}} {{.Export}}"}, packages...)...)
	list.Env = append(os.Environ(), "GOOS=js", "GOARCH=wasm")
	list.Stderr = os.Stderr
	out, err := list.Output()
	if err != nil {
		log.Fatal(err)
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		log.Fatal(err)
	}
	for line := range strings.Lines(string(bytes.TrimSpace(out))) {
		path, file, _ := strings.Cut(strings.TrimSpace(line), " ")
		f, err := os.Open(file)
		if err != nil {
			log.Fatal(err)
		}
		data, err := gcexportdata.NewReader(bufio.NewReader(f))
		if err != nil {
			log.Fatal(err)
		}
		exported, err := io.ReadAll(data)
		if err != nil {
			log.Fatal(err)
		}
		f.Close()
		if err := os.WriteFile(filepath.Join(dir, strings.ReplaceAll(path, "/", "_")), exported, 0o644); err != nil {
			log.Fatal(err)
		}
	}
}
