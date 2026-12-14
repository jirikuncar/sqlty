// Command sqlty-vet checks sqlty.SQL[R, P] queries under go vet:
//
//	go vet -vettool=$(which sqlty-vet) ./...
package main

import (
	"fmt"
	"os"
	"strings"

	"golang.org/x/tools/go/analysis/unitchecker"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

var exit = os.Exit

func main() {
	ready(os.Args)
	unitchecker.Main(analyzer.Analyzer)
}

func ready(args []string) {
	if !strings.HasSuffix(args[len(args)-1], ".cfg") {
		return
	}
	if err := engine.Ready(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		exit(1)
	}
}
