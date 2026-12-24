package main

import (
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
	x.follower = &follower{x: x, found: map[*types.Var]*keeping{}, final: map[*types.Var]bool{}}
	var hits []keptUse
	x.follower.settle(func() {
		hits = nil
		for _, fd := range x.allFuncs() {
			fn, ok := fd.p.info.Defs[fd.d.Name].(*types.Func)
			if !ok {
				continue
			}
			sig := fn.Type().(*types.Signature)
			locals, made := x.returnsNew(fd.p, fd.d, sig)
			if !made || len(locals) == 0 {
				continue
			}
			s := x.follower.scan(fd, newKeeping())
			s.made = locals
			for _, v := range sortedVars(locals) {
				s.local(v, whole)
			}
			if !s.out.held {
				continue
			}
			x.keptResults[fn] = true
			target := types.Unalias(sig.Results().At(0).Type().(*types.Pointer).Elem())
			if nt, ok := target.(*types.Named); ok && nt.TypeParams().Len() == 0 && !types.IsInterface(nt) {
				if _, own := x.declFile[nt.Obj()]; own {
					x.keptTypes[nt.Obj()] = true
				}
			}
			if s.hit != nil {
				hits = append(hits, *s.hit)
			}
		}
	})
	sort.Slice(hits, func(i, j int) bool { return hits[i].pos < hits[j].pos })
	for i, h := range hits {
		if i > 0 && h == hits[i-1] {
			continue // two functions that call the one it is in
		}
		x.m.unsupported(x.fileAt(h.pos), h.pos, h.construct)
	}
}

// keptUse is a use that keeps a pointer where Rust cannot share it.
type keptUse struct {
	pos       token.Pos
	construct string
}
