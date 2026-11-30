// Command sqlty-vet checks sqlty.SQL[R, P] queries under go vet:
//
//	go vet -vettool=$(which sqlty-vet) ./...
package main

import (
	"golang.org/x/tools/go/analysis/unitchecker"

	"github.com/jirikuncar/sqlty/go/analyzer"
)

func main() { unitchecker.Main(analyzer.Analyzer) }
