package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"slices"
	"sort"
	"sync"
)

// keptShared: Go shares a slice or map between a value a package variable
// holds and whoever else has it; the skeleton gives each its own copy.
const keptShared = "slice or map shared with a value that package variables hold, which one of them changes"

// keptSharedToo is keptShared where some of those values are held because
// a function gives back a pointer it kept (findKeptResults).
const keptSharedToo = "slice or map shared with a value that package variables or a returned pointer hold, which one of them changes"

// keeper tells what is known of a type that is a value of a shared
// interface or a part of one: whether some method of such a value writes
// behind it (`c.items[a]++`).
type keeper struct{ writes bool }

// findKeepers fills x.keepers, the registered types and the project's
// types in their fields, elements and pointees, and x.changing, the types
// with a method that writes behind its receiver.
func (x *extractor) findKeepers() {
	x.keepers = map[*types.TypeName]keeper{}
	x.changing = map[*types.TypeName]bool{}
	for fn := range x.facts.behind {
		x.changing[receiverType(fn)] = true
	}
	mark := func(root *types.TypeName, k keeper) {
		seen := map[types.Type]bool{}
		todo := []types.Type{root.Type()}
		for len(todo) > 0 {
			t := types.Unalias(todo[len(todo)-1])
			todo = todo[:len(todo)-1]
			if named, ok := t.(*types.Named); ok {
				obj := named.Obj()
				if _, own := x.declFile[obj]; !own || types.IsInterface(named) {
					continue
				}
				if had, ok := x.keepers[obj]; ok && had.writes == k.writes {
					continue
				}
				x.keepers[obj] = k
				t = named.Underlying()
			}
			if seen[t] {
				continue
			}
			seen[t] = true
			switch t := t.(type) {
			case *types.Slice:
				todo = append(todo, t.Elem())
			case *types.Array:
				todo = append(todo, t.Elem())
			case *types.Pointer:
				todo = append(todo, t.Elem())
			case *types.Map:
				todo = append(todo, t.Elem())
			case *types.Struct:
				for i := 0; i < t.NumFields(); i++ {
					todo = append(todo, t.Field(i).Type())
				}
			}
		}
	}
	// The ones that write last: a part of both kinds is written.
	for _, writes := range []bool{false, true} {
		for t := range x.registered {
			if x.changing[t] == writes {
				mark(t, keeper{writes})
			}
		}
	}
}

// keptAs marks f when a slice or map is put in a part of a value a package
// variable may hold, whose type is in.
func (x *extractor) keptAs(in types.Type, f *useFlags) {
	if in == nil {
		return
	}
	if ptr, ok := in.Underlying().(*types.Pointer); ok {
		in = ptr.Elem()
	}
	if named, ok := types.Unalias(in).(*types.Named); ok {
		if k, ok := x.keepers[named.Obj()]; ok {
			f.kept = true
			f.keptWritten = f.keptWritten || k.writes
		}
	}
}

// keptBy: a value of type t is given to a parameter or converted to a type
// to. As a shared interface's it is held as it is, with the slice or map
// it is or has (`cmds.Register(tags)`).
func (x *extractor) keptBy(to, t types.Type, f *useFlags) {
	if len(x.keepers) == 0 || to == nil || !holdsShared(t, 0) {
		return
	}
	if s, ok := to.Underlying().(*types.Slice); ok { // `cs ...Command`
		to = s.Elem()
	}
	if x.isShared(to) {
		x.keptAs(t, f)
	}
}

// keptInLiteral: e is an element of the composite literal at stack[i], and
// of the literals that one is in.
func (x *extractor) keptInLiteral(stack []ast.Node, i int, e ast.Expr, info *types.Info, f *useFlags) {
	if len(x.keepers) == 0 || !holdsShared(info.TypeOf(e), 0) {
		return
	}
	x.keptAs(info.TypeOf(e), f)
	for ; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.CompositeLit:
			x.keptAs(info.TypeOf(p), f)
		case *ast.KeyValueExpr, *ast.ParenExpr, *ast.UnaryExpr:
		default:
			return
		}
	}
}

// keptInCall: e is an element of the literal at stack[i], or of one in it,
// which may be given to a function: `setup(conf{items: m})` does with m what
// setup does with its parameter.
func (x *extractor) keptInCall(stack []ast.Node, i int, e ast.Expr, info *types.Info, f *useFlags) {
	if len(x.keepers) == 0 || !x.mayShare(info.TypeOf(e)) {
		return
	}
	for ; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.CompositeLit, *ast.KeyValueExpr, *ast.ParenExpr, *ast.UnaryExpr:
			continue
		case *ast.CallExpr:
			for k, arg := range p.Args {
				if arg == stack[i+1] {
					var given useFlags
					x.argUse(p, k, false, info, &given)
					f.mergeKept(given)
				}
			}
		}
		return
	}
}

// keptInPlace: e is assigned to lhs, a field, an element or a package
// variable. A local variable is followed instead (aliasedInto).
func (x *extractor) keptInPlace(lhs, e ast.Expr, info *types.Info, f *useFlags) {
	if len(x.keepers) == 0 || !holdsShared(info.TypeOf(e), 0) || localOf(lhs, info) != nil {
		return
	}
	x.keptAs(info.TypeOf(e), f)
	for {
		switch e := lhs.(type) {
		case *ast.ParenExpr:
			lhs = e.X
		case *ast.StarExpr:
			lhs = e.X
		case *ast.IndexExpr:
			x.keptAs(info.TypeOf(e.X), f)
			lhs = e.X
		case *ast.SelectorExpr:
			if sel := info.Selections[e]; sel == nil || sel.Kind() != types.FieldVal {
				return
			}
			x.keptAs(info.TypeOf(e.X), f)
			lhs = e.X
		default:
			return
		}
	}
}

