package golangci_test

import (
	"testing"

	"github.com/golangci/plugin-module-register/register"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/golangci"
)

func TestPluginRunsTheAnalyzerWithTypes(t *testing.T) {
	p, err := golangci.New(nil)
	if err != nil {
		t.Fatal(err)
	}
	analyzers, err := p.BuildAnalyzers()
	if err != nil || len(analyzers) != 1 || analyzers[0] != analyzer.Analyzer {
		t.Fatalf("analyzers: %v, %v", analyzers, err)
	}
	if p.GetLoadMode() != register.LoadModeTypesInfo {
		t.Fatalf("load mode: %s", p.GetLoadMode())
	}
}
