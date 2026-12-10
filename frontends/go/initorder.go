package main

import (
	"go/ast"
	"go/build"
	"go/parser"
	"go/token"
	"go/types"
	"path/filepath"
	"sort"
	"strings"
)

// Package initialization order (issue #60).
//
// The spec (Go 1.21 and later) sorts all packages by import path and, each
// step, initializes the first one whose imports all are. Go 1.27.5 runs
// that over the packages that have something to initialize: the compiler
// gives a package an init task record only when it has an init function
// with a body, a package variable it does not write as static data, or an
// import with a record (cmd/compile/internal/pkginit), and the linker
// orders the records, each step the ready one whose symbol name
// (objabi.PathToPrefix(path) + "..inittask", `main` for package main)
// sorts first (cmd/link/internal/ld/inittask.go). A package with nothing
// to initialize therefore holds back none of its importers: with main
// importing x and y, x importing only unicode/utf8 and both with an init,
// Go runs x first, where the spec's words would give y.
//
// Whether the compiler writes a variable as static data is known here
// only for plain values (constants, nil, composite literals of those,
// not maps); for the others the order is computed both ways, and a
// package whose place among the packages with work to do changes with it
// stops (unsupportedInitOrder).

const unsupportedInitOrder = "package initialization order that depends on which variables the Go compiler initializes without code"

// maxUnknownWork bounds the packages whose init task is unknown; each
// doubles the orders compared.
const maxUnknownWork = 8

type work int

const (
	workNo work = iota
	workUnknown
	workYes
)

func (w work) and(o work) work {
	if o > w {
		return o
	}
	return w
}

type initGraph struct {
	pkgs    map[string]*types.Package
	project map[string]*pkg
	main    string
	own     map[string]work
	// certain: the package has a record whatever the compiler decides.
	certain map[string]bool
	fset    *token.FileSet
}

// initRanks gives each project package its place in Go's package
// initialization order, and lists the packages whose place is not known.
func initRanks(m *module) map[string]int {
	g := &initGraph{
		pkgs:    map[string]*types.Package{},
		project: map[string]*pkg{},
		own:     map[string]work{},
		certain: map[string]bool{},
		fset:    token.NewFileSet(),
	}
	var walk func(p *types.Package)
	walk = func(p *types.Package) {
		if p == nil || g.pkgs[p.Path()] != nil {
			return
		}
		g.pkgs[p.Path()] = p
		for _, q := range p.Imports() {
			walk(q)
		}
	}
	for _, p := range m.order {
		g.project[p.path] = p
		if p.name == "main" {
			g.main = p.path
		}
		walk(p.types)
	}
	var unknown []string
	for _, path := range g.sorted() {
		if !g.isCertain(path) && g.ownWork(path) == workUnknown {
			unknown = append(unknown, path)
		}
	}
	// The order with every unknown package given a record; checked
	// against every other choice when there are few.
	all := map[string]bool{}
	for _, path := range unknown {
		all[path] = true
	}
	order := g.order(all)
	place := map[string]int{}
	for i, path := range order {
		place[path] = i
	}
	var watched []string // project packages with work to do
	for _, path := range g.sorted() {
		if g.project[path] != nil && g.ownWork(path) != workNo {
			watched = append(watched, path)
		}
	}
	moved := map[string]bool{}
	if len(unknown) > maxUnknownWork {
		for _, path := range watched {
			moved[path] = true
		}
	} else {
		for mask := 0; mask < 1<<len(unknown)-1; mask++ {
			chosen := map[string]bool{}
			for i, path := range unknown {
				chosen[path] = mask&(1<<i) != 0
			}
			other := map[string]int{}
			for i, path := range g.order(chosen) {
				other[path] = i
			}
			for i, a := range watched {
				for _, b := range watched[i+1:] {
					pa, oka := other[a]
					pb, okb := other[b]
					if oka && okb && (pa < pb) != (place[a] < place[b]) {
						moved[a], moved[b] = true, true
					}
				}
			}
		}
	}
	for _, path := range watched {
		if moved[path] {
			p := g.project[path]
			m.unsupported(p.files[0].rel, p.files[0].ast.Package, unsupportedInitOrder)
		}
	}
	ranks := map[string]int{}
	for _, path := range order {
		if g.project[path] != nil {
			ranks[path] = len(ranks)
		}
	}
	// Packages with no record: nothing of theirs runs, anywhere will do.
	for _, path := range g.sorted() {
		if _, ok := ranks[path]; !ok && g.project[path] != nil {
			ranks[path] = len(ranks)
		}
	}
	return ranks
}

