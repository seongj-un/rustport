package main

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"math"
	"path"
	"sort"
	"strconv"
	"strings"
)

// extractor turns the checked module into the intermediate representation.
type extractor struct {
	m *module
	// declFile is the file each package-level object of the module is
	// declared in.
	declFile map[types.Object]string
	// pkgOf is the package of each file.
	pkgOf map[string]*pkg
	// initRank is each project package's place in Go's package
	// initialization order, by import path (initRanks).
	initRank map[string]int
	// params holds what each function does with its parameters, by the
	// parameter's object.
	paramFlags map[*types.Var]useFlags
	// funcs maps a declaration to its IR function, for the file modes.
	funcs map[*ast.FuncDecl]*Function
	// methods are the methods of each project type, by type name.
	methods map[*types.TypeName][]*Method
	// seenStd keeps one unsupported entry per file and name.
	seenStd map[string]bool
	// called holds, for each file, the expressions a call calls (built
	// once per file: calledHere).
	called map[*file]map[ast.Expr]bool
	// initExprs is the initial value of each package variable set by its
	// own expression, with its package's type info (Info.InitOrder).
	initExprs map[*types.Var]initExpr
	// readsMemo and writtenMemo hold readsChanged and varWritten per
	// variable.
	readsMemo   map[*types.Var]bool
	writtenMemo map[*types.Var]bool
}

type initExpr struct {
	expr ast.Expr
	info *types.Info
}

// readsChanged: the initial value of package variable v reads, when the
// package is initialized, a package variable the code changes, directly
// or through the initial values of the variables it reads (issue #60).
// Go computes it before main; computed at first use it would see the
// change (`var base = 10; var limit = base * 2` with `base = 1` in main).
// The bodies of function literals do not run then.
func (x *extractor) readsChanged(v *types.Var) bool {
	if got, ok := x.readsMemo[v]; ok {
		return got
	}
	x.readsMemo[v] = false // Go refuses initialization cycles
	init, ok := x.initExprs[v]
	if !ok {
		return false
	}
	found := false
	ast.Inspect(init.expr, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			return false
		case *ast.Ident:
			if w, ok := init.info.Uses[n].(*types.Var); ok && w.Pkg() != nil && w.Parent() == w.Pkg().Scope() {
				if x.written(w) || x.readsChanged(w) {
					found = true
				}
			}
		}
		return !found
	})
	x.readsMemo[v] = found
	return found
}

// written is varWritten, once per variable.
func (x *extractor) written(v *types.Var) bool {
	if got, ok := x.writtenMemo[v]; ok {
		return got
	}
	got := x.varWritten(v)
	x.writtenMemo[v] = got
	return got
}

func extract(src, goroot string) (*Program, error) {
	m, err := load(src, goroot)
	if err != nil {
		return nil, err
	}
	x := &extractor{
		m:           m,
		declFile:    map[types.Object]string{},
		pkgOf:       map[string]*pkg{},
		paramFlags:  map[*types.Var]useFlags{},
		funcs:       map[*ast.FuncDecl]*Function{},
		methods:     map[*types.TypeName][]*Method{},
		seenStd:     map[string]bool{},
		called:      map[*file]map[ast.Expr]bool{},
		initExprs:   map[*types.Var]initExpr{},
		readsMemo:   map[*types.Var]bool{},
		writtenMemo: map[*types.Var]bool{},
	}
	for _, p := range m.order {
		for _, init := range p.info.InitOrder {
			if len(init.Lhs) == 1 {
				x.initExprs[init.Lhs[0]] = initExpr{expr: init.Rhs, info: p.info}
			}
		}
	}
	x.index()
	x.analyzeParams()
	x.initRank = initRanks(m)
	prog := &Program{
		SchemaVersion: schemaVersion,
		Lang:          "go",
		Frontend:      "go " + strings.TrimPrefix(goVersion(goroot), "go"),
		Modules:       []*Module{},
		Unsupported:   []Unsupported{},
	}
	x.collectMethods()
	for _, p := range m.order {
		for _, f := range p.files {
			prog.Modules = append(prog.Modules, x.module(p, f))
		}
	}
	sort.Slice(prog.Modules, func(i, j int) bool { return prog.Modules[i].File < prog.Modules[j].File })
	for _, p := range m.order {
		for _, f := range p.files {
			x.scan(p, f)
		}
	}
	if main, ok := m.pkgs[m.path]; ok && main.name == "main" {
		for _, f := range main.files {
			for _, d := range f.ast.Decls {
				if fd, ok := d.(*ast.FuncDecl); ok && fd.Recv == nil && fd.Name.Name == "main" {
					entry := f.rel
					prog.Entry = &entry
				}
			}
		}
	}
	if prog.Entry == nil {
		m.notes = append(m.notes, "no package main with func main at the module root")
	}
	prog.Unsupported = append(prog.Unsupported, m.unsup...)
	if prog.Unsupported == nil {
		prog.Unsupported = []Unsupported{}
	}
	prog.Notes = append(m.notes, m.unsupportedNotes()...)
	return prog, nil
}

