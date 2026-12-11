package main

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"math"
)

// Issue #71: the most permission bits a file-making call can give, for
// the cap the rules put on the runtime's write functions. Every bit any
// value of the argument can have; none (ok false) when a value cannot be
// followed to constants. Sound before precise: a value only partly known
// widens to no bound, never to a smaller one.

// maxBoundDepth stops a chain of names and calls (`a := b; b := c ..`,
// `f(p)` calling `g(p)` ..) that has not reached constants by then.
const maxBoundDepth = 32

// createMode is the mode os.Create gives.
const createMode = 0o666

type boundState int

const (
	boundReading boundState = iota + 1
	boundDone
)

// boundMemo is a variable's bound, worked out once: while it is being
// read, a use of it is unbounded (a cycle `m = m | 1` grows without end).
type boundMemo struct {
	state boundState
	bound uint64
	ok    bool
}

// callSite is one call of a project function, with the declaration it is
// in (nil: a package variable's initial value).
type callSite struct {
	p    *pkg
	call *ast.CallExpr
	fn   *ast.FuncDecl
}

// varFacts is what a function body does to one of its locals: the values
// it is bound to (`:=`, `=`, `var .. =`, `|=`), whether it is declared by
// such a statement at all, and whether anything else may change it
// (`&m`, `m++`, `m += ..`, `range`, a multi-value assignment).
type varFacts struct {
	defined bool
	values  []ast.Expr
	opaque  bool
}

// bounds holds the indexes the bound reading builds once: every call of
// each project function, the functions used other than by a call, and
// each function's facts about its locals.
type bounds struct {
	built   bool
	calls   map[*types.Func][]callSite
	escaped map[*types.Func]bool
	locals  map[*ast.FuncDecl]map[*types.Var]*varFacts
	memo    map[*types.Var]*boundMemo
	inits   map[*types.Var]varInit
}

// varInit is a package variable's initial value in its package: value
// nil for the zero value (`var perm os.FileMode`); ok false when one
// expression gives several variables (`var a, b = f()`).
type varInit struct {
	p     *pkg
	value ast.Expr
	ok    bool
}

// recordBound sets mode.Bound for a call of name with arguments args at
// mode-argument index at.
func (x *extractor) recordBound(p *pkg, mode *FileMode, call *ast.CallExpr, at int, fn *ast.FuncDecl) {
	if at < 0 {
		b := uint64(createMode)
		mode.Bound = &b
		return
	}
	if at >= len(call.Args) || call.Ellipsis.IsValid() {
		return
	}
	if b, ok := x.modeBound(p, call.Args[at], fn, 0); ok {
		mode.Bound = &b
	}
}

// modeBound is the most bits e can have.
func (x *extractor) modeBound(p *pkg, e ast.Expr, fn *ast.FuncDecl, depth int) (uint64, bool) {
	info := p.info
	e = unparen(e)
	if tv, ok := info.Types[e]; ok && tv.Value != nil {
		v, exact := constant.Uint64Val(constant.ToInt(tv.Value))
		if !exact || v > math.MaxUint32 {
			return 0, false
		}
		return v, true
	}
	if depth > maxBoundDepth {
		return 0, false
	}
	switch e := e.(type) {
	case *ast.Ident:
		v, ok := info.Uses[e].(*types.Var)
		if !ok {
			return 0, false
		}
		return x.varBound(p, v, fn, depth+1)
	case *ast.CallExpr:
		// A conversion to an integer type (`os.FileMode(perm)`) keeps the
		// bits of a value that fits; anything else is a call.
		tv, ok := info.Types[e.Fun]
		if !ok || !tv.IsType() || len(e.Args) != 1 {
			return 0, false
		}
		basic, ok := tv.Type.Underlying().(*types.Basic)
		if !ok || basic.Info()&types.IsInteger == 0 {
			return 0, false
		}
		return x.modeBound(p, e.Args[0], fn, depth+1)
	case *ast.BinaryExpr:
		a, okA := x.modeBound(p, e.X, fn, depth+1)
		b, okB := x.modeBound(p, e.Y, fn, depth+1)
		switch e.Op {
		case token.OR, token.XOR:
			if okA && okB {
				return a | b, true
			}
		case token.AND:
			// a & b has no bit that either side lacks.
			switch {
			case okA && okB:
				return a & b, true
			case okA:
				return a, true
			case okB:
				return b, true
			}
		case token.AND_NOT:
			if okA {
				return a, true
			}
		}
	}
	return 0, false
}