// rankOf is the initialization place of the package at import path p.
func (x *extractor) rankOf(p string) *int {
	if r, ok := x.initRank[p]; ok {
		return &r
	}
	return nil
}

func (g *initGraph) sorted() []string {
	paths := make([]string, 0, len(g.pkgs))
	for path := range g.pkgs {
		paths = append(paths, path)
	}
	sort.Strings(paths)
	return paths
}

// isCertain: the package has a record however the compiler writes the
// unknown variables: it is package main or runtime (always), has work of
// its own, or imports a package that is certain.
func (g *initGraph) isCertain(path string) bool {
	if got, ok := g.certain[path]; ok {
		return got
	}
	g.certain[path] = false // import cycles are refused before
	got := path == g.main || path == "runtime"
	for _, q := range g.pkgs[path].Imports() {
		if got {
			break
		}
		got = g.isCertain(q.Path())
	}
	got = got || g.ownWork(path) == workYes
	g.certain[path] = got
	return got
}

// order is the linker's order over the packages with a record, chosen
// says which packages with unknown work have one.
func (g *initGraph) order(chosen map[string]bool) []string {
	has := map[string]bool{}
	var record func(path string) bool
	record = func(path string) bool {
		if got, ok := has[path]; ok {
			return got
		}
		has[path] = false
		got := g.isCertain(path) || chosen[path]
		for _, q := range g.pkgs[path].Imports() {
			if record(q.Path()) {
				got = true
			}
		}
		has[path] = got
		return got
	}
	var nodes []string
	for _, path := range g.sorted() {
		if record(path) {
			nodes = append(nodes, path)
		}
	}
	name := func(path string) string {
		if path == g.main {
			return "main..inittask"
		}
		return pathToPrefix(path) + "..inittask"
	}
	sort.Slice(nodes, func(i, j int) bool { return name(nodes[i]) < name(nodes[j]) })
	done := map[string]bool{}
	var out []string
	for len(out) < len(nodes) {
		picked := false
		for _, path := range nodes {
			if done[path] {
				continue
			}
			ready := true
			for _, q := range g.pkgs[path].Imports() {
				if has[q.Path()] && !done[q.Path()] {
					ready = false
					break
				}
			}
			if ready {
				done[path] = true
				out = append(out, path)
				picked = true
				break
			}
		}
		if !picked {
			break // an import cycle, which the type check refuses before
		}
	}
	return out
}

// pathToPrefix is cmd/internal/objabi.PathToPrefix: the package path as
// it appears in symbol names.
func pathToPrefix(s string) string {
	slash := strings.LastIndex(s, "/")
	const hex = "0123456789abcdef"
	var b strings.Builder
	for r := 0; r < len(s); r++ {
		if c := s[r]; c <= ' ' || (c == '.' && r > slash) || c == '%' || c == '"' || c >= 0x7F {
			b.WriteByte('%')
			b.WriteByte(hex[c>>4])
			b.WriteByte(hex[c&0xF])
		} else {
			b.WriteByte(c)
		}
	}
	return b.String()
}

// ownWork: what the package itself gives its init task: an init function
// with a body or a map literal (workYes), only plain values or none
// (workNo), or values the compiler may or may not write as static data.
func (g *initGraph) ownWork(path string) work {
	if got, ok := g.own[path]; ok {
		return got
	}
	var got work
	if p := g.project[path]; p != nil {
		got = typedWork(p)
	} else {
		got = g.stdWork(path)
	}
	g.own[path] = got
	return got
}

