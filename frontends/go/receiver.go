package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"slices"
)

// What the methods of a program that keeps interface values in package
// variables do (issue #104): what a call writes of its receiver, which
// decides `&self` or `&mut self` in the types whose values such a variable
// may hold, and whether it may call a method of one of those values again.

// sharedReceiver are the methods the rules give `&self` whatever their
// receiver (SHARED_RECEIVER in go_rules.rs).
var sharedReceiver = map[string]bool{"Error": true, "String": true, "Unwrap": true, "Is": true}

// readStd are the standard methods with a pointer receiver that only read
// it, and the ones of standard interfaces that only read their value.
var readStd = map[string]bool{
	"strings.Builder.String": true, "strings.Builder.Len": true,
	"bufio.Writer.Buffered": true, "bufio.Writer.Available": true,
	"bufio.Scanner.Text": true, "bufio.Scanner.Bytes": true, "bufio.Scanner.Err": true,
	"os.File.Name":        true,
	"fmt.Stringer.String": true, "sort.Interface.Len": true, "sort.Interface.Less": true,
}

// printStd are the standard functions that only read a pointer they are
// given. Any other one given a pointer may write through it (`fmt.Sscan`).
var printStd = map[string]bool{
	"fmt.Print": true, "fmt.Println": true, "fmt.Printf": true,
	"fmt.Sprint": true, "fmt.Sprintln": true, "fmt.Sprintf": true,
	"fmt.Fprint": true, "fmt.Fprintln": true, "fmt.Fprintf": true,
	"fmt.Errorf": true,
}

// reach is what a write to a place changes: something that is seen after
// the call (own false: a value receiver's own copy, or what a local holds
// by itself), and something behind a slice, map or pointer the receiver
// refers to, which other values may refer to too.
type reach struct{ seen, behind bool }

// receiverFacts is what is known of the methods, by the function: the ones
// whose call writes what is seen after it, the ones that write behind the
// receiver, and the ones that may call a method of a shared interface.
type receiverFacts struct {
	writes, behind map[*types.Func]bool
}

// bodyIndex is one method's body: the parent of every node and the uses of
// every variable.
type bodyIndex struct {
	info   *types.Info
	parent map[ast.Node]ast.Node
	uses   map[*types.Var][]*ast.Ident
}

func indexBody(d *ast.FuncDecl, info *types.Info) *bodyIndex {
	b := &bodyIndex{info: info, parent: map[ast.Node]ast.Node{}, uses: map[*types.Var][]*ast.Ident{}}
	var stack []ast.Node
	ast.Inspect(d.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		if len(stack) > 0 {
			b.parent[n] = stack[len(stack)-1]
		}
		stack = append(stack, n)
		if id, ok := n.(*ast.Ident); ok {
			if v, ok := info.Uses[id].(*types.Var); ok {
				b.uses[v] = append(b.uses[v], id)
			}
		}
		return true
	})
	return b
}