// holdsParts: a value of type t has a slice or map in it, or leads to one
// through its pointers (`g.b.items`, where b is a pointer).
func (x *extractor) holdsParts(t types.Type) bool {
	if t == nil {
		return false
	}
	if got, ok := x.partsIn[t]; ok {
		return got
	}
	found := false
	seen, many := map[types.Type]bool{}, instances{}
	for todo := []types.Type{t}; len(todo) > 0 && !found; {
		t := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if seen[t] || many.beyond(t) {
			continue
		}
		seen[t] = true
		switch u := t.Underlying().(type) {
		case *types.Slice, *types.Map, *types.Chan:
			found = true
		case *types.Pointer:
			todo = append(todo, u.Elem())
		case *types.Array:
			todo = append(todo, u.Elem())
		case *types.Struct:
			for f := range u.Fields() {
				todo = append(todo, f.Type())
			}
		}
	}
	if x.partsIn == nil {
		x.partsIn = map[types.Type]bool{}
	}
	x.partsIn[t] = found
	return found
}

// mayShare: a value of type t has a slice or map in it that others may
// have too, or may be one (`any`). One of a shared interface is a handle.
func (x *extractor) mayShare(t types.Type) bool {
	if both, ok := t.(*types.Tuple); ok && both.Len() > 0 { // `m, ok := groups[k]`
		t = both.At(0).Type()
	}
	return x.holdsParts(t) || t != nil && types.IsInterface(t) && !x.isShared(t)
}

// isKept: a value of type t, or what it points at, is one package variables
// may hold or a part of one. What is put in it is kept (keptAs).
func (x *extractor) isKept(t types.Type) bool {
	var f useFlags
	x.keptAs(t, &f)
	return f.kept
}

// placeOf is the variable that has the place e in it (`cfg.items`,
// `groups[k]`), nil when a value package variables may hold is on the way.
// behind: the place is one that the variable points at, or an element.
func (x *extractor) placeOf(e ast.Expr, info *types.Info) (v *types.Var, behind bool) {
	for {
		switch p := e.(type) {
		case *ast.ParenExpr:
			e = p.X
			continue
		case *ast.StarExpr:
			e = p.X
		case *ast.IndexExpr:
			e = p.X
		case *ast.SliceExpr:
			e = p.X
		case *ast.SelectorExpr:
			if sel := info.Selections[p]; sel == nil {
				e = p.Sel // `conf.Table`
				continue
			} else if sel.Kind() != types.FieldVal {
				return nil, false
			}
			e = p.X
		case *ast.Ident:
			v, _ := info.Defs[p].(*types.Var)
			if v == nil {
				v, _ = info.Uses[p].(*types.Var)
			}
			return v, behind
		default:
			return nil, false
		}
		t := info.TypeOf(e)
		if x.isKept(t) {
			return nil, false
		}
		if _, isMap := typeOf(info, e).Underlying().(*types.Map); isMap || isRefType(t) {
			behind = true
		}
	}
}

// flow is where the use of a variable puts what it gives.
type flow struct {
	to []*types.Var
	// in is the `range` that gives another part in every turn.
	in *ast.RangeStmt
	// behind are the ones of to that have it where others may see it.
	behind []*types.Var
	// part: it is put in a part of them, or in a new value that they get;
	// place is that part, when it is all that is put there.
	part  bool
	place ast.Expr
	// result: a `return` gives it back as the first, second .. result.
	result int
}