// typedWork judges a project package with its type information.
func typedWork(p *pkg) work {
	w := workNo
	for _, f := range p.files {
		for _, d := range f.ast.Decls {
			switch d := d.(type) {
			case *ast.FuncDecl:
				if d.Recv == nil && d.Name.Name == "init" && d.Body != nil && len(d.Body.List) > 0 {
					return workYes
				}
			case *ast.GenDecl:
				if d.Tok != token.VAR {
					continue
				}
				for _, spec := range d.Specs {
					s := spec.(*ast.ValueSpec)
					if len(s.Values) != len(s.Names) {
						w = w.and(workUnknown) // `var a, b = f()`
						continue
					}
					for i, v := range s.Values {
						var t types.Type
						if obj := p.info.Defs[s.Names[i]]; obj != nil {
							t = obj.Type()
						}
						w = w.and(typedValue(v, t, p.info))
					}
				}
			}
		}
	}
	return w
}

// typedValue: how the compiler initializes value e held as type t.
func typedValue(e ast.Expr, t types.Type, info *types.Info) work {
	tv, ok := info.Types[e]
	if !ok {
		return workUnknown
	}
	if t != nil && types.IsInterface(t) && !tv.IsNil() {
		return workUnknown
	}
	if tv.Value != nil || tv.IsNil() {
		return workNo
	}
	switch e := e.(type) {
	case *ast.ParenExpr:
		return typedValue(e.X, t, info)
	case *ast.UnaryExpr:
		if e.Op == token.AND {
			if lit, ok := ast.Unparen(e.X).(*ast.CompositeLit); ok {
				return typedValue(lit, nil, info)
			}
		}
		return workUnknown
	case *ast.CompositeLit:
		switch u := tv.Type.Underlying().(type) {
		case *types.Map:
			return workYes
		case *types.Array:
			return typedElems(e.Elts, func(int, ast.Expr) types.Type { return u.Elem() }, info)
		case *types.Slice:
			return typedElems(e.Elts, func(int, ast.Expr) types.Type { return u.Elem() }, info)
		case *types.Struct:
			return typedElems(e.Elts, func(i int, key ast.Expr) types.Type {
				if id, ok := key.(*ast.Ident); ok {
					for j := 0; j < u.NumFields(); j++ {
						if u.Field(j).Name() == id.Name {
							return u.Field(j).Type()
						}
					}
					return nil
				}
				if i < u.NumFields() {
					return u.Field(i).Type()
				}
				return nil
			}, info)
		}
	}
	return workUnknown
}

func typedElems(elts []ast.Expr, typeOf func(int, ast.Expr) types.Type, info *types.Info) work {
	w := workNo
	for i, el := range elts {
		var key ast.Expr
		if kv, ok := el.(*ast.KeyValueExpr); ok {
			key, el = kv.Key, kv.Value
		}
		t := typeOf(i, key)
		if t == nil {
			return workUnknown
		}
		w = w.and(typedValue(el, t, info))
	}
	return w
}

// stdWork judges a standard package from its source in GOROOT (main sets
// build.Default.GOROOT), without types: the files go/build picks for this
// platform.
func (g *initGraph) stdWork(path string) work {
	if path == "unsafe" {
		return workNo
	}
	bp, err := build.Default.Import(path, "", 0)
	if err != nil || len(bp.CgoFiles) > 0 {
		return workUnknown
	}
	var files []*ast.File
	for _, name := range bp.GoFiles {
		f, err := parser.ParseFile(g.fset, filepath.Join(bp.Dir, name), nil, parser.SkipObjectResolution)
		if err != nil {
			return workUnknown
		}
		files = append(files, f)
	}
	return untypedWork(files)
}

