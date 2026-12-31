package main

import (
	"go/ast"
	"go/types"
	"slices"
)

// What a use of a variable has to do with what one of its parts was given
// to (keptLocals), told by the types: `c.env["k"] = v` changes nothing of
// `c.words`, nor does `len(groups)` read an element of `groups`.

// touched is the memory a use reads or writes that another value may share:
// maps, by their types, and cells, the types of what a slice or a pointer
// points at. any: it may be anything (an interface's value, a function's).
type touched struct {
	any         bool
	maps, cells []types.Type
}

// manyTouched is how many types a touched lists; one with more is any.
const manyTouched = 64

func (t *touched) addMap(m types.Type) { t.maps = t.add(t.maps, m) }

func (t *touched) add(to []types.Type, one types.Type) []types.Type {
	if t.any || alike(to, one) {
		return to
	}
	if len(to) == manyTouched {
		t.any = true
		return to
	}
	return append(to, one)
}

// alike: one is in all, maybe by another name: `type set map[string]bool`
// is the map it was made of (`set(m)`).
func alike(all []types.Type, one types.Type) bool {
	for _, t := range all {
		if types.Identical(t.Underlying(), one.Underlying()) {
			return true
		}
	}
	return false
}

// cell adds a T a slice or a pointer points at. A slice may also be of an
// array in it (`x.sizes[:]`), whose elements are cells of their own; no
// other part of it can be in a slice of anything but T.
func (t *touched) cell(of types.Type) {
	t.cells = t.add(t.cells, of)
	t.arrays(of)
}

// arrays adds the elements of the arrays in a value of type t.
func (t *touched) arrays(of types.Type) {
	inline(of, func(part types.Type) {
		if arr, ok := part.Underlying().(*types.Array); ok {
			t.cells = t.add(t.cells, arr.Elem())
		}
	})
}

// inline visits t and the types of the fields and array elements that are
// in the memory of a t.
func inline(t types.Type, visit func(types.Type)) {
	todo := []types.Type{t}
	seen, many := map[types.Type]bool{}, instances{}
	for len(todo) > 0 {
		t := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if seen[t] || many.beyond(t) {
			continue
		}
		seen[t] = true
		visit(t)
		switch u := t.Underlying().(type) {
		case *types.Struct:
			for f := range u.Fields() {
				todo = append(todo, f.Type())
			}
		case *types.Array:
			todo = append(todo, u.Elem())
		}
	}
}

// manyInstances is how many instances of one generic type are looked at in
// another type. `type t[P any] struct{ next *t[*P] }` has no end: an error,
// which is passed over in a module with cgo.
const manyInstances = 256

// instances counts the ones of each generic type.
type instances map[*types.TypeName]int

// beyond: t is one instance more than are looked at.
func (n instances) beyond(t types.Type) bool {
	named, ok := types.Unalias(t).(*types.Named)
	if !ok || named.TypeArgs().Len() == 0 {
		return false
	}
	n[named.Obj()]++
	return n[named.Obj()] > manyInstances
}

// reached is what can be reached from a value of type t. With whole, every
// part of the cells is listed too, for the side that is asked about: a
// pointer to a field (`&items[0].n`) may point into one.
func (x *extractor) reached(t types.Type, whole bool) *touched {
	at := reachedBy{t, whole}
	if got, ok := x.reachedAll[at]; ok {
		return got
	}
	got := &touched{}
	if x.reachedAll == nil {
		x.reachedAll = map[reachedBy]*touched{}
	}
	x.reachedAll[at] = got
	cell := got.cell
	if whole {
		cell = func(of types.Type) {
			inline(of, func(part types.Type) { got.cells = got.add(got.cells, part) })
		}
	}
	todo := []types.Type{t}
	seen, many := map[types.Type]bool{}, instances{}
	for len(todo) > 0 && !got.any {
		t := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if t == nil {
			got.any = true
			break
		}
		if seen[t] || many.beyond(t) {
			continue
		}
		seen[t] = true
		switch u := t.Underlying().(type) {
		case *types.Basic:
			got.any = got.any || u.Kind() == types.Invalid || u.Kind() == types.UnsafePointer
		case *types.Slice:
			cell(u.Elem())
			todo = append(todo, u.Elem())
		case *types.Array:
			cell(u.Elem())
			todo = append(todo, u.Elem())
		case *types.Pointer:
			cell(u.Elem())
			todo = append(todo, u.Elem())
		case *types.Map:
			got.addMap(u)
			todo = append(todo, u.Key(), u.Elem())
		case *types.Struct:
			for f := range u.Fields() {
				todo = append(todo, f.Type())
			}
		default:
			got.any = true
		}
	}
	return got
}

