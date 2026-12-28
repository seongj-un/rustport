package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"sort"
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
	seen := map[types.Type]bool{}
	for todo := []types.Type{t}; len(todo) > 0 && !found; {
		t := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if seen[t] {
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

// partInto follows an element or a field of a variable that is put in lhs,
// or that a `range` gives it. What is done with a slice or map in a local
// variable is done with the one in the element too.
func (x *extractor) partInto(lhs ast.Expr, info *types.Info, root ast.Node, depth int, f *useFlags) {
	v := localOf(lhs, info)
	if len(x.keepers) == 0 || v == nil || depth >= maxAliasDepth || !x.holdsParts(v.Type()) {
		return
	}
	f.mergeKept(x.usesOf(v, root, info, depth+1))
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
			if !ok || !x.holdsParts(v.Type()) {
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
	// others are the branches that do not run when this one has: the
	// `else` of an `if`, the later cases of a `switch`.
	others []span
}

type span struct{ from, to token.Pos }

// taken tells that a variable was given what from has, or a part of it. in
// is the `range` that gives it another part in every turn: it is one of its
// variables, or was taken out by one (ownElements).
type taken struct {
	from *types.Var
	in   *ast.RangeStmt
}

// takenFrom are the variables of a function that have a slice or map which
// another one had: `m := groups[k]`, `seen := m`, `for _, m := range
// groups`.
func (x *extractor) takenFrom(body ast.Node, info *types.Info) map[*types.Var][]taken {
	found := map[*types.Var][]taken{}
	var uses *localUses
	link := func(lhs, rhs ast.Expr, in *ast.RangeStmt) {
		v := localOf(lhs, info)
		if v == nil {
			return
		}
		if to, ok := unparen(rhs).(*ast.UnaryExpr); (!ok || to.Op != token.AND) && !x.holdsParts(v.Type()) {
			return // but for `n := &items[0].n`
		}
		for {
			switch e := rhs.(type) {
			case *ast.ParenExpr:
				rhs = e.X
				continue
			case *ast.StarExpr:
				rhs = e.X
				continue
			case *ast.IndexExpr:
				if in == nil && localOf(e.X, info) != nil {
					if uses == nil {
						uses = x.usesInBody(body, info)
					}
					in = uses.ownElements(e)
				}
				rhs = e.X
				continue
			case *ast.SliceExpr:
				rhs = e.X
				continue
			case *ast.UnaryExpr: // `p := &cfg`
				rhs = e.X
				continue
			case *ast.SelectorExpr:
				if sel := info.Selections[e]; sel != nil && sel.Kind() == types.FieldVal {
					rhs = e.X
					continue
				}
			case *ast.CallExpr: // `tags := set(m)`
				if len(e.Args) == 1 && info.Types[e.Fun].IsType() {
					rhs = e.Args[0]
					continue
				}
			}
			break
		}
		if from := localOf(rhs, info); from != nil && from != v {
			found[v] = append(found[v], taken{from, in})
		}
	}
	ast.Inspect(body, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.AssignStmt:
			for i, rhs := range n.Rhs { // the first of `m, ok := groups[k]`
				if i < len(n.Lhs) { // but `m = groups, k` in broken code
					link(n.Lhs[i], rhs, nil)
				}
			}
		case *ast.ValueSpec:
			for i, rhs := range n.Values {
				if i < len(n.Names) {
					link(n.Names[i], rhs, nil)
				}
			}
		case *ast.RangeStmt:
			if n.Value != nil {
				link(n.Value, n.X, n)
			}
		}
		return true
	})
	return found
}

// keptLocals are the places in a function where a slice or map one of its
// variables holds is given to a value package variables may hold, and is
// used again after that, when either of the two changes it. The variables
// that may have the same one (takenFrom) count as one; a use that has
// nothing to do with what was given does not count (touched.meets).
func (x *extractor) keptLocals(fd *ast.FuncDecl, info *types.Info) []token.Pos {
	from := x.takenFrom(fd.Body, info)
	taken := func(v *types.Var) bool { return len(from[v]) > 0 }
	// outside: v, or a variable it was taken from, is declared before start
	// or after end, those of a loop or a function literal (loop is nil).
	var outside func(v *types.Var, start, end token.Pos, loop ast.Node, seen map[*types.Var]bool) bool
	outside = func(v *types.Var, start, end token.Pos, loop ast.Node, seen map[*types.Var]bool) bool {
		if v.Pos() < start || v.Pos() > end {
			return true
		}
		seen[v] = true
		for _, t := range from[v] {
			// Each value a `range` gives is another one.
			if !seen[t.from] && (loop == nil || ast.Node(t.in) != loop) && outside(t.from, start, end, loop, seen) {
				return true
			}
		}
		return false
	}
	// one is the variable that stands for all that may have the same.
	one := map[*types.Var]*types.Var{}
	find := func(v *types.Var) *types.Var {
		for one[v] != nil {
			if next := one[one[v]]; next != nil {
				one[v] = next
			}
			v = one[v]
		}
		return v
	}
	for v, all := range from {
		for _, t := range all {
			if a, b := find(v), find(t.from); a != b {
				one[a] = b
			}
		}
	}
	uses := map[*types.Var][]localUse{}
	var stack []ast.Node
	ast.Inspect(fd.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		id, ok := n.(*ast.Ident)
		if !ok {
			return true
		}
		v, ok := info.Uses[id].(*types.Var)
		if !ok || v.IsField() || localOf(id, info) == nil {
			return true
		}
		switch v.Type().Underlying().(type) {
		case *types.Basic, *types.Signature, *types.Interface:
			return true
		}
		u := localUse{v: v, pos: id.Pos()}
		if u.touches, u.of = x.touches(stack, info, taken); u.touches.nothing() {
			return true // `cfg.title`
		}
		// The other names have uses of their own here.
		x.classify(id, stack, info, fd.Body, maxAliasDepth, &u.flags)
		for k, p := range stack {
			switch p := p.(type) {
			case *ast.IfStmt:
				if p.Else != nil && stack[k+1] == p.Body {
					u.others = append(u.others, span{p.Else.Pos(), p.Else.End()})
				}
			case *ast.CaseClause:
				if id.Pos() < p.Colon {
					break // what the case compares with
				}
				if b, ok := p.Body[len(p.Body)-1].(*ast.BranchStmt); !ok || b.Tok != token.FALLTHROUGH {
					u.others = append(u.others, span{p.End(), stack[k-1].End()})
				}
			case *ast.ReturnStmt:
				u.last = true
			case *ast.ForStmt: // `for i, m := 0, map[string]int{}; ..` has one m
				if !u.loop.IsValid() && outside(v, p.Body.Pos(), p.End(), p, map[*types.Var]bool{}) {
					u.loop = p.Pos()
				}
			case *ast.RangeStmt:
				if u.loop.IsValid() {
					break
				}
				if outside(v, p.Pos(), p.End(), p, map[*types.Var]bool{}) {
					u.loop = p.Pos()
				} else if !u.turn.IsValid() && outside(v, p.Pos(), p.End(), nil, map[*types.Var]bool{}) {
					u.turn = p.Pos()
				}
			case *ast.FuncLit:
				u.literal = u.literal || outside(v, p.Pos(), p.End(), nil, map[*types.Var]bool{})
			}
		}
		uses[find(v)] = append(uses[find(v)], u)
		return true
	})
	var recv *types.Var
	changing := false
	if fn, ok := info.Defs[fd.Name].(*types.Func); ok {
		recv = fn.Type().(*types.Signature).Recv()
		changing = recv != nil && x.changing[receiverType(fn.Origin())]
	}
	var found []token.Pos
	for _, all := range uses {
		received := recv != nil && find(all[0].v) == find(recv)
		// By the type of what is given: the uses that have to do with it.
		counted := map[types.Type]*useCounts{}
		at := func(pos token.Pos) int {
			return sort.Search(len(all), func(k int) bool { return all[k].pos >= pos })
		}
		for i, u := range all {
			if !u.flags.kept {
				continue
			}
			c := counted[u.of]
			if c == nil {
				given := &touched{any: true}
				if len(counted) < manyTouched {
					given = x.reached(u.of, true)
				}
				c = countUses(all, given, recv)
				counted[u.of] = c
			}
			later := c.between(i+1, len(all))
			switch {
			case u.last && !u.literal:
				later = done{}
			case u.loop.IsValid():
				later = c.between(at(u.loop), len(all))
			case !u.literal:
				for _, other := range u.others {
					not := c.between(at(other.from), at(other.to))
					later = done{later.used - not.used, later.changed - not.changed}
				}
			}
			if u.turn.IsValid() && !u.loop.IsValid() {
				// `show(groups)` above it, which the next turn runs again.
				t := c.turns[u.turn]
				if t == nil {
					t = &turnCount{upto: at(u.turn)}
					c.turns[u.turn] = t
				}
				for ; t.upto < i; t.upto++ {
					if of := all[t.upto]; of.loop.IsValid() && of.loop <= u.turn {
						t.done = t.done.plus(c.done[t.upto])
					}
				}
				later = later.plus(t.done)
			}
			if received { // the value it is called on still has it then
				later.used++
				if changing {
					later.changed++
				}
			}
			if later.used+c.anytime.used > 0 && (u.flags.keptWritten || later.changed+c.anytime.changed > 0) {
				found = append(found, u.pos)
			}
		}
	}
	return found
}