// findRegistered marks the project's types whose values a shared interface
// may hold: they or pointers to them implement one. x.registries are the
// types with such values in them that a package variable is, by itself or
// by a pointer (`var commands = &Registry{..}`), or that x.keptTypes has,
// and the ones in a value of one of all these: a Registry in a field is
// borrowed with what it is in (`app.commands.Names()`, issue #231). The
// methods of both have the receiver that what they do asks for
// (followsEffect).
func (x *extractor) findRegistered() {
	x.registered = map[*types.TypeName]bool{}
	x.registries = map[*types.TypeName]bool{}
	x.pointedAt, x.inPlace = map[*types.TypeName]bool{}, map[*types.TypeName]bool{}
	for obj := range x.shared {
		iface, ok := obj.Type().Underlying().(*types.Interface)
		if !ok || iface.NumMethods() == 0 {
			continue
		}
		for _, fn := range x.implementers(obj, iface.Method(0)) {
			x.registered[receiverType(fn)] = true
		}
	}
	var todo []types.Type
	// add: a value that is not a pointer has the types of parts in place.
	add := func(parts []types.Type, pointer bool) {
		for _, t := range parts {
			if named, ok := types.Unalias(t).(*types.Named); ok && !pointer {
				x.inPlace[named.Obj()] = true
			}
			todo = append(todo, t)
		}
	}
	for _, p := range x.m.order {
		scope := p.types.Scope()
		for _, name := range scope.Names() {
			if v, ok := scope.Lookup(name).(*types.Var); ok {
				add([]types.Type{v.Type()}, false)
				if of := pointee(v.Type()); of != nil {
					x.pointedAt[of] = true
				}
			}
		}
	}
	for t := range x.keptTypes {
		todo = append(todo, t.Type())
	}
	for t := range x.registered {
		todo = append(todo, t.Type())
	}
	holders := x.handleHolders()
	holds := func(t *types.Named) bool { return x.isShared(t) || holders[t.Obj()] }
	seen := map[types.Type]bool{}
	for len(todo) > 0 {
		t := types.Unalias(todo[len(todo)-1])
		todo = todo[:len(todo)-1]
		if seen[t] {
			continue
		}
		seen[t] = true
		if named, ok := t.(*types.Named); ok {
			if _, own := x.declFile[named.Obj()]; !own || types.IsInterface(named) {
				continue
			}
			if slices.ContainsFunc(x.namedIn(named), holds) {
				x.registries[named.Obj()] = true
			} else if !x.registered[named.Obj()] {
				continue
			}
			if named.TypeArgs().Len() > 0 {
				continue // the rules do not look into a generic type either
			}
		}
		add(partsOf(t), isPointer(t))
	}
}

// partsOf are the types of what is in a value of type t: its elements, its
// fields, or what it points at.
func partsOf(t types.Type) []types.Type {
	switch t := t.Underlying().(type) {
	case *types.Slice:
		return []types.Type{t.Elem()}
	case *types.Array:
		return []types.Type{t.Elem()}
	case *types.Pointer:
		return []types.Type{t.Elem()}
	case *types.Map:
		return []types.Type{t.Key(), t.Elem()}
	case *types.Struct:
		var parts []types.Type
		for f := range t.Fields() {
			parts = append(parts, f.Type())
		}
		return parts
	}
	return nil
}

// namedIn are the project's types with a name in a value of type t, and in
// the type arguments of those. What is in one of them is not looked at.
func (x *extractor) namedIn(t types.Type) (all []*types.Named) {
	seen := map[types.Type]bool{}
	todo := []types.Type{t}
	for len(todo) > 0 {
		t := types.Unalias(todo[len(todo)-1])
		todo = todo[:len(todo)-1]
		if seen[t] {
			continue
		}
		seen[t] = true
		if named, ok := t.(*types.Named); ok {
			if _, own := x.declFile[named.Obj()]; own {
				all = append(all, named)
				todo = slices.AppendSeq(todo, named.TypeArgs().Types())
			}
		} else {
			todo = append(todo, partsOf(t)...)
		}
	}
	return all
}

