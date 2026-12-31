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
	// lossy holds what the program turns outside bytes into text with
	// (lossyText, and "string([]byte)" for a conversion): lossyNotes.
	lossy map[string]bool
	// ascii holds what is called with one constant below 0x80
	// (`b.WriteByte(' ')`), which makes no text that is not UTF-8.
	ascii map[*ast.SelectorExpr]bool
	// scans holds the scanning functions the program calls (scanCall).
	scans map[string]bool
	// called holds, for each file, the expressions a call calls (built
	// once per file: calledHere).
	called map[*file]map[ast.Expr]bool
	// written holds varWritten per package variable: an initial value
	// that shares another's asks again (sharesWritten).
	written map[*types.Var]bool
	// keeps holds keepsParam per parameter, all judged at once
	// (computeKeeps, keepsDone); owners the declaration of each parameter
	// (paramOwner). While computeKeeps reads a body (lending), the
	// parameters an address is lent to are noted in lentTo.
	keeps     map[*types.Var]bool
	keepsDone bool
	lending   bool
	lentTo    []*types.Var
	owners    map[*types.Var]funcDecl
	// flagTargets are the package variables whose address is given as the
	// destination of a flag.*Var call (issue #67), with those addresses;
	// otherAddressed those whose address is also used elsewhere
	// (checkAddresses, settleFlagTargets). constOf is the IR constant of
	// each package variable.
	flagTargets    map[*types.Var][]flagTarget
	otherAddressed map[*types.Var]bool
	constOf        map[*types.Var]*Const
	// bodies are the bodies of the functions and function literals, and the
	// files, in the index of their files, usedIn the files that use each
	// package variable, initials the initial values of those, and funcUses
	// where each function of the project is named (indexCode, oneRun).
	bodies   map[ast.Node]bodyAt
	usedIn   map[*types.Var][]*codeIndex
	initials map[*types.Var]initial
	funcUses map[*types.Func]*funcUse
	// bounds holds what the permission bounds of the file modes read
	// (issue #71, modebound.go), built at first use.
	bounds bounds
	// sources holds the mode sources of locals, read once per depth
	// (analyze.go modeSource).
	sources sourceMemo
	// shared are the project's interfaces whose values a package variable
	// may hold (findShared), registered the types whose values one of
	// those may hold, registries the types of the variables that hold
	// them in a value of their own (findRegistered); facts tells what a
	// call of each method does with its receiver (receiverWrites);
	// reentrant are the functions that may call a method of such a value
	// (findReentrant); declOf is the declaration of each function and
	// method, methodsNamed the methods by name (issue #104).
	shared       map[*types.TypeName]bool
	registered   map[*types.TypeName]bool
	registries   map[*types.TypeName]bool
	facts        receiverFacts
	reentrant    map[*types.Func]bool
	declOf       map[*types.Func]funcDecl
	methodsNamed map[string][]*types.Func
	// pointedAt are the types a package variable is a pointer to, inPlace
	// the ones with a value that is such a variable or a part of a value
	// one may hold (findRegistered).
	pointedAt map[*types.TypeName]bool
	inPlace   map[*types.TypeName]bool
	// genericNamed are the names of the methods of generic types.
	genericNamed map[string]bool
	// ifaceFlags is what the implementing methods together do with each
	// parameter of an interface's method (linkInterfaces, in ifaceLinks);
	// lentMut are the parameters of both that one of them changes.
	ifaceFlags map[*types.Var]useFlags
	ifaceLinks []ifaceLink
	lentMut    map[*types.Var]bool
	// keepers are the types a registered value is made of, changing the
	// ones with a method that writes what its receiver shares
	// (findKeepers); sharing the specs sharesWritten stopped at
	// (checkKept).
	keepers  map[*types.TypeName]keeper
	changing map[*types.TypeName]bool
	sharing  map[*ast.ValueSpec]bool
	// keptResults are the functions that give back a new value which
	// something else holds by then, and keptTypes the project's types of
	// those values (findKeptResults).
	keptResults map[*types.Func]bool
	keptTypes   map[*types.TypeName]bool
	follower    *follower
	// parsers are the functions that call `flag.Parse` (callsParse).
	parsers map[*types.Func]bool
	// funcValues are the types of the functions that a function value may
	// be, unknownValues the ones of those whose parameters are not looked
	// up, and litOwner the literal a parameter is of (indexValues).
	funcValues    []*types.Signature
	unknownValues []types.Type
	litOwner      map[*types.Var]funcDecl
	// partsIn holds what holdsParts found of a type, reachedAll reached, and
	// touchedBy receiverTouches of a method.
	partsIn    map[types.Type]bool
	remembered map[*types.Var][]*types.Var // see findRemembered
	touchedBy  map[*types.Func]*touched
	reachedAll map[reachedBy]*touched
	// litFlags is what the literals do with their parameters, for the
	// analysis of keepers only (analyzeParams).
	litFlags map[*types.Var]useFlags
	// behindVars is what varBehind has told.
	behindVars map[*types.Var]bool
	// aliasFlags is what was read of each alias since a variable was last
	// asked about (usesOf).
	aliasFlags map[aliasAt]useFlags
}