// done counts the uses that do something with a value and the ones that may
// change it.
type done struct{ used, changed int }

func (d done) plus(o done) done { return done{d.used + o.used, d.changed + o.changed} }

// useCounts is what the uses of some variables do with one thing they have:
// each of them, the ones before each, and the ones in function literals,
// which may run at any time. turns has, by the start of a loop, the ones in
// it so far that may be of what another turn had.
type useCounts struct {
	done, before []done
	anytime      done
	turns        map[token.Pos]*turnCount
}

type turnCount struct {
	done
	upto int
}

func (c *useCounts) between(i, k int) done {
	return done{c.before[k].used - c.before[i].used, c.before[k].changed - c.before[i].changed}
}

// countUses counts the uses that have to do with given. The ones of the
// receiver recv are counted by whoever asks.
func countUses(all []localUse, given *touched, recv *types.Var) *useCounts {
	c := &useCounts{done: make([]done, len(all)), before: make([]done, len(all)+1), turns: map[token.Pos]*turnCount{}}
	for i, u := range all {
		var d done
		if u.touches.meets(given) {
			if (u.flags != useFlags{rebound: true}) {
				d.used = 1
			}
			if u.flags.mutated || u.flags.behind || u.flags.passed || u.flags.addressed || u.flags.keptWritten {
				d.changed = 1
			}
		}
		if u.literal {
			c.anytime = c.anytime.plus(d)
		}
		if u.v == recv {
			d = done{} // see received in keptLocals
		}
		c.done[i] = d
		c.before[i+1] = c.before[i].plus(d)
	}
	return c
}
