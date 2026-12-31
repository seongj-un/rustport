package main

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"slices"
	"strings"
	"unicode/utf8"
)

// useFlags is what a function does with a variable (a parameter, a local,
// a package variable), as go/types resolves its uses.
type useFlags struct {
	// mutated: an element, field or the pointed-to value is written
	// (`p[i] = v`, `p.f = v`, `*p = v`, `delete(p, k)`, a pointer method,
	// a function that changes its parameter).
	mutated bool
	// rebound: the variable itself is assigned another value (`p = q`,
	// `p++`); resliced: assigned a slice of itself (`p = p[1:]`), which a
	// borrowed slice can do too.
	rebound, resliced bool
	// appended: `append(p, ...)`.
	appended bool
	// returned, stored: the value leaves the function as a result, or is
	// put in a field, element, composite literal or another variable that
	// does.
	returned, stored bool
	// addressed: `&p`, `&p[i]`, or an array sliced (`p[:]`).
	addressed bool
	// passed: a slice or map given where the analysis cannot see what is
	// done with it (a function value, an interface method, a conversion
	// to another slice or map type) or to a standard function that keeps
	// it (keepsArgs), which may write into it later; only a package
	// variable counts it as changed (varWritten), so parameter types stay
	// as they are (review of PR #66). A standard function that writes
	// into it now is in mutatingStd.
	passed bool
	// nilCheck: compared with nil.
	nilCheck bool
	// kept: a slice or map put in a value that package variables may hold
	// (keptAs); keptWritten: in one that a method of such a value may
	// write into.
	kept, keptWritten bool
	// behind: a slice or map it has, which a copy of it shares, is written
	// into, also through a variable that has a part of it (`m :=
	// groups[k]; m[a]++`). Only what is said of kept values reads it.
	behind bool
}

// owned: the function needs its own value (a Vec or map by value): it
// grows it, gives it back, keeps it, or binds the name to another value.
func (f useFlags) owned() bool {
	return f.appended || f.returned || f.stored || f.rebound
}

func (f *useFlags) merge(o useFlags) {
	f.mutated = f.mutated || o.mutated
	f.rebound = f.rebound || o.rebound
	f.resliced = f.resliced || o.resliced
	f.appended = f.appended || o.appended
	f.returned = f.returned || o.returned
	f.stored = f.stored || o.stored
	f.addressed = f.addressed || o.addressed
	f.passed = f.passed || o.passed
	f.nilCheck = f.nilCheck || o.nilCheck
	f.kept = f.kept || o.kept
	f.keptWritten = f.keptWritten || o.keptWritten
	f.behind = f.behind || o.behind
}

// mergeKept takes over what is done with a slice or map that is in a part
// of a value, or in another variable, for what is said of kept values only.
func (f *useFlags) mergeKept(o useFlags) {
	f.kept = f.kept || o.kept
	f.keptWritten = f.keptWritten || o.keptWritten
	f.behind = f.behind || o.behind || o.addressed || o.passed
}

// mutatingStd are the standard functions that change their first
// argument, by stdKey: the ones the runtime takes as `&mut [T]` (sorting,
// reversing, `utf8.EncodeRune`, a file's `Read`). Any other supported
// standard function only reads a slice or map it is given (review of PR
// #66: counting every one as a write stopped `strings.Join(tags, ",")`).
var mutatingStd = map[string]bool{
	"sort.Strings": true, "sort.Ints": true, "sort.Float64s": true, "sort.Slice": true,
	"sort.SliceStable": true, "sort.Sort": true, "sort.Stable": true, "slices.Sort": true,
	"slices.SortFunc": true, "slices.SortStableFunc": true, "slices.Reverse": true,
	"unicode/utf8.EncodeRune": true, "os.File.Read": true,
}

type funcDecl struct {
	p *pkg
	d *ast.FuncDecl
}

func (x *extractor) allFuncs() []funcDecl {
	var out []funcDecl
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				if fd, ok := d.(*ast.FuncDecl); ok && fd.Body != nil {
					out = append(out, funcDecl{p, fd})
				}
			}
		}
	}
	return out
}

// analyzeParams settles what every function does with its parameters. A
// call passes a parameter on to the callee's flags, so it repeats until
// nothing changes. An interface's method changes a parameter when some
// type's does (linkInterfaces).
func (x *extractor) analyzeParams() {
	x.linkInterfaces()
	funcs := x.allFuncs()
	for round := 0; round < 20; round++ {
		changed := false
		for _, fd := range funcs {
			obj, _ := fd.p.info.Defs[fd.d.Name].(*types.Func)
			if obj == nil {
				continue
			}
			sig := obj.Type().(*types.Signature)
			for i := 0; i < sig.Params().Len(); i++ {
				v := sig.Params().At(i)
				flags := x.usesOf(v, fd.d.Body, fd.p.info, 0)
				flags.mutated = flags.mutated || x.lentMut[v]
				if flags != x.paramFlags[v] {
					x.paramFlags[v] = flags
					changed = true
				}
			}
		}
		if x.readImplementers() {
			changed = true
		}
		if x.readLiterals() {
			changed = true
		}
		if !changed {
			return
		}
	}
}

// ifaceLink ties a parameter of a project interface's method to the same
// one of the methods that may run.
type ifaceLink struct {
	param *types.Var
	runs  []*types.Var
}

// linkInterfaces finds the slice, map and pointer parameters of the
// methods the project's interfaces declare, once.
func (x *extractor) linkInterfaces() {
	if x.ifaceLinks != nil {
		return
	}
	x.ifaceLinks = []ifaceLink{}
	for _, p := range x.m.order {
		scope := p.types.Scope()
		for _, name := range scope.Names() {
			obj, ok := scope.Lookup(name).(*types.TypeName)
			if !ok || obj.IsAlias() {
				continue
			}
			iface, ok := obj.Type().Underlying().(*types.Interface)
			if !ok {
				continue
			}
			for i := 0; i < iface.NumExplicitMethods(); i++ {
				m := iface.ExplicitMethod(i)
				params := m.Type().(*types.Signature).Params()
				var links []ifaceLink
				var at []int
				for k := 0; k < params.Len(); k++ {
					if isRefType(params.At(k).Type()) {
						links = append(links, ifaceLink{param: params.At(k)})
						at = append(at, k)
					}
				}
				if len(links) == 0 {
					continue
				}
				for _, fn := range x.implementers(obj, m) {
					for n, k := range at {
						links[n].runs = append(links[n].runs, fn.Type().(*types.Signature).Params().At(k))
					}
				}
				x.ifaceLinks = append(x.ifaceLinks, links...)
			}
		}
	}
}

