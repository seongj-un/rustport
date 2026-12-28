package main

import (
	"go/ast"
	"go/token"
	"go/types"
)

// inPlaceAgain: Go has a method of a registry run and lets the command it
// calls use the registry again. Rust borrows the value for as long as the
// method runs, so one of the two that changes it ends the program with
// `RefCell already borrowed`. A method of a type behind a `go::Ptr` takes
// the pointer instead (Gen::lent in go_rules.rs); a registry that is a
// variable itself (`var reg Registry`) or a field (`app.commands`) has no
// pointer to give (issue #231).
const inPlaceAgain = "registry that is not behind a pointer, used again while one of its methods runs, which one of them changes"

// lendable: the rules have a `go::Ptr` for every value of type t whose
// methods may run while they use a registry: a package variable, a shared
// interface or a returned pointer that something keeps, and none in a
// value of another type.
func (x *extractor) lendable(t *types.TypeName) bool {
	return !x.inPlace[t] && (x.registered[t] || x.keptTypes[t] || x.pointedAt[t])
}

// runs is what one function or function literal does while it runs, as far
// as it matters for inPlaceAgain. What a literal in it does counts for it,
// for who calls that is not known.
type runs struct {
	calls []any // *types.Func, *ast.FuncLit, or anyLiteral
	// uses are the types with a value that a package variable the body
	// reads has in it or a field it reads is a pointer to, changes the
	// types of what it assigns to a part of.
	uses, changes map[*types.TypeName]bool
}

// anyLiteral is what the call of a function value calls: every function
// literal and every function or method used as a value.
type anyLiteral struct{}

// checkInPlace stops the methods of inPlaceAgain.
func (x *extractor) checkInPlace() {
	var does map[any]*runs
	in := map[*types.TypeName][]*types.TypeName{} // what has each type in place
	arounds := map[*types.TypeName]map[*types.TypeName]bool{}
	// around are the types whose borrow is one of the t in it.
	around := func(t *types.TypeName) map[*types.TypeName]bool {
		if all := arounds[t]; all != nil {
			return all
		}
		all := map[*types.TypeName]bool{t: true}
		for todo := []*types.TypeName{t}; len(todo) > 0; {
			inner := todo[len(todo)-1]
			todo = todo[:len(todo)-1]
			for _, outer := range in[inner] {
				if !all[outer] {
					all[outer] = true
					todo = append(todo, outer)
				}
			}
		}
		arounds[t] = all
		return all
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				d, ok := d.(*ast.FuncDecl)
				if !ok {
					continue
				}
				fn, ok := p.info.Defs[d.Name].(*types.Func)
				if !ok || !x.byEffect(fn) || x.lendable(receiverType(fn)) {
					continue
				}
				if does == nil {
					does = x.whatRuns()
					for obj := range x.declFile {
						if name, ok := obj.(*types.TypeName); ok && !name.IsAlias() {
							placed, _ := x.placedIn(name.Type().Underlying())
							for _, part := range placed {
								in[part] = append(in[part], name)
							}
						}
					}
				}
				if x.usedAgain(fn, around(receiverType(fn)), does) {
					x.m.unsupported(f.rel, d.Pos(), inPlaceAgain)
				}
			}
		}
	}
}

// placedIn are the project's types with a name of which a value of type t
// has a value in it, and the ones it has a pointer to.
func (x *extractor) placedIn(t types.Type) (placed, pointed []*types.TypeName) {
	type part struct {
		t      types.Type
		behind bool
	}
	seen := map[part]bool{}
	for todo := []part{{t, false}}; len(todo) > 0; {
		p := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if p.t = types.Unalias(p.t); seen[p] {
			continue
		}
		seen[p] = true
		if named, ok := p.t.(*types.Named); !ok {
			for _, inner := range partsOf(p.t) {
				todo = append(todo, part{inner, p.behind || isPointer(p.t)})
			}
		} else if _, own := x.declFile[named.Obj()]; own && p.behind {
			pointed = append(pointed, named.Obj())
		} else if own {
			placed = append(placed, named.Obj())
		}
	}
	return placed, pointed
}