func extract(src, goroot string) (*Program, error) {
	m, err := load(src, goroot)
	if err != nil {
		return nil, err
	}
	x := &extractor{
		m:          m,
		declFile:   map[types.Object]string{},
		pkgOf:      map[string]*pkg{},
		paramFlags: map[*types.Var]useFlags{},
		funcs:      map[*ast.FuncDecl]*Function{},
		methods:    map[*types.TypeName][]*Method{},
		seenStd:    map[string]bool{},
		lossy:      map[string]bool{},
		ascii:      map[*ast.SelectorExpr]bool{},
		scans:      map[string]bool{},
		called:     map[*file]map[ast.Expr]bool{},
		written:    map[*types.Var]bool{},
		keeps:      map[*types.Var]bool{},

		flagTargets:    map[*types.Var][]flagTarget{},
		otherAddressed: map[*types.Var]bool{},
		constOf:        map[*types.Var]*Const{},
		declOf:         map[*types.Func]funcDecl{},
		methodsNamed:   map[string][]*types.Func{},
		genericNamed:   map[string]bool{},
		parsers:        map[*types.Func]bool{},
		ifaceFlags:     map[*types.Var]useFlags{},
		lentMut:        map[*types.Var]bool{},
		sharing:        map[*ast.ValueSpec]bool{},
	}
	x.index()
	for _, fd := range x.allFuncs() {
		if fn, ok := fd.p.info.Defs[fd.d.Name].(*types.Func); ok {
			x.declOf[fn] = fd
			if receiverType(fn) != nil {
				x.methodsNamed[fn.Name()] = append(x.methodsNamed[fn.Name()], fn)
			} else if fn.Type().(*types.Signature).Recv() != nil {
				x.genericNamed[fn.Name()] = true
			}
		}
	}
	x.findKeptResults()
	x.findShared()
	x.analyzeReceivers()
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
			x.checkAddresses(p, f)
		}
	}
	prog.LibraryCalls = x.libraryCalls()
	x.checkKept()
	x.checkInPlace()
	x.settleFlagTargets()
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
	prog.Notes = append(append(m.notes, x.lossyNotes()...), m.unsupportedNotes()...)
	return prog, nil
}