// readImplementers takes over what the implementing methods do with each
// parameter. When one of them changes it, the interface's method and every
// one of theirs, which have its signature, take it as `&mut`, and so does
// a caller of any. Whether one keeps it stays with that one.
func (x *extractor) readImplementers() (changed bool) {
	for _, link := range x.ifaceLinks {
		var all useFlags
		for _, v := range link.runs {
			all.merge(x.paramFlags[v])
		}
		x.ifaceFlags[link.param] = all
		if !all.mutated && !all.addressed {
			continue
		}
		for _, v := range append(link.runs[:len(link.runs):len(link.runs)], link.param) {
			if flags := x.paramFlags[v]; !flags.mutated {
				flags.mutated = true
				x.paramFlags[v] = flags
				x.lentMut[v] = true
				changed = true
			}
		}
	}
	return changed
}

// maxAliasDepth: an alias of an alias is followed this far.
const maxAliasDepth = 4

// aliasAt is an alias met at a depth in root.
type aliasAt struct {
	root  ast.Node
	v     *types.Var
	depth int
}

// codeIndex is a file to look variables up in: its nodes in order, the
// index of the node around each (-1 for the file), and where each variable
// is used. It has no list of the nodes around every use: `x + x + ..` has
// as many levels as uses.
type codeIndex struct {
	rel    string
	info   *types.Info
	nodes  []ast.Node
	around []int
	uses   map[*types.Var][]int
}

// bodyAt is where the body of a function or a literal is in a file: the
// nodes from at up to end. The whole file is one too, for the variables of
// the literals in initial values, which are in no function.
type bodyAt struct {
	in      *codeIndex
	at, end int
}

// indexCode reads every file once: the bodies, where the package variables
// are used, their initial values, and where the functions are named.
func (x *extractor) indexCode() {
	x.bodies = map[ast.Node]bodyAt{}
	x.usedIn = map[*types.Var][]*codeIndex{}
	x.initials = map[*types.Var]initial{}
	x.funcUses = map[*types.Func]*funcUse{}
	for _, p := range x.m.order {
		for _, f := range p.files {
			c := &codeIndex{rel: f.rel, info: p.info, uses: map[*types.Var][]int{}}
			var stack []ast.Node
			at := -1
			ast.Inspect(f.ast, func(n ast.Node) bool {
				if n == nil {
					if body, ok := x.bodies[c.nodes[at]]; ok {
						body.end = len(c.nodes)
						x.bodies[c.nodes[at]] = body
					}
					at, stack = c.around[at], stack[:len(stack)-1]
					return true
				}
				c.nodes, c.around = append(c.nodes, n), append(c.around, at)
				at, stack = len(c.nodes)-1, append(stack, n)
				switch n := n.(type) {
				case *ast.File:
					x.bodies[n] = bodyAt{in: c, at: at}
				case *ast.FuncDecl:
					if n.Body != nil {
						x.bodies[n.Body] = bodyAt{in: c}
					}
				case *ast.FuncLit:
					x.bodies[n.Body] = bodyAt{in: c}
				case *ast.BlockStmt:
					if body, ok := x.bodies[n]; ok {
						body.at = at
						x.bodies[n] = body
					}
				case *ast.ValueSpec:
					if len(stack) != 3 || len(n.Values) == 0 {
						break
					}
					for i, name := range n.Names {
						if v, ok := p.info.Defs[name].(*types.Var); ok {
							x.initials[v] = initial{n.Values[min(i, len(n.Values)-1)], p.info}
						}
					}
				case *ast.Ident:
					switch obj := p.info.Uses[n].(type) {
					case *types.Func:
						fn := obj.Origin()
						if u := x.funcUses[fn]; u != nil {
							u.times++
						} else if _, own := x.declOf[fn]; own {
							in, called := calledOnce(stack)
							x.funcUses[fn] = &funcUse{in, p.info, called, 1}
						}
					case *types.Var:
						if obj.IsField() {
							break
						}
						if isPkgVar(obj) && len(c.uses[obj]) == 0 {
							x.usedIn[obj] = append(x.usedIn[obj], c)
						}
						c.uses[obj] = append(c.uses[obj], at)
					}
				}
				return true
			})
		}
	}
}

// each calls read with every use of v between the nodes from and end, in
// order: the nodes from the first down to it. The ones two uses have in
// common are kept from one to the next.
func (c *codeIndex) each(v *types.Var, from, end int, read func(id *ast.Ident, stack []ast.Node)) {
	var stack []ast.Node
	var at, below []int // the indexes of the nodes in stack, and of those to add
	uses := c.uses[v]
	first, _ := slices.BinarySearch(uses, from)
	for _, use := range uses[first:] {
		if use >= end {
			break
		}
		below = below[:0]
		for i := use; ; i = c.around[i] {
			for len(at) > 0 && at[len(at)-1] > i { // not around i
				at, stack = at[:len(at)-1], stack[:len(stack)-1]
			}
			if i < from || len(at) > 0 && at[len(at)-1] == i {
				break
			}
			below = append(below, i)
		}
		for _, i := range slices.Backward(below) {
			at, stack = append(at, i), append(stack, c.nodes[i])
		}
		read(c.nodes[use].(*ast.Ident), stack)
	}
}

// usesOf reads the uses of v in root, the body of a function or a literal,
// or a file.
// An alias is read once for each depth, for a function may have many
// (`p = p.next`).
func (x *extractor) usesOf(v *types.Var, root ast.Node, info *types.Info, depth int) useFlags {
	at := aliasAt{root, v, depth}
	if depth == 0 {
		x.aliasFlags = nil // what the functions do may be known better now
	} else if read, ok := x.aliasFlags[at]; ok {
		return read
	}
	if x.bodies == nil {
		x.indexCode()
	}
	var f useFlags
	body := x.bodies[root]
	body.in.each(v, body.at, body.end, func(id *ast.Ident, stack []ast.Node) {
		x.classify(id, stack, info, root, depth, &f)
	})
	if depth > 0 {
		if x.aliasFlags == nil {
			x.aliasFlags = map[aliasAt]useFlags{}
		}
		x.aliasFlags[at] = f
	}
	return f
}

// typeOf is the type of e, an invalid one when the type checker gave it
// none: a value of a package from outside the module, which is not read.
func typeOf(info *types.Info, e ast.Expr) types.Type {
	if t := info.TypeOf(e); t != nil {
		return t
	}
	return types.Typ[types.Invalid]
}

func unparen(e ast.Expr) ast.Expr {
	for {
		p, ok := e.(*ast.ParenExpr)
		if !ok {
			return e
		}
		e = p.X
	}
}

