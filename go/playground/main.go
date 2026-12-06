//go:build js

// Command playground checks the Go file of the docs playground in the browser: the sqlty
// analyzer, type-checked against the export data that make go-playground embeds, asking the
// page's engine (sqltyGo.engine) about each query.
package main

import (
	"embed"
	"encoding/json"
	"fmt"
	"go/ast"
	"go/constant"
	"go/parser"
	"go/scanner"
	"go/token"
	"go/types"
	"strings"
	"syscall/js"
	"unicode/utf16"
	"unicode/utf8"

	"golang.org/x/tools/go/analysis"
	"golang.org/x/tools/go/gcexportdata"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

//go:embed export
var exports embed.FS

type diagnostic struct {
	Rule     string `json:"rule"`
	Message  string `json:"message"`
	Severity string `json:"severity"`
	Start    int    `json:"start"`
	End      int    `json:"end"`
	Fix      []edit `json:"fix"`
}

type edit struct {
	Start       int    `json:"start"`
	End         int    `json:"end"`
	Replacement string `json:"replacement"`
}

type query struct {
	Line    int             `json:"line"`
	RowType string          `json:"row_type"`
	Params  string          `json:"param_type"`
	Value   []int           `json:"value"`
	SQL     string          `json:"sql"`
	Columns []engine.Column `json:"columns"`
	Types   []string        `json:"types"`
}

func main() {
	js.Global().Get("sqltyGo").Set("check", js.FuncOf(func(_ js.Value, args []js.Value) any {
		out, _ := json.Marshal(check(args[0].String()))
		return string(out)
	}))
	select {}
}

func check(source string) map[string]any {
	analyzer.Forget()
	fset := token.NewFileSet()
	units := offsets(source)
	at := func(pos token.Pos) int { return units[fset.Position(pos).Offset] }
	found := []diagnostic{}
	compiled := true
	add := func(rule, message string, start, end int) {
		found = append(found, diagnostic{rule, message, "error", start, end, []edit{}})
	}
	file, err := parser.ParseFile(fset, "queries.go", source, parser.SkipObjectResolution)
	if list, ok := err.(scanner.ErrorList); ok {
		for _, e := range list {
			add("syntax", e.Msg, units[e.Pos.Offset], units[e.Pos.Offset])
		}
		return map[string]any{"diagnostics": found, "queries": []query{}}
	}
	info := &types.Info{
		Types:        map[ast.Expr]types.TypeAndValue{},
		Defs:         map[*ast.Ident]types.Object{},
		Uses:         map[*ast.Ident]types.Object{},
		Implicits:    map[ast.Node]types.Object{},
		Instances:    map[*ast.Ident]types.Instance{},
		Selections:   map[*ast.SelectorExpr]*types.Selection{},
		Scopes:       map[ast.Node]*types.Scope{},
		FileVersions: map[*ast.File]string{},
	}
	config := types.Config{
		Importer: imported{fset, map[string]*types.Package{}},
		Error: func(err error) {
			e := err.(types.Error)
			compiled = false
			add("compile", e.Msg, at(e.Pos), at(e.Pos))
		},
	}
	pkg, _ := config.Check(file.Name.Name, fset, []*ast.File{file}, info)
	severities, _, _ := engine.Open("").Severities("")
	pass := &analysis.Pass{
		Analyzer:         analyzer.Analyzer,
		Fset:             fset,
		Files:            []*ast.File{file},
		Pkg:              pkg,
		TypesInfo:        info,
		TypesSizes:       types.SizesFor("gc", "amd64"),
		ResultOf:         map[*analysis.Analyzer]any{},
		ExportObjectFact: func(types.Object, analysis.Fact) {},
		ImportObjectFact: func(types.Object, analysis.Fact) bool { return false },
		Report: func(d analysis.Diagnostic) {
			rule := d.Category
			message := strings.TrimPrefix(d.Message, "["+rule+"] ")
			if rule == "" {
				rule = "internal-error"
			}
			add(rule, message, at(d.Pos), at(max(d.Pos, d.End)))
			if severity := severities[rule]; severity != "" {
				found[len(found)-1].Severity = severity
			}
			if len(d.SuggestedFixes) > 0 {
				for _, e := range d.SuggestedFixes[0].TextEdits {
					found[len(found)-1].Fix = append(found[len(found)-1].Fix, edit{at(e.Pos), at(e.End), string(e.NewText)})
				}
			}
		},
	}
	if compiled {
		if _, err := analyzer.Analyzer.Run(pass); err != nil {
			add("internal-error", err.Error(), 0, 0)
		}
	}
	return map[string]any{"diagnostics": found, "queries": queries(fset, pkg, info, file, source, units)}
}

func queries(fset *token.FileSet, pkg *types.Package, info *types.Info, file *ast.File, source string, units []int) []query {
	out := []query{}
	qualifier := func(p *types.Package) string {
		if p == pkg {
			return ""
		}
		return p.Name()
	}
	ast.Inspect(file, func(node ast.Node) bool {
		e, ok := node.(ast.Expr)
		switch node.(type) {
		case *ast.Ident, *ast.SelectorExpr:
			ok = false
		}
		if !ok {
			return true
		}
		tv := info.Types[e]
		r, p, ok := analyzer.SQLArgs(tv.Type)
		if !ok || tv.Value == nil {
			return true
		}
		sql := constant.StringVal(tv.Value)
		q := query{
			Line:    fset.Position(e.Pos()).Line,
			RowType: types.TypeString(r, qualifier),
			Params:  types.TypeString(p, qualifier),
			Value:   value(fset, e, sql, source, units),
			SQL:     sql,
			Columns: []engine.Column{},
			Types:   []string{},
		}
		if answer, err := engine.Open("").Query("", sql); err == nil && answer.Columns != nil {
			q.Columns = answer.Columns
			for _, c := range answer.Columns {
				q.Types = append(q.Types, analyzer.GoType(answer.Dialect, c))
			}
		}
		out = append(out, q)
		return false
	})
	return out
}

func value(fset *token.FileSet, e ast.Expr, sql, source string, units []int) []int {
	if call, ok := e.(*ast.CallExpr); ok && len(call.Args) == 1 {
		e = call.Args[0]
	}
	lit, ok := ast.Unparen(e).(*ast.BasicLit)
	if !ok {
		return nil
	}
	start := fset.Position(lit.Pos()).Offset + 1
	end := start + len(lit.Value) - 2
	if end >= len(source) || source[start-1:end+1] != lit.Value || source[start:end] != sql {
		return nil
	}
	return []int{units[start], units[end]}
}

type imported struct {
	fset     *token.FileSet
	packages map[string]*types.Package
}

func (i imported) Import(path string) (*types.Package, error) {
	if p := i.packages[path]; p != nil && p.Complete() {
		return p, nil
	}
	f, err := exports.Open("export/" + strings.ReplaceAll(path, "/", "_"))
	if err != nil {
		return nil, fmt.Errorf("the playground has no package %s", path)
	}
	defer f.Close()
	return gcexportdata.Read(f, i.fset, i.packages, path)
}

func offsets(source string) []int {
	units := make([]int, len(source)+1)
	n := 0
	for i := 0; i < len(source); {
		r, size := utf8.DecodeRuneInString(source[i:])
		for j := range size {
			units[i+j] = n
		}
		i += size
		n += utf16.RuneLen(r)
	}
	units[len(source)] = n
	return units
}