// handleHolders are the project's types with a value of a shared interface
// in them. All are found at once: with a search from each, 8,000 types that
// have one another in them took 7 s (issue #231). An interface that is only
// a type argument is taken for one that the generic type has.
func (x *extractor) handleHolders() map[*types.TypeName]bool {
	in := map[*types.TypeName][]*types.TypeName{} // what each type is in
	holders := map[*types.TypeName]bool{}
	var todo []*types.TypeName
	for obj := range x.declFile {
		name, ok := obj.(*types.TypeName)
		if !ok || name.IsAlias() || types.IsInterface(name.Type()) {
			continue
		}
		for _, part := range partsOf(name.Type()) {
			for _, named := range x.namedIn(part) {
				if x.isShared(named) && !holders[name] {
					holders[name] = true
					todo = append(todo, name)
				}
				in[named.Obj()] = append(in[named.Obj()], name)
			}
		}
	}
	for len(todo) > 0 {
		name := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		for _, outer := range in[name] {
			if !holders[outer] {
				holders[outer] = true
				todo = append(todo, outer)
			}
		}
	}
	return holders
}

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
// iface is called. A type may have the interface's method from a type it
// embeds and another one of the same name itself (`open` of another
// package), and types.Implements holds for any type that embeds one the
// checker could not find: the method itself has to be m.
func (x *extractor) implementers(iface *types.TypeName, m *types.Func) []*types.Func {
	nt, ok := iface.Type().(*types.Named)
	if !ok || nt.TypeParams().Len() > 0 {
		return nil
	}
	want := nt.Underlying().(*types.Interface)
	var found []*types.Func
	for _, fn := range x.methodsNamed[m.Name()] {
		if fn.Id() == m.Id() && types.Identical(fn.Type(), m.Type()) &&
			types.Implements(types.NewPointer(receiverType(fn).Type()), want) {
			found = append(found, fn)
		}
	}
	return found
}

// declaredIn is the project's interface type m is a method of, or nil.
func (x *extractor) declaredIn(m *types.Func) *types.TypeName {
	nt, ok := types.Unalias(m.Type().(*types.Signature).Recv().Type()).(*types.Named)
	if !ok {
		return nil
	}
	if _, own := x.declFile[nt.Obj()]; !own {
		return nil
	}
	return nt.Obj()
}

// takesMut: the rules write the method with `&mut self` whatever its body
// does.
func (x *extractor) takesMut(fn *types.Func) bool {
	return pointerReceiver(fn) && !sharedReceiver[fn.Name()] && !x.byEffect(fn)
}

// byEffect: fn is a method of a type whose receivers follow what the
// methods do.
func (x *extractor) byEffect(fn *types.Func) bool {
	return x.followsEffect(receiverType(fn))
}

// followsEffect is byEffect for all the methods of a type. The rules read
// it (ByEffect of the IR): the parameters the methods are called on are
// borrowed for what they do too, and the two must agree.
func (x *extractor) followsEffect(t *types.TypeName) bool {
	return x.registered[t] || x.registries[t]
}

func pointerReceiver(fn *types.Func) bool {
	recv := fn.Type().(*types.Signature).Recv()
	if recv == nil {
		return false
	}
	_, ptr := types.Unalias(recv.Type()).(*types.Pointer)
	return ptr
}

// analyzeReceivers fills x.paramFlags and x.facts. What a function does
// with a parameter depends on the methods it calls on it, and what a
// method does with its receiver on the functions it gives it to, so both
// are read again until no more methods are found writing. A program that
// takes more rounds than any real one has every method count as writing,
// which is never wrong, only stricter. A program with no shared interface
// needs none of it: its receivers are what the source says.
func (x *extractor) analyzeReceivers() {
	if len(x.shared) == 0 {
		x.analyzeParams()
		return
	}
	const rounds = 8
	x.findRegistered()
	bodies := map[*types.Func]*bodyIndex{}
	for fn, fd := range x.declOf {
		if fn.Type().(*types.Signature).Recv() != nil {
			bodies[fn] = indexBody(fd.d, fd.p.info)
		}
	}
	writing := 0
	for round := 0; ; round++ {
		x.analyzeParams()
		if round == rounds {
			break
		}
		x.facts = x.receiverWrites(bodies)
		if len(x.facts.writes) == writing {
			break
		}
		writing = len(x.facts.writes)
		if round == rounds-1 {
			for fn := range bodies {
				x.facts.writes[fn], x.facts.behind[fn] = true, true
			}
		}
	}
	x.findKeepers()
	x.analyzeParams()
	x.findReentrant()
}

// writesValue: a call of the value receiver method fn of a type whose
// values package variables may hold changes a map or slice that the copy
// it gets shares.
func (x *extractor) writesValue(fn *types.Func) bool {
	return x.facts.writes[fn] && x.registered[receiverType(fn)]
}