// lossyNotes is one note naming what x.lossy holds, or none.
func (x *extractor) lossyNotes() []string {
	if len(x.lossy) == 0 {
		return nil
	}
	names := make([]string, 0, len(x.lossy))
	for name := range x.lossy {
		names = append(names, name)
	}
	sort.Strings(names)
	return []string{"UTF-8이 아닌 입력이나 글자 중간에서 잘린 조각은 원본과 다르게 읽습니다(" + strings.Join(names, ", ") +
		"): 문자열이 그 바이트를 담지 못하므로 출력, 비교 결과, 파일 이름이 달라질 수 있습니다(docs/convert-go.md의 알려진 한계)"}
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
					Function:       fn,
					Private:        !ast.IsExported(fd.Name.Name),
					MutatesThis:    ptr,
					WritesReceiver: x.facts.writes[obj],
					KeepsReceiver:  x.sharesPointers(nt.Obj()) && x.keepsReceiver(obj),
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
	_, made := x.returnsNew(p, d, sig)
	fn.ReturnsKept = made && x.keptResults[obj]
	fn.ReturnsFresh = made && !fn.ReturnsKept
	fn.MayBeNil = x.mayBeNil(p, d, sig)
	fn.Reentrant = x.reentrant[obj]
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
			ErrorChain: []string{}, Fields: []ClassField{}, Methods: []*Method{}, Snippet: snip,
			ByEffect: x.followsEffect(obj), InPlace: x.followsEffect(obj) && x.inPlace[obj]}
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
			Fields: []Field{}, Snippet: snip, Shared: x.shared[obj]}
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
			Ty: x.typ(u), Snippet: snip, Defined: true, Methods: methods,
			ByEffect: x.followsEffect(obj), InPlace: x.followsEffect(obj) && x.inPlace[obj]}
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
	if d.Tok == token.VAR && len(s.Values) == 1 && len(s.Names) > 1 {
		if calls {
			x.m.unsupported(f.rel, s.Pos(), "package variables set together by one call")
		} else {
			// `var v, ok = m["k"]`: no InitOrder place of its own, so it
			// would be computed where it is read (issue #64).
			x.m.unsupported(f.rel, s.Pos(), "package variables set together by one expression")
		}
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
			x.constOf[o] = c
			// Any package changing it counts, `conf.Base = 1` too (issue
			// #64: classify follows a package-qualified name).
			c.Mutated = x.varWritten(o)
			// A pointer the code only writes through (`*verbose = true`,
			// a pointer method) stays a cell: the cell holds a shared
			// go::Ptr, so every read sees the write, as in Go. Assigning
			// the variable or taking its address changes it (issue #60).
			if _, ptr := o.Type().Underlying().(*types.Pointer); ptr && c.Mutated && !x.varRebound(o) {
				c.Mutated = false
			}
			var value ast.Expr
			if len(s.Values) == len(s.Names) {
				for i, name := range s.Names {
					if name == n {
						value = s.Values[i]
						if tv, ok := p.info.Types[value]; ok && tv.Value != nil {
							c.Literal = literal(tv.Value)
						}
					}
				}
			}
			c.FileModes = x.fileModes(p, f, s, nil)
			if value != nil {
				// The skeleton keeps each package variable in storage of
				// its own, so an initial value that would share another's
				// cannot keep the alias (review of PR #66). An address of
				// another variable stops wherever it is made
				// (checkAddresses).
				if x.sharesWritten(p.info, value, o) {
					x.sharing[s] = true
					x.m.unsupported(f.rel, n.Pos(), "package variable whose initial value shares a slice or map with a package variable the code changes")
				}
				c.ErrorText = errorsNewText(p.info, value)
			}
			// Go computes every package variable before main, in
			// Info.InitOrder (issue #64, after #55 and #60 each found a
			// case the old default missed). Only one whose initial value
			// is the same whenever it is computed may be computed later
			// (`plain`): where it is read when no code changes it, or once
			// at its first use as a state when some code does.
			c.Plain = len(s.Values) == 0 || value != nil && plainInit(p.info, value)
			for i, init := range p.info.InitOrder {
				if len(init.Lhs) == 1 && init.Lhs[0] == o {
					order := i
					c.InitOrder = &order
				}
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

// plainInit: the initial value e is the same whenever it is computed, so
// a variable no code changes may compute it where it is read (issue #64):
// a constant expression, or a value of a type that holds nothing shared
// (no pointer, slice, map, channel or interface: standard code given one
// may change what it refers to, which the analysis does not see) built
// only from parts that read no package variable, call nothing and cannot
// panic (plainExpr).
func plainInit(info *types.Info, e ast.Expr) bool {
	if tv, ok := info.Types[e]; ok && tv.Value != nil {
		return true
	}
	if tv, ok := info.Types[e]; !ok || !unshared(tv.Type, 0) {
		return false
	}
	return plainExpr(info, e, 0)
}

// plainExpr: e is one of the parts plainInit allows, all the way down:
// constants, literals, function literals (their bodies run when called),
// functions, composite literals, field selections without a pointer on
// the way, unary and binary operators that cannot panic, conversions to a
// non-interface type that cannot fail, and the builtins len, cap, min,
// max, real, imag and complex. Anything else (a package variable, a call,
// an index, a slice, a dereference, a type assertion, a division or shift
// by a value that is not constant, a comparison of interfaces) is not:
// Go would run it before main, where a panic stops the program before it
// prints anything (review of PR #66).
func plainExpr(info *types.Info, e ast.Expr, depth int) bool {
	if depth > 64 {
		return false
	}
	tv, ok := info.Types[e]
	if ok && tv.Value != nil {
		return true // the compiler computed it
	}
	switch e := e.(type) {
	case *ast.BasicLit, *ast.FuncLit:
		return true
	case *ast.Ident:
		switch info.Uses[e].(type) {
		case *types.Const, *types.Nil, *types.Func:
			return true
		}
		return false
	case *ast.ParenExpr:
		return plainExpr(info, e.X, depth+1)
	case *ast.CompositeLit:
		_, isStruct := typeOf(info, e).Underlying().(*types.Struct)
		for _, elt := range e.Elts {
			if kv, ok := elt.(*ast.KeyValueExpr); ok {
				if !isStruct && !plainExpr(info, kv.Key, depth+1) {
					return false
				}
				elt = kv.Value
			}
			if !plainExpr(info, elt, depth+1) {
				return false
			}
		}
		return true
	case *ast.SelectorExpr:
		sel := info.Selections[e]
		if sel == nil {
			// `pkg.Name`: a constant or a function of another package.
			switch info.Uses[e.Sel].(type) {
			case *types.Const, *types.Func:
				return true
			}
			return false
		}
		if sel.Kind() == types.MethodExpr {
			return true // `T.Method`: a function
		}
		return !sel.Indirect() && plainExpr(info, e.X, depth+1)
	case *ast.UnaryExpr:
		switch e.Op {
		case token.ADD, token.SUB, token.NOT, token.XOR:
			return plainExpr(info, e.X, depth+1)
		}
		return false
	case *ast.BinaryExpr:
		switch e.Op {
		case token.QUO, token.REM:
			// An integer divided by a zero that is not constant panics.
			if b, ok := typeOf(info, e).Underlying().(*types.Basic); !ok || b.Info()&types.IsInteger != 0 {
				if y := info.Types[e.Y]; y.Value == nil {
					return false
				}
			}
		case token.SHL, token.SHR:
			// A negative shift count that is not constant panics.
			if y := info.Types[e.Y]; y.Value == nil {
				if b, ok := typeOf(info, e.Y).Underlying().(*types.Basic); !ok || b.Info()&types.IsUnsigned == 0 {
					return false
				}
			}
		case token.EQL, token.NEQ:
			// Interfaces holding values Go cannot compare panic.
			if holdsInterface(info.TypeOf(e.X), 0) || holdsInterface(info.TypeOf(e.Y), 0) {
				return false
			}
		}
		return plainExpr(info, e.X, depth+1) && plainExpr(info, e.Y, depth+1)
	case *ast.CallExpr:
		if fun, ok := info.Types[e.Fun]; ok && fun.IsType() {
			// A conversion to an interface, or of a slice to an array or
			// an array pointer (which panics when the slice is short).
			switch fun.Type.Underlying().(type) {
			case *types.Interface, *types.Array, *types.Pointer:
				return false
			}
			return len(e.Args) == 1 && plainExpr(info, e.Args[0], depth+1)
		}
		id, ok := unparen(e.Fun).(*ast.Ident)
		if !ok {
			return false
		}
		b, ok := info.Uses[id].(*types.Builtin)
		if !ok {
			return false
		}
		switch b.Name() {
		case "len", "cap", "min", "max", "real", "imag", "complex":
			for _, arg := range e.Args {
				if !plainExpr(info, arg, depth+1) {
					return false
				}
			}
			return true
		}
		return false
	}
	return false
}

// sharesWritten: the initial value e of package variable v holds a slice,
// map or channel and reads a package variable whose value holds one too
// (`var b = a`, `var view = items[1:]`, `Config{Paths: paths}`, `f(a)`),
// so the two may share it, and some code changes either of them: the
// change would show through the other in Go but not in the skeleton,
// which keeps them apart (review of PR #66). Unchanged, the two read the
// same either way.
func (x *extractor) sharesWritten(info *types.Info, e ast.Expr, v *types.Var) bool {
	if !holdsShared(info.TypeOf(e), 0) {
		return false
	}
	var read []*types.Var
	ast.Inspect(e, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			return false
		case *ast.Ident:
			if w, ok := info.Uses[n].(*types.Var); ok && w.Pkg() != nil && w.Parent() == w.Pkg().Scope() && holdsShared(w.Type(), 0) {
				read = append(read, w)
			}
		}
		return true
	})
	if len(read) == 0 {
		return false
	}
	if x.varWritten(v) {
		return true
	}
	for _, w := range read {
		if x.varWritten(w) {
			return true
		}
	}
	return false
}

