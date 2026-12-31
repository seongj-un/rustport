package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"slices"
)

// ownElements: every turn of the loop that gives k its value takes another
// element out of g with `g[k]`, one that no other element of g shares
// anything with. The loop is returned; nil when that is not known.
//
//	for _, k := range keys { ws := groups[k]; .. }
//
// k is a key or an index of a `range`, or the value of one over keys that
// were gathered once each (onceEach), and g a variable of the function
// whose elements are all made for their places.
func (u *localUses) ownElements(at *ast.IndexExpr) *ast.RangeStmt {
	g, k := localOf(at.X, u.info), localOf(at.Index, u.info)
	if g == nil || k == nil {
		return nil
	}
	loop, known := u.loops[k]
	if !known {
		loop = u.loopOf(k)
		u.loops[k] = loop
	}
	if loop == nil {
		return nil
	}
	made, known := u.made[g]
	if !known {
		made = u.madeInPlace(g)
		u.made[g] = made
	}
	if !made {
		return nil
	}
	return loop
}

// loopOf is the `range` that gives k another value in every turn, or nil.
func (u *localUses) loopOf(k *types.Var) *ast.RangeStmt {
	if len(u.defs[k]) != 1 || !u.onlyRead(k) {
		return nil
	}
	loop, ok := u.parent[u.defs[k][0]].(*ast.RangeStmt)
	if !ok || loop.Tok != token.DEFINE {
		return nil
	}
	if localOf(loop.Key, u.info) == k {
		if t := u.info.TypeOf(loop.X); t == nil || !onceEachKey(t) || deletes(loop.Body, u.info) {
			return nil
		}
	} else if !u.onceEach(loop.X) {
		return nil
	}
	return loop
}

// onceEachKey: a `range` over a t gives every key or index once.
func onceEachKey(t types.Type) bool {
	switch t := t.Underlying().(type) {
	case *types.Map, *types.Slice, *types.Array:
		return true
	case *types.Basic:
		return t.Info()&(types.IsInteger|types.IsString) != 0
	}
	return false
}

// deletes: a key that is deleted and put back may come again.
func deletes(body ast.Node, info *types.Info) (found bool) {
	ast.Inspect(body, func(n ast.Node) bool {
		if call, ok := n.(*ast.CallExpr); ok && (builtinName(call, info) == "delete" || builtinName(call, info) == "clear") {
			found = true
		}
		return !found
	})
	return found
}

// localUses are the uses of the variables of one function's body, the names
// that declare them, and what every node is in: one map for all the uses,
// which may be deep in one long expression. loops, once, made, keys, given
// and after hold what loopOf, onceEach, madeInPlace, partKey, changed and
// late found.
type localUses struct {
	x        *extractor
	info     *types.Info
	parent   map[ast.Node]ast.Node
	of, defs map[*types.Var][]*ast.Ident
	loops    map[*types.Var]*ast.RangeStmt
	once     map[*types.Var]bool
	made     map[*types.Var]bool
	keys     map[*types.Var]partKey
	given    map[*types.Var][]token.Pos
	after    map[*types.Var]bool
}

func (x *extractor) usesInBody(body ast.Node, info *types.Info) *localUses {
	u := &localUses{x, info, map[ast.Node]ast.Node{}, map[*types.Var][]*ast.Ident{}, map[*types.Var][]*ast.Ident{}, map[*types.Var]*ast.RangeStmt{}, map[*types.Var]bool{}, map[*types.Var]bool{}, map[*types.Var]partKey{}, map[*types.Var][]token.Pos{}, map[*types.Var]bool{}}
	var stack []ast.Node
	ast.Inspect(body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		if len(stack) > 0 {
			u.parent[n] = stack[len(stack)-1]
		}
		stack = append(stack, n)
		if id, ok := n.(*ast.Ident); ok {
			if v, ok := info.Uses[id].(*types.Var); ok && !v.IsField() {
				u.of[v] = append(u.of[v], id)
			} else if v, ok := info.Defs[id].(*types.Var); ok {
				u.defs[v] = append(u.defs[v], id)
			}
		}
		return true
	})
	return u
}

// onlyRead: v is a number, a string or a boolean, and no use of it gives it
// another value.
func (u *localUses) onlyRead(v *types.Var) bool {
	if _, basic := v.Type().Underlying().(*types.Basic); !basic {
		return false
	}
	for _, id := range u.of[v] {
		if !u.read(id) {
			return false
		}
	}
	return true
}