// methodCall is a method called on what a receiver holds.
type methodCall struct {
	callee types.Object
	at     reach
}

// receiverWrites tells, for every method of the project, whether a call
// may change what other holders of the receiver see: for a pointer
// receiver anything it points at, for a value receiver only what the copy
// shares (`h.counts[k]++`; `h.n++` changes the method's own copy). A use
// it does not know counts as a write. A method that only calls such a
// method on its receiver writes too, through any chain of calls, and so
// does one that calls a method of an interface that some implementing
// type writes in.
func (x *extractor) receiverWrites(bodies map[*types.Func]*bodyIndex) receiverFacts {
	facts := receiverFacts{writes: map[*types.Func]bool{}, behind: map[*types.Func]bool{}}
	writes, behind := map[types.Object]bool{}, map[types.Object]bool{}
	type edge struct {
		caller types.Object
		at     reach
	}
	calledBy := map[types.Object][]edge{}
	var todo []types.Object
	mark := func(obj types.Object, w, b bool) {
		if w && !writes[obj] || b && !behind[obj] {
			writes[obj] = writes[obj] || w
			behind[obj] = behind[obj] || b
			todo = append(todo, obj)
		}
	}
	known := map[types.Object]bool{}
	var link func(obj types.Object)
	// link adds the edges into an interface (its methods) or one of its
	// methods (the implementing types').
	link = func(obj types.Object) {
		if known[obj] {
			return
		}
		known[obj] = true
		switch obj := obj.(type) {
		case *types.TypeName:
			iface := obj.Type().Underlying().(*types.Interface)
			for i := 0; i < iface.NumMethods(); i++ {
				m := iface.Method(i).Origin()
				if x.declaredIn(m) == nil {
					continue
				}
				calledBy[m] = append(calledBy[m], edge{obj, reach{true, true}})
				link(m)
			}
		case *types.Func:
			iface := x.declaredIn(obj)
			if x.shared[iface] {
				return
			}
			for _, fn := range x.implementers(iface, obj) {
				calledBy[fn] = append(calledBy[fn], edge{obj, reach{true, true}})
				if x.takesMut(fn) {
					mark(obj, true, false)
				}
			}
		}
	}
	for fn, body := range bodies {
		s := receiverScan{x: x, b: body, info: body.info, done: map[followed]bool{}}
		s.follow(fn.Type().(*types.Signature).Recv(), reach{seen: true})
		s.run()
		mark(fn, s.writes, s.behind)
		for _, call := range s.calls {
			if m, ok := call.callee.(*types.Func); !ok || types.IsInterface(m.Type().(*types.Signature).Recv().Type()) {
				link(call.callee)
			}
			calledBy[call.callee] = append(calledBy[call.callee], edge{fn, call.at})
		}
	}
	for len(todo) > 0 {
		obj := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		for _, e := range calledBy[obj] {
			mark(e.caller, writes[obj], behind[obj] || writes[obj] && e.at.behind)
		}
	}
	for obj, w := range writes {
		if fn, ok := obj.(*types.Func); ok && w {
			facts.writes[fn] = true
		}
	}
	for obj, b := range behind {
		if fn, ok := obj.(*types.Func); ok && b {
			facts.behind[fn] = true
		}
	}
	return facts
}

// followed is a variable whose uses are read: the receiver, or a local
// that holds a part of what the receiver does (`words := l.words`, `for _,
// row := range b.cells`); at is what a write through it changes when it is
// a pointer.
type followed struct {
	v  *types.Var
	at reach
}

// receiverScan reads one method's body for its receiver: whether the body
// itself may write what the receiver holds, and the project methods it
// calls on the receiver or a part of it.
type receiverScan struct {
	x      *extractor
	b      *bodyIndex
	info   *types.Info
	done   map[followed]bool
	todo   []followed
	writes bool
	behind bool
	calls  []methodCall
}