// holdsInterface: comparing values of type t may compare interfaces (an
// interface, or an array or struct holding one), which panics when they
// hold values Go cannot compare.
func holdsInterface(t types.Type, depth int) bool {
	if t == nil || depth > 16 {
		return true
	}
	switch u := t.Underlying().(type) {
	case *types.Interface:
		return true
	case *types.Array:
		return holdsInterface(u.Elem(), depth+1)
	case *types.Struct:
		for i := 0; i < u.NumFields(); i++ {
			if holdsInterface(u.Field(i).Type(), depth+1) {
				return true
			}
		}
	}
	return false
}

// holdsShared: a value of type t holds a slice, map or channel, which a
// copy of it shares. A pointer or an interface holds one too, but the
// skeleton keeps those as shared handles (go::Ptr, go::Error), which a
// copy shares as Go's does.
func holdsShared(t types.Type, depth int) bool {
	if t == nil || depth > 16 {
		return false
	}
	switch u := t.Underlying().(type) {
	case *types.Slice, *types.Map, *types.Chan:
		return true
	case *types.Array:
		return holdsShared(u.Elem(), depth+1)
	case *types.Struct:
		for i := 0; i < u.NumFields(); i++ {
			if holdsShared(u.Field(i).Type(), depth+1) {
				return true
			}
		}
	}
	return false
}