// goesInto are the variables that get what the use of a variable in stack
// gives, when that has a slice or map in it or is a pointer to a part:
// `m := groups[k]`, `seen := m`, `for _, m := range groups`, `n := v.(set)`,
// `cfg.items = m`, `ms = append(ms, m)`, `copy(ms, groups)`,
// `n := &items[0].n`. A place of a shared interface's type gets a handle.
// own, which may be nil, gives the `range` that takes another element out
// by its key in every turn.
func (x *extractor) goesInto(stack []ast.Node, info *types.Info, own func(*ast.IndexExpr) *ast.RangeStmt) (f flow) {
	cur, _ := stack[len(stack)-1].(ast.Expr)
	// pointer: cur is, or has, a pointer to a part, or a variable that may be
	// one. A pointer that is taken out of a slice or a map is none: what that
	// is in Rust is for the model to say.
	pointer := isPointer(info.TypeOf(cur))
	wrapped := false // cur is a new value with it in it
	shares := func(t types.Type) bool {
		return x.mayShare(t) || pointer && t != nil && !x.isShared(t)
	}
	put := func(place ast.Expr) {
		v, behind := x.placeOf(place, info)
		if v == nil || !shares(v.Type()) || !shares(info.TypeOf(place)) {
			return
		}
		f.to = append(f.to, v)
		if behind {
			f.behind = append(f.behind, v)
		}
		if f.part = wrapped || isElement(place); !wrapped {
			f.place = place
		}
	}
	inLiteral := func(lit *ast.CompositeLit, e ast.Expr) bool {
		return !x.isKept(info.TypeOf(lit)) && shares(placeIn(lit, e, info))
	}
	for i := len(stack) - 2; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
			continue
		case *ast.StarExpr:
			cur, pointer = p, false
			continue
		case *ast.IndexExpr:
			if p.X != cur {
				return
			}
			if own != nil && f.in == nil && localOf(cur, info) != nil {
				f.in = own(p)
			}
			cur, pointer = p, false
			continue
		case *ast.SliceExpr:
			if p.X != cur {
				return
			}
			cur = p
			continue
		case *ast.SelectorExpr:
			sel := info.Selections[p]
			if sel != nil && (p.X != cur || sel.Kind() != types.FieldVal) {
				return
			}
			cur, pointer = p, false
			continue
		case *ast.UnaryExpr: // `p := &cfg`
			if p.Op != token.AND {
				return
			}
			cur, pointer = p, true
			continue
		case *ast.RangeStmt:
			if p.X == cur && p.Value != nil {
				put(p.Value)
			}
			f.in = p
			return
		}
		if !shares(info.TypeOf(cur)) {
			return
		}
		switch p := stack[i].(type) {
		case *ast.TypeAssertExpr:
			if p.Type != nil {
				cur = p
				break
			}
			// `switch n := v.(type)` has an n for each case.
			if i >= 2 {
				if sw, ok := stack[i-2].(*ast.TypeSwitchStmt); ok {
					for _, clause := range sw.Body.List {
						if v, ok := info.Implicits[clause].(*types.Var); ok && shares(v.Type()) {
							f.to = append(f.to, v)
						}
					}
				}
			}
			return
		case *ast.KeyValueExpr:
			if p.Value != cur {
				return
			}
			if i > 0 {
				i-- // the literal it is in
			}
			lit, ok := stack[i].(*ast.CompositeLit)
			if !ok || !inLiteral(lit, p) {
				return
			}
			cur, wrapped = lit, true
		case *ast.CompositeLit:
			if !inLiteral(p, cur) {
				return
			}
			cur, wrapped = p, true
		case *ast.CallExpr:
			if p.Fun == cur {
				return
			}
			if tv := info.Types[p.Fun]; tv.IsType() { // `tags := set(m)`
				if x.isKept(tv.Type) {
					return
				}
				cur = p
				break
			}
			name := builtinName(p, info)
			if name == "" {
				f.to = x.rememberedBy(p, cur, info)
			}
			if name != "append" && name != "copy" || !shares(elemType(info.TypeOf(p.Args[0]))) {
				return // what is copied are the elements
			}
			wrapped = wrapped || p.Args[0] != cur
			if name == "copy" {
				if len(p.Args) == 2 && p.Args[1] == cur {
					put(p.Args[0])
				}
				return
			}
			cur = p
		case *ast.AssignStmt:
			// The first of `m, ok := groups[k]`; `m = groups, k` is in code
			// whose type errors were passed over.
			for j, rhs := range p.Rhs {
				if rhs == cur && j < len(p.Lhs) {
					put(p.Lhs[j])
				}
			}
			return
		case *ast.ValueSpec:
			for j, rhs := range p.Values {
				if rhs == cur && j < len(p.Names) {
					put(p.Names[j])
				}
			}
			return
		case *ast.ReturnStmt:
			f.result, f.part = slices.Index(p.Results, cur)+1, wrapped
			return
		default:
			return
		}
	}
	return
}

// placeIn is the type of the place that e, a value or a `key: value` in lit,
// is for: a field or an element.
func placeIn(lit *ast.CompositeLit, e ast.Expr, info *types.Info) types.Type {
	t := info.TypeOf(lit)
	if t == nil {
		return nil
	}
	if ptr, ok := t.Underlying().(*types.Pointer); ok { // the `{..}` in `[]*T{{..}}`
		t = ptr.Elem()
	}
	st, ok := t.Underlying().(*types.Struct)
	if !ok {
		return elemType(t)
	}
	if kv, ok := e.(*ast.KeyValueExpr); ok {
		return info.TypeOf(kv.Key)
	}
	if k := slices.Index(lit.Elts, e); 0 <= k && k < st.NumFields() {
		return st.Field(k).Type()
	}
	return nil
}

// followKept takes over what is done with what the variable used in stack
// has in the variables that get it (goesInto): with a slice or map in a
// local variable it is done with the one in the element too.
func (x *extractor) followKept(stack []ast.Node, info *types.Info, root ast.Node, depth int, f *useFlags) {
	if len(x.keepers) == 0 || depth >= maxAliasDepth {
		return
	}
	for _, v := range x.goesInto(stack, info, nil).to {
		if !isPkgVar(v) {
			f.mergeKept(x.usesOf(v, root, info, depth+1))
		}
	}
}

// keptByValue: argument k of a call of a function value. Every function it
// may be is asked (callees), a literal that is called where it stands by
// itself.
func (x *extractor) keptByValue(call *ast.CallExpr, k int, info *types.Info, f *useFlags) {
	t := info.TypeOf(call.Args[k])
	if len(x.keepers) == 0 || !x.holdsParts(t) {
		return
	}
	var runs []*types.Signature
	if lit, ok := unparen(call.Fun).(*ast.FuncLit); ok {
		if sig, ok := info.TypeOf(lit).(*types.Signature); ok {
			runs = append(runs, sig)
		}
	} else {
		runs, _ = x.callees(call, info)
	}
	for _, sig := range runs {
		if sig.Params().Len() == 0 {
			continue // `f(three())`
		}
		v := paramOf(sig, k)
		x.keptBy(v.Type(), t, f)
		flags, lit := x.litFlags[v]
		if !lit {
			flags = x.paramFlags[v]
		}
		f.mergeKept(flags)
	}
}

// readLiterals reads what the function literals do with the slices and
// maps they are given, as analyzeParams does for the functions.
func (x *extractor) readLiterals() (changed bool) {
	if len(x.keepers) == 0 {
		return false
	}
	if x.litOwner == nil {
		x.indexValues()
	}
	if x.litFlags == nil {
		x.litFlags = map[*types.Var]useFlags{}
	}
	for _, sig := range x.funcValues {
		for v := range sig.Params().Variables() {
			lit, ok := x.litOwner[v]
			if !ok || !x.mayShare(v.Type()) {
				continue
			}
			if flags := x.usesOf(v, lit.d.Body, lit.p.info, 0); flags != x.litFlags[v] {
				x.litFlags[v] = flags
				changed = true
			}
		}
	}
	return changed
}

