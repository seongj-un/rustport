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
	// anyValue stands for every function value: it calls each function that
	// is used as a value or has a function literal in it.
	noSig := types.NewSignatureType(nil, nil, nil, nil, nil, false)
	anyValue := types.NewFunc(token.NoPos, nil, "func", noSig)
	calledBy := map[*types.Func][]*types.Func{}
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
	read := func(fn *types.Func, body ast.Node, info *types.Info) {
		callees := map[*ast.Ident]bool{}
		ast.Inspect(body, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.FuncLit:
				calledBy[fn] = append(calledBy[fn], anyValue)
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
			case *ast.SelectorExpr: // `run := registry[name].Run`
				if _, ok := info.Uses[n.Sel].(*types.Func); ok && !callees[n.Sel] && x.isShared(info.TypeOf(n.X)) {
					mark(anyValue)
				}
			case *ast.Ident:
				switch obj := info.Uses[n].(type) {
				case *types.Func:
					if !callees[n] {
						calledBy[obj.Origin()] = append(calledBy[obj.Origin()], anyValue)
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
	for fn, fd := range x.declOf {
		read(fn, fd.d.Body, fd.p.info)
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			for _, d := range f.ast.Decls {
				d, ok := d.(*ast.GenDecl)
				if !ok || d.Tok != token.VAR {
					continue
				}
				// `var run = func(name string) { registry[name].Run() }`, as
				// if a function gave the value.
				for _, spec := range d.Specs {
					read(types.NewFunc(spec.Pos(), nil, "init", noSig), spec, p.info)
				}
			}
		}
	}
	// Who runs when an interface's method is called.
	into := map[*types.Func][]*types.Func{}
	for m := range calledBy {
		if receiverType(m) != nil {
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
		for _, m := range into[fn] {
			for _, caller := range calledBy[m] {
				mark(caller)
			}
			// Once is enough: every caller of it is marked.
			delete(calledBy, m)
		}
	}
}