// errorsNewText: the message when the initial value e is one call
// `errors.New` of a constant string and nothing else, the only value the
// rules write as the package's sentinel; nil otherwise (a wrapped call, an
// argument of `fmt.Errorf`, a comment), which is computed before main like
// any other (review of PR #66).
func errorsNewText(info *types.Info, e ast.Expr) *string {
	call, ok := unparen(e).(*ast.CallExpr)
	if !ok || len(call.Args) != 1 || call.Ellipsis.IsValid() {
		return nil
	}
	sel, ok := unparen(call.Fun).(*ast.SelectorExpr)
	if !ok || sel.Sel.Name != "New" {
		return nil
	}
	pkg, ok := unparen(sel.X).(*ast.Ident)
	if !ok {
		return nil
	}
	name, ok := info.Uses[pkg].(*types.PkgName)
	if !ok || name.Imported().Path() != "errors" {
		return nil
	}
	arg := info.Types[call.Args[0]]
	if arg.Value == nil || arg.Value.Kind() != constant.String {
		return nil
	}
	text := constant.StringVal(arg.Value)
	return &text
}

// unshared: a value of type t holds nothing another value may share: a
// basic type, a function, or an array or struct of such.
func unshared(t types.Type, depth int) bool {
	if depth > 16 {
		return false
	}
	switch u := t.Underlying().(type) {
	case *types.Basic:
		return u.Kind() != types.UnsafePointer
	case *types.Signature:
		return true
	case *types.Array:
		return unshared(u.Elem(), depth+1)
	case *types.Struct:
		for i := 0; i < u.NumFields(); i++ {
			if !unshared(u.Field(i).Type(), depth+1) {
				return false
			}
		}
		return true
	}
	return false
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