// read: e is not given another value.
func (u *localUses) read(e ast.Expr) bool {
	switch p := u.parent[e].(type) {
	case *ast.AssignStmt:
		return !slices.Contains(p.Lhs, e)
	case *ast.RangeStmt:
		return p.X == e
	case *ast.UnaryExpr:
		return p.Op != token.AND
	case *ast.IncDecStmt, *ast.ParenExpr, *ast.SelectorExpr:
		return false
	}
	return true
}

// keysOf: e is `maps.Keys(m)`, every key of a map once.
func keysOf(e ast.Expr, info *types.Info) bool {
	call, ok := unparen(e).(*ast.CallExpr)
	if !ok || len(call.Args) != 1 {
		return false
	}
	fn := calleeOf(call, info)
	return fn != nil && stdKey(fn) == "maps.Keys"
}

// ordersStd are the standard functions that only put the elements of their
// first argument in another order.
var ordersStd = map[string]bool{
	"sort.Strings": true, "sort.Ints": true, "sort.Float64s": true, "sort.Slice": true,
	"sort.SliceStable": true, "slices.Sort": true, "slices.SortFunc": true,
	"slices.SortStableFunc": true, "slices.Reverse": true,
}

// onceEach: e is a slice with no value twice, keys of a map:
// `slices.Sorted(maps.Keys(m))`, or a variable of the function that is given
// that, or that starts empty and gets each key of one `range` over a map.
// Nothing else may be done with the variable but to order and read it.
func (u *localUses) onceEach(e ast.Expr) bool {
	info := u.info
	gathered := func(e ast.Expr) bool {
		call, ok := unparen(e).(*ast.CallExpr)
		if !ok || len(call.Args) == 0 {
			return false
		}
		fn := calleeOf(call, info)
		if fn == nil {
			return false
		}
		switch stdKey(fn) {
		case "slices.Sorted", "slices.Collect", "slices.SortedFunc", "slices.SortedStableFunc":
			return keysOf(call.Args[0], info)
		}
		return false
	}
	if gathered(e) {
		return true
	}
	v := localOf(e, info)
	if v == nil {
		return false
	}
	once, known := u.once[v]
	if !known {
		once = u.gathersOnce(v, gathered)
		u.once[v] = once
	}
	return once
}

// gathersOnce is onceEach for a variable; gathered tells of a value that it
// is a slice of all the keys.
func (u *localUses) gathersOnce(v *types.Var, gathered func(ast.Expr) bool) bool {
	info := u.info
	if len(u.defs[v]) != 1 {
		return false
	}
	def := u.defs[v][0]
	first, empty := initialOf(def, u.parent[def])
	full := first != nil && gathered(first)
	if !full && !empty && !startsEmpty(first, info) {
		return false
	}
	filled := false
	for _, at := range u.of[v] {
		id := ast.Expr(at)
		switch p := u.parent[at].(type) {
		case *ast.AssignStmt: // `keys = append(keys, k)`
			if len(p.Lhs) != 1 || p.Lhs[0] != id || p.Tok != token.ASSIGN || full || filled || !u.appendsKey(p, v, def) {
				return false
			}
			filled = true
		case *ast.CallExpr:
			switch name := builtinName(p, info); {
			case name == "len" || name == "cap":
			case name == "append" && p.Args[0] == id:
				if to, ok := u.parent[p].(*ast.AssignStmt); !ok || localOf(to.Lhs[0], info) != v {
					return false
				}
			case name != "":
				return false
			default:
				fn := calleeOf(p, info)
				if fn == nil || !u.x.stdPkg(fn.Pkg()) || p.Args[0] != id || !ordersStd[stdKey(fn)] {
					return false
				}
			}
		case *ast.RangeStmt:
			if p.X != id {
				return false
			}
		case *ast.IndexExpr: // `keys[i] < keys[j]`
			if p.X != id || !u.read(p) {
				return false
			}
		default:
			return false
		}
	}
	return true
}

