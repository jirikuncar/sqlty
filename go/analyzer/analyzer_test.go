package analyzer_test

import (
	"encoding/gob"
	"io"
	"path/filepath"
	"testing"

	"golang.org/x/tools/go/analysis"
	"golang.org/x/tools/go/analysis/analysistest"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

func withoutFacts() *analysis.Analyzer {
	a := *analyzer.Analyzer
	a.FactTypes = nil
	return &a
}

func TestAnalyzer(t *testing.T) {
	analysistest.Run(t, analysistest.TestData(), withoutFacts(), "./clean", "./broken", "./crlf", "./ignored", "./noschema", "./cgo", "./dynamic", "./overrides", "./databasesql", "./mysql", "./sqlite", "./duckdb", "./sqlxscany", "./sqlxscany/remapped", "./sqlxscany/sqlitenamed")
}

func TestQueriesOfOtherPackages(t *testing.T) {
	analysistest.Run(t, analysistest.TestData(), analyzer.Analyzer, "./sqlxscany/queries", "./sqlxscany/importer")
}

func TestFactsSurviveTheEncodingVetStoresThemIn(t *testing.T) {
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

func TestGoTypeIsTheFirstTypeAColumnScansInto(t *testing.T) {
	text, bigint, decimal, unknown := "TEXT", "BIGINT", "DECIMAL", "POINT"
	yes, no := true, false
	for _, c := range []struct {
		column engine.Column
		want   string
	}{
		{engine.Column{SQLType: &text, Nullable: &yes}, "*string"},
		{engine.Column{SQLType: &bigint, Nullable: &no}, "int64"},
		{engine.Column{SQLType: &decimal, Nullable: &yes}, "pgtype.Numeric"},
		{engine.Column{SQLType: &unknown}, ""},
	} {
		if got := analyzer.GoType("postgres", c.column); got != c.want {
			t.Errorf("GoType(%s) = %q, want %q", *c.column.SQLType, got, c.want)
		}
	}
}
