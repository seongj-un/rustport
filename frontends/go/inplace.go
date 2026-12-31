package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"slices"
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
	// of: this is what the call of an interface's method runs.
	of bool
	// reads are the package variables the body reads. Of the pointers it
	// takes out of a field or a package variable, behind are the types of the
	// ones it goes through and gives of the ones it returns (copied.go).
	// changes are the types of what it assigns to a part of.
	reads         map[*types.Var]bool
	behind, gives map[any]bool // types.Type, or *types.Var for what is in a local one
	changes       map[types.Type]bool
}

// anyLiteral is what the call of a function value calls: every function
// literal and every function or method used as a value.
type anyLiteral struct{}

func mark[K comparable](set *map[K]bool, key K) {
	if *set == nil {
		*set = map[K]bool{}
	}
	(*set)[key] = true
}

// lentMethod is a method that borrows its receiver for as long as it runs.
type lentMethod struct {
	fn  *types.Func
	rel string
	pos token.Pos
}

// checkInPlace stops the methods of inPlaceAgain.
func (x *extractor) checkInPlace() {
	var all []lentMethod
	of := map[*types.TypeName][]*types.Func{}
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
				all = append(all, lentMethod{fn, f.rel, d.Pos()})
				of[receiverType(fn)] = append(of[receiverType(fn)], fn)
			}
		}
	}
	if len(all) == 0 {
		return
	}
	c := &copies{held: map[*types.Var][]types.Type{}, to: map[*types.Var][]*types.Var{}, points: map[types.Type]bool{}}
	a := &again{x: x, copies: c, does: x.whatRuns(c), in: map[*types.TypeName][]*types.TypeName{}, stops: map[*types.Func]bool{}}
	for obj := range x.declFile {
		if name, ok := obj.(*types.TypeName); ok && !name.IsAlias() {
			for _, part := range x.placedIn(name.Type().Underlying()) {
				a.in[part] = append(a.in[part], name)
			}
		}
	}
	a.all = a.graph(nil)
	for t, methods := range of {
		a.check(t, methods)
	}
	for _, m := range all {
		if a.stops[m.fn] {
			x.m.unsupported(m.rel, m.pos, inPlaceAgain)
		}
	}
}

// placedIn are the project's types with a name of which a value of type t
// has a value in it.
func (x *extractor) placedIn(t types.Type) (placed []*types.TypeName) {
	seen := map[types.Type]bool{}
	for todo := []types.Type{t}; len(todo) > 0; {
		t := types.Unalias(todo[len(todo)-1])
		todo = todo[:len(todo)-1]
		if seen[t] || isPointer(t) {
			continue
		}
		seen[t] = true
		if named, ok := t.(*types.Named); !ok {
			todo = append(todo, partsOf(t)...)
		} else if _, own := x.declFile[named.Obj()]; own {
			placed = append(placed, named.Obj())
		}
	}
	return placed
}

// whatRuns reads every function and function literal of the program.
func (x *extractor) whatRuns(c *copies) map[any]*runs {
	does := map[any]*runs{anyLiteral{}: {}}
	values := does[anyLiteral{}]
	for fn, fd := range x.declOf {
		x.bodyRuns(fn, fd.d.Body, fd.p.info, does, values)
		c.read(fd.d, fd.p.info, does[fn], does)
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				if d, ok := d.(*ast.GenDecl); ok && d.Tok == token.VAR { // `var run = func() { .. }`
					x.bodyRuns(d, d, p.info, does, values)
					c.read(d, p.info, does[d], does)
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
				into := &runs{of: true}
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
	run := &runs{}
	does[key] = run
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
					mark(&run.changes, v.Type())
				}
				return
			default:
				return
			}
			if t := info.TypeOf(e); t != nil {
				if ptr, ok := t.Underlying().(*types.Pointer); ok {
					t = ptr.Elem()
				}
				mark(&run.changes, t)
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
				if isPkgVar(obj) {
					mark(&run.reads, obj)
				}
			}
		}
		return true
	})
}

// again finds the methods during which something uses a value of the
// receiver's type, or of one it is in, by another way than the receiver,
// and one of the two changes it. All methods of a type are looked at
// together: with a search from each, the time grew with the cube of the
// source (issue #231).
type again struct {
	x      *extractor
	copies *copies
	does   map[any]*runs
	in     map[*types.TypeName][]*types.TypeName // what has each type in place
	all    callers
	stops  map[*types.Func]bool
	// apart is the graph in which a command that one package variable alone
	// has runs only where that variable is read, only those commands
	// (apart.go); both are nil until a type asks for them.
	apart callers
	only  map[*types.TypeName]*types.Var
}

// callers are the bodies that run each one. A package variable is one too,
// which runs the commands that it alone has.
type callers map[any][]any

func (a *again) graph(only map[*types.TypeName]*types.Var) callers {
	to := callers{}
	for body, run := range a.does {
		for _, callee := range run.calls {
			if fn, ok := callee.(*types.Func); ok && run.of && only[receiverType(fn)] != nil {
				continue
			}
			to[callee] = append(to[callee], body)
		}
		if only != nil {
			for v := range run.reads {
				to[v] = append(to[v], body)
			}
		}
	}
	for fn := range a.x.declOf {
		if v := only[receiverType(fn)]; v != nil {
			to[fn] = append(to[fn], v)
		}
	}
	return to
}