// index records where every package-level object is declared.
func (x *extractor) index() {
	for _, p := range x.m.order {
		for _, f := range p.files {
			x.pkgOf[f.rel] = p
			for _, d := range f.ast.Decls {
				switch d := d.(type) {
				case *ast.FuncDecl:
					if obj := p.info.Defs[d.Name]; obj != nil && d.Recv == nil {
						x.declFile[obj] = f.rel
					}
				case *ast.GenDecl:
					for _, spec := range d.Specs {
						switch s := spec.(type) {
						case *ast.TypeSpec:
							if obj := p.info.Defs[s.Name]; obj != nil {
								x.declFile[obj] = f.rel
							}
						case *ast.ValueSpec:
							for _, n := range s.Names {
								if obj := p.info.Defs[n]; obj != nil {
									x.declFile[obj] = f.rel
								}
							}
						}
					}
				}
			}
		}
	}
}

// collectMethods makes the IR methods of every project type, wherever in
// its package they are written.
func (x *extractor) collectMethods() {
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				fd, ok := d.(*ast.FuncDecl)
				if !ok || fd.Recv == nil || len(fd.Recv.List) == 0 {
					continue
				}
				obj, _ := p.info.Defs[fd.Name].(*types.Func)
				if obj == nil {
					continue
				}
				recv := obj.Type().(*types.Signature).Recv()
				t := recv.Type()
				ptr := false
				if pt, ok := t.(*types.Pointer); ok {
					t, ptr = pt.Elem(), true
				}
				nt, ok := types.Unalias(t).(*types.Named)
				if !ok {
					continue
				}
				fn := x.function(p, f, fd, obj)
				typeFile := x.declFile[nt.Obj()]
				if typeFile != f.rel {
					fn.Snippet.File = f.rel
				}
				x.methods[nt.Obj()] = append(x.methods[nt.Obj()], &Method{
					Function:    fn,
					Private:     !ast.IsExported(fd.Name.Name),
					MutatesThis: ptr,
				})
			}
		}
	}
}

func (x *extractor) snippet(rel string, from, to token.Pos) Snippet {
	start := x.m.fset.Position(from)
	end := x.m.fset.Position(to)
	src := x.m.srcs[rel]
	text := ""
	if start.Offset >= 0 && end.Offset <= len(src) && start.Offset <= end.Offset {
		text = string(src[start.Offset:end.Offset])
	}
	return Snippet{Span: Span{Line: start.Line, Column: start.Column, EndLine: end.Line}, Source: text}
}

// module is the IR of one file.
func (x *extractor) module(p *pkg, f *file) *Module {
	mod := &Module{
		File:       f.rel,
		Imports:    []Import{},
		Items:      []Item{},
		Statements: []Snippet{},
		Package:    &Package{Dir: p.dir, Name: p.name, Path: p.path, InitRank: x.rankOf(p.path)},
	}
	for _, spec := range f.ast.Imports {
		ip, _ := strconv.Unquote(spec.Path.Value)
		alias := path.Base(ip)
		if imported, ok := x.m.pkgs[ip]; ok {
			alias = imported.name
		} else if pn := p.info.Implicits[spec]; pn != nil {
			alias = pn.Name()
		}
		if spec.Name != nil {
			alias = spec.Name.Name
		}
		imp := Import{From: ip, Names: []ImportedName{{Name: "*", Alias: alias}}}
		if own, ok := x.m.pkgs[ip]; ok {
			dir := own.dir
			imp.File = &dir
		}
		mod.Imports = append(mod.Imports, imp)
	}
	inits := 0
	for _, d := range f.ast.Decls {
		switch d := d.(type) {
		case *ast.FuncDecl:
			if d.Recv != nil {
				continue
			}
			obj, _ := p.info.Defs[d.Name].(*types.Func)
			if obj == nil {
				// init functions are not in Defs as objects of the scope.
				if d.Name.Name != "init" {
					continue
				}
			}
			fn := x.function(p, f, d, obj)
			fn.Item = "function"
			if d.Name.Name == "init" {
				inits++
				if inits > 1 {
					fn.Name = "init#" + strconv.Itoa(inits)
				}
			}
			mod.Items = append(mod.Items, fn)
		case *ast.GenDecl:
			for _, spec := range d.Specs {
				switch s := spec.(type) {
				case *ast.TypeSpec:
					if item := x.typeItem(p, f, d, s); item != nil {
						mod.Items = append(mod.Items, item)
					}
				case *ast.ValueSpec:
					mod.Items = append(mod.Items, x.valueItems(p, f, d, s)...)
				}
			}
		}
	}
	return mod
}

