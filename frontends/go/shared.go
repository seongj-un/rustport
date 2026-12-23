package main

import (
	"go/ast"
	"go/token"
	"go/types"
)

// Package variables that hold interface values (issue #104): `var registry
// = map[string]Handler{"a": aHandler{}, "b": &bHandler{n: 1}}`. A Go
// interface value is copied by copying a pointer to what it holds, so the
// map's values, the ones a lookup gives and the ones a function returns
// are the same value. The skeleton writes such an interface's values as
// shared handles (`Rc<dyn Handler>`), whose methods take `&self`: what a
// method may write decides how (receiverWrites).

// findShared marks the project's interfaces that a value of some package
// variable's type may hold: the variable itself, or an element, key, field
// or pointee of it, however deep.
func (x *extractor) findShared() {
	x.shared = map[*types.TypeName]bool{}
	seen := map[types.Type]bool{}
	var visit func(t types.Type)
	visit = func(t types.Type) {
		if t == nil || seen[t] {
			return
		}
		seen[t] = true
		switch t := t.(type) {
		case *types.Alias:
			visit(types.Unalias(t))
		case *types.Named:
			if _, own := x.declFile[t.Obj()]; !own {
				return
			}
			if types.IsInterface(t) {
				x.shared[t.Obj()] = true
				return
			}
			visit(t.Underlying())
		case *types.Slice:
			visit(t.Elem())
		case *types.Array:
			visit(t.Elem())
		case *types.Pointer:
			visit(t.Elem())
		case *types.Map:
			visit(t.Key())
			visit(t.Elem())
		case *types.Struct:
			for i := 0; i < t.NumFields(); i++ {
				visit(t.Field(i).Type())
			}
		}
	}
	for _, p := range x.m.order {
		scope := p.types.Scope()
		for _, name := range scope.Names() {
			if v, ok := scope.Lookup(name).(*types.Var); ok {
				visit(v.Type())
			}
		}
	}
}

// mayBeNil: the function gives back a value of a shared interface with no
// error beside it, and some return may give a nil one (`h := registry[name];
// return h`, `return nil, false`): a handle cannot say that, so the model
// writes the signature (`Option`). A value of a type that is no interface
// or pointer, `&T{..}`, and a call of a function that makes its result on
// the spot are not nil.
func (x *extractor) mayBeNil(p *pkg, d *ast.FuncDecl, sig *types.Signature) bool {
	n := sig.Results().Len()
	if d.Body == nil || n == 0 || types.Identical(sig.Results().At(n-1).Type(), types.Universe.Lookup("error").Type()) {
		return false
	}
	var at []int
	for i := 0; i < n; i++ {
		if x.isShared(sig.Results().At(i).Type()) {
			at = append(at, i)
		}
	}
	if len(at) == 0 {
		return false
	}
	nilable := false
	ast.Inspect(d.Body, func(node ast.Node) bool {
		switch node := node.(type) {
		case *ast.FuncLit:
			return false
		case *ast.ReturnStmt:
			for _, i := range at {
				if len(node.Results) != n || !x.neverNil(node.Results[i], p.info) {
					nilable = true
				}
			}
			return false
		}
		return true
	})
	return nilable
}

// isShared: t is an interface findShared marked.
func (x *extractor) isShared(t types.Type) bool {
	nt, ok := types.Unalias(t).(*types.Named)
	return ok && x.shared[nt.Obj()]
}

// neverNil: the value e gives an interface is not nil.
func (x *extractor) neverNil(e ast.Expr, info *types.Info) bool {
	e = unparen(e)
	if call, ok := e.(*ast.CallExpr); ok {
		if tv, ok := info.Types[call.Fun]; ok && tv.IsType() && len(call.Args) == 1 {
			return x.neverNil(call.Args[0], info)
		}
		if fn := calleeOf(call, info); fn != nil {
			if owner, ok := x.declOf[fn.Origin()]; ok {
				if x.returnsFresh(owner.p, owner.d, fn.Origin().Type().(*types.Signature)) {
					return true
				}
			}
		}
	}
	if u, ok := e.(*ast.UnaryExpr); ok && u.Op == token.AND {
		return true
	}
	t := info.TypeOf(e)
	if t == nil {
		return false
	}
	switch t.Underlying().(type) {
	case *types.Interface, *types.Pointer:
		return false
	case *types.Basic:
		return t.Underlying().(*types.Basic).Kind() != types.UntypedNil
	}
	return true
}

