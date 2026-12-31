package main

import (
	"fmt"
	"go/ast"
	"go/token"
	"go/types"
	"slices"
	"sort"
)

// `for n, g := range groups` gives another element in every turn, but two
// of them may be the same map: `groups := map[string]map[string]int{"x":
// one, "y": one}`. What the function itself puts in groups tells (issue
// #231); of what it was given or got from a function nothing is known.

// putIn is a use of a variable that puts what it has in a part of another
// one, or in a value that is.
type putIn struct {
	id     *ast.Ident
	src    ast.Expr // the part of the variable that is put there
	place  ast.Expr // `groups["x"]`; nil for a new element or a new value
	behind bool     // the place is one that the other variable points at
}

// twice: two elements of v may be, or have, the same slice or map. The
// function puts one thing in two places of v or of what it puts in v, the
// same one in every turn of a loop, or an element of v in another place.
func (s *sameParts) twice(v *types.Var) bool {
	got, known := s.doubled[v]
	if !known && len(s.puts) > 0 {
		got = s.putTwice(v)
		s.doubled[v] = got
	}
	return got
}

// manyPuts is how much is read of one function for twice; what goes beyond
// is taken for the same.
const manyPuts = 1 << 20

func (s *sameParts) putTwice(v *types.Var) bool {
	if s.into == nil {
		s.into = map[*types.Var][]*types.Var{}
		for _, to := range s.getters {
			for _, t := range s.from[to] {
				if !t.part {
					s.into[t.from] = append(s.into[t.from], to)
				}
			}
		}
	}
	// in are the variables whose places are in an element of v: all of
	// them, or (false) only the ones they point at (`g := groups["x"]`).
	in := map[*types.Var]bool{}
	var order, todo []*types.Var
	add := func(v *types.Var, all bool) {
		had, ok := in[v]
		if !ok {
			order = append(order, v)
		}
		if !ok || all && !had {
			in[v] = all
			todo = append(todo, v)
		}
	}
	for add(v, true); len(todo) > 0; {
		one := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if s.read += 1 + len(s.from[one]) + len(s.into[one]) + len(s.puts[one]); s.read > manyPuts {
			return true
		}
		for _, t := range s.from[one] {
			if !t.element || t.in != nil { // but `groups["x"] = rows[0]` puts none of rows
				add(t.from, true)
			}
		}
		for _, to := range s.into[one] {
			add(to, false)
		}
	}
	had := map[string]bool{}
	for _, to := range order {
		for _, p := range s.puts[to] {
			if !in[to] && !p.behind {
				continue
			}
			keys := s.keysOf(p.src)
			var place partKey
			if p.place != nil {
				place = s.uses().partKey(p.place)
			}
			for _, key := range keys {
				if p.place != nil && place.text == key.text {
					continue // `groups[k] = append(groups[k], w)`
				}
				if _, own := in[key.root]; own && key.element || had[key.text] || s.uses().repeats(p, key, place, v) {
					return true
				}
			}
			for _, key := range keys {
				had[key.text] = true
			}
			if s.read += len(keys); s.read > manyPuts {
				return true
			}
		}
	}
	return false
}

// keysOf are what the part src of a variable may be: itself, or what the
// variable was given (`m := one; if big { m = two }`).
func (s *sameParts) keysOf(src ast.Expr) []partKey {
	key := s.uses().partKey(src)
	keys := []partKey{key}
	if key.parts == 0 && key.root != nil {
		for _, e := range s.sets[key.root] {
			keys = append(keys, s.uses().partKey(e))
		}
	}
	return keys
}

// repeats: a loop that starts after v is declared puts the same value in v
// in every turn, and not in the same place.
func (u *localUses) repeats(p putIn, key, place partKey, v *types.Var) bool {
	for n := u.parent[p.id]; n != nil && n.Pos() > v.Pos(); n = u.parent[n] {
		switch n.(type) {
		case *ast.FuncLit:
			return false // it may run once
		case *ast.ForStmt, *ast.RangeStmt:
			if !u.changes(key, n) && (p.place == nil || u.changes(place, n)) {
				return true
			}
		}
	}
	return false
}

// partKey tells two uses of the same part of a variable: `groups["x"]`, or
// g after `g := groups["x"]`.
type partKey struct {
	text  string
	parts int // how many names and indexes text has
	root  *types.Var
	vars  []*types.Var // the variables it is named by
	// element: it is an element of a map, or one with a constant index. Of
	// `all[i], all[j] = all[j], all[i]` it is not known.
	element bool
	// other: it may be another one each time (`rows[next()]`).
	other bool
}