// classify reads one use of a variable from its surroundings.
func (x *extractor) classify(id *ast.Ident, stack []ast.Node, info *types.Info, root ast.Node, depth int, f *useFlags) {
	if len(stack) > 1 { // from a file down
		if fd, ok := stack[1].(*ast.FuncDecl); ok {
			root = fd.Body // where a local variable is used
		}
	}
	x.classifyAt(id, len(stack)-1, stack, info, root, depth, f)
	x.followKept(stack, info, root, depth, f)
}

// classifyAt reads what is done with cur, the variable id or what a type
// assertion takes out of it, at stack[at].
func (x *extractor) classifyAt(cur ast.Expr, at int, stack []ast.Node, info *types.Info, root ast.Node, depth int, f *useFlags) {
	id, _ := stack[len(stack)-1].(*ast.Ident)
	inside := false
	// behind: cur is in what a copy of the variable shares.
	behind := false
	i := at - 1
climb:
	for ; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
		case *ast.IndexExpr:
			if p.X != cur {
				break climb
			}
			inside = true
			if t := info.TypeOf(cur); t != nil {
				_, arr := t.Underlying().(*types.Array)
				behind = behind || !arr
			}
			cur = p
		case *ast.SliceExpr:
			if p.X != cur {
				break climb
			}
			// Slicing an array takes its address: the slice writes into
			// it wherever it goes (returned, stored, given to a standard
			// function; review of PR #66).
			if t := info.TypeOf(cur); t != nil {
				if _, arr := t.Underlying().(*types.Array); arr {
					f.addressed = true
					if inside {
						f.mutated = true
					}
				}
			}
			cur = p
		case *ast.StarExpr:
			if p.X != cur {
				break climb
			}
			inside, behind = true, true
			cur = p
		case *ast.SelectorExpr:
			// `conf.Base`: the package-qualified name is the variable
			// itself, so another package's `conf.Base = 1` changes it
			// (issue #64).
			if p.Sel == cur {
				if pid, ok := p.X.(*ast.Ident); ok {
					if _, pkg := info.Uses[pid].(*types.PkgName); pkg {
						cur = p
						continue
					}
				}
				break climb
			}
			if p.X != cur {
				break climb
			}
			sel := info.Selections[p]
			if sel == nil {
				break climb
			}
			if sel.Kind() == types.FieldVal {
				inside = true
				behind = behind || sel.Indirect()
				cur = p
				continue
			}
			// A method call or method value: a pointer receiver may
			// change it (where only what the method does counts: when it
			// does), and so may a value receiver whose copy shares a map
			// or slice the method writes (`func (r registry) add(..) {
			// r[k] = v }`, issue #104). A struct whose field holds the
			// map counts as changed only as a package variable.
			if fn, ok := sel.Obj().(*types.Func); ok {
				f.behind = f.behind || x.facts.writes[fn.Origin()]
				if recv := fn.Type().(*types.Signature).Recv(); recv != nil {
					if _, ptr := recv.Type().(*types.Pointer); ptr {
						if !x.byEffect(fn.Origin()) || x.facts.writes[fn.Origin()] {
							f.mutated = true
						}
					} else if x.writesValue(fn.Origin()) {
						if isRefType(recv.Type()) {
							f.mutated = true
						} else {
							f.passed = true
						}
					}
				}
			}
			return
		default:
			break climb
		}
	}
	if i < 0 {
		return
	}
	switch p := stack[i].(type) {
	case *ast.TypeAssertExpr: // `v.(map[string]int)`, as a kept value only
		if len(x.keepers) > 0 && p.Type != nil {
			var taken useFlags
			x.classifyAt(p, i, stack, info, root, depth, &taken)
			f.mergeKept(taken)
		}
	case *ast.AssignStmt:
		for j, lhs := range p.Lhs {
			if lhs != cur {
				continue
			}
			if inside {
				f.mutated = true
				f.behind = f.behind || behind
				continue
			}
			if len(p.Rhs) == len(p.Lhs) {
				if s, ok := unparen(p.Rhs[j]).(*ast.SliceExpr); ok && isUseOf(s.X, id, info) {
					f.resliced = true
					continue
				}
			}
			f.rebound = true
		}
		for j, rhs := range p.Rhs {
			// `m, ok := groups[k]` has one of these too; `m = groups, k`
			// is in a program whose type errors were passed over.
			if rhs != cur || j >= len(p.Lhs) {
				continue
			}
			x.keptInPlace(p.Lhs[j], cur, info, f)
			if !inside {
				x.aliasedInto(p.Lhs[j], info, root, depth, f)
			}
		}
	case *ast.ValueSpec:
		for j, v := range p.Values {
			if v == cur && j < len(p.Names) && !inside {
				x.aliasedInto(p.Names[j], info, root, depth, f)
			}
		}
	case *ast.IncDecStmt:
		if inside {
			f.mutated = true
			f.behind = f.behind || behind
		} else {
			f.rebound = true
		}
	case *ast.RangeStmt:
		// `for k, v = range xs` assigns k and v (review of PR #66).
		if p.Tok == token.ASSIGN && (p.Key == cur || p.Value == cur) {
			if inside {
				f.mutated = true
				f.behind = f.behind || behind
			} else {
				f.rebound = true
			}
		}
	case *ast.UnaryExpr:
		if p.Op == token.AND {
			f.addressed = true
			if inside {
				f.mutated = true
			}
		}
	case *ast.CallExpr:
		if p.Fun == cur {
			return
		}
		for k, arg := range p.Args {
			if arg != cur {
				continue
			}
			x.argUse(p, k, inside, info, f)
		}
	case *ast.ReturnStmt:
		if !inside || isRefType(info.TypeOf(cur)) {
			f.returned = true
		}
	case *ast.CompositeLit:
		if !inside || isRefType(info.TypeOf(cur)) {
			f.stored = true
		}
		x.keptInLiteral(stack, i, cur, info, f)
		x.keptInCall(stack, i, cur, info, f)
	case *ast.KeyValueExpr:
		if p.Value == cur && (!inside || isRefType(info.TypeOf(cur))) {
			f.stored = true
		}
		if p.Value == cur {
			x.keptInLiteral(stack, i, cur, info, f)
			x.keptInCall(stack, i, cur, info, f)
		}
	case *ast.BinaryExpr:
		if (p.Op == token.EQL || p.Op == token.NEQ) && !inside {
			other := p.X
			if other == cur {
				other = p.Y
			}
			if isNil(other, info) {
				f.nilCheck = true
			}
		}
	}
}