type reachedBy struct {
	t     types.Type
	whole bool
}

func (t *touched) nothing() bool { return !t.any && len(t.maps)+len(t.cells) == 0 }

// meets: the use may read or write some of what a kept value has.
func (t *touched) meets(kept *touched) bool {
	if t.nothing() {
		return false
	}
	if t.any || kept.any {
		return true
	}
	for _, m := range t.maps {
		if alike(kept.maps, m) {
			return true
		}
	}
	for _, c := range t.cells {
		if alike(kept.cells, c) {
			return true
		}
	}
	return false
}

// touches is what the use of a variable at the top of stack touches, and
// the type of the part of it that is used: `c.words` of c. A part that is
// only put in another variable of the function (given) is read, not what it
// has: the uses of that variable tell what is done with it.
func (x *extractor) touches(stack []ast.Node, info *types.Info, given bool) (*touched, types.Type) {
	cur := stack[len(stack)-1].(ast.Expr)
	t := info.TypeOf(cur)
	got := &touched{}
	// shared: the part is in memory others may point at; field: as a field
	// of what they point at, which is a cell already.
	shared, field := false, false
	enter := func(of types.Type) {
		got.cells = got.add(got.cells, of)
		t, shared, field = of, true, false
	}
	i := len(stack) - 2
climb:
	for ; i >= 0 && t != nil; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
		case *ast.StarExpr:
			ptr, ok := t.Underlying().(*types.Pointer)
			if !ok {
				break climb
			}
			enter(ptr.Elem())
			cur = p
		case *ast.SelectorExpr:
			sel := info.Selections[p]
			if p.X != cur || sel == nil || sel.Kind() != types.FieldVal || len(sel.Index()) != 1 {
				break climb
			}
			if ptr, ok := t.Underlying().(*types.Pointer); ok {
				enter(ptr.Elem())
			}
			t, field = sel.Type(), true
			cur = p
		case *ast.IndexExpr:
			if p.X != cur {
				break climb
			}
			of := t.Underlying()
			if ptr, ok := of.(*types.Pointer); ok {
				enter(ptr.Elem())
				of = ptr.Elem().Underlying()
			}
			switch u := of.(type) {
			case *types.Map:
				got.addMap(u)
				t, shared, field = u.Elem(), false, false
			case *types.Slice:
				enter(u.Elem())
			case *types.Array:
				enter(u.Elem())
			default:
				break climb
			}
			cur = p
		default:
			break climb
		}
	}
	if t == nil {
		return &touched{any: true}, nil
	}
	if shared && !field {
		got.cell(t)
	} else {
		got.arrays(t)
	}
	var parent ast.Node
	if i >= 0 {
		parent = stack[i]
	}
	deep := !given
	switch p := parent.(type) {
	case *ast.CallExpr:
		switch name := builtinName(p, info); {
		case (name == "len" || name == "cap") && len(p.Args) == 1:
			// The number of elements, not one of them.
			deep = false
			if m, ok := t.Underlying().(*types.Map); ok {
				got.addMap(m)
			}
		case name == "copy" || name == "append" && !deep:
			// The elements, but not what they have.
			s, ok := t.Underlying().(*types.Slice)
			if ok && (name == "copy" || p.Args[0] == cur || p.Ellipsis.IsValid()) {
				deep = false
				got.cell(s.Elem())
			}
		}
	case *ast.AssignStmt: // `groups[k] = m` changes no map that was in groups
		deep = deep && !slices.Contains(p.Lhs, cur)
	case *ast.RangeStmt:
		if p.X != cur {
			break
		}
		blank := p.Value == nil
		if id, ok := p.Value.(*ast.Ident); ok && id.Name == "_" {
			blank = true
		}
		if !blank && deep {
			break
		}
		switch u := t.Underlying().(type) {
		case *types.Slice:
			deep = false
			if !blank {
				got.cell(u.Elem())
			}
		case *types.Map:
			deep = false
			got.addMap(u)
		}
	}
	if deep {
		all := x.reached(t, false)
		got.any = got.any || all.any
		for _, m := range all.maps {
			got.addMap(m)
		}
		for _, c := range all.cells {
			got.cells = got.add(got.cells, c)
		}
	}
	return got, t
}
