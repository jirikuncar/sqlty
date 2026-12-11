package analyzer_test

import (
	"encoding/gob"
	"io"
	"path/filepath"
	"testing"

	"golang.org/x/tools/go/analysis"
	"golang.org/x/tools/go/analysis/analysistest"

	"github.com/jirikuncar/sqlty/go/analyzer"
)

func withoutFacts() *analysis.Analyzer {
	a := *analyzer.Analyzer
	a.FactTypes = nil
	return &a
}

func TestAnalyzer(t *testing.T) {
	analysistest.Run(t, analysistest.TestData(), withoutFacts(), "./clean", "./broken", "./crlf", "./ignored", "./noschema", "./cgo", "./dynamic", "./overrides", "./databasesql", "./mysql", "./sqlite", "./duckdb", "./sqlxscany", "./sqlxscany/remapped", "./sqlxscany/sqlitenamed", "./helpers", "./plain", "./functions", "./named")
}

func TestQueriesOfOtherPackages(t *testing.T) {
	analysistest.Run(t, analysistest.TestData(), analyzer.Analyzer, "./sqlxscany/queries", "./sqlxscany/importer")
}

func TestFactsSurviveTheEncodingVetStoresThemIn(t *testing.T) {
	if len(analyzer.Analyzer.FactTypes) == 0 {
		t.Fatal("the analyzer declares no facts for vet to store")
	}
	for _, fact := range analyzer.Analyzer.FactTypes {
		fact.AFact()
		if err := gob.NewEncoder(io.Discard).Encode(fact); err != nil {
			t.Errorf("%T: %v", fact, err)
		}
	}
}

func TestSuggestedFixes(t *testing.T) {
	analysistest.RunWithSuggestedFixes(t, analysistest.TestData(), withoutFacts(), "./fixes", "./fixes/app", "./fixes/exposed")
}

func TestABadConfigurationIsAnInternalError(t *testing.T) {
	dir, err := filepath.Abs("_badconfig")
	if err != nil {
		t.Fatal(err)
	}
	analysistest.Run(t, dir, withoutFacts(), "./src")
}