// checkKept stops at a slice or map given to a value that package
// variables may hold when other code has it too and one of the two changes
// it (`var commands = map[string]Command{"add": addCmd{items}, "count":
// countCmd{items}}`, where `add` writes `c.items[a]++`): in Rust each has
// a copy of its own, and the change would not show in the other (review of
// PR #176). For a package variable or a receiver that is wherever it is
// given, unless it is an element of a variable that only the code which
// takes it out uses (takenOnce); for a parameter or a local variable, when
// it is used after that, by any name (keptLocals).
func (x *extractor) checkKept() {
	if len(x.keepers) == 0 {
		return
	}
	type hit struct {
		rel string
		pos token.Pos
	}
	var hits []hit
	x.aliasFlags = nil // read again, with all that is known now
	if x.bodies == nil {
		x.indexCode()
	}
	x.findRemembered()
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				if fd, ok := d.(*ast.FuncDecl); ok && fd.Body != nil {
					for _, pos := range x.keptLocals(fd, p.info) {
						hits = append(hits, hit{f.rel, pos})
					}
				}
			}
		}
	}
	for v := range x.usedIn {
		uses, once := 0, false
		written := x.varWritten(v)
		var writes, reads []hit // by the value it is in, or by others
		x.eachPkgUse(v, func(c *codeIndex, id *ast.Ident, stack []ast.Node) {
			uses++
			once = uses == 1 && x.takenOnce(stack, c.info)
			var f useFlags
			x.classify(id, stack, c.info, stack[0], 0, &f)
			written = written || f.behind
			if f.returned && holdsShared(v.Type(), 0) {
				// `return tags`, as a value of such an interface.
				x.keptAs(v.Type(), &f)
			}
			if !f.kept || x.stopped(stack) {
				return
			}
			if at := (hit{c.rel, id.Pos()}); f.keptWritten {
				writes = append(writes, at)
			} else {
				reads = append(reads, at)
			}
		})
		if once && x.ownValues(v) {
			continue // `for _, d := range table { register(&say{d.words}) }`
		}
		hits = append(hits, writes...)
		if written {
			hits = append(hits, reads...)
		}
	}
	sort.Slice(hits, func(i, j int) bool { return hits[i].pos < hits[j].pos })
	text := keptShared
	if len(x.keptTypes) > 0 {
		text = keptSharedToo
	}
	for _, h := range hits {
		x.m.unsupported(h.rel, h.pos, text)
	}
}

// varBehind: some code writes into what package variable v shares with
// others, or may do so.
func (x *extractor) varBehind(v *types.Var) bool {
	if got, ok := x.behindVars[v]; ok {
		return got
	}
	got := slices.ContainsFunc(x.pkgVarFlags(v), func(f useFlags) bool { return f.behind || f.addressed || f.passed })
	if x.behindVars == nil {
		x.behindVars = map[*types.Var]bool{}
	}
	x.behindVars[v] = got
	return got
}

// takenOnce: the use gives the parts of a variable to a local one, by a
// `range` or as `d := table[0]`, and runs at most once (oneRun).
func (x *extractor) takenOnce(stack []ast.Node, info *types.Info) bool {
	part := false
	k := len(stack) - 2
climb:
	for ; k > 0; k-- {
		switch p := stack[k].(type) {
		case *ast.ParenExpr:
		case *ast.IndexExpr, *ast.StarExpr:
			part = true
		case *ast.SelectorExpr: // but `conf.Table` is the variable itself
			part = part || p.Sel != stack[len(stack)-1]
		default:
			break climb
		}
	}
	switch stack[k].(type) {
	case *ast.RangeStmt:
	case *ast.AssignStmt, *ast.ValueSpec:
		if !part {
			return false
		}
	default:
		return false
	}
	return x.oneRun(stack, info)
}

// oneRun: what is at the top of stack, from the file down, runs at most
// once: it is in no loop or literal, in `main`, an `init`, or a function
// that is named in one place only, a call that runs at most once itself.
func (x *extractor) oneRun(stack []ast.Node, info *types.Info) bool {
	seen := map[*types.Func]bool{}
	for in, once := inNoLoop(stack); ; {
		if !once || in == nil || in.Recv != nil {
			return false
		}
		if in.Name.Name == "init" {
			return true
		}
		fn, _ := info.Defs[in.Name].(*types.Func)
		if fn == nil || seen[fn] {
			return false
		}
		seen[fn] = true
		use := x.funcUses[fn]
		if fn.Name() == "main" && fn.Pkg().Name() == "main" {
			return use == nil
		}
		if use == nil || use.times != 1 {
			return false
		}
		in, once, info = use.in, use.called, use.info
	}
}

// inNoLoop: what is at the top of stack, from the file down, runs at most
// once each time the function in it does: it is in no loop or literal.
func inNoLoop(stack []ast.Node) (in *ast.FuncDecl, once bool) {
	for k, n := range stack {
		switch n := n.(type) {
		case *ast.FuncDecl:
			in = n
		case *ast.FuncLit, *ast.ForStmt:
			return nil, false
		case *ast.RangeStmt: // what it goes over is read before the loop
			if stack[k+1] != ast.Node(n.X) {
				return nil, false
			}
		}
	}
	return in, true
}

