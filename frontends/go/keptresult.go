package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"sort"
)

// keptOutside: the error or standard library value has a copy in Rust.
const keptOutside = "pointer that a function returns after giving it to an error or a standard library value"

// keptPart: a `go::Ptr` holds a value of its own, not a part of another.
const keptPart = "address of a field or an element kept elsewhere by a function that returns a pointer to the whole value"

// findKeptResults fills x.keptResults: the functions that give back a new
// `*T` (returnsNew) after they put the pointer somewhere it stays (issue
// #245): `a.Add("help", &help{app: a}); return a`. The caller has to get
// that pointer, not a value of its own, so the skeleton gives it as a
// `go::Ptr<T>`, and a T is held as the value of a package variable is.
func (x *extractor) findKeptResults() {
	x.keptResults = map[*types.Func]bool{}
	x.keptTypes = map[*types.TypeName]bool{}
	x.givesBack = map[*types.Var]bool{}
	x.flagsPart = map[*types.Var]bool{}
	var hits []keptUse
	for fn, fd := range x.declOf {
		sig := fn.Type().(*types.Signature)
		locals, made := x.returnsNew(fd.p, fd.d, sig)
		if !made {
			continue
		}
		for v := range locals {
			if !x.keptIn(v, fd, x.heldHere(fd, locals, nil)) {
				continue
			}
			x.keptResults[fn] = true
			target := types.Unalias(sig.Results().At(0).Type().(*types.Pointer).Elem())
			if nt, ok := target.(*types.Named); ok && nt.TypeParams().Len() == 0 && !types.IsInterface(nt) {
				if _, own := x.declFile[nt.Obj()]; own {
					x.keptTypes[nt.Obj()] = true
				}
			}
			if use := x.notShared(v, fd, map[*types.Var]bool{}); use != nil {
				hits = append(hits, *use)
			}
		}
	}
	sort.Slice(hits, func(i, j int) bool { return hits[i].pos < hits[j].pos })
	for i, h := range hits {
		if i > 0 && h == hits[i-1] {
			continue // two of the returned locals, or two functions
		}
		x.m.unsupported(h.rel, h.pos, h.construct)
	}
}

// keptUse is a use that keeps a pointer where Rust cannot share it.
type keptUse struct {
	rel       string
	pos       token.Pos
	construct string
}

// heldHere tells for keptIn which uses of a returned local do not outlive
// the function's own variables: the variable at the top of the stack is its
// result or gives another of the returned locals its value, and it, a
// function literal that reads it, a `bufio` value over it or the result of
// a function that only gives it back (`a.With(3)`) goes into a local
// variable whose own uses all stay, or nowhere. So is the address of a part
// of it. One that is a flag's (`flag.StringVar(&o.name, ..)`) stays when
// the function calls `flag.Parse` later, which writes it for the last time;
// else it does not, or is noted in flagged for the caller to do so.
func (x *extractor) heldHere(owner funcDecl, locals map[*types.Var]bool, flagged *bool) func(stack []ast.Node) bool {
	info := owner.p.info
	parsed := func(n ast.Node) bool {
		for _, stmt := range owner.d.Body.List {
			if e, ok := stmt.(*ast.ExprStmt); ok && e.Pos() > n.Pos() {
				if call, ok := unparen(e.X).(*ast.CallExpr); ok {
					if fn := calleeOf(call, info); fn != nil && x.stdPkg(fn.Pkg()) && stdKey(fn) == "flag.Parse" {
						return true
					}
				}
			}
		}
		if flagged != nil {
			*flagged = true
		}
		return flagged != nil
	}
	// lent: the parameter v gets the address at n and only gives it back.
	lent := func(v *types.Var, n ast.Node) bool {
		return x.onlyGivesBack(v) && (!x.flagsPart[v] || parsed(n))
	}
	seen := map[*types.Var]bool{}
	var stays func(stack []ast.Node) bool
	into := func(lhs ast.Expr) bool {
		v := localOf(lhs, info)
		if v == nil {
			return false
		}
		if locals[v] || seen[v] {
			return true
		}
		seen[v] = true
		return !x.keptIn(v, owner, stays)
	}
	// result: what the call at the top of stack gives stays.
	result := func(stack []ast.Node) bool {
		if _, dropped := stack[len(stack)-2].(*ast.ExprStmt); dropped {
			return true
		}
		return x.addressStays(info, stack, nil) || stays(stack)
	}
	stays = func(stack []ast.Node) bool {
		i := len(stack) - 1
		// A closure, a `bufio` value over the variable and a part of it
		// are not it.
		_, itself := stack[i].(*ast.Ident)
		if call, ok := stack[i].(*ast.CallExpr); ok {
			fn := calleeOf(call, info)
			itself = fn != nil && !x.stdPkg(fn.Pkg())
		}
		if se, ok := stack[i].(*ast.SelectorExpr); ok && calledAt(stack, i) { // a method of a part
			recv := info.Selections[se].Obj().(*types.Func).Origin().Type().(*types.Signature).Recv()
			return lent(recv, se) && result(stack[:i])
		}
		for i > 0 {
			if _, ok := stack[i-1].(*ast.ParenExpr); !ok {
				break
			}
			i--
		}
		if i == 0 {
			return false
		}
		switch p := stack[i-1].(type) {
		case *ast.ReturnStmt:
			for _, n := range stack[:i] {
				if _, lit := n.(*ast.FuncLit); lit {
					return false
				}
			}
			t := returnedAs(owner, p, stack[i])
			return itself && t != nil && !types.IsInterface(t)
		case *ast.AssignStmt:
			for j, r := range p.Rhs {
				if r == stack[i] && len(p.Lhs) == len(p.Rhs) {
					return into(p.Lhs[j])
				}
			}
		case *ast.ValueSpec:
			for j, r := range p.Values {
				if r == stack[i] && len(p.Names) == len(p.Values) {
					return into(p.Names[j])
				}
			}
		case *ast.CallExpr:
			if fn := calleeOf(p, info); fn != nil && x.stdPkg(fn.Pkg()) && !types.IsInterface(receiverOf(fn)) {
				if flagVars[stdKey(fn)] {
					return parsed(p)
				}
				return p.Fun != stack[i] && fn.Pkg().Path() == "bufio" && result(stack[:i])
			}
			for k, arg := range p.Args {
				if arg == stack[i] {
					to, known := x.argParams(p, k, info)
					for _, v := range to {
						if !lent(v, p) {
							return false
						}
					}
					// A standard interface's method gives back numbers.
					fn := calleeOf(p, info)
					return known && (fn != nil && x.stdPkg(fn.Pkg()) || result(stack[:i]))
				}
			}
		case *ast.SelectorExpr:
			sel := info.Selections[p]
			if sel == nil || sel.Kind() != types.MethodVal || !calledAt(stack, i-1) {
				return false
			}
			recv := sel.Obj().(*types.Func).Origin().Type().(*types.Signature).Recv()
			return lent(recv, p) && result(stack[:i-1])
		}
		return false
	}
	return stays
}