// aliasedInto follows a variable copied into lhs: a local takes over its
// uses; anything else (a field, an element, a package variable) keeps it.
func (x *extractor) aliasedInto(lhs ast.Expr, info *types.Info, root ast.Node, depth int, f *useFlags) {
	id, ok := unparen(lhs).(*ast.Ident)
	if !ok {
		f.stored = true
		return
	}
	if id.Name == "_" {
		return
	}
	obj := info.Defs[id]
	if obj == nil {
		obj = info.Uses[id]
	}
	v, ok := obj.(*types.Var)
	if !ok {
		return
	}
	if v.Parent() == v.Pkg().Scope() {
		f.stored = true
		return
	}
	if depth >= maxAliasDepth {
		f.stored = true
		return
	}
	alias := x.usesOf(v, root, info, depth+1)
	alias.rebound, alias.resliced = false, false
	f.merge(alias)
}

// argUse reads a variable passed as argument k of a call.
func (x *extractor) argUse(call *ast.CallExpr, k int, inside bool, info *types.Info, f *useFlags) {
	fun := unparen(call.Fun)
	if id, ok := fun.(*ast.Ident); ok {
		if b, ok := info.Uses[id].(*types.Builtin); ok {
			switch b.Name() {
			case "append":
				if k == 0 && !inside {
					f.appended = true
				} else if k > 0 && !call.Ellipsis.IsValid() {
					f.stored = true
					// `append(all, tags)`, as in a composite literal.
					x.keptBy(elemType(info.TypeOf(call.Args[0])), info.TypeOf(call.Args[k]), f)
				}
			case "delete", "clear", "copy":
				if k == 0 {
					f.mutated, f.behind = true, true
				}
			}
			return
		}
	}
	// A slice or map given where the analysis cannot see what is done
	// with it may be written into.
	shared := false
	if t := info.TypeOf(call.Args[k]); t != nil {
		switch t.Underlying().(type) {
		case *types.Slice, *types.Map:
			shared = true
		}
	}
	if tv, ok := info.Types[call.Fun]; ok && tv.IsType() {
		// A conversion to a string copies; to another slice or map type
		// it shares.
		if b, ok := tv.Type.Underlying().(*types.Basic); !ok || b.Info()&types.IsString == 0 {
			f.passed = f.passed || shared
			if t := info.TypeOf(call.Args[k]); len(x.keepers) > 0 && holdsShared(t, 0) {
				x.keptAs(tv.Type, f) // `tagSet(items)`
				x.keptBy(tv.Type, t, f)
			}
		}
		return
	}
	callee := calleeOf(call, info)
	if callee == nil {
		f.passed = f.passed || shared
		x.keptByValue(call, k, info, f)
		return
	}
	// An interface method: the analysis does not know which body runs.
	if recv := callee.Type().(*types.Signature).Recv(); recv != nil && types.IsInterface(recv.Type()) {
		f.passed = f.passed || shared
	}
	if x.stdPkg(callee.Pkg()) {
		key := stdKey(callee)
		if k == 0 && mutatingStd[key] || scanWrites(key, k) {
			f.mutated, f.behind = true, true
		}
		if keepsArgs[key] {
			f.passed = f.passed || shared
		}
		return
	}
	sig, ok := callee.Type().(*types.Signature)
	if !ok || sig.Params().Len() == 0 {
		return
	}
	pv := paramOf(sig, k)
	if origin := callee.Origin(); origin != callee {
		pv = paramOf(origin.Type().(*types.Signature), k)
	}
	pf := x.paramFlags[pv]
	if pf.mutated || pf.addressed {
		f.mutated = true
	}
	f.passed = f.passed || pf.passed
	if pf.owned() && !inside {
		f.stored = true
	}
	t := info.TypeOf(call.Args[k])
	if len(x.keepers) == 0 || t == nil {
		return
	}
	if _, basic := t.Underlying().(*types.Basic); !basic {
		x.keptBy(pv.Type(), t, f)
		if all, ok := x.ifaceFlags[pv]; ok {
			pf = all
		}
		f.mergeKept(pf)
	}
}

// paramOf is the parameter that argument k of a call goes to.
func paramOf(sig *types.Signature, k int) *types.Var {
	return sig.Params().At(min(k, sig.Params().Len()-1))
}

// stdPkg: a standard library package (a module path may have no dot
// either, so the module's own packages are told apart first).
func (x *extractor) stdPkg(p *types.Package) bool {
	return p != nil && x.m.pkgs[p.Path()] == nil && isStd(p.Path())
}

// calleeOf is the function a call names, when it names one.
func calleeOf(call *ast.CallExpr, info *types.Info) *types.Func {
	fun := unparen(call.Fun)
	switch e := fun.(type) {
	case *ast.IndexExpr:
		fun = e.X
	case *ast.IndexListExpr:
		fun = e.X
	}
	switch e := fun.(type) {
	case *ast.Ident:
		fn, _ := info.Uses[e].(*types.Func)
		return fn
	case *ast.SelectorExpr:
		if sel := info.Selections[e]; sel != nil {
			fn, _ := sel.Obj().(*types.Func)
			return fn
		}
		fn, _ := info.Uses[e.Sel].(*types.Func)
		return fn
	}
	return nil
}

func isUseOf(e ast.Expr, id *ast.Ident, info *types.Info) bool {
	other, ok := unparen(e).(*ast.Ident)
	return ok && info.Uses[other] != nil && info.Uses[other] == info.Uses[id]
}

func isNil(e ast.Expr, info *types.Info) bool {
	id, ok := unparen(e).(*ast.Ident)
	if !ok {
		return false
	}
	_, isNil := info.Uses[id].(*types.Nil)
	return isNil
}

// isRefType: a value that shares what it points at (slice, map, pointer).
func isRefType(t types.Type) bool {
	if t == nil {
		return false
	}
	switch t.Underlying().(type) {
	case *types.Slice, *types.Map, *types.Pointer:
		return true
	}
	return false
}

// varRebound: the code assigns package variable v another value or takes
// its address; a write through it (`*v = x`) is not one.
func (x *extractor) varRebound(v *types.Var) bool {
	for _, flags := range x.pkgVarFlags(v) {
		if flags.rebound || flags.addressed {
			return true
		}
	}
	return false
}

// varWritten reports a package variable that some code changes, once per
// variable (after analyzeParams, whose flags it reads).
func (x *extractor) varWritten(v *types.Var) bool {
	if got, ok := x.written[v]; ok {
		return got
	}
	got := false
	for _, flags := range x.pkgVarFlags(v) {
		if flags.mutated || flags.rebound || flags.resliced || flags.appended || flags.addressed || flags.passed {
			got = true
			break
		}
	}
	x.written[v] = got
	return got
}