func (x *extractor) typeParams(list *types.TypeParamList) []string {
	names := []string{}
	for i := 0; i < list.Len(); i++ {
		names = append(names, list.At(i).Obj().Name())
	}
	return names
}

// function is the IR of a function or method declaration.
func (x *extractor) function(p *pkg, f *file, d *ast.FuncDecl, obj *types.Func) *Function {
	fn := &Function{
		Name:       d.Name.Name,
		Exported:   ast.IsExported(d.Name.Name),
		TypeParams: []string{},
		Params:     []Param{},
		Returns:    kind("void"),
		Snippet:    x.snippet(f.rel, d.Pos(), d.End()),
	}
	x.funcs[d] = fn
	if obj == nil {
		return fn
	}
	sig := obj.Type().(*types.Signature)
	fn.TypeParams = x.typeParams(sig.TypeParams())
	if sig.Recv() != nil {
		fn.TypeParams = x.typeParams(sig.RecvTypeParams())
	}
	fn.Params = x.params(sig)
	fn.Returns = x.results(sig.Results())
	fn.ReturnsFresh = x.returnsFresh(p, d, sig)
	return fn
}

func (x *extractor) params(sig *types.Signature) []Param {
	params := []Param{}
	for i := 0; i < sig.Params().Len(); i++ {
		v := sig.Params().At(i)
		name := v.Name()
		if name == "" || name == "_" {
			name = "arg" + strconv.Itoa(i)
		}
		flags := x.paramFlags[v]
		params = append(params, Param{
			Name:        name,
			Ty:          x.typ(v.Type()),
			Rest:        sig.Variadic() && i == sig.Params().Len()-1,
			Mutated:     flags.mutated || flags.addressed,
			NullChecked: flags.nilCheck,
			Owned:       flags.owned(),
		})
	}
	return params
}

func (x *extractor) results(r *types.Tuple) Type {
	switch r.Len() {
	case 0:
		return kind("void")
	case 1:
		return x.typ(r.At(0).Type())
	}
	elems := make([]Type, r.Len())
	for i := range elems {
		elems[i] = x.typ(r.At(i).Type())
	}
	return tuple(elems)
}

// typeItem is the IR of a type declaration: a struct is a class, an
// interface an interface, anything else a type alias (defined, with its
// methods, unless it is a real alias).
func (x *extractor) typeItem(p *pkg, f *file, d *ast.GenDecl, s *ast.TypeSpec) Item {
	obj, _ := p.info.Defs[s.Name].(*types.TypeName)
	if obj == nil || s.Name.Name == "_" {
		return nil
	}
	snip := x.snippet(f.rel, s.Pos(), s.End())
	if len(d.Specs) == 1 {
		snip = x.snippet(f.rel, d.Pos(), d.End())
	}
	exported := ast.IsExported(s.Name.Name)
	params := []string{}
	if nt, ok := obj.Type().(*types.Named); ok {
		params = x.typeParams(nt.TypeParams())
	}
	methods := x.methods[obj]
	if s.Assign.IsValid() {
		return &TypeAlias{Item: "type_alias", Name: s.Name.Name, Exported: exported, TypeParams: params,
			Ty: x.typ(types.Unalias(obj.Type())), Snippet: snip}
	}
	switch u := obj.Type().Underlying().(type) {
	case *types.Struct:
		c := &Class{Item: "class", Name: s.Name.Name, Exported: exported, TypeParams: params,
			ErrorChain: []string{}, Fields: []ClassField{}, Methods: []*Method{}, Snippet: snip}
		for i := 0; i < u.NumFields(); i++ {
			fv := u.Field(i)
			if fv.Embedded() {
				continue // listed by scan
			}
			c.Fields = append(c.Fields, ClassField{Name: fv.Name(), Ty: x.typ(fv.Type()), Private: !fv.Exported()})
		}
		if methods != nil {
			c.Methods = methods
		}
		return c
	case *types.Interface:
		i := &Interface{Item: "interface", Name: s.Name.Name, Exported: exported, TypeParams: params,
			Fields: []Field{}, Snippet: snip}
		if it, ok := s.Type.(*ast.InterfaceType); ok {
			for _, field := range it.Methods.List {
				ft, ok := field.Type.(*ast.FuncType)
				if !ok || len(field.Names) == 0 {
					continue
				}
				mobj, _ := p.info.Defs[field.Names[0]].(*types.Func)
				if mobj == nil {
					continue
				}
				sig := mobj.Type().(*types.Signature)
				fn := &Function{Name: field.Names[0].Name, Exported: mobj.Exported(), TypeParams: []string{},
					Params: x.params(sig), Returns: x.results(sig.Results()),
					Snippet: x.snippet(f.rel, field.Pos(), ft.End())}
				i.Methods = append(i.Methods, &Method{Function: fn, Private: !mobj.Exported()})
			}
		}
		return i
	default:
		return &TypeAlias{Item: "type_alias", Name: s.Name.Name, Exported: exported, TypeParams: params,
			Ty: x.typ(u), Snippet: snip, Defined: true, Methods: methods}
	}
}

