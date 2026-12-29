package analyzer_test

import (
	"encoding/gob"
	"go/ast"
	"go/types"
	"io"
	"path/filepath"
	"testing"

	"golang.org/x/tools/go/analysis"
	"golang.org/x/tools/go/analysis/analysistest"
	"golang.org/x/tools/go/types/typeutil"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

func withoutFacts() *analysis.Analyzer {
	a := *analyzer.Analyzer
	a.FactTypes = nil
	return &a
}

func TestAnalyzer(t *testing.T) {
	results := analysistest.Run(t, analysistest.TestData(), withoutFacts(), "./clean", "./broken", "./crlf", "./ignored", "./noschema", "./cgo", "./dynamic", "./overrides", "./databasesql", "./mysql", "./sqlite", "./duckdb", "./sqlxscany", "./sqlxscany/remapped", "./sqlxscany/sqlitenamed", "./helpers", "./plain", "./graph", "./functions", "./named", "./prepared", "./in", "./mappers/upper", "./mappers/exact", "./mappers/global", "./mappers/jsontag", "./mappers/unknown", "./mappers/conflict", "./mappers/constructor", "./mappers/scany")
	called := map[string]bool{}
	for _, result := range results {
		for _, file := range result.Pass.Files {
			ast.Inspect(file, func(n ast.Node) bool {
				if call, ok := n.(*ast.CallExpr); ok {
					if fn, ok := typeutil.Callee(result.Pass.TypesInfo, call).(*types.Func); ok {
						called[analyzer.DriverCall(fn)] = true
					}
				}
				return true
			})
		}
	}
	for _, driver := range engine.LoadDrivers().Drivers {
		for _, call := range driver.Calls {
			if !called[call.ID] {
				t.Errorf("no test data runs driver call %s", call.ID)
			}
		}
	}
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
