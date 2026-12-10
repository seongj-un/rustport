// Command extract reads one Go module for rustport (stage 4) and writes its
// intermediate representation (src/ir.rs, docs/ir.md) as JSON to stdout.
//
//	extract <source folder>
//
// It only reads: the source folder, and the standard library sources under
// GOROOT, which go/types checks the imports against. It never runs the go
// command. A problem that stops the reading (a link, an unreadable file, a
// type error in a project without unsupported constructs) ends it with exit
// code 1 and one line on stderr; a construct outside the supported range is
// listed in `unsupported`, never dropped.
package main

import (
	"encoding/json"
	"fmt"
	"go/build"
	"os"
	"strings"
)

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: extract <source folder>")
		os.Exit(2)
	}
	goroot := os.Getenv("GOROOT")
	if goroot == "" {
		fmt.Fprintln(os.Stderr, "extract: GOROOT is not set")
		os.Exit(1)
	}
	// The standard library is read from source, in this process: no go
	// command, no module lookups.
	build.Default.GOROOT = goroot
	build.Default.CgoEnabled = false
	build.Default.GOOS = "linux"
	build.Default.GOARCH = "amd64"
	os.Setenv("GO111MODULE", "off")

	prog, err := extract(os.Args[1], goroot)
	if err != nil {
		fmt.Fprintln(os.Stderr, "extract:", err)
		os.Exit(1)
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(prog); err != nil {
		fmt.Fprintln(os.Stderr, "extract:", err)
		os.Exit(1)
	}
}

// goVersion is the version of the Go root, "go1.27.5", from its VERSION
// file.
func goVersion(goroot string) string {
	data, err := os.ReadFile(goroot + "/VERSION")
	if err != nil {
		return "unknown"
	}
	first, _, _ := strings.Cut(string(data), "\n")
	return strings.TrimSpace(first)
}
