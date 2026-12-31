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
// method may write decides how (receiver.go).

// findShared marks the project's interfaces that a value of some package
// variable's type may hold: the variable itself, or an element, key, field
// or pointee of it, however deep. So are the ones a value may hold that a
// function gives back while something else holds it (findKeptResults), the
// ones that may hold it, and the ones through which a value of another
// shared interface may be called and keep itself.
func (x *extractor) findShared() {
	x.shared = map[*types.TypeName]bool{}
	seen, many := map[types.Type]bool{}, instances{}
	var visit func(t types.Type)
	visit = func(t types.Type) {
		if t == nil || seen[t] || many.beyond(t) {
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
	for t := range x.keptTypes {
		visit(t.Type())
	}
	for grew := len(x.shared)+len(x.keptTypes) > 0; grew; {
		grew = false
		held := map[*types.TypeName]bool{}
		for name := range x.shared {
			if iface := name.Type().Underlying().(*types.Interface); iface.NumMethods() > 0 {
				for _, fn := range x.implementers(name, iface.Method(0)) {
					held[receiverType(fn)] = true
				}
			}
		}
		for obj := range x.declFile {
			name, ok := obj.(*types.TypeName)
			if !ok || x.shared[name] {
				continue
			}
			iface, ok := name.Type().Underlying().(*types.Interface)
			if !ok {
				continue
			}
			for i := 0; i < iface.NumMethods(); i++ {
				for _, fn := range x.implementers(name, iface.Method(i)) {
					if t := receiverType(fn); x.keptTypes[t] || held[t] && x.keepsReceiver(fn) {
						x.shared[name], grew = true, true
					}
				}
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
				if _, made := x.returnsNew(owner.p, owner.d, fn.Origin().Type().(*types.Signature)); made {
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
