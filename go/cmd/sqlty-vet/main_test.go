package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"testing"

	"golang.org/x/tools/go/analysis"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

func TestMain(m *testing.M) {
	if os.Getenv("SQLTY_VET_MAIN") == "1" {
		os.Args = append(os.Args[:1], "-V=full")
		main()
	}
	os.Exit(m.Run())
}

func TestPrintsItsVersionForGoVet(t *testing.T) {
	cmd := exec.Command(os.Args[0])
	cmd.Env = append(os.Environ(), "SQLTY_VET_MAIN=1")
	out, err := cmd.Output()
	if err != nil || !strings.Contains(string(out), " version ") || !strings.Contains(string(out), "sqlty") {
		t.Fatalf("%s, %v", out, err)
	}
}

func TestWithoutSqltyEveryPackageFailsWithHowToInstallIt(t *testing.T) {
	t.Setenv("PATH", t.TempDir())
	_, err := analyzer.Analyzer.Run(&analysis.Pass{})
	if err == nil || !strings.Contains(err.Error(), "found none (npm i -g @sqlty/cli@") {
		t.Fatalf("analyzer: %v", err)
	}
	if _, _, err := engine.Open(t.TempDir()).Severities("q.go"); err == nil {
		t.Fatal("engine: no error")
	}
	var codes []int
	exit = func(code int) { codes = append(codes, code) }
	t.Cleanup(func() { exit = os.Exit })
	ready([]string{"sqlty-vet", "-V=full"})
	ready([]string{"sqlty-vet", "vet.cfg"})
	if !slices.Equal(codes, []int{1}) {
		t.Fatalf("only a unit of go vet needs sqlty: %v", codes)
	}
}

func TestBuildsWithoutCgoForEveryPlatform(t *testing.T) {
	for _, platform := range []string{"linux/amd64", "linux/arm64", "darwin/amd64", "darwin/arm64", "windows/amd64", "windows/arm64"} {
		goos, goarch, _ := strings.Cut(platform, "/")
		cmd := exec.Command("go", "build", "-o", os.DevNull, ".", "../../golangci")
		cmd.Env = append(os.Environ(), "CGO_ENABLED=0", "GOOS="+goos, "GOARCH="+goarch)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: %s %v", platform, out, err)
		}
	}
}

func TestAFailedRunWithoutSqltyIsNotCachedAsClean(t *testing.T) {
	vet := filepath.Join(t.TempDir(), "sqlty-vet")
	if out, err := exec.Command("go", "build", "-o", vet, ".").CombinedOutput(); err != nil {
		t.Fatalf("%s %v", out, err)
	}
	run := func(path string) (string, error) {
		cmd := exec.Command("go", "vet", "-vettool="+vet, "./plain")
		cmd.Dir = "../../analyzer/testdata"
		cmd.Env = append(os.Environ(), "GOCACHE="+filepath.Join(os.TempDir(), "sqlty-vet-cache-"+t.Name()), "GOFLAGS=-mod=mod", "GOTOOLCHAIN=go1.26.12", "CGO_ENABLED=0", "PATH="+path)
		out, err := cmd.CombinedOutput()
		return string(out), err
	}
	t.Cleanup(func() { os.RemoveAll(filepath.Join(os.TempDir(), "sqlty-vet-cache-"+t.Name())) })
	if out, err := run(filepath.Join(runtime.GOROOT(), "bin")); err == nil || !strings.Contains(out, "found none") {
		t.Fatalf("without sqlty: %s %v", out, err)
	}
	if out, _ := run(os.Getenv("PATH")); !strings.Contains(out, "[unknown-column]") {
		t.Fatalf("with sqlty: %s", out)
	}
}