// calledOnce is inNoLoop for the name of a function, which has to be what a
// call calls: `setup()`, `cmds.Setup()`.
func calledOnce(stack []ast.Node) (in *ast.FuncDecl, once bool) {
	k := len(stack) - 2
	cur := stack[k+1]
	if sel, ok := stack[k].(*ast.SelectorExpr); ok && sel.Sel == cur {
		cur = sel
		k--
	}
	if call, ok := stack[k].(*ast.CallExpr); !ok || ast.Node(call.Fun) != cur {
		return nil, false
	}
	return inNoLoop(stack)
}

// ownValues: the initial value of v has nothing in it that another variable
// has too: it names none with a slice or map, and calls no function of the
// project that gives one.
func (x *extractor) ownValues(v *types.Var) bool {
	of := x.initials[v]
	if of.value == nil {
		return true
	}
	own := true
	ast.Inspect(of.value, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			return false
		case *ast.Ident:
			if v, ok := of.info.Uses[n].(*types.Var); ok && !v.IsField() && x.holdsParts(v.Type()) {
				own = false
			}
		case *ast.CallExpr:
			if tv, ok := of.info.Types[n.Fun]; ok && tv.IsType() || builtinName(n, of.info) != "" {
				return true
			}
			fn := calleeOf(n, of.info)
			if (fn == nil || !x.stdPkg(fn.Pkg())) && x.holdsParts(of.info.TypeOf(n)) {
				own = false
			}
		}
		return own
	})
	return own
}

// stopped: the initial value this is in is outside already
// (sharesWritten).
func (x *extractor) stopped(stack []ast.Node) bool {
	for _, n := range stack {
		if spec, ok := n.(*ast.ValueSpec); ok && x.sharing[spec] {
			return true
		}
	}
	return false
}

// localUse is one use of a variable of a function: what is done with it
// and which uses may come after it.
type localUse struct {
	v     *types.Var
	pos   token.Pos
	flags useFlags
	// touches is what the use reads or writes that another value may share,
	// and of the type of what is used (`c.words` of c).
	touches *touched
	of      types.Type
	// last: nothing in the function runs after it (`return &add{items}`).
	last bool
	// loop is where the outermost loop around it starts that may give it
	// the same value again: the variable, or what it was taken from, is
	// declared outside of it.
	loop token.Pos
	// turn is the loop where it starts that gives it another value in every
	// turn, which some other use may have in another turn too.
	turn token.Pos
	// literal: in a function literal, which may run at any time, with a
	// value from outside of it.
	literal bool
	// deferred: in a call that a `defer` leaves for the end.
	deferred bool
	// others are the branches that do not run when this one has: the
	// `else` of an `if`, the later cases of a `switch`.
	others []span
}

type span struct{ from, to token.Pos }

// sameParts are the variables of a function that may have the same slice
// or map (goesInto), as one set each.
type sameParts struct {
	// from are what each was given, or a part of it.
	from map[*types.Var][]taken
	// one is another variable of the set, up to the one that stands for it.
	one map[*types.Var]*types.Var
	// first and last are where the first and the last of a set are declared.
	first, last map[*types.Var]token.Pos
	// getters are the ones in from, by where they are declared, and
	// repeated what again found of them, by the loop.
	getters  []*types.Var
	repeated map[ast.Node]map[*types.Var]bool
	// puts are the uses that put something in a part of each, sets what each
	// was given itself, into the ones that got what each has or a part of it,
	// doubled what twice found, and read how much it read for that.
	puts    map[*types.Var][]putIn
	sets    map[*types.Var][]ast.Expr
	into    map[*types.Var][]*types.Var
	doubled map[*types.Var]bool
	read    int
	uses    func() *localUses
	// global are the package variables that have what a set has.
	global map[*types.Var][]*types.Var
	// callers are the sets of which a caller has a value too, for it was put
	// in what a parameter points at.
	callers map[*types.Var]bool
	// given are the uses that only put it in another variable of the
	// function.
	given map[*ast.Ident]bool
}

// taken tells that a variable was given what from has, or a part of it. in
// is the `range` that gives it another part in every turn: it is one of its
// variables, or was taken out by one (ownElements). part: it was put in a
// part of the variable; element: only a part of from was.
type taken struct {
	from          *types.Var
	in            *ast.RangeStmt
	part, element bool
}

func (s *sameParts) find(v *types.Var) *types.Var {
	for s.one[v] != nil {
		if next := s.one[s.one[v]]; next != nil {
			s.one[v] = next
		}
		v = s.one[v]
	}
	return v
}

// linked: another variable may have what v has.
func (s *sameParts) linked(v *types.Var) bool { return s.first[s.find(v)].IsValid() }

