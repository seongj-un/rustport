package main

import "go/types"

// receiverType is the named project type fn is a method of; nil for a
// function, an interface's method and a generic type's.
func receiverType(fn *types.Func) *types.TypeName {
	recv := fn.Type().(*types.Signature).Recv()
	if recv == nil {
		return nil
	}
	t := types.Unalias(recv.Type())
	if ptr, ok := t.(*types.Pointer); ok {
		t = types.Unalias(ptr.Elem())
	}
	nt, ok := t.(*types.Named)
	if !ok || types.IsInterface(nt) || nt.TypeParams().Len() > 0 {
		return nil
	}
	return nt.Obj()
}

// implementers are the methods that may run when method m of the interface
// iface is called.
func (x *extractor) implementers(iface *types.TypeName, m *types.Func) []*types.Func {
	nt, ok := iface.Type().(*types.Named)
	if !ok || nt.TypeParams().Len() > 0 {
		return nil
	}
	want := nt.Underlying().(*types.Interface)
	var found []*types.Func
	for _, fn := range x.methodsNamed[m.Name()] {
		if types.Implements(types.NewPointer(receiverType(fn).Type()), want) {
			found = append(found, fn)
		}
	}
	return found
}
