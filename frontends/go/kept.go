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

// checkKept stops at a slice or map given to a value that package
// variables may hold when other code has it too and one of the two changes
// it (`var commands = map[string]Command{"add": addCmd{items}, "count":
// countCmd{items}}`, where `add` writes `c.items[a]++`): in Rust each has
// a copy of its own, and the change would not show in the other (review of
// PR #176). For a package variable or a receiver that is wherever it is
// given; for a parameter or a local variable, when it is used after that.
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
		for _, u := range uses {
			var f useFlags
			x.classify(u.id, u.stack, u.info, u.file, 0, &f)
			if f.returned && holdsShared(v.Type(), 0) {
				// `return tags`, as a value of such an interface.
				x.keptAs(v.Type(), &f)
			}
			if f.kept && (f.keptWritten || x.varWritten(v)) && !x.stopped(u.stack) {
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
	pos   token.Pos
	flags useFlags
	// last: nothing in the function runs after it (`return &add{items}`).
	last bool
	// loop is where the outermost loop around it starts that the variable
	// is declared outside of: what is in it may run again.
	loop token.Pos
	// literal: in a function literal, which may run at any time.
	literal bool
	// others are the branches that do not run when this one has: the
	// `else` of an `if`, the later cases of a `switch`.
	others []span
}

type span struct{ from, to token.Pos }

// keptLocals are the places in a function where a slice or map one of its
// variables holds is given to a value package variables may hold, and is
// used again after that, when either of the two changes it.
func (x *extractor) keptLocals(fd *ast.FuncDecl, info *types.Info) []token.Pos {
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
		u := localUse{pos: id.Pos()}
		x.classify(id, stack, info, fd.Body, 0, &u.flags)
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
			case *ast.ForStmt, *ast.RangeStmt:
				if !u.loop.IsValid() && v.Pos() < p.Pos() {
					u.loop = p.Pos()
				}
			case *ast.FuncLit:
				if v.Pos() < p.Pos() || v.Pos() > p.End() {
					u.literal = true
				}
			}
		}
		uses[v] = append(uses[v], u)
		return true
	})
	recv, _ := info.Defs[fd.Name].(*types.Func)
	var found []token.Pos
	for v, all := range uses {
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
			if u.flags.mutated || u.flags.passed || u.flags.addressed || u.flags.keptWritten {
				d.changed = 1
			}
			before[i+1] = done{before[i].used + d.used, before[i].changed + d.changed}
			if u.literal {
				anytime = done{anytime.used + d.used, anytime.changed + d.changed}
			}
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
			case recv != nil && v == recv.Type().(*types.Signature).Recv():
				// The value it is called on still has it after the call.
				later = done{used: 1}
				if x.changing[receiverType(recv.Origin())] {
					later.changed = 1
				}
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
			if later.used+anytime.used > 0 && (u.flags.keptWritten || later.changed+anytime.changed > 0) {
				found = append(found, u.pos)
			}
		}
	}
	return found
}
