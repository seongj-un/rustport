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
	if x.pkgUses == nil {
		x.indexPkgVarUses()
	}
	type hit struct {
		rel string
		pos token.Pos
	}
	var hits []hit
	x.aliasFlags = nil // read again, with all that is known now
	files := map[*ast.File]string{}
	for _, p := range x.m.order {
		for _, f := range p.files {
			files[f.ast] = f.rel
			for _, d := range f.ast.Decls {
				if fd, ok := d.(*ast.FuncDecl); ok && fd.Body != nil {
					for _, pos := range x.keptLocals(fd, p.info) {
						hits = append(hits, hit{f.rel, pos})
					}
				}
			}
		}
	}
	for v, uses := range x.pkgUses {
		if len(uses) == 1 && takenOnce(uses[0].stack) {
			continue // `for _, d := range table { register(&say{d.words}) }`
		}
		flags := make([]useFlags, len(uses))
		written := x.varWritten(v)
		for i, u := range uses {
			x.classify(u.id, u.stack, u.info, u.file, 0, &flags[i])
			written = written || flags[i].behind
		}
		for i, u := range uses {
			f := &flags[i]
			if f.returned && holdsShared(v.Type(), 0) {
				// `return tags`, as a value of such an interface.
				x.keptAs(v.Type(), f)
			}
			if f.kept && (f.keptWritten || written) && !x.stopped(u.stack) {
				hits = append(hits, hit{files[u.file], u.id.Pos()})
			}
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

// takenOnce: the use in stack, from the file down, gives the parts of a
// variable to a local one, by a `range` or as `d := table[0]`, and runs at
// most once: it is in `main` or `init`, and in no loop or literal there.
func takenOnce(stack []ast.Node) bool {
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
	for k, n := range stack {
		switch n := n.(type) {
		case *ast.FuncDecl:
			file, _ := stack[0].(*ast.File)
			main := n.Name.Name == "main" && file != nil && file.Name.Name == "main"
			if n.Recv != nil || !main && n.Name.Name != "init" {
				return false
			}
		case *ast.FuncLit, *ast.ForStmt:
			return false
		case *ast.RangeStmt: // what it goes over is read before the loop
			if stack[k+1] != ast.Node(n.X) {
				return false
			}
		}
	}
	return true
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
	// last: nothing in the function runs after it (`return &add{items}`).
	last bool
	// loop is where the outermost loop around it starts that may give it
	// the same value again: the variable, or what it was taken from, is
	// declared outside of it.
	loop token.Pos
	// literal: in a function literal, which may run at any time, with a
	// value from outside of it.
	literal bool
	// others are the branches that do not run when this one has: the
	// `else` of an `if`, the later cases of a `switch`.
	others []span
}

type span struct{ from, to token.Pos }

// taken tells that a variable was given what from has, or a part of it, by
// the range statement in when it is one of its variables.
type taken struct {
	from *types.Var
	in   *ast.RangeStmt
}

// takenFrom are the variables of a function that have a slice or map which
// another one had: `m := groups[k]`, `seen := m`, `for _, m := range
// groups`.
func (x *extractor) takenFrom(body ast.Node, info *types.Info) map[*types.Var][]taken {
	found := map[*types.Var][]taken{}
	link := func(lhs, rhs ast.Expr, in *ast.RangeStmt) {
		v := localOf(lhs, info)
		if v == nil || !x.holdsParts(v.Type()) {
			return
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

// apart: the use in stack is of a field that shares nothing
// (`cfg.title`), whatever else the variable has.
func apart(stack []ast.Node, info *types.Info) bool {
	cur, _ := stack[len(stack)-1].(ast.Expr)
	field := false
	for i := len(stack) - 2; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
			continue
		case *ast.StarExpr:
			cur = p
			continue
		case *ast.SelectorExpr:
			if sel := info.Selections[p]; p.X == cur && sel != nil && sel.Kind() == types.FieldVal {
				cur, field = p, true
				continue
			}
		}
		break
	}
	t := info.TypeOf(cur)
	if !field || t == nil {
		return false
	}
	_, basic := t.Underlying().(*types.Basic)
	return basic
}

// keptLocals are the places in a function where a slice or map one of its
// variables holds is given to a value package variables may hold, and is
// used again after that, when either of the two changes it. The variables
// that may have the same one (takenFrom) count as one.
func (x *extractor) keptLocals(fd *ast.FuncDecl, info *types.Info) []token.Pos {
	from := x.takenFrom(fd.Body, info)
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
		if apart(stack, info) {
			return true
		}
		u := localUse{v: v, pos: id.Pos()}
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
				if !u.loop.IsValid() && outside(v, p.Pos(), p.End(), p, map[*types.Var]bool{}) {
					u.loop = p.Pos()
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
		// done counts the uses that do something with the value and the
		// ones that may change it; before[i] is for the ones before the
		// i-th.
		type done struct{ used, changed int }
		before := make([]done, len(all)+1)
		var anytime done
		for i, u := range all {
			var d done
			if (u.flags != useFlags{rebound: true}) {
				d.used = 1
			}
			if u.flags.mutated || u.flags.behind || u.flags.passed || u.flags.addressed || u.flags.keptWritten {
				d.changed = 1
			}
			if u.literal {
				anytime = done{anytime.used + d.used, anytime.changed + d.changed}
			}
			if u.v == recv {
				d = done{} // see received below
			}
			before[i+1] = done{before[i].used + d.used, before[i].changed + d.changed}
		}
		between := func(i, k int) done {
			return done{before[k].used - before[i].used, before[k].changed - before[i].changed}
		}
		at := func(pos token.Pos) int {
			return sort.Search(len(all), func(k int) bool { return all[k].pos >= pos })
		}
		for i, u := range all {
			if !u.flags.kept {
				continue
			}
			later := between(i+1, len(all))
			switch {
			case u.last && !u.literal:
				later = done{}
			case u.loop.IsValid():
				later = between(at(u.loop), len(all))
			case !u.literal:
				for _, other := range u.others {
					not := between(at(other.from), at(other.to))
					later = done{later.used - not.used, later.changed - not.changed}
				}
			}
			if received { // the value it is called on still has it then
				later.used++
				if changing {
					later.changed++
				}
			}
			if later.used+anytime.used > 0 && (u.flags.keptWritten || later.changed+anytime.changed > 0) {
				found = append(found, u.pos)
			}
		}
	}
	return found
}
