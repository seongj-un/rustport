// Command invstock prints the stock a list of movements leaves.
package main

import (
	"bufio"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"sort"
	"strconv"
	"strings"

	"invstock/internal/report"
	"invstock/internal/stock"
)

const reportPerm = 0o644

// version is registered when the package is initialized, before main.
var version = flag.Bool("version", false, "print the version and exit")

func main() {
	os.Exit(run())
}

func run() int {
	format := flag.String("format", "text", "output `format`: text or csv")
	by := flag.String("by", "name", "sort by `key`: name, qty or value")
	low := flag.Int("low", 5, "mark items with fewer than `n` units")
	out := flag.String("o", "", "write the report to `file` instead of stdout")
	quiet := flag.Bool("q", false, "do not list the bad lines")
	flag.Usage = func() {
		fmt.Fprintf(os.Stderr, "usage: invstock [flags] [file ...]\n\nReads movements (OP ITEM QTY [PRICE]) from the files, or stdin.\n\nflags:\n")
		flag.PrintDefaults()
	}
	flag.Parse()
	if *version {
		fmt.Println("invstock 1.0")
		return 0
	}
	f, err := report.New(*format)
	if err != nil {
		fmt.Fprintln(os.Stderr, "invstock:", err)
		return 2
	}

	ledger := stock.NewLedger()
	moves := make(map[string]int)
	var problems []error
	sources := flag.Args()
	if len(sources) == 0 {
		sources = []string{"-"}
	}
	for _, name := range sources {
		bad, err := readSource(name, ledger, moves)
		problems = append(problems, bad...)
		if err != nil {
			fmt.Fprintln(os.Stderr, "invstock:", err)
			return 1
		}
	}
	reportProblems(problems, *quiet)

	text, totals := report.Render(f, ledger.Items(*by), *low)
	if *out != "" {
		if err := os.WriteFile(*out, []byte(text), reportPerm); err != nil {
			fmt.Fprintln(os.Stderr, "invstock:", err)
			return 1
		}
		fmt.Printf("wrote %s: %d items, %d units, value %.2f\n", *out, totals.Items, totals.Units, totals.Cost)
	} else {
		w := bufio.NewWriter(os.Stdout)
		w.WriteString(text)
		fmt.Fprintf(w, "moves: %s\n", joinCounts(moves))
		w.Flush()
	}
	if len(problems) > 0 {
		return 3
	}
	return 0
}

// readSource applies a file ("-" is stdin) and returns its bad lines.
func readSource(name string, ledger *stock.Ledger, moves map[string]int) ([]error, error) {
	var r io.Reader = os.Stdin
	label := "stdin"
	if name != "-" {
		f, err := os.Open(name)
		if err != nil {
			return nil, err
		}
		defer f.Close()
		r, label = f, name
	}
	sc := bufio.NewScanner(r)
	var bad []error
	for line := 1; sc.Scan(); line++ {
		text := strings.TrimSpace(sc.Text())
		if text == "" || strings.HasPrefix(text, "#") {
			continue
		}
		m, err := stock.ParseLine(text)
		if err == nil {
			err = ledger.Apply(m)
		}
		if err != nil {
			bad = append(bad, &stock.LineError{Source: label, Line: line, Err: err})
		} else {
			moves[m.Op.String()]++
		}
	}
	if err := sc.Err(); err != nil {
		return bad, fmt.Errorf("read %s: %w", label, err)
	}
	return bad, nil
}

// reportProblems prints each bad line and a count by kind.
func reportProblems(problems []error, quiet bool) {
	if len(problems) == 0 {
		return
	}
	kinds := make(map[string]int)
	for _, p := range problems {
		if !quiet {
			fmt.Fprintln(os.Stderr, "invstock:", p)
		}
		switch {
		case errors.Is(p, stock.ErrInsufficient):
			kinds["insufficient"]++
		case errors.Is(p, stock.ErrUnknownOp):
			kinds["unknown-op"]++
		case errors.Is(p, strconv.ErrSyntax):
			kinds["syntax"]++
		case errors.Is(p, strconv.ErrRange):
			kinds["range"]++
		default:
			kinds["other"]++
		}
	}
	fmt.Fprintf(os.Stderr, "invstock: %d bad lines (%s)\n", len(problems), joinCounts(kinds))
}

// joinCounts writes "name=count" pairs sorted by name.
func joinCounts(counts map[string]int) string {
	keys := make([]string, 0, len(counts))
	for k := range counts {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for i, k := range keys {
		keys[i] = fmt.Sprintf("%s=%d", k, counts[k])
	}
	return strings.Join(keys, " ")
}