// initial is the initial value of a package variable.
type initial struct {
	value ast.Expr
	info  *types.Info
}

// eachPkgUse calls read with every use of package variable v in the
// program, in file order: the nodes from its file down to it.
func (x *extractor) eachPkgUse(v *types.Var, read func(c *codeIndex, id *ast.Ident, stack []ast.Node)) {
	if x.bodies == nil {
		x.indexCode()
	}
	for _, c := range x.usedIn[v] {
		c.each(v, 0, len(c.nodes), func(id *ast.Ident, stack []ast.Node) { read(c, id, stack) })
	}
}

// pkgVarFlags reads the uses of package variable v file by file. Walking
// every file once per variable took 36 s for 2000 variables beside 4000
// functions.
func (x *extractor) pkgVarFlags(v *types.Var) []useFlags {
	var out []useFlags
	var cur *codeIndex
	x.eachPkgUse(v, func(c *codeIndex, id *ast.Ident, stack []ast.Node) {
		if c != cur {
			cur = c
			out = append(out, useFlags{})
		}
		x.classify(id, stack, c.info, stack[0], 0, &out[len(out)-1])
	})
	return out
}

// funcUse is where a function is named first and how many times it is: in
// is the function around that, nil outside of one, and called tells that it
// is a call that runs at most once each time in does.
type funcUse struct {
	in     *ast.FuncDecl
	info   *types.Info
	called bool
	times  int
}

// returnsNew: the function gives back `*T` made on the spot: every
// return's first result is `&T{...}`, `new(T)`, a local bound once to one
// of those, or nil next to an error. The locals are returned too.
func (x *extractor) returnsNew(p *pkg, d *ast.FuncDecl, sig *types.Signature) (map[*types.Var]bool, bool) {
	if d.Body == nil || sig.Results().Len() == 0 {
		return nil, false
	}
	if _, ok := sig.Results().At(0).Type().(*types.Pointer); !ok {
		return nil, false
	}
	withError := sig.Results().Len() == 2 && types.Identical(sig.Results().At(1).Type(), types.Universe.Lookup("error").Type())
	if sig.Results().Len() > 1 && !withError {
		return nil, false
	}
	locals := map[*types.Var]bool{}
	fresh := true
	returns := 0
	ast.Inspect(d.Body, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			return false
		case *ast.ReturnStmt:
			returns++
			if len(n.Results) == 0 {
				fresh = false
				return false
			}
			first := unparen(n.Results[0])
			if isNil(first, p.info) && withError {
				return false
			}
			if !x.newValue(first, p.info, d.Body, locals) {
				fresh = false
			}
			return false
		}
		return true
	})
	return locals, fresh && returns > 0
}

// newValue: e is `&T{...}`, `new(T)` or a local bound once to one of
// those, which is noted in locals; one that is read for the second time
// (`a, b = b, a`) is not.
func (x *extractor) newValue(e ast.Expr, info *types.Info, body ast.Node, locals map[*types.Var]bool) bool {
	switch e := unparen(e).(type) {
	case *ast.UnaryExpr:
		if e.Op == token.AND {
			_, ok := unparen(e.X).(*ast.CompositeLit)
			return ok
		}
	case *ast.CallExpr:
		if id, ok := unparen(e.Fun).(*ast.Ident); ok {
			b, ok := info.Uses[id].(*types.Builtin)
			return ok && b.Name() == "new"
		}
	case *ast.Ident:
		v, ok := info.Uses[e].(*types.Var)
		if !ok || v.Parent() == v.Pkg().Scope() {
			return false
		}
		if made, read := locals[v]; read {
			return made
		}
		locals[v] = false
		var def ast.Expr
		defs := 0
		ast.Inspect(body, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.AssignStmt:
				for j, l := range n.Lhs {
					if lid, ok := unparen(l).(*ast.Ident); ok && (info.Defs[lid] == v || info.Uses[lid] == v) {
						defs++
						if len(n.Rhs) == len(n.Lhs) {
							def = n.Rhs[j]
						}
					}
				}
			case *ast.ValueSpec:
				for j, name := range n.Names {
					if info.Defs[name] == v {
						defs++
						if j < len(n.Values) {
							def = n.Values[j]
						}
					}
				}
			}
			return true
		})
		if defs == 1 && def != nil && x.newValue(def, info, body, locals) {
			locals[v] = true
			return true
		}
	}
	return false
}

// fileModes records the file-making calls under root (stage 4 decision 7:
// the TypeScript rules of issues #41 to #47). Only calls go/types resolves
// to the os functions count; such a function used any other way is
// listed as unsupported by scan.
func (x *extractor) fileModes(p *pkg, f *file, root ast.Node, fn *ast.FuncDecl) []FileMode {
	var modes []FileMode
	// The nodes from root to the one visited: a call under a FuncLit is
	// in a function literal (issue #69).
	var stack []ast.Node
	ast.Inspect(root, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		call, ok := n.(*ast.CallExpr)
		if !ok {
			return true
		}
		callee := calleeOf(call, p.info)
		if callee == nil || callee.Pkg() == nil || callee.Pkg().Path() != "os" {
			return true
		}
		if sig, ok := callee.Type().(*types.Signature); !ok || sig.Recv() != nil {
			return true
		}
		name := "os." + callee.Name()
		at, ok := fileMakers[name]
		if !ok {
			return true
		}
		line := x.m.fset.Position(call.Pos()).Line
		mode := FileMode{Call: name, Line: line}
		for _, outer := range stack[:len(stack)-1] {
			if _, ok := outer.(*ast.FuncLit); ok {
				mode.InFunctionLiteral = true
			}
		}
		if at >= 0 && at < len(call.Args) && !call.Ellipsis.IsValid() {
			arg := call.Args[at]
			text := oneLine(x.snippet(f.rel, arg.Pos(), arg.End()).Source)
			mode.Options = &text
			src := x.modeSource(arg, p.info, fn, 0)
			mode.Mode = src
			if len(src.Names) == 0 && len(src.Literals) == 0 && len(src.Parts) == 0 {
				x.m.unsupported(f.rel, call.Pos(), fileModeUnknown+" ("+name+")")
			}
		} else if at >= 0 {
			unknown := &ModeSource{Names: []string{}, Literals: []uint64{}, Parts: []string{}, From: []string{"unknown"}}
			mode.Mode = unknown
			x.m.unsupported(f.rel, call.Pos(), fileModeUnknown+" ("+name+")")
		}
		x.recordBound(p, &mode, call, at, fn)
		modes = append(modes, mode)
		return true
	})
	return modes
}

