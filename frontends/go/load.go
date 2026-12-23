package main

import (
	"errors"
	"fmt"
	"go/ast"
	"go/build"
	"go/build/constraint"
	"go/importer"
	"go/parser"
	"go/token"
	"go/types"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
)

// Limits on what one reading takes in.
const (
	maxFiles     = 2000
	maxFileBytes = 4 << 20
	maxTotal     = 32 << 20
)

// module is the project: its go.mod and its packages.
type module struct {
	root   string // canonical source folder
	path   string // module path
	goLine string // "1.27" from the go directive
	fset   *token.FileSet
	pkgs   map[string]*pkg // by import path
	order  []*pkg          // dependencies first
	unsup  []Unsupported
	notes  []string
	srcs   map[string][]byte   // by relative file
	lines  map[string][]string // by relative file, split once (lineText)
	// unsupCount counts the entries of each file and construct.
	unsupCount map[string]int
	std        types.ImporterFrom
	fake       map[string]*types.Package
	checked    map[string]bool
}

type pkg struct {
	dir   string // relative, "." for the root
	path  string // import path
	name  string
	files []*file
	types *types.Package
	info  *types.Info
}

type file struct {
	rel string
	ast *ast.File
}

// unsupportedListed is how many entries of one construct in one file are
// listed in full; the rest are counted in a note (issue #55: a file of
// 16000 `go f()` lines made 16000 entries).
const unsupportedListed = 5

func (m *module) unsupported(rel string, pos token.Pos, construct string) {
	key := rel + "\x00" + construct
	m.unsupCount[key]++
	if m.unsupCount[key] > unsupportedListed {
		return
	}
	line, col, excerpt := 0, 0, ""
	if pos.IsValid() {
		p := m.fset.Position(pos)
		line, col = p.Line, p.Column
		excerpt = m.lineText(rel, p.Line)
	}
	m.unsup = append(m.unsup, Unsupported{File: rel, Line: line, Column: col, Construct: construct, Excerpt: excerpt})
}

// unsupportedNotes are the notes for the entries unsupported did not list,
// in file and construct order.
func (m *module) unsupportedNotes() []string {
	var keys []string
	for key, n := range m.unsupCount {
		if n > unsupportedListed {
			keys = append(keys, key)
		}
	}
	sort.Strings(keys)
	var notes []string
	for _, key := range keys {
		rel, construct, _ := strings.Cut(key, "\x00")
		notes = append(notes, fmt.Sprintf("%s: %d more of %q (the first %d are listed)",
			rel, m.unsupCount[key]-unsupportedListed, construct, unsupportedListed))
	}
	return notes
}

// lineText is a source line, trimmed and cut to 120 characters. The lines
// of a file are split once; the text returned is a copy, so an entry does
// not keep the whole file alive (issue #55).
func (m *module) lineText(rel string, line int) string {
	lines, ok := m.lines[rel]
	if !ok {
		lines = strings.Split(string(m.srcs[rel]), "\n")
		m.lines[rel] = lines
	}
	if line < 1 || line > len(lines) {
		return ""
	}
	text := strings.TrimSpace(lines[line-1])
	if r := []rune(text); len(r) > 120 {
		return string(r[:120])
	}
	return strings.Clone(text)
}

// load reads go.mod and every package of the module, and type-checks them.
func load(src, goroot string) (*module, error) {
	root, err := filepath.Abs(src)
	if err != nil {
		return nil, err
	}
	info, err := os.Lstat(root)
	if err != nil {
		return nil, err
	}
	if info.Mode()&fs.ModeSymlink != 0 || !info.IsDir() {
		return nil, fmt.Errorf("the source folder is not a folder: %s", src)
	}
	m := &module{
		root:       root,
		fset:       token.NewFileSet(),
		pkgs:       map[string]*pkg{},
		srcs:       map[string][]byte{},
		lines:      map[string][]string{},
		unsupCount: map[string]int{},
		fake:       map[string]*types.Package{},
		checked:    map[string]bool{},
	}
	if err := m.readGoMod(); err != nil {
		// Neither a go.mod nor a Go file: an empty program, which the
		// Rust side refuses as for every language (issue #145).
		if errors.Is(err, fs.ErrNotExist) && m.readFiles() == nil && len(m.pkgs) == 0 {
			return m, nil
		}
		return nil, err
	}
	if err := m.readFiles(); err != nil {
		return nil, err
	}
	m.prune()
	if len(m.pkgs) == 0 {
		return m, nil
	}
	m.std = importer.ForCompiler(m.fset, "source", nil).(types.ImporterFrom)
	if err := m.check(); err != nil {
		return nil, err
	}
	return m, nil
}

