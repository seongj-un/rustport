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
	x.follower = newFollower(x)
	x.follower.settle(func() {
		for _, fd := range x.allFuncs() {
			if fn, ok := fd.p.info.Defs[fd.d.Name].(*types.Func); ok {
				x.follower.keepsResult(fn)
			}
		}
	})
	x.follower.settled = true
	var hits []keptUse
	for _, hit := range x.follower.results {
		if hit != nil {
			hits = append(hits, *hit)
		}
	}
	sort.Slice(hits, func(i, j int) bool { return hits[i].pos < hits[j].pos })
	for i, h := range hits {
		if i > 0 && h == hits[i-1] {
			continue // two functions that call the one it is in
		}
		x.m.unsupported(x.fileAt(h.pos), h.pos, h.construct)
	}
}

// keepsResult: fn gives back a new `*T`, and kept when it put the pointer
// somewhere it stays before that. What another function puts in such a
// result is not its own, so fn is read when it is asked for, whichever is
// first in the program. Of functions that call each other one asks while fn
// is being read, and is read again if the answer was wrong then.
func (f *follower) keepsResult(fn *types.Func) (made, kept bool) {
	x := f.x
	fd, ok := x.declOf[fn]
	if !ok {
		return false, false
	}
	locals, made := x.returnsNew(fd.p, fd.d, fn.Type().(*types.Signature))
	if !made || len(locals) == 0 || f.settled {
		return made, x.keptResults[fn]
	}
	f.asked(fn)
	if _, read := f.results[fn]; !read {
		f.readResult(fn)
	}
	return true, x.keptResults[fn]
}

func (f *follower) readResult(fn *types.Func) {
	x := f.x
	_, read := f.results[fn]
	f.results[fn] = nil
	fd := x.declOf[fn]
	sig := fn.Type().(*types.Signature)
	s := f.scan(fd, newKeeping(), f.one(sig.Results().At(0).Type()))
	s.made, _ = x.returnsNew(fd.p, fd.d, sig)
	f.reading = append(f.reading, fn)
	for _, v := range sortedVars(s.made) {
		s.local(v, whole)
	}
	f.reading = f.reading[:len(f.reading)-1]
	f.results[fn] = s.hit
	if !s.out.stays || x.keptResults[fn] {
		return
	}
	x.keptResults[fn] = true
	f.changed(fn, !read)
	target := types.Unalias(sig.Results().At(0).Type().(*types.Pointer).Elem())
	if nt, ok := target.(*types.Named); ok && nt.TypeParams().Len() == 0 && !types.IsInterface(nt) {
		if _, own := x.declFile[nt.Obj()]; own {
			x.keptTypes[nt.Obj()] = true
		}
	}
}

// keptUse is a use that keeps a pointer where Rust cannot share it.
type keptUse struct {
	pos       token.Pos
	construct string
}

// sharesPointers: more than one place may have a pointer to the same value of
// type t, which is a `go::Ptr` then.
func (x *extractor) sharesPointers(t *types.TypeName) bool {
	return x.registered[t] || x.registries[t] || x.keptTypes[t]
}

// keepsReceiver: the method may leave the pointer it is called on
// somewhere, or gives it back in a function or an interface's value.
func (x *extractor) keepsReceiver(fn *types.Func) bool {
	sig := fn.Type().(*types.Signature)
	if !pointerReceiver(fn) {
		return false
	}
	var k *keeping
	of := x.follower.one(sig.Recv().Type())
	x.follower.settle(func() { k = x.follower.param(sig.Recv(), whole, of) })
	for g := range k.gives {
		if (g.as == whole || g.as == within) && !isPointer(sig.Results().At(g.result).Type()) {
			return true
		}
	}
	return k.held
}