// valueItems are the constants and package variables of one spec.
func (x *extractor) valueItems(p *pkg, f *file, d *ast.GenDecl, s *ast.ValueSpec) []Item {
	var items []Item
	snip := x.snippet(f.rel, s.Pos(), s.End())
	if len(d.Specs) == 1 {
		snip = x.snippet(f.rel, d.Pos(), d.End())
	}
	calls := false
	for _, v := range s.Values {
		calls = calls || initCalls(p.info, v)
	}
	if d.Tok == token.VAR && calls && len(s.Values) == 1 && len(s.Names) > 1 {
		x.m.unsupported(f.rel, s.Pos(), "package variables set together by one call")
	}
	for _, n := range s.Names {
		if n.Name == "_" {
			if d.Tok == token.VAR && calls {
				x.m.unsupported(f.rel, n.Pos(), "package variable _ with a call in its initial value")
			}
			continue
		}
		obj := p.info.Defs[n]
		if obj == nil {
			continue
		}
		c := &Const{Item: "const", Name: n.Name, Exported: ast.IsExported(n.Name), Ty: x.typ(obj.Type()),
			Snippet: snip}
		switch o := obj.(type) {
		case *types.Const:
			c.Literal = literal(o.Val())
		case *types.Var:
			c.Variable = true
			c.Mutated = x.varWritten(o)
			// A pointer kept in a cell (`var verbose = flag.Bool(..)`) is
			// a shared go::Ptr: writing through it (`*verbose = true`, a
			// pointer method) changes what every read sees, as in Go.
			// Only assigning the variable or taking its address changes
			// it (issue #60).
			if _, ptr := o.Type().Underlying().(*types.Pointer); ptr && calls && c.Mutated && !x.varRebound(o) {
				c.Mutated = false
			}
			if len(s.Values) == len(s.Names) {
				for i, name := range s.Names {
					if name == n {
						if tv, ok := p.info.Types[s.Values[i]]; ok && tv.Value != nil {
							c.Literal = literal(tv.Value)
						}
					}
				}
			}
			c.FileModes = x.fileModes(p, f, s, nil)
			// Go runs the initial values of package variables before
			// main, in Info.InitOrder (issue #55). One with a call is run
			// once in that order; changed by the code too, it cannot be.
			c.Calls = calls
			// Without a call, an initial value that reads a variable the
			// code changes is computed before main as well (issue #60).
			c.ReadsChanged = !calls && x.readsChanged(o)
			if c.ReadsChanged && c.Mutated {
				x.m.unsupported(f.rel, n.Pos(), "package variable changed by the code whose initial value reads another changed variable")
			}
			for i, init := range p.info.InitOrder {
				if len(init.Lhs) == 1 && init.Lhs[0] == o {
					order := i
					c.InitOrder = &order
				}
			}
			if calls && c.Mutated {
				x.m.unsupported(f.rel, n.Pos(), "package variable changed by the code whose initial value calls a function")
			}
		}
		items = append(items, c)
	}
	return items
}