// reaching are the bodies that are one of from or run one of them.
func (to callers) reaching(from []any) map[any]bool {
	found := map[any]bool{}
	for todo := slices.Clone(from); len(todo) > 0; {
		body := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if !found[body] {
			found[body] = true
			todo = append(todo, to[body]...)
		}
	}
	return found
}

// manyApart is how many package variables with a value of one type are
// told apart.
const manyApart = 16

func (a *again) check(name *types.TypeName, methods []*types.Func) {
	x := a.x
	// around are the types whose borrow is one of the value of the type in it.
	around := map[*types.TypeName]bool{name: true}
	for todo := []*types.TypeName{name}; len(todo) > 0; {
		inner := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		for _, outer := range a.in[inner] {
			if !around[outer] {
				around[outer] = true
				todo = append(todo, outer)
			}
		}
	}
	var has func(t types.Type) *found
	parts := map[types.Type]*found{}
	has = func(t types.Type) *found {
		t = types.Unalias(t)
		if got := parts[t]; got != nil {
			return got
		}
		got := &found{}
		parts[t] = got
		if named, ok := t.(*types.Named); ok {
			got.placed = around[named.Obj()]
			got.outer = got.placed && named.Obj() != name
			if namesParts(t) {
				return got
			}
		}
		for _, inner := range partsOf(t) {
			in := has(inner)
			got.placed = got.placed || in.placed && !isPointer(t)
			got.pointed = got.pointed || in.pointed || in.placed && isPointer(t)
			got.outer = got.outer || in.outer
		}
		return got
	}
	// through: something of a set of runs goes through such a pointer.
	through := func(is func(*found) bool) func(set map[any]bool) bool {
		having := a.copies.having(func(t types.Type) bool { return is(has(t)) })
		return func(set map[any]bool) bool {
			for from := range set {
				switch from := from.(type) {
				case *types.Var:
					if having[from] {
						return true
					}
				case types.Type:
					if is(has(from)) {
						return true
					}
				}
			}
			return false
		}
	}
	pointed := through(func(f *found) bool { return f.pointed })
	pointedOut := through(func(f *found) bool { return f.pointed && f.outer })
	var vars []*types.Var
	seen := map[*types.Var]bool{}
	var behind, changed, read []any
	for body, run := range a.does {
		if pointed(run.behind) || pointed(run.gives) {
			behind = append(behind, body)
		}
		fn, ok := body.(*types.Func)
		change := ok && x.facts.writes[fn] && around[receiverType(fn)]
		for t := range run.changes {
			change = change || has(t).placed
		}
		if change {
			changed = append(changed, body)
		}
		reads := false
		for v := range run.reads {
			if has(v.Type()).placed {
				reads = true
				if !seen[v] {
					seen[v] = true
					vars = append(vars, v)
				}
			}
		}
		if reads {
			read = append(read, body)
		}
	}
	// stopped are the methods that stop in the graph to. The value one is
	// called on may be in each of these package variables, or in none; with
	// no list, it may be in any that has one.
	stopped := func(to callers, each []*types.Var) (all []*types.Func) {
		byPointer, changes := to.reaching(behind), to.reaching(changed)
		type context struct {
			v    *types.Var
			used map[any]bool
		}
		contexts := []context{{nil, nil}}
		if each == nil {
			contexts[0].used = to.reaching(read)
		}
		for _, v := range each {
			c := context{v: v}
			if has(v.Type()).placed {
				var from []any
				for body, run := range a.does {
					if run.reads[v] {
						from = append(from, body)
					}
				}
				c.used = to.reaching(from)
			}
			contexts = append(contexts, c)
		}
		for _, fn := range methods {
			run := a.does[fn]
			if run == nil {
				continue
			}
			// What it returns is used when it no longer runs. In one that
			// calls nothing, a pointer to its own type is one to the receiver
			// only where that points to itself. One to a type that this one
			// is in is taken for the value around the receiver.
			used := pointedOut(run.behind) || len(run.calls) > 0 && pointed(run.behind) ||
				slices.ContainsFunc(run.calls, func(callee any) bool { return byPointer[callee] })
			if slices.ContainsFunc(contexts, func(c context) bool {
				return (used || c.used[fn] || c.v != nil && (byPointer[c.v] || c.used[c.v])) &&
					(x.facts.writes[fn] || changes[fn] || c.v != nil && changes[c.v])
			}) {
				all = append(all, fn)
			}
		}
		return all
	}
	methods = stopped(a.all, nil)
	if len(methods) > 0 && len(vars) > 1 && len(vars) <= manyApart {
		if a.only == nil {
			a.only = x.keptApart()
			a.apart = a.graph(a.only)
		}
		if len(a.only) > 0 {
			for _, v := range a.only {
				if !seen[v] {
					seen[v] = true
					vars = append(vars, v)
				}
			}
			methods = stopped(a.apart, vars)
		}
	}
	for _, fn := range methods {
		a.stops[fn] = true
	}
}

// found is what a value of some type has of the types asked about: one in
// it, or a pointer to one.
type found struct {
	placed, pointed bool
	outer           bool // that one is of a type that the type is in
}