func (x *extractor) sameIn(fd *ast.FuncDecl, info *types.Info) *sameParts {
	body := fd.Body
	s := &sameParts{
		from: map[*types.Var][]taken{}, one: map[*types.Var]*types.Var{},
		first: map[*types.Var]token.Pos{}, last: map[*types.Var]token.Pos{},
		repeated: map[ast.Node]map[*types.Var]bool{},
		global:   map[*types.Var][]*types.Var{}, callers: map[*types.Var]bool{}, given: map[*ast.Ident]bool{},
		puts: map[*types.Var][]putIn{}, sets: map[*types.Var][]ast.Expr{}, doubled: map[*types.Var]bool{},
		uses: sync.OnceValue(func() *localUses { return x.usesInBody(body, info) }),
	}
	own := func(at *ast.IndexExpr) *ast.RangeStmt { return s.uses().ownElements(at) }
	global := map[*types.Var][]*types.Var{}
	callers, all := map[*types.Var]bool{}, map[*types.Var]bool{}
	link := func(v, to *types.Var, into flow, id *ast.Ident, src ast.Expr) {
		if into.part {
			s.puts[to] = append(s.puts[to], putIn{id, src, into.place, slices.Contains(into.behind, to)})
		} else if into.in == nil {
			s.sets[to] = append(s.sets[to], src)
		}
		if to == v {
			return
		}
		s.from[to] = append(s.from[to], taken{v, into.in, into.part, isElement(src)})
		all[v], all[to] = true, true
		if a, b := s.find(v), s.find(to); a != b {
			s.one[a] = b
		}
	}
	var returned []func() // the ones that give v back in a result a `defer` may read
	withStack(body, func(n ast.Node, stack []ast.Node) {
		id, ok := n.(*ast.Ident)
		if !ok {
			return
		}
		v, ok := info.Uses[id].(*types.Var)
		if !ok || v.IsField() || isPkgVar(v) {
			return
		}
		switch v.Type().Underlying().(type) {
		case *types.Basic, *types.Signature:
			return
		}
		into := x.goesInto(stack, info, own)
		s.given[id] = len(into.to) > 0 && !slices.ContainsFunc(into.to, isPkgVar)
		for _, to := range into.behind {
			if to.Pos() < body.Pos() {
				callers[v] = true
			}
		}
		for _, to := range into.to {
			if isPkgVar(to) {
				global[v] = append(global[v], to)
				continue
			}
			link(v, to, into, id, usedPart(stack))
		}
		if into.result == 0 {
			return
		}
		if named := results(fd, stack, info); into.result <= len(named) {
			to, src := named[into.result-1], usedPart(stack)
			returned = append(returned, func() {
				if s.uses().late(to) {
					link(v, to, into, id, src)
				}
			})
		}
	})
	for _, read := range returned {
		read()
	}
	for v := range all {
		one := s.find(v)
		if at, ok := s.first[one]; !ok || v.Pos() < at {
			s.first[one] = v.Pos()
		}
		s.last[one] = max(s.last[one], v.Pos())
		if len(s.from[v]) > 0 {
			s.getters = append(s.getters, v)
		}
	}
	slices.SortFunc(s.getters, func(a, b *types.Var) int { return int(a.Pos() - b.Pos()) })
	for v, to := range global {
		s.global[s.find(v)] = append(s.global[s.find(v)], to...)
	}
	for v := range callers {
		s.callers[s.find(v)] = true
	}
	return s
}

// outside: v, or another variable of its set, is declared before start or
// after end.
func (s *sameParts) outside(v *types.Var, start, end token.Pos) bool {
	if one := s.find(v); s.linked(v) {
		return s.first[one] < start || s.last[one] > end
	}
	return v.Pos() < start || v.Pos() > end
}

// again: v may have the same value the next time that node runs, a loop or
// a function literal, where what is between start and end runs each time.
// It is declared outside of that, or was given what such a variable has;
// each value a `range` gives is another one, unless two may be the same
// (twice).
func (s *sameParts) again(v *types.Var, node ast.Node, start, end token.Pos) bool {
	if v.Pos() < start || v.Pos() > end {
		return true
	}
	if len(s.from[v]) == 0 {
		return false
	}
	found, known := s.repeated[node]
	if !known {
		found = map[*types.Var]bool{}
		s.repeated[node] = found
		to := map[*types.Var][]*types.Var{} // the ones that got what each has
		var todo []*types.Var
		k := sort.Search(len(s.getters), func(k int) bool { return s.getters[k].Pos() >= start })
		for ; k < len(s.getters) && s.getters[k].Pos() <= end; k++ {
			v := s.getters[k]
			for _, t := range s.from[v] {
				if at := t.from.Pos(); ast.Node(t.in) == node && !s.twice(t.from) {
					continue
				} else if start <= at && at <= end {
					to[t.from] = append(to[t.from], v)
				} else if !found[v] {
					found[v] = true
					todo = append(todo, v)
				}
			}
		}
		for len(todo) > 0 {
			from := todo[len(todo)-1]
			todo = todo[:len(todo)-1]
			for _, v := range to[from] {
				if !found[v] {
					found[v] = true
					todo = append(todo, v)
				}
			}
		}
	}
	return found[v]
}

// withStack calls read with every node under root and the nodes from root
// down to it.
func withStack(root ast.Node, read func(n ast.Node, stack []ast.Node)) {
	var stack []ast.Node
	ast.Inspect(root, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		read(n, stack)
		return true
	})
}

// lent: what the variable used in stack has is given to the call of a
// `defer`, as an argument or the value a method is called on.
func (x *extractor) lent(stack []ast.Node, info *types.Info) bool {
	for i := len(stack) - 1; i >= 2; i-- {
		switch stack[i].(type) {
		case *ast.FuncLit:
			return false // it is read when it runs, as any other
		case *ast.CallExpr:
			if _, ok := stack[i-1].(*ast.DeferStmt); !ok || i+1 == len(stack) {
				continue
			}
			given, _ := stack[i+1].(ast.Expr)
			if method, ok := given.(*ast.SelectorExpr); ok && stack[i].(*ast.CallExpr).Fun == given {
				given = method.X
			}
			return x.mayShare(info.TypeOf(given))
		}
	}
	return false
}

// deferredMethod is the method that the `defer` around the top of stack
// calls on what is there; nil when that is an argument of the call.
func deferredMethod(stack []ast.Node, info *types.Info) *types.Func {
	for i := len(stack) - 2; i > 0; i-- {
		call, ok := stack[i].(*ast.CallExpr)
		if _, last := stack[i-1].(*ast.DeferStmt); !ok || !last {
			continue
		}
		if sel, ok := call.Fun.(*ast.SelectorExpr); !ok || stack[i+1] != ast.Node(sel) || info.Selections[sel] == nil {
			return nil
		}
		for _, part := range stack[i+2 : len(stack)-1] {
			switch part.(type) {
			case *ast.ParenExpr, *ast.StarExpr, *ast.SelectorExpr:
			default:
				return nil // `defer f.open().close()` calls `open` right away
			}
		}
		if fn := calleeOf(call, info); fn != nil {
			return fn.Origin()
		}
		return nil
	}
	return nil
}