func (x *extractor) varBound(p *pkg, v *types.Var, fn *ast.FuncDecl, depth int) (uint64, bool) {
	x.buildBounds()
	memo := x.bounds.memo[v]
	if memo != nil {
		if memo.state == boundReading {
			return 0, false
		}
		return memo.bound, memo.ok
	}
	memo = &boundMemo{state: boundReading}
	x.bounds.memo[v] = memo
	var bound uint64
	var ok bool
	switch {
	case v.Pkg() == nil || v.IsField():
		// A field: any function may set it.
	case v.Parent() == v.Pkg().Scope():
		// A package variable (issue #72): its initial value when no code
		// changes it (PR #66's use flags: assigned, `++`, `|=`, its
		// address taken, a pointer method), as `var reportPerm
		// os.FileMode = 0o600` that only os.WriteFile reads; any function
		// may set it otherwise.
		if iv, found := x.bounds.inits[v]; found && iv.ok && !x.varWritten(v) {
			if iv.value == nil {
				bound, ok = 0, true
			} else {
				bound, ok = x.modeBound(iv.p, iv.value, nil, depth+1)
			}
		}
	case fn != nil && isParam(v, fn, p.info):
		bound, ok = x.paramBound(p, v, fn, depth)
	case fn != nil:
		bound, ok = x.localBound(p, v, fn, depth)
	}
	memo.state, memo.bound, memo.ok = boundDone, bound, ok
	return bound, ok
}

// paramBound is what every call of fn passes for parameter v. Methods
// (an interface call names no declaration) and functions used as values
// have none.
func (x *extractor) paramBound(p *pkg, v *types.Var, fn *ast.FuncDecl, depth int) (uint64, bool) {
	obj, _ := p.info.Defs[fn.Name].(*types.Func)
	if obj == nil || fn.Recv != nil || x.bounds.escaped[obj] {
		return 0, false
	}
	sig := obj.Type().(*types.Signature)
	at := -1
	for i := 0; i < sig.Params().Len(); i++ {
		if sig.Params().At(i) == v {
			at = i
		}
	}
	if at < 0 || (sig.Variadic() && at == sig.Params().Len()-1) {
		return 0, false
	}
	// What the body assigns to the parameter, and what every call passes.
	// A function nothing calls makes nothing: no bits.
	var bound uint64
	if facts := x.localFacts(p, fn)[v]; facts != nil {
		if facts.opaque {
			return 0, false
		}
		for _, value := range facts.values {
			if value == nil {
				continue
			}
			b, ok := x.modeBound(p, value, fn, depth+1)
			if !ok {
				return 0, false
			}
			bound |= b
		}
	}
	for _, site := range x.bounds.calls[obj] {
		if site.call.Ellipsis.IsValid() || at >= len(site.call.Args) {
			return 0, false
		}
		b, ok := x.modeBound(site.p, site.call.Args[at], site.fn, depth+1)
		if !ok {
			return 0, false
		}
		bound |= b
	}
	return bound, true
}

// localBound is every value fn's body binds v to.
func (x *extractor) localBound(p *pkg, v *types.Var, fn *ast.FuncDecl, depth int) (uint64, bool) {
	facts := x.localFacts(p, fn)[v]
	if facts == nil || !facts.defined || facts.opaque {
		return 0, false
	}
	var bound uint64
	for _, value := range facts.values {
		if value == nil {
			// `var m os.FileMode`: zero.
			continue
		}
		b, ok := x.modeBound(p, value, fn, depth+1)
		if !ok {
			return 0, false
		}
		bound |= b
	}
	return bound, true
}