// initialOf is the value the variable is declared with by id in the
// statement in; empty when it has none (`var keys []string`).
func initialOf(id *ast.Ident, in ast.Node) (first ast.Expr, empty bool) {
	switch p := in.(type) {
	case *ast.AssignStmt:
		for i, l := range p.Lhs {
			if l == ast.Expr(id) && len(p.Rhs) == len(p.Lhs) {
				return p.Rhs[i], false
			}
		}
	case *ast.ValueSpec:
		for i, name := range p.Names {
			if name == id && len(p.Values) == len(p.Names) {
				return p.Values[i], false
			}
		}
		return nil, len(p.Values) == 0
	}
	return nil, false
}

// startsEmpty: e is `[]string{}`, `make([]string, 0, n)` or nil.
func startsEmpty(e ast.Expr, info *types.Info) bool {
	switch e := e.(type) {
	case *ast.CompositeLit:
		return len(e.Elts) == 0
	case *ast.CallExpr:
		if builtinName(e, info) != "make" || len(e.Args) < 2 {
			return false
		}
		n := info.Types[e.Args[1]].Value
		return n != nil && n.ExactString() == "0"
	}
	return e != nil && isNil(e, info)
}

// appendsKey: the assignment to gives v, which def declares, `append(v, k)`
// with the key k of a `range` over a map that runs at most once for each v,
// and appends at most once a turn.
func (u *localUses) appendsKey(to *ast.AssignStmt, v *types.Var, def *ast.Ident) bool {
	info := u.info
	call, ok := to.Rhs[0].(*ast.CallExpr)
	if !ok || builtinName(call, info) != "append" || len(call.Args) != 2 || call.Ellipsis.IsValid() || localOf(call.Args[0], info) != v {
		return false
	}
	k := localOf(call.Args[1], info)
	if k == nil || !u.onlyRead(k) {
		return false
	}
	around := map[ast.Node]bool{}
	for n := u.parent[def]; n != nil; n = u.parent[n] {
		around[n] = true
	}
	seen := false
	for n := ast.Node(to); n != nil; n = u.parent[n] {
		if around[n] {
			return seen // both are in this
		}
		switch p := n.(type) {
		case *ast.FuncLit, *ast.ForStmt:
			return false
		case *ast.RangeStmt:
			t := info.TypeOf(p.X)
			if seen || t == nil || p.Key == nil || localOf(p.Key, info) != k || p.Tok != token.DEFINE || deletes(p.Body, info) {
				return false
			}
			if _, ok := t.Underlying().(*types.Map); !ok && !keysOf(p.X, info) {
				return false
			}
			seen = true
		}
	}
	return false
}

// madeInPlace: g is a variable of the function, a map or slice whose
// elements are maps or slices that are made where they are put in it
// (`map[string]int{}`, `append(g[k], word)`), so no two of them share
// anything. They have none in them, for two could get the same one later
// (`g["a"].items = m`, `g["a"]["x"] = m`). A function that gets g could put
// one in two places.
func (u *localUses) madeInPlace(g *types.Var) bool {
	info := u.info
	if len(u.defs[g]) != 1 {
		return false
	}
	ofParts := func(t types.Type) bool {
		switch t.Underlying().(type) {
		case *types.Map, *types.Slice:
			return true
		}
		return false
	}
	if t := g.Type(); !ofParts(t) || !ofParts(elemType(t)) || u.x.mayShare(elemType(elemType(t))) {
		return false
	}
	def := u.defs[g][0]
	if first, empty := initialOf(def, u.parent[def]); !empty && (first == nil || !madeHere(first, info)) {
		return false
	}
	for _, at := range u.of[g] {
		id := ast.Expr(at)
		switch p := u.parent[at].(type) {
		case *ast.CallExpr:
			switch builtinName(p, info) {
			case "len", "cap", "delete":
			case "append": // `g = append(g, []string{w})`
				to, ok := u.parent[p].(*ast.AssignStmt)
				if !ok || p.Args[0] != id || len(to.Lhs) != 1 || localOf(to.Lhs[0], info) != g {
					return false
				}
			default:
				if !keysOf(p, info) {
					return false
				}
			}
		case *ast.AssignStmt: // of g itself
			if len(p.Lhs) != 1 || p.Lhs[0] != id {
				return false
			}
			call, ok := p.Rhs[0].(*ast.CallExpr)
			if !ok || builtinName(call, info) != "append" {
				if !madeHere(p.Rhs[0], info) {
					return false
				}
				continue
			}
			if len(call.Args) == 0 || localOf(call.Args[0], info) != g || call.Ellipsis.IsValid() {
				return false
			}
			for _, arg := range call.Args[1:] {
				if !madeHere(arg, info) {
					return false
				}
			}
		case *ast.RangeStmt:
			if p.X != id {
				return false
			}
		case *ast.IndexExpr:
			if p.X != id {
				return false
			}
			switch to := u.parent[p].(type) {
			case *ast.AssignStmt:
				for i, l := range to.Lhs {
					if l == ast.Expr(p) && (len(to.Lhs) != len(to.Rhs) || !madeFor(p, to.Rhs[i], info)) {
						return false
					}
				}
			case *ast.RangeStmt: // `for _, g[k] = range others`
				if to.X != ast.Expr(p) {
					return false
				}
			case *ast.UnaryExpr:
				if to.Op == token.AND {
					return false
				}
			case *ast.ParenExpr:
				return false
			}
		default:
			return false
		}
	}
	return true
}

