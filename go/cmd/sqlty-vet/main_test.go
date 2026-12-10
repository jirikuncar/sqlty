package main

import (
	"os"
	"os/exec"
	"strings"
	"testing"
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