// localFacts walks fn's body once for what it does to its locals.
func (x *extractor) localFacts(p *pkg, fn *ast.FuncDecl) map[*types.Var]*varFacts {
	x.buildBounds()
	if facts, ok := x.bounds.locals[fn]; ok {
		return facts
	}
	info := p.info
	facts := map[*types.Var]*varFacts{}
	of := func(id *ast.Ident) *varFacts {
		obj := info.Defs[id]
		if obj == nil {
			obj = info.Uses[id]
		}
		v, ok := obj.(*types.Var)
		if !ok {
			return nil
		}
		if facts[v] == nil {
			facts[v] = &varFacts{}
		}
		return facts[v]
	}
	ident := func(e ast.Expr) *ast.Ident {
		id, _ := unparen(e).(*ast.Ident)
		return id
	}
	ast.Inspect(fn, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.AssignStmt:
			for i, l := range n.Lhs {
				id := ident(l)
				if id == nil {
					continue
				}
				f := of(id)
				if f == nil {
					continue
				}
				if n.Tok == token.DEFINE && info.Defs[id] != nil {
					f.defined = true
				}
				switch {
				case len(n.Lhs) != len(n.Rhs):
					f.opaque = true
				case n.Tok == token.DEFINE || n.Tok == token.ASSIGN || n.Tok == token.OR_ASSIGN || n.Tok == token.XOR_ASSIGN:
					f.values = append(f.values, n.Rhs[i])
				case n.Tok == token.AND_ASSIGN || n.Tok == token.AND_NOT_ASSIGN:
					// Clears bits only.
				default:
					f.opaque = true
				}
			}
		case *ast.ValueSpec:
			for i, name := range n.Names {
				f := of(name)
				if f == nil {
					continue
				}
				f.defined = true
				switch {
				case len(n.Values) == 0:
					f.values = append(f.values, nil)
				case len(n.Values) == len(n.Names):
					f.values = append(f.values, n.Values[i])
				default:
					f.opaque = true
				}
			}
		case *ast.IncDecStmt:
			if id := ident(n.X); id != nil {
				if f := of(id); f != nil {
					f.opaque = true
				}
			}
		case *ast.UnaryExpr:
			if n.Op == token.AND {
				if id := ident(n.X); id != nil {
					if f := of(id); f != nil {
						f.opaque = true
					}
				}
			}
		case *ast.RangeStmt:
			for _, e := range []ast.Expr{n.Key, n.Value} {
				if id := ident(e); id != nil {
					if f := of(id); f != nil {
						f.opaque = true
					}
				}
			}
		}
		return true
	})
	x.bounds.locals[fn] = facts
	return facts
}

// buildBounds indexes every call of a project function by its callee, in
// one walk of the module, and the functions used any other way.
func (x *extractor) buildBounds() {
	if x.bounds.built {
		return
	}
	x.bounds = bounds{
		built:   true,
		calls:   map[*types.Func][]callSite{},
		escaped: map[*types.Func]bool{},
		locals:  map[*ast.FuncDecl]map[*types.Var]*varFacts{},
		memo:    map[*types.Var]*boundMemo{},
		inits:   map[*types.Var]varInit{},
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				if gd, ok := d.(*ast.GenDecl); ok && gd.Tok == token.VAR {
					for _, spec := range gd.Specs {
						vs, _ := spec.(*ast.ValueSpec)
						if vs == nil {
							continue
						}
						for i, n := range vs.Names {
							v, _ := p.info.Defs[n].(*types.Var)
							if v == nil {
								continue
							}
							iv := varInit{p: p, ok: len(vs.Values) == 0 || len(vs.Values) == len(vs.Names)}
							if iv.ok && len(vs.Values) > 0 {
								iv.value = vs.Values[i]
							}
							x.bounds.inits[v] = iv
						}
					}
				}
				fd, _ := d.(*ast.FuncDecl)
				callees := map[ast.Expr]bool{}
				ast.Inspect(d, func(n ast.Node) bool {
					call, ok := n.(*ast.CallExpr)
					if !ok {
						return true
					}
					if obj := calleeOf(call, p.info); obj != nil {
						x.bounds.calls[obj] = append(x.bounds.calls[obj], callSite{p, call, fd})
						fun := unparen(call.Fun)
						if ix, ok := fun.(*ast.IndexExpr); ok {
							fun = ix.X
						} else if ix, ok := fun.(*ast.IndexListExpr); ok {
							fun = ix.X
						}
						callees[fun] = true
						if sel, ok := fun.(*ast.SelectorExpr); ok {
							callees[sel.Sel] = true
						}
					}
					return true
				})
				ast.Inspect(d, func(n ast.Node) bool {
					id, ok := n.(*ast.Ident)
					if !ok || callees[id] {
						return true
					}
					// A declaration's own name is a definition, not a use.
					if obj, ok := p.info.Uses[id].(*types.Func); ok {
						x.bounds.escaped[obj] = true
					}
					return true
				})
			}
		}
	}
}