// receiverOf is the type of fn's receiver, or nil's for a function.
func receiverOf(fn *types.Func) types.Type {
	if recv := fn.Type().(*types.Signature).Recv(); recv != nil {
		return recv.Type()
	}
	return types.Typ[types.UntypedNil]
}

// argParams are the project's parameters that may get argument k of a
// call: of the function it names, of every method an interface's may be, or
// of every literal and function used as a value of the type of the function
// value it calls (`for _, option := range options { option(a) }`). It does
// not tell for one of `...T` and for a method expression
// (`T.Method(v, a)`).
func (x *extractor) argParams(call *ast.CallExpr, k int, info *types.Info) ([]*types.Var, bool) {
	t := info.TypeOf(call.Fun)
	if t == nil {
		return nil, false
	}
	sig, ok := t.Underlying().(*types.Signature)
	if !ok || k >= sig.Params().Len() || sig.Variadic() && k == sig.Params().Len()-1 || isMethodExpr(call.Fun, info) {
		return nil, false
	}
	at := func(fn *types.Func) *types.Var {
		return fn.Origin().Type().(*types.Signature).Params().At(k)
	}
	var found []*types.Var
	if fn := calleeOf(call, info); fn != nil {
		if !types.IsInterface(receiverOf(fn)) {
			return []*types.Var{at(fn)}, true
		}
		if x.stdPkg(fn.Pkg()) { // `io.Reader`: no supported type keeps it
			for _, m := range x.methodsNamed[fn.Name()] {
				if m.Id() == fn.Id() && types.Identical(m.Type(), fn.Type()) {
					found = append(found, at(m))
				}
			}
			return found, true
		}
		if iface := x.declaredIn(fn); iface != nil {
			for _, m := range x.implementers(iface, fn) {
				found = append(found, at(m))
			}
		}
		return found, len(found) > 0
	}
	if x.litOwner == nil {
		x.indexValues()
	}
	if x.unknownValue {
		return nil, false
	}
	for _, value := range x.funcValues {
		if types.Identical(value, sig) {
			found = append(found, value.Params().At(k))
		}
	}
	return found, len(found) > 0
}

// isMethodExpr: `T.Method`, a function with the receiver as its first
// parameter.
func isMethodExpr(fun ast.Expr, info *types.Info) bool {
	se, ok := unparen(fun).(*ast.SelectorExpr)
	if !ok {
		return false
	}
	sel := info.Selections[se]
	return sel != nil && sel.Kind() == types.MethodExpr
}