func oneLine(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if r := []rune(s); len(r) > 120 {
		s = string(r[:120])
	}
	return s
}

func newSource(from string) *ModeSource {
	return &ModeSource{Names: []string{}, Literals: []uint64{}, Parts: []string{}, From: []string{from}}
}

// modeSource is where a permission argument comes from. A constant gives
// its value (and the constant's name); a parameter, local, field, package
// variable or project function its name; an expression its parts.
// Anything else is unknown.
func (x *extractor) modeSource(e ast.Expr, info *types.Info, fn *ast.FuncDecl, depth int) *ModeSource {
	e = unparen(e)
	if tv, ok := info.Types[e]; ok && tv.Value != nil {
		src := newSource("literal")
		if v, ok := constant.Uint64Val(constant.ToInt(tv.Value)); ok {
			src.Literals = append(src.Literals, v)
		}
		if name := constName(e, info); name != "" {
			src.Names = append(src.Names, name)
			src.From = []string{"constant"}
		}
		return src
	}
	if depth > 8 {
		return newSource("unknown")
	}
	switch e := e.(type) {
	case *ast.Ident:
		v, ok := info.Uses[e].(*types.Var)
		if !ok {
			return newSource("unknown")
		}
		if v.Parent() == v.Pkg().Scope() {
			src := newSource("global")
			src.Names = append(src.Names, e.Name)
			return src
		}
		if fn != nil && isParam(v, fn, info) {
			src := newSource("parameter")
			src.Names = append(src.Names, e.Name)
			return src
		}
		// A local: its name, and what every assignment gives it.
		if fn == nil {
			src := newSource("local")
			src.Names = append(src.Names, e.Name)
			return src
		}
		return x.localSource(v, e.Name, info, fn, depth).clone()
	case *ast.SelectorExpr:
		if sel := info.Selections[e]; sel != nil && sel.Kind() == types.FieldVal {
			src := newSource("member")
			src.Names = append(src.Names, e.Sel.Name)
			return src
		}
		if v, ok := info.Uses[e.Sel].(*types.Var); ok && v.Parent() == v.Pkg().Scope() {
			src := newSource("global")
			src.Names = append(src.Names, e.Sel.Name)
			return src
		}
	case *ast.CallExpr:
		if tv, ok := info.Types[e.Fun]; ok && tv.IsType() && len(e.Args) == 1 {
			return x.modeSource(e.Args[0], info, fn, depth+1)
		}
		callee := calleeOf(e, info)
		if callee != nil && callee.Pkg() != nil && !x.stdPkg(callee.Pkg()) {
			src := newSource("call")
			src.Names = append(src.Names, callee.Name())
			return src
		}
		// A standard call (strconv.ParseUint ...): the names it reads.
		src := newSource("call")
		for _, arg := range e.Args {
			inner := x.modeSource(arg, info, fn, depth+1)
			src.Parts = append(src.Parts, inner.Names...)
			src.Parts = append(src.Parts, inner.Parts...)
		}
		src.Parts = dedupe(src.Parts)
		if len(src.Parts) == 0 {
			return newSource("unknown")
		}
		return src
	case *ast.BinaryExpr:
		src := newSource("expression")
		for _, side := range []ast.Expr{e.X, e.Y} {
			inner := x.modeSource(side, info, fn, depth+1)
			if len(inner.Names) == 0 && len(inner.Literals) == 0 && len(inner.Parts) == 0 {
				return newSource("unknown")
			}
			src.Literals = append(src.Literals, inner.Literals...)
			src.Parts = append(src.Parts, inner.Names...)
			src.Parts = append(src.Parts, inner.Parts...)
		}
		src.Parts = dedupe(src.Parts)
		return src
	case *ast.UnaryExpr:
		inner := x.modeSource(e.X, info, fn, depth+1)
		src := newSource("expression")
		src.Literals = append([]uint64{}, inner.Literals...)
		src.Parts = dedupe(append(inner.Names, inner.Parts...))
		if len(src.Literals) == 0 && len(src.Parts) == 0 {
			return newSource("unknown")
		}
		return src
	}
	return newSource("unknown")
}

// sourceMemo is what modeSource reads of locals: each function's
// assignments by variable, from one walk of its body, and each local's
// source at each depth. Without it, `m = m | 1` repeated n times walked
// the body n times at every level (exponential in the depth).
type sourceMemo struct {
	assigns map[*ast.FuncDecl]map[*types.Var][]ast.Expr
	locals  map[sourceKey]*ModeSource
}

type sourceKey struct {
	v     *types.Var
	depth int
}

// localSource is local v's name and what every assignment in fn gives it,
// in source order; the literals, parts and origins once each.
func (x *extractor) localSource(v *types.Var, name string, info *types.Info, fn *ast.FuncDecl, depth int) *ModeSource {
	if x.sources.locals == nil {
		x.sources.locals = map[sourceKey]*ModeSource{}
		x.sources.assigns = map[*ast.FuncDecl]map[*types.Var][]ast.Expr{}
	}
	key := sourceKey{v, depth}
	if src, ok := x.sources.locals[key]; ok {
		return src
	}
	src := newSource("local")
	src.Names = append(src.Names, name)
	for _, rhs := range x.assignsIn(fn, info)[v] {
		inner := x.modeSource(rhs, info, fn, depth+1)
		src.Literals = append(src.Literals, inner.Literals...)
		src.Parts = append(src.Parts, inner.Parts...)
		src.Parts = append(src.Parts, inner.Names...)
		src.From = append(src.From, inner.From...)
	}
	src.Literals = dedupeUints(src.Literals)
	src.Parts = dedupe(src.Parts)
	src.From = dedupe(src.From)
	x.sources.locals[key] = src
	return src
}

// assignsIn is every value fn's body assigns to each variable (`=`, `:=`,
// `op=`, `var .. =`), from statements with as many values as names.
func (x *extractor) assignsIn(fn *ast.FuncDecl, info *types.Info) map[*types.Var][]ast.Expr {
	if found, ok := x.sources.assigns[fn]; ok {
		return found
	}
	found := map[*types.Var][]ast.Expr{}
	ast.Inspect(fn, func(n ast.Node) bool {
		var lhs, rhs []ast.Expr
		switch n := n.(type) {
		case *ast.AssignStmt:
			lhs, rhs = n.Lhs, n.Rhs
		case *ast.ValueSpec:
			for _, name := range n.Names {
				lhs = append(lhs, name)
			}
			rhs = n.Values
		default:
			return true
		}
		if len(lhs) != len(rhs) {
			return true
		}
		for j, l := range lhs {
			lid, ok := unparen(l).(*ast.Ident)
			if !ok {
				continue
			}
			obj := info.Defs[lid]
			if obj == nil {
				obj = info.Uses[lid]
			}
			if v, ok := obj.(*types.Var); ok {
				found[v] = append(found[v], rhs[j])
			}
		}
		return true
	})
	x.sources.assigns[fn] = found
	return found
}