// readGoMod takes the module path and refuses what stage 4 leaves out:
// requirements, replacements and other module downloads.
func (m *module) readGoMod() error {
	data, err := readRegular(m.root, "go.mod")
	if err != nil {
		return fmt.Errorf("go.mod: %w", err)
	}
	m.srcs["go.mod"] = data
	block := ""
	for i, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimSpace(raw)
		if c := strings.Index(line, "//"); c >= 0 {
			line = strings.TrimSpace(line[:c])
		}
		if line == "" {
			continue
		}
		if block != "" {
			if line == ")" {
				block = ""
			} else {
				m.goModLine(i+1, block, line)
			}
			continue
		}
		word, rest, _ := strings.Cut(line, " ")
		rest = strings.TrimSpace(rest)
		if rest == "(" {
			block = word
			continue
		}
		switch word {
		case "module":
			p, err := strconv.Unquote(rest)
			if err != nil {
				p = rest
			}
			m.path = p
		case "go":
			m.goLine = rest
		case "toolchain", "godebug":
		default:
			m.goModLine(i+1, word, rest)
		}
	}
	if m.path == "" {
		return errors.New("go.mod has no module line")
	}
	return nil
}

func (m *module) goModLine(line int, word, rest string) {
	m.unsup = append(m.unsup, Unsupported{
		File:      "go.mod",
		Line:      line,
		Column:    1,
		Construct: "go.mod " + word + " (only the standard library is supported)",
		Excerpt:   strings.TrimSpace(word + " " + rest),
	})
}

// readRegular reads a regular file below root, refusing links.
func readRegular(root, rel string) ([]byte, error) {
	full := filepath.Join(root, filepath.FromSlash(rel))
	info, err := os.Lstat(full)
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("not a regular file (links are not followed): %s", rel)
	}
	if info.Size() > maxFileBytes {
		return nil, fmt.Errorf("file larger than %d bytes: %s", maxFileBytes, rel)
	}
	return os.ReadFile(full)
}