func (s *receiverScan) follow(v *types.Var, at reach) {
	f := followed{v, at}
	if v != nil && !s.done[f] {
		s.done[f] = true
		s.todo = append(s.todo, f)
	}
}

func (s *receiverScan) run() {
	for len(s.todo) > 0 {
		f := s.todo[len(s.todo)-1]
		s.todo = s.todo[:len(s.todo)-1]
		for _, id := range s.b.uses[f.v] {
			s.use(id, f.at)
		}
	}
}

// write: something at a place is changed; unknown: a use the analysis does
// not know may change anything.
func (s *receiverScan) write(at reach) {
	s.writes = s.writes || at.seen
	s.behind = s.behind || at.behind
}

func (s *receiverScan) unknown() { s.write(reach{true, true}) }

// typeOf is the type of e; of `v, ok := m[k]` and `v, ok := e.(T)` the
// value's.
func (s *receiverScan) typeOf(e ast.Expr) types.Type {
	t := s.info.TypeOf(e)
	if tuple, ok := t.(*types.Tuple); ok && tuple.Len() > 0 {
		return tuple.At(0).Type()
	}
	return t
}

func isPointer(t types.Type) bool {
	if t == nil {
		return false
	}
	_, ok := t.Underlying().(*types.Pointer)
	return ok
}

// use reads one use of a followed variable from its surroundings, up the
// fields, elements and pointees it goes through.
func (s *receiverScan) use(id *ast.Ident, at reach) {
	var cur ast.Expr = id
	// cur is the variable itself; it is the address of the place `now`.
	bare, address := true, false
	// now is what a write to cur changes.
	var now reach
	// target is what a write behind cur changes.
	target := func() reach {
		switch {
		case address:
			return now
		case bare && isPointer(s.typeOf(cur)):
			return at
		}
		return reach{true, true}
	}
	step := func(next ast.Expr) { cur, bare, address = next, false, false }
	p := s.b.parent[id]
climb:
	for ; p != nil; p = s.b.parent[p] {
		switch p := p.(type) {
		case *ast.ParenExpr:
			cur = p
		case *ast.StarExpr:
			now = target()
			step(p)
		case *ast.SliceExpr:
			if p.X != cur {
				return // a bound
			}
			step(p)
		case *ast.IndexExpr:
			if p.X != cur {
				return // an index or key
			}
			if address || isRefType(s.typeOf(cur)) {
				now = target()
			}
			step(p)
		case *ast.SelectorExpr:
			sel := s.info.Selections[p]
			if sel == nil || p.X != cur {
				s.unknown()
				return
			}
			if sel.Kind() != types.FieldVal {
				if address || isPointer(s.typeOf(cur)) {
					now = target()
				}
				s.method(p, sel, s.typeOf(cur), now)
				return
			}
			if address || isPointer(s.typeOf(cur)) || sel.Indirect() {
				now = target()
			}
			step(p)
		case *ast.TypeAssertExpr:
			if p.Type == nil {
				s.typeSwitch(p)
				return
			}
			step(p)
		case *ast.UnaryExpr:
			if p.Op != token.AND {
				return
			}
			cur, bare, address = p, false, true
		case *ast.CallExpr:
			// A conversion holds what it converts, and so may what append
			// gives; anything else is a call.
			if tv, ok := s.info.Types[p.Fun]; ok && tv.IsType() && p.Fun != cur {
				step(p)
				continue
			}
			if builtinName(p, s.info) == "append" && p.Args[0] == cur {
				step(p)
				continue
			}
			break climb
		default:
			break climb
		}
	}
	t := s.typeOf(cur)
	if p == nil || t == nil {
		s.unknown()
		return
	}
	pointer := address || isPointer(t)
	// A slice, map, pointer or interface value handed on: it is still
	// what the receiver holds.
	handed := pointer || isRefType(t) || holdsShared(t, 0) || types.IsInterface(t) && !s.x.isShared(t)
	// give follows what lhs gets. A slice or map put anywhere but in a
	// local variable is copied in Rust with either receiver; a pointer
	// is not.
	give := func(lhs ast.Expr) {
		if v := localOf(lhs, s.info); v != nil {
			s.follow(v, target())
		} else if id, ok := unparen(lhs).(*ast.Ident); pointer && !(ok && id.Name == "_") {
			s.unknown()
		}
	}
	switch p := p.(type) {
	case *ast.AssignStmt:
		for _, lhs := range p.Lhs {
			if lhs == cur {
				if !bare { // else the variable itself gets another value
					s.write(now)
				}
				return
			}
		}
		for j, rhs := range p.Rhs {
			if rhs == cur && handed && j < len(p.Lhs) {
				give(p.Lhs[j])
			}
		}
	case *ast.ValueSpec:
		for j, value := range p.Values {
			if value == cur && handed && j < len(p.Names) {
				give(p.Names[j])
			}
		}
	case *ast.IncDecStmt:
		if !bare {
			s.write(now)
		}
	case *ast.RangeStmt:
		if p.X != cur {
			if !bare {
				s.write(now)
			}
			return
		}
		key, elem := rangeTypes(t)
		s.each(p.Key, key)
		s.each(p.Value, elem)
	case *ast.CallExpr:
		for k, arg := range p.Args {
			if arg == cur && handed {
				s.argument(p, k, t, pointer, target())
			}
		}
	case *ast.ReturnStmt, *ast.CompositeLit, *ast.KeyValueExpr:
		if pointer {
			s.unknown()
		}
	case *ast.BinaryExpr, *ast.IfStmt, *ast.ForStmt, *ast.SwitchStmt, *ast.CaseClause, *ast.ExprStmt:
	default:
		s.unknown()
	}
}