// readStd are the standard methods with a pointer receiver that only read
// it.
var readStd = map[string]bool{
	"strings.Builder.String": true, "strings.Builder.Len": true,
	"bufio.Writer.Buffered": true, "bufio.Writer.Available": true,
	"bufio.Scanner.Text": true, "bufio.Scanner.Bytes": true, "bufio.Scanner.Err": true,
	"os.File.Name": true,
}

// receiverWrites tells, for every method of the project, whether a call
// may change what other holders of the receiver see: for a pointer
// receiver anything it points at, for a value receiver only what the copy
// shares (`h.counts[k]++`; `h.n++` changes the method's own copy). A use
// it does not know counts as a write. A method that only calls such a
// method on its receiver writes too, through any chain of calls.
func (x *extractor) receiverWrites() map[*types.Func]bool {
	writes := map[*types.Func]bool{}
	calledBy := map[*types.Func][]*types.Func{}
	var writing []*types.Func
	mark := func(fn *types.Func) {
		if !writes[fn] {
			writes[fn] = true
			writing = append(writing, fn)
		}
	}
	for _, fd := range x.allFuncs() {
		fn, _ := fd.p.info.Defs[fd.d.Name].(*types.Func)
		if fn == nil {
			continue
		}
		recv := fn.Type().(*types.Signature).Recv()
		if recv == nil {
			continue
		}
		direct, calls := x.receiverUses(recv, fd)
		if direct {
			mark(fn)
		}
		for _, callee := range calls {
			calledBy[callee] = append(calledBy[callee], fn)
		}
	}
	for len(writing) > 0 {
		fn := writing[len(writing)-1]
		writing = writing[:len(writing)-1]
		for _, caller := range calledBy[fn] {
			mark(caller)
		}
	}
	return writes
}

// analyzeReceivers fills x.paramFlags and x.writes. What a function does
// with a parameter depends on the value receiver methods it calls on it,
// and what a method does with its receiver on the functions it gives it
// to, so both are read again until such a method is found writing no
// more. A program that takes more rounds than any real one has every
// method count as writing, which is never wrong, only stricter.
func (x *extractor) analyzeReceivers() {
	const rounds = 8
	byValue := 0
	for round := 0; ; round++ {
		x.analyzeParams()
		if round == rounds {
			return
		}
		x.writes = x.receiverWrites()
		n := 0
		for fn := range x.writes {
			if _, ptr := fn.Type().(*types.Signature).Recv().Type().(*types.Pointer); !ptr {
				n++
			}
		}
		if n == byValue {
			return
		}
		byValue = n
		if round == rounds-1 {
			for fn := range x.declOf {
				if fn.Type().(*types.Signature).Recv() != nil {
					x.writes[fn] = true
				}
			}
		}
	}
}

// receiverUses walks one method's body for its receiver: whether the body
// itself may write through it, and the project methods it calls on the
// receiver or a part of it, whose writes are its own.
func (x *extractor) receiverUses(recv *types.Var, fd funcDecl) (writes bool, calls []*types.Func) {
	info := fd.p.info
	_, pointer := recv.Type().Underlying().(*types.Pointer)
	var stack []ast.Node
	ast.Inspect(fd.d.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		if id, ok := n.(*ast.Ident); ok && !writes && info.Uses[id] == recv {
			w, callee := x.receiverUse(id, stack, info, pointer)
			writes = w
			if callee != nil {
				calls = append(calls, callee)
			}
		}
		return true
	})
	return writes, calls
}