// receiverTouches is what a method of the project touches of the value it
// is called on: `f.close()` that prints `f.name` reads no other field.
func (x *extractor) receiverTouches(fn *types.Func) *touched {
	if got := x.touchedBy[fn]; got != nil {
		return got
	}
	got := &touched{}
	if x.touchedBy == nil {
		x.touchedBy = map[*types.Func]*touched{}
	}
	x.touchedBy[fn] = got
	of, recv := x.declOf[fn], fn.Type().(*types.Signature).Recv()
	withStack(of.d.Body, func(n ast.Node, stack []ast.Node) {
		if id, ok := n.(*ast.Ident); ok && of.p.info.Uses[id] == types.Object(recv) {
			one, _ := x.touches(stack, of.p.info, false)
			got.any = got.any || one.any
			for _, m := range one.maps {
				got.addMap(m)
			}
			for _, c := range one.cells {
				got.cells = got.add(got.cells, c)
			}
		}
	})
	return got
}

// results are the named results of the function around the last node of
// stack, a `return` with no values, which gives them back.
func results(fd *ast.FuncDecl, stack []ast.Node, info *types.Info) (all []*types.Var) {
	list := fd.Type.Results
	for _, n := range slices.Backward(stack) {
		if lit, ok := n.(*ast.FuncLit); ok {
			list = lit.Type.Results
			break
		}
	}
	if list == nil {
		return nil
	}
	for _, field := range list.List {
		for _, name := range field.Names {
			if v, ok := info.Defs[name].(*types.Var); ok {
				all = append(all, v)
			}
		}
	}
	return all
}

// manyReturned is how many values of named results the bare returns of one
// function may give back to be read one by one. No public program has more
// than 171; 3,000 results and 3,000 returns took all the memory (issue #231).
const manyReturned = 1 << 14

// keptLocals are the places in a function where a slice or map one of its
// variables holds is given to a value package variables may hold, and is
// used again after that, when either of the two changes it. The variables
// that may have the same one (sameParts) count as one; a use that has
// nothing to do with what was given does not count (touched.meets).
func (x *extractor) keptLocals(fd *ast.FuncDecl, info *types.Info) []token.Pos {
	same := x.sameIn(fd, info)
	uses := map[*types.Var][]localUse{}
	returned, unread := 0, map[*types.Var]bool{} // the sets with a result beyond manyReturned
	note := func(u localUse, stack []ast.Node) {
		for k, p := range stack[:len(stack)-1] {
			switch p := p.(type) {
			case *ast.IfStmt:
				if p.Else != nil && stack[k+1] == p.Body {
					u.others = append(u.others, span{p.Else.Pos(), p.Else.End()})
				}
			case *ast.CaseClause:
				if u.pos < p.Colon {
					break // what the case compares with
				}
				if b, ok := p.Body[len(p.Body)-1].(*ast.BranchStmt); !ok || b.Tok != token.FALLTHROUGH {
					u.others = append(u.others, span{p.End(), stack[k-1].End()})
				}
			case *ast.ReturnStmt:
				u.last = true
			case *ast.ForStmt: // `for i, m := 0, map[string]int{}; ..` has one m
				if !u.loop.IsValid() && same.again(u.v, p, p.Body.Pos(), p.End()) {
					u.loop = p.Pos()
				} else if !u.turn.IsValid() && same.outside(u.v, p.Body.Pos(), p.End()) {
					u.turn = p.Pos()
				}
			case *ast.RangeStmt:
				if u.loop.IsValid() {
					break
				}
				if same.again(u.v, p, p.Pos(), p.End()) {
					u.loop = p.Pos()
				} else if !u.turn.IsValid() && same.outside(u.v, p.Pos(), p.End()) {
					u.turn = p.Pos()
				}
			case *ast.FuncLit:
				u.literal = u.literal || same.again(u.v, p, p.Pos(), p.End())
			}
		}
		one := same.find(u.v)
		uses[one] = append(uses[one], u)
	}
	withStack(fd.Body, func(n ast.Node, stack []ast.Node) {
		if ret, ok := n.(*ast.ReturnStmt); ok && len(ret.Results) == 0 {
			for _, v := range results(fd, stack, info) {
				if !x.mayShare(v.Type()) {
					continue
				}
				if returned++; returned > manyReturned {
					unread[same.find(v)] = true
				} else {
					note(localUse{v: v, pos: ret.Pos(), flags: useFlags{returned: true}, touches: x.reached(v.Type(), false), of: v.Type()}, stack)
				}
			}
			return
		}
		id, ok := n.(*ast.Ident)
		if !ok {
			return
		}
		v, ok := info.Uses[id].(*types.Var)
		if !ok || v.IsField() || localOf(id, info) == nil {
			return
		}
		switch v.Type().Underlying().(type) {
		case *types.Basic, *types.Signature:
			return
		case *types.Interface:
			if !same.linked(v) {
				return
			}
		}
		u := localUse{v: v, pos: id.Pos(), deferred: x.lent(stack, info)}
		if u.touches, u.of = x.touches(stack, info, same.given[id]); u.touches.nothing() {
			return // `cfg.title`
		}
		if u.deferred {
			fn := deferredMethod(stack, info)
			if _, own := x.declOf[fn]; own {
				if u.touches = x.receiverTouches(fn); u.touches.nothing() {
					return
				}
			}
		}
		// The other names have uses of their own here, and one that a value
		// is put in may be no more than that: `m.tags = tags`, whose type
		// package variables hold values of elsewhere (keptInPlace).
		x.classify(id, stack, info, fd.Body, maxAliasDepth, &u.flags)
		if same.given[id] {
			u.flags.kept, u.flags.keptWritten = false, false
		}
		note(u, stack)
	})
	var recv *types.Var
	changing := false
	if fn, ok := info.Defs[fd.Name].(*types.Func); ok {
		recv = fn.Type().(*types.Signature).Recv()
		changing = recv != nil && x.changing[receiverType(fn.Origin())]
	}
	var found []token.Pos
	for one, all := range uses {
		received := recv != nil && one == same.find(recv)
		// By the type of what is given: the uses that have to do with it.
		counted := map[types.Type]*useCounts{}
		at := func(pos token.Pos) int {
			return sort.Search(len(all), func(k int) bool { return all[k].pos >= pos })
		}
		for i, u := range all {
			if !u.flags.kept {
				continue
			}
			of := u.of
			if counted[of] == nil && len(counted) >= manyTouched {
				of = nil // of one type more it is any part, as of an unknown one
			}
			c := counted[of]
			if c == nil {
				given := x.reached(of, true)
				c = countUses(all, given, recv)
				if received { // the value it is called on still has it then
					c.elsewhere.used++
					if changing {
						c.elsewhere.changed++
					}
				}
				if same.callers[one] {
					c.elsewhere.used++
				}
				if unread[one] {
					c.elsewhere = c.elsewhere.plus(done{1, 1})
				}
				for _, v := range same.global[one] {
					if x.reached(v.Type(), false).meets(given) {
						c.elsewhere.used++
						if x.varBehind(v) {
							c.elsewhere.changed++
						}
					}
				}
				counted[of] = c
			}
			later := c.between(i+1, len(all))
			// turn counts what other turns do with what they share with this one.
			var turn *turnCount
			if u.turn.IsValid() && (!u.loop.IsValid() || u.turn < u.loop) {
				if turn = c.turns[u.turn]; turn == nil {
					turn = &turnCount{of: c, all: all, loop: u.turn, from: at(u.turn), before: []done{{}}}
					c.turns[u.turn] = turn
				}
			}
			switch {
			case u.last && !u.literal:
				later = done{}
			case u.loop.IsValid():
				later = c.between(at(u.loop), len(all))
			case !u.literal:
				for _, other := range u.others {
					from, to := at(other.from), at(other.to)
					later = later.minus(c.between(from, to))
					if turn != nil && other.from > u.turn { // the next turn may run it
						later = later.plus(turn.between(from, to))
					}
				}
			}
			if turn != nil { // `show(groups)` above it, which the next turn runs again
				later = later.plus(turn.between(turn.from, i))
			}
			later = later.plus(c.anytime).plus(c.atEnd).plus(c.elsewhere)
			if u.deferred {
				later = later.minus(c.done[i]) // itself
			}
			if later.used > 0 && (u.flags.keptWritten || later.changed > 0) {
				found = append(found, u.pos)
			}
		}
	}
	return found
}