// clone copies src's lists, so that a caller appending to them never
// writes into a memoized source.
func (src *ModeSource) clone() *ModeSource {
	return &ModeSource{
		Names:    append([]string{}, src.Names...),
		Literals: append([]uint64{}, src.Literals...),
		Parts:    append([]string{}, src.Parts...),
		From:     append([]string{}, src.From...),
	}
}

func dedupeUints(list []uint64) []uint64 {
	seen := map[uint64]bool{}
	out := []uint64{}
	for _, v := range list {
		if !seen[v] {
			seen[v] = true
			out = append(out, v)
		}
	}
	return out
}

func dedupe(list []string) []string {
	seen := map[string]bool{}
	out := []string{}
	for _, s := range list {
		if !seen[s] {
			seen[s] = true
			out = append(out, s)
		}
	}
	return out
}

// constName is the constant an expression names, through conversions
// (`os.FileMode(dirPerm)`): `dirPerm`.
func constName(e ast.Expr, info *types.Info) string {
	e = unparen(e)
	switch t := e.(type) {
	case *ast.Ident:
		if c, ok := info.Uses[t].(*types.Const); ok && c.Pkg() != nil {
			return t.Name
		}
	case *ast.SelectorExpr:
		if _, ok := info.Uses[t.Sel].(*types.Const); ok {
			return t.Sel.Name
		}
	case *ast.CallExpr:
		if tv, ok := info.Types[t.Fun]; ok && tv.IsType() && len(t.Args) == 1 {
			return constName(t.Args[0], info)
		}
	}
	return ""
}

func isParam(v *types.Var, fn *ast.FuncDecl, info *types.Info) bool {
	lists := []*ast.FieldList{fn.Type.Params}
	if fn.Recv != nil {
		lists = append(lists, fn.Recv)
	}
	for _, list := range lists {
		if list == nil {
			continue
		}
		for _, field := range list.List {
			for _, name := range field.Names {
				if info.Defs[name] == v {
					return true
				}
			}
		}
	}
	return false
}

// scan lists what one file uses outside stage 4: constructs, packages and
// standard names the runtime lacks, file operations it has no function
// for, local time; and records the file-making calls of each function.
func (x *extractor) scan(p *pkg, f *file) {
	m := x.m
	for _, group := range f.ast.Comments {
		for _, c := range group.List {
			if strings.HasPrefix(c.Text, "//go:") && !strings.HasPrefix(c.Text, "//go:build") {
				directive, _, _ := strings.Cut(c.Text[2:], " ")
				m.unsupported(f.rel, c.Pos(), directive+" directive")
			}
		}
	}
	for _, spec := range f.ast.Imports {
		ip := spec.Path.Value[1 : len(spec.Path.Value)-1]
		switch {
		case ip == "C":
			// Listed when the files are read (readFiles), before the
			// type check that cannot import "C".
		case spec.Name != nil && spec.Name.Name == ".":
			m.unsupported(f.rel, spec.Pos(), "dot import")
		case m.pkgs[ip] != nil:
		case !isStd(ip):
			m.unsupported(f.rel, spec.Pos(), "import from outside the module and the standard library ("+ip+")")
		case supportedStd[ip] == nil:
			m.unsupported(f.rel, spec.Pos(), "package outside the Go runtime ("+ip+")")
		}
	}
	for _, d := range f.ast.Decls {
		if fd, ok := d.(*ast.FuncDecl); ok && fd.Body != nil {
			if fn := x.funcs[fd]; fn != nil {
				fn.FileModes = x.fileModes(p, f, fd.Body, fd)
			}
		} else if ok {
			// Its body is assembly or another package's (go:linkname).
			m.unsupported(f.rel, fd.Pos(), "function without a body (assembly or linkname)")
		}
	}
	bytes := map[ast.Expr]bool{} // what is taken as bytes, not as text
	whole := token.NoPos         // the end of the last constant expression
	ast.Inspect(f.ast, func(n ast.Node) bool {
		if e, ok := n.(ast.Expr); ok {
			if v := p.info.Types[e].Value; v != nil && inExpr(e) >= whole {
				whole = e.End()
				if !bytes[e] && notText(e, v) {
					m.unsupported(f.rel, e.Pos(), textOutside)
				}
			}
		}
		switch n := n.(type) {
		case *ast.GoStmt:
			m.unsupported(f.rel, n.Pos(), "goroutine (go statement)")
		case *ast.SelectStmt:
			m.unsupported(f.rel, n.Pos(), "select")
		case *ast.SendStmt:
			m.unsupported(f.rel, n.Pos(), "channel send")
		case *ast.ChanType:
			m.unsupported(f.rel, n.Pos(), "channel type")
		case *ast.UnaryExpr:
			if n.Op == token.ARROW {
				m.unsupported(f.rel, n.Pos(), "channel receive")
			}
		case *ast.BranchStmt:
			if n.Tok == token.GOTO {
				m.unsupported(f.rel, n.Pos(), "goto")
			}
		case *ast.LabeledStmt:
			switch n.Stmt.(type) {
			case *ast.ForStmt, *ast.RangeStmt, *ast.SwitchStmt, *ast.TypeSwitchStmt:
			default:
				m.unsupported(f.rel, n.Pos(), "label outside a loop or switch")
			}
		case *ast.StructType:
			for _, field := range n.Fields.List {
				if len(field.Names) == 0 {
					m.unsupported(f.rel, field.Pos(), "struct embedding")
				}
			}
		case *ast.InterfaceType:
			for _, field := range n.Methods.List {
				if len(field.Names) == 0 {
					if tv, ok := p.info.Types[field.Type]; ok && types.IsInterface(tv.Type) {
						if iface, ok := tv.Type.Underlying().(*types.Interface); ok && iface.IsMethodSet() {
							m.unsupported(f.rel, field.Pos(), "interface embedding")
						}
					}
				}
			}
		case *ast.Ident:
			// uintptr and complex numbers (stage 4 decision 4).
			if tn, ok := p.info.Uses[n].(*types.TypeName); ok && tn.Pkg() == nil {
				switch tn.Name() {
				case "uintptr", "complex64", "complex128":
					m.unsupported(f.rel, n.Pos(), "type "+tn.Name())
				}
			}
		case *ast.CallExpr:
			x.scanCall(p, f, n)
			if textOfBytes(p, n) {
				x.lossy["string([]byte)"] = true
			}
			if e := bytesOfText(p, n); e != nil {
				bytes[e] = true
			}
			if se, ok := unparen(n.Fun).(*ast.SelectorExpr); ok && len(n.Args) == 1 && asciiByte(p, n.Args[0]) {
				x.ascii[se] = true
			}
			if id, ok := unparen(n.Fun).(*ast.Ident); ok {
				if b, ok := p.info.Uses[id].(*types.Builtin); ok {
					switch b.Name() {
					case "recover", "print", "println", "complex", "real", "imag":
						m.unsupported(f.rel, n.Pos(), "builtin "+b.Name())
					}
				}
			}
		case *ast.SelectorExpr:
			x.stdUse(p, f, n)
		}
		return true
	})
}

