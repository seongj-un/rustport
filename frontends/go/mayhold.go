package main

import "go/types"

// mayHold tells by types where a pointer that was put in a value may be when
// something is read out of that value. What it does not know it says yes to.
type mayHold struct {
	x *extractor
	// concrete are the program's types that are no interfaces, a generic
	// one as each of its instances.
	concrete []*types.Named
	// implement are those of them an interface may have a value of.
	implement map[*types.Interface][]*types.Named
	known     map[[2]types.Type]bool
}

func newMayHold(x *extractor) mayHold {
	m := mayHold{x: x, implement: map[*types.Interface][]*types.Named{}, known: map[[2]types.Type]bool{}}
	add := func(t types.Type) {
		if nt, ok := types.Unalias(t).(*types.Named); ok && !types.IsInterface(nt) && !x.stdPkg(nt.Obj().Pkg()) {
			m.concrete = append(m.concrete, nt)
		}
	}
	for _, p := range x.m.order {
		for _, obj := range p.info.Defs {
			if name, ok := obj.(*types.TypeName); ok {
				if nt, ok := name.Type().(*types.Named); ok && nt.TypeParams().Len() == 0 {
					add(nt)
				}
			}
		}
		for _, inst := range p.info.Instances {
			add(inst.Type)
		}
	}
	return m
}

// pointee is the declared type t is a pointer to, or nil.
func pointee(t types.Type) *types.TypeName {
	p, ok := t.Underlying().(*types.Pointer)
	if !ok {
		return nil
	}
	return declared(p.Elem())
}

// declared is the declaration of t, or nil for a type without a name.
func declared(t types.Type) *types.TypeName {
	if nt, ok := types.Unalias(t).(*types.Named); ok {
		return nt.Origin().Obj()
	}
	return nil
}

// be: a value of type t may be the pointer, whose type is of.
func (m *mayHold) be(t, of types.Type) bool {
	if t == nil {
		return false
	}
	t = types.Unalias(t)
	if _, param := t.(*types.TypeParam); param || types.Identical(t.Underlying(), of.Underlying()) {
		return true
	}
	if name := pointee(t); name != nil && name == pointee(of) {
		return true
	}
	iface, is := t.Underlying().(*types.Interface)
	other, either := of.Underlying().(*types.Interface)
	switch {
	case is && either:
		return true
	case is:
		return implements(of, iface)
	case either:
		_, basic := t.Underlying().(*types.Basic)
		return !basic && implements(t, other)
	}
	return false
}

// implements: t is an iface, for a type with type arguments by the names of
// the methods.
func implements(t types.Type, iface *types.Interface) bool {
	if types.Implements(t, iface) {
		return true
	}
	of := t
	if p, ok := t.Underlying().(*types.Pointer); ok {
		of = p.Elem()
	}
	nt, ok := types.Unalias(of).(*types.Named)
	if !ok || nt.TypeParams().Len() == 0 {
		return false
	}
	set := types.NewMethodSet(t)
	for i := range iface.NumMethods() {
		if fn := iface.Method(i); set.Lookup(fn.Pkg(), fn.Name()) == nil {
			return false
		}
	}
	return true
}

// hold: a value of type t may have the pointer, whose type is of, in it, but
// not in a value of the type that points at (scan.inOther).
func (m *mayHold) hold(t, of types.Type) bool {
	if t == nil {
		return false
	}
	key := [2]types.Type{t, of}
	got, known := m.known[key]
	if !known {
		got = m.search(t, of, false, map[*types.TypeName]bool{pointee(of): true})
		m.known[key] = got
	}
	return got
}

// search looks through what a t is made of. In a generic type (generic) its
// type parameters are nothing yet: the arguments are looked at beside it.
func (m *mayHold) search(t, of types.Type, generic bool, seen map[*types.TypeName]bool) bool {
	in := func(part types.Type) bool {
		if _, param := types.Unalias(part).(*types.TypeParam); param {
			return !generic
		}
		return m.be(part, of) || m.search(part, of, generic, seen)
	}
	t = types.Unalias(t)
	if nt, ok := t.(*types.Named); ok {
		for arg := range nt.TypeArgs().Types() {
			if in(arg) {
				return true
			}
		}
		if seen[nt.Origin().Obj()] {
			return false
		}
		seen[nt.Origin().Obj()] = true
		if nt.TypeArgs().Len() > 0 {
			nt, generic = nt.Origin(), true
		}
		t = nt
	}
	switch u := t.Underlying().(type) {
	case *types.Basic:
		return false
	case *types.Pointer:
		if _, param := types.Unalias(u.Elem()).(*types.TypeParam); param {
			return true // the argument is looked at as itself, not as `*A`
		}
		// A pointer to a pointer has that one in it.
		return m.be(u.Elem(), of) || m.search(u.Elem(), of, generic, seen)
	case *types.Slice:
		return in(u.Elem())
	case *types.Array:
		return in(u.Elem())
	case *types.Map:
		return in(u.Key()) || in(u.Elem())
	case *types.Struct:
		for f := range u.Fields() {
			if in(f.Type()) {
				return true
			}
		}
		return false
	case *types.Interface:
		return m.behind(t, u, of, seen)
	}
	return true // a function may read anything
}

// behind: a value of the interface t may have the pointer in it. One of the
// standard library may be anything that wraps another, but for an error.
func (m *mayHold) behind(t types.Type, iface *types.Interface, of types.Type, seen map[*types.TypeName]bool) bool {
	if iface.NumMethods() == 0 {
		return true
	}
	if nt, ok := t.(*types.Named); ok && nt.Obj().Pkg() != nil && m.x.stdPkg(nt.Obj().Pkg()) {
		return true
	}
	all, known := m.implement[iface]
	if !known {
		for _, nt := range m.concrete {
			if implements(types.NewPointer(nt), iface) {
				all = append(all, nt)
			}
		}
		m.implement[iface] = all
	}
	for _, nt := range all {
		if m.search(nt, of, false, seen) {
			return true
		}
	}
	return false
}