// done counts the uses that do something with a value and the ones that may
// change it.
type done struct{ used, changed int }

func (d done) plus(o done) done  { return done{d.used + o.used, d.changed + o.changed} }
func (d done) minus(o done) done { return done{d.used - o.used, d.changed - o.changed} }

// useCounts is what the uses of some variables do with one thing they have:
// each of them, the ones before each, the ones in function literals, which
// may run at any time, the ones that a `defer` leaves for the end, and what
// is done elsewhere, by the receiver's value or a package variable that has
// it too. turns has the ones in a loop, by its start.
type useCounts struct {
	done, before              []done
	anytime, atEnd, elsewhere done
	turns                     map[token.Pos]*turnCount
}

// turnCount counts the uses in a loop that may be of what another turn had.
type turnCount struct {
	of     *useCounts
	all    []localUse
	loop   token.Pos
	from   int    // the first one in the loop
	before []done // the ones before each, as far as was asked
}

func (t *turnCount) between(i, k int) done {
	for n := t.from + len(t.before) - 1; n < k; n++ {
		d := t.before[len(t.before)-1]
		if u := t.all[n]; u.loop.IsValid() && u.loop <= t.loop {
			d = d.plus(t.of.done[n])
		}
		t.before = append(t.before, d)
	}
	return t.before[k-t.from].minus(t.before[i-t.from])
}

func (c *useCounts) between(i, k int) done { return c.before[k].minus(c.before[i]) }

// countUses counts the uses that have to do with given. The ones of the
// receiver recv are counted by whoever asks.
func countUses(all []localUse, given *touched, recv *types.Var) *useCounts {
	c := &useCounts{done: make([]done, len(all)), before: make([]done, len(all)+1), turns: map[token.Pos]*turnCount{}}
	for i, u := range all {
		var d done
		if u.touches.meets(given) {
			d.used = 1
			// `sizes = [2]int{}` writes into what `sizes[:]` is a slice of.
			if u.flags.rebound || u.flags.mutated || u.flags.behind || u.flags.passed || u.flags.addressed || u.flags.keptWritten {
				d.changed = 1
			}
		}
		if u.literal {
			c.anytime = c.anytime.plus(d)
		}
		if u.deferred {
			c.atEnd = c.atEnd.plus(d)
		}
		if u.v == recv {
			d = done{} // see elsewhere in keptLocals
		}
		c.done[i] = d
		c.before[i+1] = c.before[i].plus(d)
	}
	return c
}