// initCalls: the initial value e calls a function when the package is
// initialized. Conversions and builtins other than panic, print and
// println are not calls; the bodies of function literals do not run then.
func initCalls(info *types.Info, e ast.Expr) bool {
	calls := false
	ast.Inspect(e, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			return false
		case *ast.CallExpr:
			if tv, ok := info.Types[n.Fun]; ok && tv.IsType() {
				return true
			}
			if id, ok := unparen(n.Fun).(*ast.Ident); ok {
				if b, ok := info.Uses[id].(*types.Builtin); ok {
					switch b.Name() {
					case "panic", "print", "println":
					default:
						return true
					}
				}
			}
			calls = true
		}
		return !calls
	})
	return calls
}

// literal is a constant's value as JSON: a number, string or boolean;
// nil when it has no such form (too large, not finite).
func literal(v constant.Value) any {
	switch v.Kind() {
	case constant.Bool:
		return constant.BoolVal(v)
	case constant.String:
		return constant.StringVal(v)
	case constant.Int:
		if i, ok := constant.Int64Val(v); ok {
			return i
		}
		if u, ok := constant.Uint64Val(v); ok {
			return u
		}
	case constant.Float:
		if f, _ := constant.Float64Val(v); !math.IsInf(f, 0) && !math.IsNaN(f) {
			return f
		}
	}
	return nil
}

// typ is the IR form of a checked type.
func (x *extractor) typ(t types.Type) Type {
	switch t := t.(type) {
	case *types.Alias:
		if file, ok := x.declFile[t.Obj()]; ok {
			return named(t.Obj().Name(), file, nil)
		}
		// A standard alias keeps the name it is written with
		// (`os.FileMode`, not `io/fs.FileMode`).
		if pkg := t.Obj().Pkg(); x.stdPkg(pkg) {
			return runtimeType(pkg.Path()+"."+t.Obj().Name(), nil)
		}
		return x.typ(types.Unalias(t))
	case *types.Basic:
		switch t.Kind() {
		case types.Bool, types.UntypedBool:
			return kind("boolean")
		case types.String, types.UntypedString:
			return kind("string")
		case types.Int, types.UntypedInt:
			return goInt(64, true, "int")
		case types.Int8:
			return goInt(8, true, "int8")
		case types.Int16:
			return goInt(16, true, "int16")
		case types.Int32, types.UntypedRune:
			return goInt(32, true, t.Name())
		case types.Int64:
			return goInt(64, true, "int64")
		case types.Uint:
			return goInt(64, false, "uint")
		case types.Uint8:
			return goInt(8, false, t.Name())
		case types.Uint16:
			return goInt(16, false, "uint16")
		case types.Uint32:
			return goInt(32, false, "uint32")
		case types.Uint64:
			return goInt(64, false, "uint64")
		case types.Float32:
			return goFloat(32)
		case types.Float64, types.UntypedFloat:
			return goFloat(64)
		case types.UntypedNil:
			return kind("null")
		}
		return other(t.String())
	case *types.Slice:
		return goSlice(x.typ(t.Elem()))
	case *types.Array:
		return goArray(x.typ(t.Elem()), t.Len())
	case *types.Map:
		return goMap(x.typ(t.Key()), x.typ(t.Elem()))
	case *types.Pointer:
		return goPointer(x.typ(t.Elem()))
	case *types.Tuple:
		elems := make([]Type, t.Len())
		for i := range elems {
			elems[i] = x.typ(t.At(i).Type())
		}
		return tuple(elems)
	case *types.Signature:
		params := x.params(t)
		return Type{"kind": "function", "params": params, "returns": x.results(t.Results())}
	case *types.Struct:
		fields := []Field{}
		for i := 0; i < t.NumFields(); i++ {
			fields = append(fields, Field{Name: t.Field(i).Name(), Ty: x.typ(t.Field(i).Type())})
		}
		return Type{"kind": "object", "fields": fields}
	case *types.Interface:
		if t.Empty() {
			return kind("any")
		}
		return other(t.String())
	case *types.TypeParam:
		return Type{"kind": "type_param", "name": t.Obj().Name()}
	case *types.Named:
		obj := t.Obj()
		var args []Type
		for i := 0; i < t.TypeArgs().Len(); i++ {
			args = append(args, x.typ(t.TypeArgs().At(i)))
		}
		if obj.Pkg() == nil {
			if obj.Name() == "error" {
				return kind("error")
			}
			return other(obj.Name())
		}
		if file, ok := x.declFile[obj]; ok {
			return named(obj.Name(), file, args)
		}
		return runtimeType(obj.Pkg().Path()+"."+obj.Name(), args)
	}
	return other(t.String())
}