// each: a loop variable gets the values of type t of what the receiver
// holds, one after the other.
func (s *receiverScan) each(lhs ast.Expr, t types.Type) {
	if lhs == nil || t == nil {
		return
	}
	if !isRefType(t) && !holdsShared(t, 0) && (!types.IsInterface(t) || s.x.isShared(t)) {
		return
	}
	if v := localOf(lhs, s.info); v != nil {
		s.follow(v, reach{true, true})
	} else if id, ok := unparen(lhs).(*ast.Ident); isPointer(t) && !(ok && id.Name == "_") {
		s.unknown()
	}
}

// rangeTypes are the types of the keys and values `range` gives for a t;
// nil for the ones that are no part of it.
func rangeTypes(t types.Type) (key, elem types.Type) {
	if ptr, ok := t.Underlying().(*types.Pointer); ok {
		t = ptr.Elem()
	}
	switch u := t.Underlying().(type) {
	case *types.Slice:
		return nil, u.Elem()
	case *types.Array:
		return nil, u.Elem()
	case *types.Map:
		return u.Key(), u.Elem()
	}
	return nil, nil
}

// localOf is the local variable e names, or nil.
func localOf(e ast.Expr, info *types.Info) *types.Var {
	id, ok := unparen(e).(*ast.Ident)
	if !ok {
		return nil
	}
	v, _ := info.Defs[id].(*types.Var)
	if v == nil {
		v, _ = info.Uses[id].(*types.Var)
	}
	if v == nil || v.Pkg() == nil || v.Parent() == v.Pkg().Scope() {
		return nil
	}
	return v
}

func builtinName(call *ast.CallExpr, info *types.Info) string {
	if id, ok := unparen(call.Fun).(*ast.Ident); ok {
		if b, ok := info.Uses[id].(*types.Builtin); ok {
			return b.Name()
		}
	}
	return ""
}