// longKey is how many parts of parts a partKey names.
const longKey = 8

func (u *localUses) partKey(e ast.Expr) partKey { return u.keyAt(e, 0) }

// keyAt is partKey for e, which is as deep in another part.
func (u *localUses) keyAt(e ast.Expr, depth int) partKey {
	if e == nil || depth > longKey {
		return partKey{other: true}
	}
	other := partKey{text: fmt.Sprint("?", e.Pos()), other: true}
	switch p := e.(type) {
	case *ast.ParenExpr:
		return u.keyAt(p.X, depth+1)
	case *ast.StarExpr:
		return u.keyAt(p.X, depth+1)
	case *ast.SliceExpr:
		return u.keyAt(p.X, depth+1)
	case *ast.UnaryExpr:
		if p.Op == token.AND {
			return u.keyAt(p.X, depth+1)
		}
	case *ast.BasicLit:
		return partKey{text: p.Value}
	case *ast.Ident:
		v := localOf(p, u.info)
		if v == nil {
			if obj := u.info.Uses[p]; obj != nil { // a constant, or a package variable
				of, _ := obj.(*types.Var)
				return partKey{text: fmt.Sprint(p.Name, obj.Pos()), other: of != nil}
			}
			return other
		}
		key, known := u.keys[v]
		if !known {
			key = partKey{text: fmt.Sprint(v.Name(), v.Pos()), root: v, vars: []*types.Var{v}}
			u.keys[v] = key
			if len(u.defs[v]) == 1 && len(u.changed(v)) == 0 {
				first, _ := initialOf(u.defs[v][0], u.parent[u.defs[v][0]])
				if got := u.keyAt(first, 0); got.root != nil && got.parts < longKey/2 {
					key = got
				}
			}
			u.keys[v] = key
		}
		return key
	case *ast.SelectorExpr:
		if sel := u.info.Selections[p]; sel != nil && sel.Kind() == types.FieldVal {
			key := u.keyAt(p.X, depth+1)
			key.text += "." + p.Sel.Name
			key.parts++
			return key
		}
	case *ast.IndexExpr:
		key, at := u.keyAt(p.X, depth+1), u.keyAt(p.Index, depth+1)
		_, isMap := typeOf(u.info, p.X).Underlying().(*types.Map)
		key.element = key.element || isMap || u.info.Types[p.Index].Value != nil
		key.text += "[" + at.text + "]"
		key.vars = slices.Concat(key.vars, at.vars)
		key.other = key.other || at.other
		key.parts += at.parts + 1
		return key
	}
	return other
}

// changes: the part key names may be another one in every turn of loop.
func (u *localUses) changes(key partKey, loop ast.Node) bool {
	return key.other || slices.ContainsFunc(key.vars, func(v *types.Var) bool {
		if loop.Pos() <= v.Pos() && v.Pos() < loop.End() {
			return true
		}
		at := u.changed(v)
		k := sort.Search(len(at), func(k int) bool { return at[k] >= loop.Pos() })
		return k < len(at) && at[k] < loop.End()
	})
}

// changed is where v is given another value than its first.
func (u *localUses) changed(v *types.Var) []token.Pos {
	at, known := u.given[v]
	if !known {
		for _, id := range u.of[v] {
			switch p := u.parent[id].(type) {
			case *ast.AssignStmt:
				if slices.Contains(p.Lhs, ast.Expr(id)) {
					at = append(at, id.Pos())
				}
			case *ast.RangeStmt:
				if p.X != ast.Expr(id) {
					at = append(at, id.Pos())
				}
			case *ast.IncDecStmt:
				at = append(at, id.Pos())
			case *ast.UnaryExpr:
				if p.Op == token.AND {
					at = append(at, id.Pos())
				}
			}
		}
		u.given[v] = at
	}
	return at
}

// late: a function literal, or what is given the address of v, may read or
// change v when the function has returned: `defer func() { m["n"]++ }()`
// of a named result m.
func (u *localUses) late(v *types.Var) bool {
	got, known := u.after[v]
	for k := 0; k < len(u.of[v]) && !known && !got; k++ {
		n := ast.Node(u.of[v][k])
		at, ok := u.parent[n].(*ast.UnaryExpr)
		got = ok && at.Op == token.AND
		for ; n != nil && !got; n = u.parent[n] {
			_, lit := n.(*ast.FuncLit)
			got = lit && v.Pos() < n.Pos()
		}
	}
	u.after[v] = got
	return got
}