// indexValues notes the type of every function literal and, as if it were a
// function, where its parameters are used, and of every function and method
// that is used as a value. The type of a generic one and of a method
// expression as a value is not looked up (unknownValue).
func (x *extractor) indexValues() {
	x.litOwner = map[*types.Var]funcDecl{}
	called := map[*ast.Ident]bool{}
	used := map[*types.Func]bool{}
	for _, p := range x.m.order {
		for _, f := range p.files {
			ast.Inspect(f.ast, func(n ast.Node) bool {
				switch n := n.(type) {
				case *ast.CallExpr: // before the name it calls
					switch fun := unparen(n.Fun).(type) {
					case *ast.Ident:
						called[fun] = true
					case *ast.SelectorExpr:
						called[fun.Sel] = true
					}
				case *ast.SelectorExpr:
					x.unknownValue = x.unknownValue || isMethodExpr(n, p.info) && !called[n.Sel]
				case *ast.Ident:
					if fn, ok := p.info.Uses[n].(*types.Func); ok && !called[n] && !used[fn] {
						used[fn] = true
						value := fn.Type().(*types.Signature)
						x.funcValues = append(x.funcValues, value)
						x.unknownValue = x.unknownValue || fn.Origin() != fn || value.TypeParams().Len() > 0 || value.RecvTypeParams().Len() > 0
					}
				case *ast.FuncLit:
					if sig, ok := p.info.TypeOf(n).(*types.Signature); ok {
						x.funcValues = append(x.funcValues, sig)
						for i := 0; i < sig.Params().Len(); i++ {
							x.litOwner[sig.Params().At(i)] = funcDecl{p, &ast.FuncDecl{Type: n.Type, Body: n.Body}}
						}
					}
				}
				return true
			})
		}
	}
}

// onlyGivesBack: the function whose parameter or receiver v is keeps it
// nowhere, but may return it, and make a part of it a flag's (x.flagsPart).
func (x *extractor) onlyGivesBack(v *types.Var) bool {
	if got, ok := x.givesBack[v]; ok {
		return got
	}
	x.givesBack[v] = false // while it is read: a recursion may keep it
	owner, ok := x.paramOwner()[v]
	if !ok {
		owner, ok = x.litOwner[v]
	}
	flags := false
	x.givesBack[v] = ok && !x.keptIn(v, owner, x.heldHere(owner, nil, &flags))
	x.flagsPart[v] = flags
	return x.givesBack[v]
}

// notShared finds the first use of v, a variable of owner, that puts it in
// an interface of the standard library which keeps it (an `error`), gives
// it to a function that does (`bufio.NewWriter(v)`), or keeps the address
// of a part of it. It follows v into the local variables and the project's
// functions that get the pointer.
func (x *extractor) notShared(v *types.Var, owner funcDecl, seen map[*types.Var]bool) *keptUse {
	if seen[v] {
		return nil
	}
	seen[v] = true
	info := owner.p.info
	here := x.heldHere(owner, nil, nil)
	var found *keptUse
	hit := func(n ast.Node, construct string) {
		found = &keptUse{fileOf(owner), n.Pos(), construct}
	}
	var stack []ast.Node
	ast.Inspect(owner.d.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		e, ok := n.(ast.Expr)
		if !ok || found != nil {
			return true
		}
		if root, method := addressOf(info, e); root == v {
			// A method value of a part is a closure over the whole.
			called := method == nil || calledAt(stack, len(stack)-1)
			if called && !x.addressUseStays(info, stack, method) && !here(stack) {
				hit(e, keptPart)
			}
			return true
		}
		id, ok := e.(*ast.Ident)
		if !ok || info.Uses[id] != v || x.addressStays(info, stack, v) || here(stack) {
			return true
		}
		if call, ok := stack[len(stack)-2].(*ast.CallExpr); ok {
			if fn := calleeOf(call, info); fn != nil && x.stdPkg(fn.Pkg()) && keepsArgs[stdKey(fn)] {
				hit(id, keptOutside) // `fmt.Errorf("%w", v)`
				return true
			}
		}
		place, to := placeOf(stack, info)
		if ret, ok := stack[len(stack)-2].(*ast.ReturnStmt); ok {
			place = returnedAs(owner, ret, id)
		}
		if nt, ok := types.Unalias(place).(*types.Named); ok && types.IsInterface(nt) {
			if obj := nt.Obj(); (obj.Pkg() == nil || x.stdPkg(obj.Pkg())) && nt.Underlying().(*types.Interface).NumMethods() > 0 {
				hit(id, keptOutside)
			}
			return true
		}
		if to == nil {
			return true
		}
		next, ok := x.paramOwner()[to]
		if !ok {
			next = owner // a local variable
		}
		found = x.notShared(to, next, seen)
		return true
	})
	return found
}

