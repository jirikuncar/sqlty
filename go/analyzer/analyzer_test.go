package analyzer_test

import (
	"path/filepath"
	"testing"

	"golang.org/x/tools/go/analysis/analysistest"

	"github.com/jirikuncar/sqlty/go/analyzer"
)

func TestAnalyzer(t *testing.T) {
	analysistest.Run(t, analysistest.TestData(), analyzer.Analyzer, "./clean", "./broken", "./crlf", "./ignored", "./noschema", "./cgo", "./dynamic")
}

// A configuration that does not read fails every query of its project.
func TestABadConfigurationIsAnInternalError(t *testing.T) {
	dir, err := filepath.Abs("_badconfig")
	if err != nil {
		t.Fatal(err)
	}
	analysistest.Run(t, dir, analyzer.Analyzer, "./src")
}