// usedPart is the part of the variable at the top of stack that is used:
// `groups["x"].items`.
func usedPart(stack []ast.Node) ast.Expr {
	cur := stack[len(stack)-1].(ast.Expr)
	for i := len(stack) - 2; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr, *ast.StarExpr:
		case *ast.IndexExpr:
			if p.X != cur {
				return cur
			}
		case *ast.SliceExpr:
			if p.X != cur {
				return cur
			}
		case *ast.SelectorExpr:
		case *ast.UnaryExpr:
			if p.Op != token.AND {
				return cur
			}
		default:
			return cur
		}
		cur = stack[i].(ast.Expr)
	}
	return cur
}

// isElement: e is a part of a variable, not one itself.
func isElement(e ast.Expr) bool {
	for {
		switch p := e.(type) {
		case *ast.ParenExpr:
			e = p.X
		case *ast.StarExpr:
			e = p.X
		case *ast.SliceExpr:
			e = p.X
		case *ast.UnaryExpr:
			e = p.X
		case *ast.Ident:
			return false
		default:
			return true
		}
	}
}

// findRemembered fills x.remembered: the package variables that a function
// puts what a parameter has in, itself or by a function it gives that to
// (`func remember(m map[string]int) { last = m }`). As in analyzeParams, a
// chain of calls is followed a limited way.
func (x *extractor) findRemembered() {
	x.remembered = map[*types.Var][]*types.Var{}
	read := map[*ast.FuncDecl]bool{}
	for v := range x.usedIn {
		if x.mayShare(v.Type()) && x.varWritten(v) {
			x.eachPkgUse(v, func(_ *codeIndex, _ *ast.Ident, stack []ast.Node) {
				if d, ok := stack[1].(*ast.FuncDecl); ok {
					read[d] = true
				}
			})
		}
	}
	funcs := x.allFuncs()
	var callers map[*types.Func][]*ast.FuncDecl
	for round := 0; round < 20 && len(read) > 0; round++ {
		var grew []*types.Func
		for _, fd := range funcs {
			fn, ok := fd.p.info.Defs[fd.d.Name].(*types.Func)
			if !ok || !read[fd.d] || !x.takesParts(fn) {
				continue
			}
			same, more := x.sameIn(fd.d, fd.p.info), false
			for p := range fn.Type().(*types.Signature).Params().Variables() {
				for _, v := range same.global[same.find(p)] {
					if !slices.Contains(x.remembered[p], v) {
						x.remembered[p] = append(x.remembered[p], v)
						more = true
					}
				}
			}
			if more {
				grew = append(grew, fn)
			}
		}
		if len(grew) > 0 && callers == nil {
			callers = x.callersOf(funcs)
		}
		clear(read)
		for _, fn := range grew {
			for _, d := range callers[fn] {
				read[d] = true
			}
		}
	}
}

// takesParts: a parameter of fn may share something with a package variable.
func (x *extractor) takesParts(fn *types.Func) bool {
	for p := range fn.Type().(*types.Signature).Params().Variables() {
		if x.mayShare(p.Type()) {
			return true
		}
	}
	return false
}

// callersOf are the functions that name each function.
func (x *extractor) callersOf(funcs []funcDecl) map[*types.Func][]*ast.FuncDecl {
	callers := map[*types.Func][]*ast.FuncDecl{}
	for _, fd := range funcs {
		ast.Inspect(fd.d.Body, func(n ast.Node) bool {
			if id, ok := n.(*ast.Ident); ok {
				if fn, ok := fd.p.info.Uses[id].(*types.Func); ok {
					if of := callers[fn.Origin()]; len(of) == 0 || of[len(of)-1] != fd.d {
						callers[fn.Origin()] = append(of, fd.d)
					}
				}
			}
			return true
		})
	}
	return callers
}

// rememberedBy are the package variables that the function call calls puts
// its argument arg in.
func (x *extractor) rememberedBy(call *ast.CallExpr, arg ast.Expr, info *types.Info) (vars []*types.Var) {
	fn := calleeOf(call, info)
	if fn == nil || len(x.remembered) == 0 {
		return nil
	}
	if sig := fn.Origin().Type().(*types.Signature); sig.Params().Len() > 0 {
		if k := slices.Index(call.Args, arg); k >= 0 {
			vars = slices.Clone(x.remembered[paramOf(sig, k)])
		}
	}
	return vars
}