// receiverUse reads one use of a receiver from its surroundings, up the
// fields, elements and pointees it goes through. shares: what is reached
// is shared with other holders of the receiver.
func (x *extractor) receiverUse(id *ast.Ident, stack []ast.Node, info *types.Info, shares bool) (writes bool, callee *types.Func) {
	var cur ast.Expr = id
	i := len(stack) - 2
climb:
	for ; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
		case *ast.StarExpr:
			cur, shares = p, true
		case *ast.SliceExpr:
			if p.X != cur {
				return false, nil // a bound
			}
			cur = p
		case *ast.IndexExpr:
			if p.X != cur {
				return false, nil // an index or key
			}
			if isRefType(info.TypeOf(cur)) {
				shares = true
			}
			cur = p
		case *ast.SelectorExpr:
			sel := info.Selections[p]
			if sel == nil {
				return true, nil
			}
			if sel.Kind() == types.FieldVal {
				if isRefType(info.TypeOf(cur)) || sel.Indirect() {
					shares = true
				}
				cur = p
				continue
			}
			return x.receiverCall(p, stack[:i+1], sel, info, shares)
		default:
			break climb
		}
	}
	if i < 0 {
		return true, nil
	}
	t := info.TypeOf(cur)
	if t == nil {
		return true, nil
	}
	// A slice, map, pointer or interface value handed on: it is still
	// what the receiver holds.
	handed := isRefType(t) || holdsShared(t, 0) || types.IsInterface(t) && !x.isShared(t)
	switch p := stack[i].(type) {
	case *ast.AssignStmt:
		for _, lhs := range p.Lhs {
			if lhs == cur {
				return shares, nil
			}
		}
		return handed, nil
	case *ast.ValueSpec:
		return handed, nil
	case *ast.IncDecStmt:
		return shares, nil
	case *ast.UnaryExpr:
		return p.Op == token.AND, nil
	case *ast.RangeStmt:
		if p.X != cur {
			return shares, nil
		}
		// The values the loop variable gets, handed on.
		var elem types.Type
		switch u := t.Underlying().(type) {
		case *types.Slice:
			elem = u.Elem()
		case *types.Array:
			elem = u.Elem()
		case *types.Map:
			elem = u.Elem()
		case *types.Basic:
			return false, nil
		}
		return p.Value != nil && (elem == nil || isRefType(elem) || holdsShared(elem, 0) || types.IsInterface(elem) && !x.isShared(elem)), nil
	case *ast.CallExpr:
		for k, arg := range p.Args {
			if arg == cur {
				return x.receiverArg(p, k, info, handed), nil
			}
		}
		return false, nil // a function value called
	case *ast.ReturnStmt, *ast.CompositeLit, *ast.KeyValueExpr:
		// What the receiver holds given away is copied in Rust with
		// either receiver; the pointer itself is not.
		_, ptr := t.Underlying().(*types.Pointer)
		return ptr, nil
	case *ast.BinaryExpr, *ast.IfStmt, *ast.ForStmt, *ast.SwitchStmt, *ast.CaseClause, *ast.ExprStmt:
		return false, nil
	}
	return true, nil
}

// receiverCall: a method selected on the receiver or on a part of it. One
// with a value receiver gets a copy, which may still share.
func (x *extractor) receiverCall(se *ast.SelectorExpr, stack []ast.Node, sel *types.Selection, info *types.Info, shares bool) (writes bool, callee *types.Func) {
	fn, _ := sel.Obj().(*types.Func)
	if fn == nil || sel.Kind() != types.MethodVal || !calledAt(stack, len(stack)-1) {
		return true, nil // a method value holds the receiver
	}
	recv := fn.Type().(*types.Signature).Recv()
	if recv == nil {
		return true, nil
	}
	if types.IsInterface(recv.Type()) {
		return !x.isShared(info.TypeOf(se.X)), nil
	}
	if x.stdPkg(fn.Pkg()) {
		_, ptr := recv.Type().(*types.Pointer)
		return ptr && shares && !readStd[stdKey(fn)], nil
	}
	if _, ptr := recv.Type().(*types.Pointer); ptr && !shares {
		// A pointer method on the method's own copy.
		return false, nil
	}
	return false, fn.Origin()
}

// receiverArg: argument k of call, which the receiver holds: written when
// the call may change it or keep it.
func (x *extractor) receiverArg(call *ast.CallExpr, k int, info *types.Info, handed bool) bool {
	if id, ok := unparen(call.Fun).(*ast.Ident); ok {
		if b, ok := info.Uses[id].(*types.Builtin); ok {
			switch b.Name() {
			case "append":
				return k == 0 || handed && !call.Ellipsis.IsValid()
			case "copy", "delete", "clear":
				return k == 0
			}
			return false
		}
	}
	if tv, ok := info.Types[call.Fun]; ok && tv.IsType() {
		b, ok := tv.Type.Underlying().(*types.Basic)
		return handed && !(ok && b.Info()&types.IsString != 0)
	}
	if !handed {
		return false
	}
	fn := calleeOf(call, info)
	if fn == nil {
		return true
	}
	sig := fn.Type().(*types.Signature)
	if recv := sig.Recv(); recv != nil && types.IsInterface(recv.Type()) {
		return true
	}
	if x.stdPkg(fn.Pkg()) {
		key := stdKey(fn)
		return k == 0 && mutatingStd[key] || keepsArgs[key]
	}
	params := fn.Origin().Type().(*types.Signature).Params()
	if params.Len() == 0 {
		return true
	}
	if k >= params.Len() {
		k = params.Len() - 1
	}
	pf := x.paramFlags[params.At(k)]
	return pf.mutated || pf.addressed || pf.passed || pf.owned()
}