// plainBasic are the predeclared types the compiler writes as static data.
var plainBasic = map[string]bool{
	"bool": true, "string": true, "byte": true, "rune": true, "uintptr": true,
	"int": true, "int8": true, "int16": true, "int32": true, "int64": true,
	"uint": true, "uint8": true, "uint16": true, "uint32": true, "uint64": true,
	"float32": true, "float64": true,
}

// untypedWork judges parsed files: only constants, plain literals and
// array, slice and struct literals of those count as plain.
func untypedWork(files []*ast.File) work {
	consts := map[string]bool{}
	plainStructs := map[string]bool{}
	for _, f := range files {
		for _, d := range f.Decls {
			gd, ok := d.(*ast.GenDecl)
			if !ok {
				continue
			}
			for _, spec := range gd.Specs {
				switch s := spec.(type) {
				case *ast.ValueSpec:
					if gd.Tok == token.CONST {
						for _, n := range s.Names {
							consts[n.Name] = true
						}
					}
				case *ast.TypeSpec:
					if st, ok := s.Type.(*ast.StructType); ok && s.TypeParams == nil {
						plain := true
						for _, field := range st.Fields.List {
							id, ok := field.Type.(*ast.Ident)
							plain = plain && ok && plainBasic[id.Name]
						}
						plainStructs[s.Name.Name] = plain
					}
				}
			}
		}
	}
	var constant func(e ast.Expr) bool
	constant = func(e ast.Expr) bool {
		switch e := e.(type) {
		case *ast.BasicLit:
			return true
		case *ast.Ident:
			return consts[e.Name] || e.Name == "true" || e.Name == "false"
		case *ast.ParenExpr:
			return constant(e.X)
		case *ast.UnaryExpr:
			return e.Op != token.AND && e.Op != token.ARROW && constant(e.X)
		case *ast.BinaryExpr:
			return constant(e.X) && constant(e.Y)
		}
		return false
	}
	// lit: a composite literal of element type elem (an identifier, or
	// nil when the literal gives its own type).
	var lit func(e ast.Expr, elem ast.Expr) work
	lit = func(e ast.Expr, elem ast.Expr) work {
		if constant(e) {
			return workNo
		}
		cl, ok := e.(*ast.CompositeLit)
		if !ok {
			return workUnknown
		}
		typ := cl.Type
		if typ == nil {
			typ = elem
		}
		switch t := typ.(type) {
		case *ast.MapType:
			return workYes
		case *ast.ArrayType:
			w := workNo
			for _, el := range cl.Elts {
				if kv, ok := el.(*ast.KeyValueExpr); ok {
					if !constant(kv.Key) {
						return workUnknown
					}
					el = kv.Value
				}
				w = w.and(lit(el, t.Elt))
			}
			return w
		case *ast.Ident:
			if plainBasic[t.Name] {
				return workUnknown // a conversion written as a literal is not one
			}
			if !plainStructs[t.Name] {
				return workUnknown
			}
			for _, el := range cl.Elts {
				if kv, ok := el.(*ast.KeyValueExpr); ok {
					el = kv.Value
				}
				if !constant(el) {
					return workUnknown
				}
			}
			return workNo
		}
		return workUnknown
	}
	w := workNo
	for _, f := range files {
		for _, d := range f.Decls {
			switch d := d.(type) {
			case *ast.FuncDecl:
				if d.Recv == nil && d.Name.Name == "init" && d.Body != nil && len(d.Body.List) > 0 {
					return workYes
				}
			case *ast.GenDecl:
				if d.Tok != token.VAR {
					continue
				}
				for _, spec := range d.Specs {
					s := spec.(*ast.ValueSpec)
					if len(s.Values) == 0 {
						continue
					}
					if len(s.Values) != len(s.Names) {
						w = w.and(workUnknown)
						continue
					}
					if s.Type != nil {
						id, ok := s.Type.(*ast.Ident)
						if !ok || !plainBasic[id.Name] {
							w = w.and(workUnknown) // perhaps an interface
							continue
						}
					}
					for _, v := range s.Values {
						w = w.and(lit(v, nil))
					}
				}
			}
		}
	}
	return w
}