// readFiles finds and parses the Go files of the module.
func (m *module) readFiles() error {
	byDir := map[string][]string{}
	count, total := 0, int64(0)
	err := filepath.WalkDir(m.root, func(full string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, _ := filepath.Rel(m.root, full)
		rel = filepath.ToSlash(rel)
		if d.Type()&fs.ModeSymlink != 0 {
			return fmt.Errorf("link in the source folder (links are not followed): %s", rel)
		}
		if d.IsDir() {
			if rel == "." {
				return nil
			}
			name := d.Name()
			if strings.HasPrefix(name, ".") || strings.HasPrefix(name, "_") || name == "testdata" {
				return fs.SkipDir
			}
			if name == "vendor" {
				m.unsup = append(m.unsup, Unsupported{File: rel, Line: 0, Column: 0, Construct: "vendor folder", Excerpt: rel})
				return fs.SkipDir
			}
			if _, err := os.Stat(filepath.Join(full, "go.mod")); err == nil {
				m.unsup = append(m.unsup, Unsupported{File: rel + "/go.mod", Construct: "nested module", Excerpt: rel})
				return fs.SkipDir
			}
			return nil
		}
		if !d.Type().IsRegular() {
			return fmt.Errorf("not a regular file: %s", rel)
		}
		switch path.Ext(rel) {
		case ".s", ".S", ".syso":
			// The build links them into the package (issue #55).
			m.unsup = append(m.unsup, Unsupported{File: rel, Construct: "assembly or object file (" + path.Ext(rel) + ")", Excerpt: rel})
			return nil
		}
		if !strings.HasSuffix(rel, ".go") || strings.HasSuffix(rel, "_test.go") {
			return nil
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		count++
		total += info.Size()
		if count > maxFiles || total > maxTotal {
			return fmt.Errorf("more than %d Go files or %d bytes", maxFiles, maxTotal)
		}
		dir := path.Dir(rel)
		byDir[dir] = append(byDir[dir], rel)
		return nil
	})
	if err != nil {
		return err
	}
	dirs := make([]string, 0, len(byDir))
	for dir := range byDir {
		dirs = append(dirs, dir)
	}
	sort.Strings(dirs)
	for _, dir := range dirs {
		files := byDir[dir]
		sort.Strings(files)
		p := &pkg{dir: dir, path: m.path}
		if dir != "." {
			p.path = m.path + "/" + dir
		}
		for _, rel := range files {
			data, err := readRegular(m.root, rel)
			if err != nil {
				return err
			}
			m.srcs[rel] = data
			// Files the build would pick by GOOS, GOARCH or a //go:build
			// line are outside stage 4; the ones linux/amd64 leaves out
			// are not read at all.
			base := path.Base(rel)
			match, err := build.Default.MatchFile(filepath.Join(m.root, dir), base)
			if err != nil {
				return fmt.Errorf("%s: %w", rel, err)
			}
			f, err := parser.ParseFile(m.fset, rel, data, parser.ParseComments|parser.SkipObjectResolution)
			if err != nil {
				return err
			}
			if !match && onlyIgnore(f, base) {
				// `//go:build ignore` alone (with or without the old
				// `// +build ignore`): go build leaves the file out (a
				// generator run with go run); skipped with a note. Only
				// when Go leaves it out too (issue #60): a line Go does
				// not read as a constraint (`//go:buildignore`) keeps the
				// file in the build, and here.
				m.notes = append(m.notes, rel+": //go:build ignore: not part of the build, not read")
				continue
			}
			if constrained(f, base) {
				m.unsupported(rel, f.Package, "build constraint")
			}
			if !match {
				continue
			}
			for _, spec := range f.Imports {
				if spec.Path.Value == `"C"` {
					// Before the type check, which cannot import "C".
					m.unsupported(rel, spec.Pos(), "cgo (import \"C\")")
				}
			}
			if p.name == "" {
				p.name = f.Name.Name
			} else if p.name != f.Name.Name {
				return fmt.Errorf("%s: package %s, but %s has package %s", rel, f.Name.Name, p.files[0].rel, p.name)
			}
			p.files = append(p.files, &file{rel: rel, ast: f})
		}
		if len(p.files) > 0 {
			m.pkgs[p.path] = p
		}
	}
	return nil
}

// prune keeps the packages the root package reaches through imports
// (issue #55): another package main (`cmd/tool/main.go`) or a package
// nothing imports is not part of the root's build, so it is not read, and
// a note names it; its entries in the unsupported list go too. A module
// without a root package (a library) keeps every package.
func (m *module) prune() {
	root, ok := m.pkgs[m.path]
	if !ok {
		return
	}
	keep := map[string]bool{}
	var visit func(p *pkg)
	visit = func(p *pkg) {
		if keep[p.path] {
			return
		}
		keep[p.path] = true
		for _, f := range p.files {
			for _, spec := range f.ast.Imports {
				ip, _ := strconv.Unquote(spec.Path.Value)
				if dep, ok := m.pkgs[ip]; ok {
					visit(dep)
				}
			}
		}
	}
	visit(root)
	dropped := map[string]bool{}
	for ip, p := range m.pkgs {
		if !keep[ip] {
			dropped[p.dir] = true
			delete(m.pkgs, ip)
		}
	}
	if len(dropped) == 0 {
		return
	}
	var kept []Unsupported
	for _, u := range m.unsup {
		if !dropped[path.Dir(u.File)] {
			kept = append(kept, u)
		}
	}
	m.unsup = kept
	dirs := make([]string, 0, len(dropped))
	for dir := range dropped {
		dirs = append(dirs, dir)
	}
	sort.Strings(dirs)
	for _, dir := range dirs {
		m.notes = append(m.notes, dir+": package not imported from the root package, not read")
	}
}

// onlyIgnore reports a file whose every build constraint line, as Go reads
// them (go/build/constraint: `//go:build` and the old `// +build`), is the
// tag `ignore` alone, with one `//go:build` line at most and no GOOS/GOARCH
// suffix. A comment Go does not read as a constraint (`//go:buildignore`)
// is no constraint line.
func onlyIgnore(f *ast.File, base string) bool {
	lines, goBuild := 0, 0
	for _, group := range f.Comments {
		if group.Pos() > f.Package {
			break
		}
		for _, c := range group.List {
			isGo, isPlus := constraint.IsGoBuild(c.Text), constraint.IsPlusBuild(c.Text)
			if !isGo && !isPlus {
				continue
			}
			lines++
			if isGo {
				goBuild++
			}
			expr, err := constraint.Parse(c.Text)
			if err != nil {
				return false
			}
			if tag, ok := expr.(*constraint.TagExpr); !ok || tag.Tag != "ignore" {
				return false
			}
		}
	}
	if lines == 0 || goBuild > 1 {
		return false
	}
	stem := strings.TrimSuffix(base, ".go")
	for _, part := range strings.Split(stem, "_")[1:] {
		if knownOS[part] || knownArch[part] {
			return false
		}
	}
	return true
}

// constrained reports a //go:build or // +build line before the package
// clause (as go/build/constraint reads them), or a GOOS/GOARCH file name
// suffix.
func constrained(f *ast.File, base string) bool {
	for _, group := range f.Comments {
		if group.Pos() > f.Package {
			break
		}
		for _, c := range group.List {
			if constraint.IsGoBuild(c.Text) || constraint.IsPlusBuild(c.Text) {
				return true
			}
		}
	}
	stem := strings.TrimSuffix(base, ".go")
	parts := strings.Split(stem, "_")
	for _, part := range parts[1:] {
		if knownOS[part] || knownArch[part] {
			return true
		}
	}
	return false
}

var knownOS = map[string]bool{
	"aix": true, "android": true, "darwin": true, "dragonfly": true, "freebsd": true, "hurd": true,
	"illumos": true, "ios": true, "js": true, "linux": true, "nacl": true, "netbsd": true, "openbsd": true,
	"plan9": true, "solaris": true, "wasip1": true, "windows": true, "zos": true,
}

var knownArch = map[string]bool{
	"386": true, "amd64": true, "arm": true, "arm64": true, "loong64": true, "mips": true, "mipsle": true,
	"mips64": true, "mips64le": true, "ppc64": true, "ppc64le": true, "riscv64": true, "s390x": true, "wasm": true,
}

// check type-checks every package, dependencies first.
func (m *module) check() error {
	var visit func(p *pkg, stack []string) error
	visit = func(p *pkg, stack []string) error {
		if m.checked[p.path] {
			return nil
		}
		for _, s := range stack {
			if s == p.path {
				return fmt.Errorf("import cycle: %s", strings.Join(append(stack, p.path), " -> "))
			}
		}
		stack = append(stack, p.path)
		for _, f := range p.files {
			for _, spec := range f.ast.Imports {
				ip, _ := strconv.Unquote(spec.Path.Value)
				if dep, ok := m.pkgs[ip]; ok {
					if err := visit(dep, stack); err != nil {
						return err
					}
				}
			}
		}
		var typeErrors []string
		conf := types.Config{
			Importer:  (*moduleImporter)(m),
			GoVersion: m.goVersion(),
			Sizes:     types.SizesFor("gc", "amd64"),
			Error: func(err error) {
				if len(typeErrors) < 10 {
					typeErrors = append(typeErrors, err.Error())
				}
			},
		}
		p.info = &types.Info{
			Types:      map[ast.Expr]types.TypeAndValue{},
			Defs:       map[*ast.Ident]types.Object{},
			Uses:       map[*ast.Ident]types.Object{},
			Selections: map[*ast.SelectorExpr]*types.Selection{},
			Implicits:  map[ast.Node]types.Object{},
			Instances:  map[*ast.Ident]types.Instance{},
		}
		asts := make([]*ast.File, len(p.files))
		for i, f := range p.files {
			asts[i] = f.ast
		}
		p.types, _ = conf.Check(p.path, m.fset, asts, p.info)
		m.checked[p.path] = true
		m.order = append(m.order, p)
		if len(typeErrors) > 0 {
			// A module with unsupported parts (an import from outside)
			// may not check; it stops before any model call anyway.
			if len(m.unsup) == 0 {
				return fmt.Errorf("type error: %s", typeErrors[0])
			}
			for _, e := range typeErrors {
				m.notes = append(m.notes, "type error: "+e)
			}
		}
		return nil
	}
	paths := make([]string, 0, len(m.pkgs))
	for p := range m.pkgs {
		paths = append(paths, p)
	}
	sort.Strings(paths)
	for _, p := range paths {
		if err := visit(m.pkgs[p], nil); err != nil {
			return err
		}
	}
	return nil
}

func (m *module) goVersion() string {
	if m.goLine == "" {
		return ""
	}
	return "go" + m.goLine
}

// moduleImporter gives the module's own packages, the standard library
// from source, and an empty package for anything else (listed as
// unsupported where it is imported).
type moduleImporter module

func (mi *moduleImporter) Import(p string) (*types.Package, error) {
	return mi.ImportFrom(p, "", 0)
}

func (mi *moduleImporter) ImportFrom(p, dir string, mode types.ImportMode) (*types.Package, error) {
	m := (*module)(mi)
	if own, ok := m.pkgs[p]; ok {
		if own.types == nil {
			return nil, fmt.Errorf("package %s is not checked yet", p)
		}
		return own.types, nil
	}
	if p == m.path || strings.HasPrefix(p, m.path+"/") {
		return nil, fmt.Errorf("package %s is not in the module", p)
	}
	if isStd(p) {
		return m.std.ImportFrom(p, dir, mode)
	}
	if fake, ok := m.fake[p]; ok {
		return fake, nil
	}
	fake := types.NewPackage(p, path.Base(p))
	fake.MarkComplete()
	m.fake[p] = fake
	return fake, nil
}

// isStd reports a standard library path: no dot in its first element and
// not inside the module.
func isStd(p string) bool {
	first, _, _ := strings.Cut(p, "/")
	return !strings.Contains(first, ".") && p != "C"
}