// madeFor: e is made for the element at: a new value, or `append(at, ..)`.
func madeFor(at *ast.IndexExpr, e ast.Expr, info *types.Info) bool {
	call, ok := e.(*ast.CallExpr)
	if !ok || builtinName(call, info) != "append" {
		return madeHere(e, info)
	}
	if len(call.Args) == 0 {
		return false
	}
	old, ok := call.Args[0].(*ast.IndexExpr)
	if !ok || !sameName(old.X, at.X, info) || !sameName(old.Index, at.Index, info) {
		return false
	}
	for _, arg := range call.Args[1:] {
		if t := info.TypeOf(arg); !madeHere(arg, info) && (!call.Ellipsis.IsValid() || t == nil || !plainElements(t)) {
			return false
		}
	}
	return true
}

// sameName: a and b are the same expression, which gives the same value
// both times: a name, a constant, or a part of one of them.
func sameName(a, b ast.Expr, info *types.Info) bool {
	switch a := a.(type) {
	case *ast.Ident:
		b, ok := b.(*ast.Ident)
		return ok && info.Uses[a] != nil && info.Uses[a] == info.Uses[b]
	case *ast.BasicLit:
		b, ok := b.(*ast.BasicLit)
		return ok && a.Value == b.Value
	case *ast.SelectorExpr:
		b, ok := b.(*ast.SelectorExpr)
		return ok && a.Sel.Name == b.Sel.Name && sameName(a.X, b.X, info)
	case *ast.IndexExpr:
		b, ok := b.(*ast.IndexExpr)
		return ok && sameName(a.X, b.X, info) && sameName(a.Index, b.Index, info)
	case *ast.SliceExpr:
		b, ok := b.(*ast.SliceExpr)
		same := func(a, b ast.Expr) bool { return a == nil && b == nil || a != nil && b != nil && sameName(a, b, info) }
		return ok && sameName(a.X, b.X, info) && same(a.Low, b.Low) && same(a.High, b.High) && same(a.Max, b.Max)
	}
	return false
}

// plainElements: t is a slice of numbers, strings or booleans, or a string.
func plainElements(t types.Type) bool {
	if s, ok := t.Underlying().(*types.Slice); ok {
		t = s.Elem()
	}
	_, basic := t.Underlying().(*types.Basic)
	return basic
}

// madeHere: nothing else has a part of the value of e: a literal of such
// values, `make`, nil, or a number, string or boolean.
func madeHere(e ast.Expr, info *types.Info) bool {
	switch e := e.(type) {
	case *ast.ParenExpr:
		return madeHere(e.X, info)
	case *ast.CompositeLit:
		for _, elt := range e.Elts {
			if kv, ok := elt.(*ast.KeyValueExpr); ok {
				elt = kv.Value
			}
			if !madeHere(elt, info) {
				return false
			}
		}
		return true
	case *ast.UnaryExpr:
		if lit, ok := e.X.(*ast.CompositeLit); ok && e.Op == token.AND {
			return madeHere(lit, info)
		}
	case *ast.CallExpr:
		if name := builtinName(e, info); name == "make" || name == "new" {
			return true
		}
	}
	if isNil(e, info) {
		return true
	}
	t := info.TypeOf(e)
	if t == nil {
		return false
	}
	_, basic := t.Underlying().(*types.Basic)
	return basic && t.Underlying() != types.Typ[types.Invalid]
}