// textOfBytes: call converts bytes to a string type (`string(b)`).
func textOfBytes(p *pkg, call *ast.CallExpr) bool {
	to, ok := p.info.Types[call.Fun]
	if !ok || !to.IsType() || len(call.Args) != 1 {
		return false
	}
	if b, ok := to.Type.Underlying().(*types.Basic); !ok || b.Info()&types.IsString == 0 {
		return false
	}
	from, ok := p.info.Types[call.Args[0]]
	if !ok || from.Type == nil {
		return false
	}
	s, ok := from.Type.Underlying().(*types.Slice)
	if !ok {
		return false
	}
	e, ok := s.Elem().Underlying().(*types.Basic)
	return ok && e.Kind() == types.Uint8
}

// textOutside: a Go string keeps any bytes, a Rust one only UTF-8. The
// constant would be another text, of another length (issue #166).
const textOutside = "string constant that is not UTF-8"

// inExpr is a position in e. The start of `"a" + "b" + ..` is as many
// levels down as it has terms.
func inExpr(e ast.Expr) token.Pos {
	if sum, ok := e.(*ast.BinaryExpr); ok {
		return sum.OpPos
	}
	return e.Pos()
}

// notText: e, whose value is v, is one of textOutside. A name is not: what
// declares it is.
func notText(e ast.Expr, v constant.Value) bool {
	switch e.(type) {
	case *ast.Ident, *ast.SelectorExpr:
		return false
	}
	return v.Kind() == constant.String && !utf8.ValidString(constant.StringVal(v))
}

// bytesOfText is the string of which call only takes the bytes, or nil:
// `[]byte("\x89PNG")`, `append(b, "\xff"...)`, `copy(b, "\xff")`.
func bytesOfText(p *pkg, call *ast.CallExpr) ast.Expr {
	if to := p.info.Types[call.Fun]; to.IsType() && len(call.Args) == 1 {
		if s, ok := to.Type.Underlying().(*types.Slice); ok {
			if b, ok := s.Elem().Underlying().(*types.Basic); ok && b.Kind() == types.Uint8 {
				return call.Args[0]
			}
		}
		return nil
	}
	name := builtinName(call, p.info)
	if len(call.Args) == 2 && (name == "copy" || name == "append" && call.Ellipsis.IsValid()) {
		return call.Args[1]
	}
	return nil
}

// asciiByte: e is a constant below 0x80 (`' '`), a character by itself.
func asciiByte(p *pkg, e ast.Expr) bool {
	tv, ok := p.info.Types[e]
	if !ok || tv.Value == nil || tv.Value.Kind() != constant.Int {
		return false
	}
	c, exact := constant.Int64Val(tv.Value)
	return exact && 0 <= c && c < 0x80
}

// stdUse checks one `pkg.Name` or `value.Method` against the runtime.
func (x *extractor) stdUse(p *pkg, f *file, se *ast.SelectorExpr) {
	var key string
	if sel := p.info.Selections[se]; sel != nil {
		obj := sel.Obj()
		if !x.stdPkg(obj.Pkg()) {
			return
		}
		recv := sel.Recv()
		if ptr, ok := recv.(*types.Pointer); ok {
			recv = ptr.Elem()
		}
		nt, ok := types.Unalias(recv).(*types.Named)
		if !ok {
			return
		}
		key = nt.Obj().Pkg().Path() + "." + nt.Obj().Name() + "." + obj.Name()
	} else {
		obj := p.info.Uses[se.Sel]
		if obj == nil || !x.stdPkg(obj.Pkg()) {
			return
		}
		if _, ok := obj.(*types.PkgName); ok {
			return
		}
		key = obj.Pkg().Path() + "." + obj.Name()
	}
	// os.FileMode and os.PathError are aliases of io/fs names.
	if rest, ok := strings.CutPrefix(key, "io/fs."); ok {
		key = "os." + rest
	}
	pos := se.Sel.Pos()
	short := key
	if i := strings.LastIndex(key, "/"); i >= 0 {
		short = key[i+1:]
	}
	once := func(construct string) {
		if !x.seenStd[f.rel+" "+construct] {
			x.seenStd[f.rel+" "+construct] = true
			x.m.unsupported(f.rel, pos, construct)
		}
	}
	switch {
	case localTime[key]:
		once(localTimeOutside + " (" + short + ")")
	case fileOutside[key]:
		once(fileOperationOutside + " (" + short + ")")
	case supportedSet[key]:
		// The call is visited before what it calls (x.ascii).
		if lossyText[key] && !(key == "strings.Builder.WriteByte" && x.ascii[se]) {
			x.lossy[key] = true
		}
		if _, maker := fileMakers[key]; maker && !x.calledHere(p, f, se) {
			once(fileOperationOutside + " (" + short + " as a value)")
		}
		if _, scan := scanStd[key]; scan && !x.calledHere(p, f, se) {
			once(stdOutside + " (" + short + " as a value)")
		}
	default:
		once(stdOutside + " (" + short + ")")
	}
}

// calledHere: se is the function a call calls (not a value passed on).
// The file's called expressions are collected once (issue #55: a walk of
// the whole file for each os call was quadratic).
func (x *extractor) calledHere(p *pkg, f *file, se *ast.SelectorExpr) bool {
	called, ok := x.called[f]
	if !ok {
		called = map[ast.Expr]bool{}
		ast.Inspect(f.ast, func(n ast.Node) bool {
			if call, ok := n.(*ast.CallExpr); ok {
				called[unparen(call.Fun)] = true
			}
			return true
		})
		x.called[f] = called
	}
	return called[se]
}