// returnedAs is the type of owner's result that e, a value of its return
// ret, is; nil when a call gives them all.
func returnedAs(owner funcDecl, ret *ast.ReturnStmt, e ast.Node) types.Type {
	var results []types.Type
	if owner.d.Type.Results != nil {
		for _, f := range owner.d.Type.Results.List {
			for range max(len(f.Names), 1) {
				results = append(results, owner.p.info.TypeOf(f.Type))
			}
		}
	}
	for j, r := range ret.Results {
		if r == e && len(ret.Results) == len(results) {
			return results[j]
		}
	}
	return nil
}

// fileOf is the path of the file a function is declared in.
func fileOf(fd funcDecl) string {
	for _, f := range fd.p.files {
		if f.ast.FileStart <= fd.d.Pos() && fd.d.Pos() < f.ast.FileEnd {
			return f.rel
		}
	}
	return ""
}

// placeOf is the type of the place the expression at the top of stack is
// put in: a parameter, a variable, a field, an element or a conversion;
// nil for any other use. For a local variable, and a parameter or receiver
// of a function the call names, it gives that too.
func placeOf(stack []ast.Node, info *types.Info) (types.Type, *types.Var) {
	i := len(stack) - 1
	for i > 0 {
		if _, ok := stack[i-1].(*ast.ParenExpr); !ok {
			break
		}
		i--
	}
	if i == 0 {
		return nil, nil
	}
	cur := stack[i]
	switch p := stack[i-1].(type) {
	case *ast.CallExpr:
		if tv, ok := info.Types[p.Fun]; ok && tv.IsType() {
			return tv.Type, nil
		}
		for k, arg := range p.Args {
			if arg == cur {
				return argPlace(p, k, info)
			}
		}
	case *ast.SelectorExpr:
		if sel := info.Selections[p]; sel != nil && sel.Kind() == types.MethodVal {
			if recv := sel.Obj().(*types.Func).Origin().Type().(*types.Signature).Recv(); recv != nil {
				return recv.Type(), recv
			}
		}
	case *ast.AssignStmt:
		for j, r := range p.Rhs {
			if r == cur && len(p.Lhs) == len(p.Rhs) {
				return info.TypeOf(p.Lhs[j]), localOf(p.Lhs[j], info)
			}
		}
	case *ast.ValueSpec:
		for j, r := range p.Values {
			if r == cur && len(p.Names) == len(p.Values) {
				return info.TypeOf(p.Names[j]), localOf(p.Names[j], info)
			}
		}
	case *ast.KeyValueExpr:
		if outer, ok := stack[max(i-2, 0)].(*ast.CompositeLit); ok && p.Value == cur {
			if t := info.TypeOf(outer); t != nil {
				if _, ok := t.Underlying().(*types.Struct); ok {
					return info.TypeOf(p.Key), nil
				}
				return elemType(t), nil
			}
		}
	case *ast.CompositeLit:
		t := info.TypeOf(p)
		if t == nil {
			return nil, nil
		}
		st, ok := t.Underlying().(*types.Struct)
		if !ok {
			return elemType(t), nil
		}
		for j, e := range p.Elts {
			if e == cur && j < st.NumFields() {
				return st.Field(j).Type(), nil
			}
		}
	}
	return nil, nil
}

// argPlace is placeOf for argument k of a call.
func argPlace(call *ast.CallExpr, k int, info *types.Info) (types.Type, *types.Var) {
	if builtinName(call, info) == "append" {
		return elemType(info.TypeOf(call)), nil
	}
	fn := calleeOf(call, info)
	t := info.TypeOf(call.Fun)
	expr := isMethodExpr(call.Fun, info)
	if fn != nil && !expr {
		t = fn.Type()
	}
	if t == nil {
		return nil, nil
	}
	sig, ok := t.Underlying().(*types.Signature)
	if !ok {
		return nil, nil
	}
	params := sig.Params()
	last := params.Len() - 1
	if sig.Variadic() && k >= last {
		return elemType(params.At(last).Type()), nil
	}
	if k > last {
		return nil, nil
	}
	if fn == nil {
		return params.At(k).Type(), nil
	}
	own := fn.Origin().Type().(*types.Signature)
	if expr && k == 0 {
		return params.At(k).Type(), own.Recv()
	} else if expr {
		return params.At(k).Type(), own.Params().At(k - 1)
	}
	return params.At(k).Type(), own.Params().At(k)
}

func elemType(t types.Type) types.Type {
	if t == nil {
		return nil
	}
	switch t := t.Underlying().(type) {
	case *types.Slice:
		return t.Elem()
	case *types.Array:
		return t.Elem()
	case *types.Map:
		return t.Elem()
	}
	return nil
}