// typeSwitch: `switch v := h.last.(type)`: v holds the value in every case.
func (s *receiverScan) typeSwitch(e *ast.TypeAssertExpr) {
	var n ast.Node = e
	for n != nil {
		if sw, ok := n.(*ast.TypeSwitchStmt); ok {
			for _, clause := range sw.Body.List {
				if v, ok := s.info.Implicits[clause].(*types.Var); ok {
					s.follow(v, reach{true, true})
				}
			}
			return
		}
		n = s.b.parent[n]
	}
}

// method: a method selected on the receiver or on a part of it, of type t.
// One with a value receiver gets a copy, which may still share.
func (s *receiverScan) method(se *ast.SelectorExpr, sel *types.Selection, t types.Type, now reach) {
	fn, _ := sel.Obj().(*types.Func)
	var called ast.Node = se
	parent := s.b.parent[called]
	for {
		paren, ok := parent.(*ast.ParenExpr)
		if !ok {
			break
		}
		called, parent = paren, s.b.parent[paren]
	}
	call, ok := parent.(*ast.CallExpr)
	if fn == nil || sel.Kind() != types.MethodVal || !ok || call.Fun != called {
		s.unknown() // a method value holds the receiver
		return
	}
	fn = fn.Origin()
	if types.IsInterface(fn.Type().(*types.Signature).Recv().Type()) {
		switch {
		case s.x.isShared(t):
		case fn.Pkg() == nil: // error's
		case s.x.stdPkg(fn.Pkg()):
			if !readStd[stdKey(fn)] {
				s.unknown()
			}
		case s.x.declaredIn(fn) == nil:
			s.unknown()
		default:
			s.calls = append(s.calls, methodCall{fn, reach{true, true}})
		}
		return
	}
	if pointerReceiver(fn) && !now.seen {
		return // a pointer method on the method's own copy
	}
	if s.x.stdPkg(fn.Pkg()) {
		if pointerReceiver(fn) && !readStd[stdKey(fn)] {
			s.write(now)
		}
		return
	}
	if receiverType(fn) == nil {
		s.unknown() // a generic type's
		return
	}
	if s.x.takesMut(fn) {
		s.write(reach{seen: now.seen})
	}
	s.calls = append(s.calls, methodCall{fn, now})
}

// argument: argument k of call is something of type t that the receiver
// holds: written when the call may change it, or keep a pointer.
func (s *receiverScan) argument(call *ast.CallExpr, k int, t types.Type, pointer bool, target reach) {
	switch builtinName(call, s.info) {
	case "":
	case "append":
		if pointer {
			s.unknown()
		}
		return
	case "copy", "delete", "clear":
		if k == 0 {
			s.write(target)
		}
		return
	default:
		return
	}
	fn := calleeOf(call, s.info)
	if fn == nil {
		s.unknown()
		return
	}
	fn = fn.Origin()
	sig := fn.Type().(*types.Signature)
	if s.x.stdPkg(fn.Pkg()) {
		key := stdKey(fn)
		if k == 0 && mutatingStd[key] || scanWrites(key, k) || keepsArgs[key] && !printStd[key] || pointer && !printStd[key] {
			s.write(target)
		}
		return
	}
	if fn.Pkg() == nil || sig.Params().Len() == 0 {
		s.unknown()
		return
	}
	param := sig.Params().At(min(k, sig.Params().Len()-1))
	flags := s.x.paramFlags[param]
	if recv := sig.Recv(); recv != nil && types.IsInterface(recv.Type()) {
		var ok bool
		if flags, ok = s.x.ifaceFlags[param]; !ok {
			s.unknown()
			return
		}
	}
	if pt := param.Type(); types.IsInterface(pt) && !s.x.isShared(pt) && !flags.owned() {
		if named, ok := types.Unalias(pt).(*types.Named); ok {
			if _, own := s.x.declFile[named.Obj()]; own {
				// `&dyn Trait`, or `&mut dyn Trait`.
				s.calls = append(s.calls, methodCall{named.Obj(), target})
				return
			}
		}
	}
	if flags.mutated || flags.addressed || flags.passed || pointer && flags.owned() {
		s.write(target)
	}
}