// whatRuns reads every function and function literal of the program.
func (x *extractor) whatRuns() map[any]*runs {
	does := map[any]*runs{anyLiteral{}: {}}
	values := does[anyLiteral{}]
	for fn, fd := range x.declOf {
		x.bodyRuns(fn, fd.d.Body, fd.p.info, does, values)
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				if d, ok := d.(*ast.GenDecl); ok && d.Tok == token.VAR { // `var run = func() { .. }`
					x.bodyRuns(d, d, p.info, does, values)
				}
			}
		}
	}
	// What an interface's method runs.
	for _, run := range does {
		for _, callee := range run.calls {
			m, ok := callee.(*types.Func)
			if !ok || does[m] != nil {
				continue
			}
			if recv := m.Type().(*types.Signature).Recv(); recv == nil || !types.IsInterface(recv.Type()) {
				continue
			}
			if iface := x.declaredIn(m); iface != nil {
				into := &runs{}
				for _, fn := range x.implementers(iface, m) {
					into.calls = append(into.calls, fn)
				}
				does[m] = into
			}
		}
	}
	return does
}

// bodyRuns fills does[key] from body, and does of the literals in it.
func (x *extractor) bodyRuns(key any, body ast.Node, info *types.Info, does map[any]*runs, values *runs) {
	run := &runs{uses: map[*types.TypeName]bool{}, changes: map[*types.TypeName]bool{}}
	does[key] = run
	add := func(set map[*types.TypeName]bool, names []*types.TypeName) {
		for _, name := range names {
			set[name] = true
		}
	}
	// change notes what has the place e in it (`app.title = "a"`).
	change := func(e ast.Expr) {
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
				if info.Selections[p] == nil {
					e = p.Sel
					continue
				}
				e = p.X
			case *ast.Ident:
				if v, ok := info.Uses[p].(*types.Var); ok && isPkgVar(v) {
					placed, _ := x.placedIn(v.Type())
					add(run.changes, placed)
				}
				return
			default:
				return
			}
			if t := info.TypeOf(e); t != nil {
				if ptr, ok := t.Underlying().(*types.Pointer); ok {
					t = ptr.Elem()
				}
				placed, _ := x.placedIn(t)
				add(run.changes, placed)
			}
		}
	}
	called := map[*ast.Ident]bool{}
	ast.Inspect(body, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncLit:
			x.bodyRuns(n, n.Body, info, does, values)
			run.calls = append(run.calls, n)
			values.calls = append(values.calls, n)
			return false
		case *ast.CallExpr:
			switch builtinName(n, info) {
			case "delete", "clear", "copy":
				if len(n.Args) > 0 {
					change(n.Args[0])
				}
			case "":
				if tv := info.Types[n.Fun]; tv.IsType() {
					break
				}
				switch e := unparen(n.Fun).(type) {
				case *ast.Ident:
					called[e] = true
				case *ast.SelectorExpr:
					called[e.Sel] = true
				}
				if calleeOf(n, info) == nil {
					run.calls = append(run.calls, anyLiteral{})
				}
			}
		case *ast.AssignStmt:
			if n.Tok != token.DEFINE {
				for _, l := range n.Lhs {
					change(l)
				}
			}
		case *ast.IncDecStmt:
			change(n.X)
		case *ast.RangeStmt:
			if n.Tok == token.ASSIGN {
				change(n.Key)
				change(n.Value)
			}
		case *ast.UnaryExpr:
			if n.Op == token.AND {
				change(n.X)
			}
		case *ast.Ident:
			switch obj := info.Uses[n].(type) {
			case *types.Func:
				run.calls = append(run.calls, obj.Origin())
				if !called[n] {
					values.calls = append(values.calls, obj.Origin())
				}
			case *types.Var:
				placed, pointed := x.placedIn(obj.Type())
				if isPkgVar(obj) {
					add(run.uses, placed)
				}
				if isPkgVar(obj) || obj.IsField() {
					add(run.uses, pointed)
				}
			}
		}
		return true
	})
}

// usedAgain: while method fn runs, something uses a value of one of the
// types around by another way than the receiver, and one of the two
// changes it.
func (x *extractor) usedAgain(fn *types.Func, around map[*types.TypeName]bool, does map[any]*runs) bool {
	hits := func(set map[*types.TypeName]bool) bool {
		for t := range set {
			if around[t] {
				return true
			}
		}
		return false
	}
	used, changed := false, x.facts.writes[fn]
	seen := map[any]bool{fn: true}
	for todo := []any{fn}; len(todo) > 0 && !(used && changed); {
		body := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if m, ok := body.(*types.Func); ok && m != fn && x.facts.writes[m] && around[receiverType(m)] {
			changed = true
		}
		run := does[body]
		if run == nil {
			continue
		}
		used = used || hits(run.uses)
		changed = changed || hits(run.changes)
		for _, callee := range run.calls {
			if !seen[callee] {
				seen[callee] = true
				todo = append(todo, callee)
			}
		}
	}
	return used && changed
}
