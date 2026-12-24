package main

import (
	"go/ast"
	"go/token"
	"go/types"
)

// findReentrant fills x.reentrant: the functions that may call a method of
// a value package variables hold, through any chain of calls: a method of
// a shared interface, or anything done with a pointer such a variable is
// (`var commands = &Registry{..}`) or holds. A command that lists the
// registry it is in calls itself again.
func (x *extractor) findReentrant() {
	x.reentrant = map[*types.Func]bool{}
	// anyValue stands for a call of a function value, which may be any
	// function used as a value or holding a function literal.
	anyValue := types.NewLabel(token.NoPos, nil, "func")
	calledBy := map[types.Object][]*types.Func{}
	asValue := map[*types.Func]bool{}
	var todo []*types.Func
	mark := func(fn *types.Func) {
		if !x.reentrant[fn] {
			x.reentrant[fn] = true
			todo = append(todo, fn)
		}
	}
	// held: a value of type t is one a package variable may hold.
	held := func(t types.Type) bool {
		if t == nil {
			return false
		}
		if ptr, ok := t.Underlying().(*types.Pointer); ok {
			named, ok := types.Unalias(ptr.Elem()).(*types.Named)
			return ok && (x.registered[named.Obj()] || x.registries[named.Obj()])
		}
		return x.isShared(t)
	}
	for fn, fd := range x.declOf {
		info := fd.p.info
		callees := map[*ast.Ident]bool{}
		ast.Inspect(fd.d.Body, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.FuncLit:
				asValue[fn] = true
			case *ast.CallExpr:
				if tv, ok := info.Types[n.Fun]; ok && tv.IsType() || builtinName(n, info) != "" {
					return true
				}
				callee := calleeOf(n, info)
				if callee == nil {
					if _, lit := unparen(n.Fun).(*ast.FuncLit); !lit {
						calledBy[anyValue] = append(calledBy[anyValue], fn)
					}
					return true
				}
				callee = callee.Origin()
				switch e := unparen(n.Fun).(type) {
				case *ast.Ident:
					callees[e] = true
				case *ast.SelectorExpr:
					callees[e.Sel] = true
					if x.isShared(info.TypeOf(e.X)) {
						mark(fn)
					}
				}
				if x.stdPkg(callee.Pkg()) {
					// Printing a value calls its String or Error.
					for _, arg := range n.Args {
						if held(info.TypeOf(arg)) {
							mark(fn)
						}
					}
					return true
				}
				calledBy[callee] = append(calledBy[callee], fn)
			case *ast.Ident:
				switch obj := info.Uses[n].(type) {
				case *types.Func:
					if !callees[n] {
						asValue[obj.Origin()] = true
					}
				case *types.Var:
					if isPkgVar(obj) && isPointer(obj.Type()) && held(obj.Type()) {
						mark(fn)
					}
				}
			}
			return true
		})
	}
	// Who runs when an interface's method or a function value is called.
	into := map[*types.Func][]types.Object{}
	for obj := range calledBy {
		m, ok := obj.(*types.Func)
		if !ok || receiverType(m) != nil {
			continue
		}
		if recv := m.Type().(*types.Signature).Recv(); recv == nil || !types.IsInterface(recv.Type()) {
			continue
		}
		if iface := x.declaredIn(m); iface != nil {
			if x.shared[iface] {
				for _, caller := range calledBy[m] {
					mark(caller)
				}
			}
			for _, fn := range x.implementers(iface, m) {
				into[fn] = append(into[fn], m)
			}
		}
	}
	for len(todo) > 0 {
		fn := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		for _, caller := range calledBy[fn] {
			mark(caller)
		}
		through := into[fn]
		if asValue[fn] {
			through = append(through[:len(through):len(through)], anyValue)
		}
		for _, obj := range through {
			for _, caller := range calledBy[obj] {
				mark(caller)
			}
			// Once is enough: every caller of it is marked.
			delete(calledBy, obj)
		}
	}
}
