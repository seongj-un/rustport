package main

import (
	"cmp"
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"maps"
	"slices"
	"sort"
	"strings"
)

// shape is what an expression has of the pointer that is followed.
type shape uint8

const (
	// whole is the pointer itself.
	whole shape = iota
	// within is a value it is in: of a type of the project, or a function
	// that reads it.
	within
	// part is the address of a field or an element of what it points at.
	part
	// partIn is a value such an address is in.
	partIn
	// copied is an `error` or a value of the standard library that it is
	// in, which gets a copy in Rust.
	copied
)

// of is the shape of what a function calls t when the one it got is s.
func (s shape) of(t shape) shape {
	switch s {
	case whole:
		return t
	case part:
		if t == within || t == partIn {
			return partIn
		}
	}
	return s
}

// in is the shape of a value that s is put in.
func (s shape) in() shape {
	switch s {
	case whole:
		return within
	case part:
		return partIn
	}
	return s
}

// copiedBy: a method whose receiver is a recv gets a copy of what a pointer
// of type t points at.
func (s shape) copiedBy(recv, t types.Type) bool {
	return (s == whole || s == part) && isPointer(t) && !isPointer(recv) && !types.IsInterface(recv)
}

// shared: Rust can keep it as a `go::Ptr`.
func (s shape) shared() bool { return s == whole || s == within }

// keeping is what a function does with a pointer that one of its variables
// has when it is called.
type keeping struct {
	// held: the pointer is put in some other value, be it one that is gone
	// when the function is done. stays: something else may have it then.
	// Not noted here when that is what a parameter has, which puts tells.
	held, stays bool
	// puts are the places it, or what there is of it, is known to be put
	// in, and where in the source.
	puts map[put]token.Pos
	// gives is what it gives back.
	gives map[given]bool
	// flags is what is a flag's (`flag.IntVar(&a.n, ..)`) with no
	// `flag.Parse` after it, which writes it for the last time.
	flags map[shape]token.Pos
}

// put: into a part of what a variable has, a parameter or one of the
// function a literal is in; nil for a package variable or a place that is
// not known.
type put struct {
	into *types.Var
	as   shape
}

type given struct {
	result int
	as     shape
}

func newKeeping() *keeping {
	return &keeping{puts: map[put]token.Pos{}, gives: map[given]bool{}, flags: map[shape]token.Pos{}}
}

// size tells two states of k apart: more is found, or the same earlier.
func (k *keeping) size() (n int, at token.Pos) {
	n = len(k.puts) + len(k.gives) + len(k.flags)
	for _, is := range []bool{k.held, k.stays} {
		if is {
			n++
		}
	}
	for _, pos := range k.puts {
		at += pos
	}
	for _, pos := range k.flags {
		at += pos
	}
	return n, at
}

// earliest notes pos for key when there is none before it.
func earliest[K comparable](at map[K]token.Pos, key K, pos token.Pos) {
	if had, ok := at[key]; !ok || pos < had {
		at[key] = pos
	}
}

// sortedKeys are m's keys in the order of the source, then by the rest.
func sortedKeys[K comparable](m map[K]token.Pos, before func(a, b K) int) []K {
	keys := slices.Collect(maps.Keys(m))
	slices.SortFunc(keys, func(a, b K) int { return cmp.Or(cmp.Compare(m[a], m[b]), before(a, b)) })
	return keys
}

func (k *keeping) sortedPuts() []put {
	at := func(p put) token.Pos {
		if p.into == nil {
			return token.NoPos
		}
		return p.into.Pos()
	}
	return sortedKeys(k.puts, func(a, b put) int { return cmp.Or(cmp.Compare(at(a), at(b)), cmp.Compare(a.as, b.as)) })
}

func sortedGives(gives map[given]bool) []given {
	return slices.SortedFunc(maps.Keys(gives), func(a, b given) int {
		return cmp.Or(cmp.Compare(a.result, b.result), cmp.Compare(a.as, b.as))
	})
}

// follower follows a pointer through the variables and functions that get
// it. What is found of a parameter is kept, for a function has many
// callers. Of functions that call each other one asks for what another does
// before that is read to the end: when more is found of it, the ones that
// asked are read again (settle).
type follower struct {
	x     *extractor
	found map[entry]*keeping
	// visited are the parameters that have been read, final once nothing
	// they asked for can change.
	final, visited map[entry]bool
	// results are the functions keepsResult has read, with the first use in
	// one that Rust cannot share. settled: all of x.keptResults is known.
	results map[*types.Func]*keptUse
	settled bool
	// reading is what is being read, the last one for the ones before it;
	// askers who asked for a parameter (an entry) or a function's result;
	// stale the ones to read again, waiting the same as a set.
	reading []any
	askers  map[any]map[any]bool
	stale   []any
	waiting map[any]bool
	pointed map[*types.TypeName]types.Type
	others  []types.Type
	may     mayHold
}

// entry is a parameter that gets a pointer of type `of` (follower.one):
// the pointer itself or, when in, a value it is in.
type entry struct {
	v  *types.Var
	in bool
	of types.Type
}

func newFollower(x *extractor) *follower {
	return &follower{
		x: x, found: map[entry]*keeping{}, final: map[entry]bool{}, visited: map[entry]bool{},
		results: map[*types.Func]*keptUse{}, askers: map[any]map[any]bool{}, waiting: map[any]bool{},
		pointed: map[*types.TypeName]types.Type{}, may: newMayHold(x),
	}
}

// one is the same type for all that are t.
func (f *follower) one(t types.Type) types.Type {
	if name := pointee(t); name != nil {
		if _, ok := f.pointed[name]; !ok {
			f.pointed[name] = t
		}
		return f.pointed[name]
	}
	for _, had := range f.others {
		if types.Identical(had, t) {
			return had
		}
	}
	f.others = append(f.others, t)
	return t
}

// settle reads what read asks for, and again what asked for something of
// which more was found later, until nothing is left. A line of functions
// that call their neighbours is read in the time of its length: reading all
// of them for each step of the line took 94 s for 3,200 (issue #231).
func (f *follower) settle(read func()) {
	read()
	for len(f.stale) > 0 {
		last := f.stale[len(f.stale)-1]
		f.stale = f.stale[:len(f.stale)-1]
		delete(f.waiting, last)
		switch what := last.(type) {
		case entry:
			f.readParam(what)
		case *types.Func:
			f.readResult(what)
		}
	}
	for p := range f.visited {
		f.final[p] = true
	}
	clear(f.visited)
	clear(f.askers)
}

// asked notes that what is being read asks for what.
func (f *follower) asked(what any) {
	if len(f.reading) == 0 {
		return
	}
	if f.askers[what] == nil {
		f.askers[what] = map[any]bool{}
	}
	f.askers[what][f.reading[len(f.reading)-1]] = true
}

// changed: more was found of what, so the ones that asked for it are read
// again. The one for which it has just been read for the first time has not
// gone on yet.
func (f *follower) changed(what any, first bool) {
	for asker := range f.askers[what] {
		if first && asker != what && len(f.reading) > 0 && asker == f.reading[len(f.reading)-1] {
			continue
		}
		if !f.waiting[asker] {
			f.waiting[asker] = true
			f.stale = append(f.stale, asker)
		}
	}
}

// param is what the project's function (or literal) whose parameter or
// receiver v is does with a pointer of type `of` that v gets as as: of what
// is not the pointer or a value it is in, what it does with v's.
func (f *follower) param(v *types.Var, as shape, of types.Type) *keeping {
	if !as.shared() {
		of = f.one(v.Type())
	}
	p := entry{v, as == within, of}
	k := f.found[p]
	if k == nil {
		k = newKeeping()
		f.found[p] = k
	}
	if f.final[p] {
		return k
	}
	f.asked(p)
	if !f.visited[p] {
		f.readParam(p)
	}
	return k
}

func (f *follower) readParam(p entry) {
	first := !f.visited[p]
	f.visited[p] = true
	k := f.found[p]
	owner, ok := f.x.paramOwner()[p.v]
	if !ok {
		owner, ok = f.x.litOwner[p.v]
	}
	n, at := k.size()
	f.reading = append(f.reading, p)
	if !ok {
		k.held, k.stays = true, true
	} else if p.in {
		f.scan(owner, k, p.of).local(p.v, within)
	} else {
		f.scan(owner, k, p.of).local(p.v, whole)
	}
	f.reading = f.reading[:len(f.reading)-1]
	if m, to := k.size(); m != n || to != at {
		f.changed(p, first)
	}
}

func (f *follower) scan(owner funcDecl, out *keeping, of types.Type) *scan {
	s := &scan{
		follower: f, owner: owner, info: owner.p.info, out: out, of: of,
		params: map[*types.Var]bool{}, has: map[*types.Var]map[shape]bool{},
		lits: map[*ast.FuncLit]map[shape]bool{}, litGives: map[given]bool{},
		placed: map[put]token.Pos{}, deep: map[put]token.Pos{}, behind: map[put]bool{}, went: map[visit]bool{},
	}
	for _, list := range []*ast.FieldList{owner.d.Recv, owner.d.Type.Params} {
		if list == nil {
			continue
		}
		for _, field := range list.List {
			for _, name := range field.Names {
				if v, ok := s.info.Defs[name].(*types.Var); ok {
					s.params[v] = true
				}
			}
		}
	}
	return s
}

// visit is an expression whose value has been followed, as what, and which
// result of a call.
type visit struct {
	at     ast.Node
	as     shape
	result int
}

// scan reads one function's body.
type scan struct {
	*follower
	owner funcDecl
	info  *types.Info
	out   *keeping
	// of is the type of the pointer.
	of     types.Type
	params map[*types.Var]bool
	// has are the function's own variables that have some of it by now.
	has map[*types.Var]map[shape]bool
	// lits are the function literals that read it, and litGives what those
	// give back.
	lits     map[*ast.FuncLit]map[shape]bool
	litGives map[given]bool
	// placed is what is put in a part of what a variable has, deep what of
	// that is put where origin.deep says.
	placed map[put]token.Pos
	// behind are the ones of placed that are put behind a pointer, a slice
	// or a map of what the variable has.
	behind map[put]bool
	deep   map[put]token.Pos
	went   map[visit]bool
	// made are the locals a constructor returns, nil for any other
	// function; hit is its first use that Rust cannot share.
	made map[*types.Var]bool
	hit  *keptUse
}

// read are the shapes of what is read, as a value of type t, out of one that
// the pointer is in as as.
func (s *scan) read(as shape, t types.Type) []shape {
	if as != within {
		return []shape{as}
	}
	var got []shape
	if s.may.be(t, s.of) {
		got = append(got, whole)
	}
	if s.may.hold(t, s.of) {
		got = append(got, within)
	}
	return got
}

// local follows v, a variable of the function that has some of the pointer.
func (s *scan) local(v *types.Var, as shape) {
	if s.has[v][as] || len(s.read(as, v.Type())) == 0 {
		return
	}
	if s.has[v] == nil {
		s.has[v] = map[shape]bool{}
	}
	s.has[v][as] = true
	// What was put in it before is in the value itself.
	var before map[put]token.Pos
	switch as {
	case whole, part:
		before = s.placed
	case within:
		before = s.deep
	}
	for p, pos := range before {
		if p.into == v {
			s.itself(p.as, pos)
		}
	}
	result := -1
	if s.owner.d.Type.Results != nil {
		i := 0
		for _, field := range s.owner.d.Type.Results.List {
			for _, name := range field.Names {
				if s.info.Defs[name] == v {
					result = i
				}
				i++
			}
		}
	}
	var stack []ast.Node
	ast.Inspect(s.owner.d.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		if ret, ok := n.(*ast.ReturnStmt); ok && result >= 0 && len(ret.Results) == 0 && litOf(stack) == nil {
			s.out.gives[given{result, as}] = true
		}
		e, ok := n.(ast.Expr)
		if !ok {
			return true
		}
		if id, ok := e.(*ast.Ident); ok && s.info.Uses[id] == v {
			s.goes(stack, as, 0)
		} else if root, method := addressOf(s.info, e); root == v {
			s.address(stack, v, as, method)
		} else {
			return true
		}
		for j, outer := range stack {
			lit, ok := outer.(*ast.FuncLit)
			if !ok || lit.Pos() <= v.Pos() && v.Pos() < lit.End() || s.lits[lit][as.in()] {
				continue
			}
			if s.lits[lit] == nil {
				s.lits[lit] = map[shape]bool{}
			}
			s.lits[lit][as.in()] = true
			s.goes(stack[:j+1], as.in(), 0)
		}
		return true
	})
}

// litOf is the function literal the node at the top of stack is in.
func litOf(stack []ast.Node) *ast.FuncLit {
	for i := len(stack) - 1; i >= 0; i-- {
		if lit, ok := stack[i].(*ast.FuncLit); ok {
			return lit
		}
	}
	return nil
}

// address: the expression at the top of stack is an address into v
// (addressOf), or calls or is the method of a part of it.
func (s *scan) address(stack []ast.Node, v *types.Var, as shape, method *types.Func) {
	inner := as.of(part)
	switch e := stack[len(stack)-1].(type) {
	case *ast.UnaryExpr:
		if localOf(e.X, s.info) == v { // of the variable
			s.out.held = s.out.held || as.shared()
			s.goes(stack, as.in(), 0)
			return
		}
	case *ast.SelectorExpr:
		if localOf(e.X, s.info) == v {
			inner = as
		}
		if at := callAt(stack, len(stack)-1); at >= 0 {
			if !s.x.stdPkg(method.Pkg()) {
				s.call(stack[:at+1], -1, inner)
			}
			return
		}
		s.bound(e, inner)
		s.goes(stack, as.in(), 0) // a function that reads v
		return
	}
	for _, got := range s.read(inner, s.info.TypeOf(stack[len(stack)-1].(ast.Expr))) {
		s.goes(stack, got, 0)
	}
}

// callAt is the index of the call that calls stack[i], or -1.
func callAt(stack []ast.Node, i int) int {
	if !calledAt(stack, i) {
		return -1
	}
	for i--; ; i-- {
		if _, ok := stack[i].(*ast.CallExpr); ok {
			return i
		}
	}
}

// goes tells where the value of the expression at the top of stack goes, or
// result res of the call it is.
func (s *scan) goes(stack []ast.Node, as shape, res int) {
	i := len(stack) - 1
	if s.went[visit{stack[i], as, res}] {
		return
	}
	s.went[visit{stack[i], as, res}] = true
	for i > 0 {
		if _, ok := stack[i-1].(*ast.ParenExpr); !ok {
			break
		}
		i--
	}
	if i == 0 {
		return
	}
	cur, up := stack[i], stack[:i]
	switch p := stack[i-1].(type) {
	case *ast.ExprStmt, *ast.DeferStmt, *ast.GoStmt, *ast.BinaryExpr, *ast.SwitchStmt, *ast.CaseClause:
	case *ast.StarExpr:
		s.opened(up, as)
	case *ast.UnaryExpr:
		if _, lit := unparen(p.X).(*ast.CompositeLit); lit && p.Op == token.AND {
			s.goes(up, as, 0)
		}
	case *ast.SelectorExpr:
		sel := s.info.Selections[p]
		if sel == nil || sel.Kind() != types.MethodVal {
			s.opened(up, as)
			return
		}
		fn := sel.Obj().(*types.Func)
		if t := receiverOf(fn); isPointer(t) && !isPointer(s.info.TypeOf(p.X)) || as.copiedBy(t, s.info.TypeOf(p.X)) {
			return // address has it, or nothing does
		}
		if at := callAt(stack, i-1); at < 0 {
			s.bound(p, as)
			s.goes(up, as.in(), 0)
		} else if !s.x.stdPkg(fn.Pkg()) || types.IsInterface(receiverOf(fn)) {
			s.call(stack[:at+1], -1, as)
		}
	case *ast.IndexExpr:
		if p.X == cur && as != whole && as != part {
			s.opened(up, as)
		} else if p.X == cur {
			if as != part && hasElements(s.info.TypeOf(p.X)) {
				s.goes(up, as, 0)
			}
		} else if written(up) {
			s.store(p.X, as.in(), cur.Pos())
		}
	case *ast.SliceExpr:
		if v, _ := addressOf(s.info, p); v == nil && p.X == cur {
			s.goes(up, as, 0)
		}
	case *ast.TypeAssertExpr:
		if p.Type == nil {
			s.stays(as)
			return
		}
		for _, got := range s.read(as, s.info.TypeOf(p.Type)) {
			s.goes(up, got, 0)
		}
	case *ast.RangeStmt:
		if p.X == cur && as == within {
			for _, l := range []ast.Expr{p.Key, p.Value} {
				if l != nil {
					s.assignRead(l, as, cur.Pos())
				}
			}
		} else if p.X == cur && p.Value != nil && as != part && hasElements(s.info.TypeOf(p.X)) {
			s.assign(p.Value, as, cur.Pos())
		}
	case *ast.KeyValueExpr:
		t := s.literalType(stack[i-2])
		if _, ok := t.(*types.Struct); ok {
			t = s.info.TypeOf(p.Key)
		} else if m, ok := t.(*types.Map); ok && p.Key == cur {
			t = m.Key()
		} else {
			t = elemType(t)
		}
		s.literal(stack[:i-1], as.at(s.x, t))
	case *ast.CompositeLit:
		t := s.literalType(p)
		if st, ok := t.(*types.Struct); ok {
			for j, e := range p.Elts {
				if e == cur && j < st.NumFields() {
					t = st.Field(j).Type()
				}
			}
		} else {
			t = elemType(t)
		}
		s.literal(up, as.at(s.x, t))
	case *ast.AssignStmt:
		for j, r := range p.Rhs {
			if r != cur {
				continue
			}
			if len(p.Lhs) != len(p.Rhs) {
				j = res
			}
			if j < len(p.Lhs) { // not in code that does not compile
				s.assign(p.Lhs[j], as, cur.Pos())
			}
		}
	case *ast.ValueSpec:
		for j, r := range p.Values {
			if r != cur {
				continue
			}
			if len(p.Names) != len(p.Values) {
				j = res
			}
			if j < len(p.Names) {
				s.assign(p.Names[j], as, cur.Pos())
			}
		}
	case *ast.ReturnStmt:
		s.returned(stack[:i+1], p, as, res)
	case *ast.CallExpr:
		if p.Fun == cur {
			for _, got := range sortedGives(s.litGives) {
				s.goes(up, got.as, got.result)
			}
			if sig, ok := typeOf(s.info, p.Fun).Underlying().(*types.Signature); ok && as == within {
				s.results(up, sig)
			}
			return
		}
		for k, arg := range p.Args {
			if arg == cur {
				s.argument(up, p, max(k, res), as)
			}
		}
	default:
		s.stays(as)
	}
}

// opened: the expression at the top of stack is a field or an element of the
// value that has it, or what a pointer points at.
func (s *scan) opened(stack []ast.Node, as shape) {
	switch as {
	case within:
		t := s.info.TypeOf(stack[len(stack)-1].(ast.Expr))
		if of, ok := t.(*types.Tuple); ok { // `v, ok := m[k]`
			t = of.At(0).Type()
		}
		for _, got := range s.read(as, t) {
			s.goes(stack, got, 0)
		}
	case whole: // another value, but its address is a part
		s.partOf(stack)
		// A parameter that gets a struct with a copy or an address in it.
		if p, ok := stack[len(stack)-1].(*ast.SelectorExpr); ok && !refers(typeOf(s.info, p.X)) && s.carries(s.info.TypeOf(p), as) {
			s.goes(stack, as, 0)
		}
	case copied, partIn: // `h.own.err = a; list[0] = h.own`
		if s.carries(s.info.TypeOf(stack[len(stack)-1].(ast.Expr)), as) {
			s.goes(stack, as, 0)
		}
	}
}

// carries: a value of type t may be what has it as as, or have that in it.
func (s *scan) carries(t types.Type, as shape) bool {
	if of, ok := t.(*types.Tuple); ok {
		t = of.At(0).Type()
	}
	if as == copied && isPointer(s.of) {
		return s.may.be(t, s.of) || s.may.hold(t, s.of)
	}
	return t != nil && pointsAway(t, map[types.Type]bool{})
}

// pointsAway: a value of type t has a pointer, a slice, a function or an
// interface's value in it.
func pointsAway(t types.Type, seen map[types.Type]bool) bool {
	if seen[t] {
		return false
	}
	seen[t] = true
	switch t := t.Underlying().(type) {
	case *types.Basic:
		return false
	case *types.Array:
		return pointsAway(t.Elem(), seen)
	case *types.Struct:
		for f := range t.Fields() {
			if pointsAway(f.Type(), seen) {
				return true
			}
		}
		return false
	}
	return true
}

// partOf: the expression at the top of stack is in the value the pointer
// points at. Its address, or that of a part of it, may be taken.
func (s *scan) partOf(stack []ast.Node) {
	for i := len(stack) - 1; i > 0; i-- {
		cur := stack[i].(ast.Expr)
		t := s.info.TypeOf(cur)
		if t == nil {
			return
		}
		_, array := t.Underlying().(*types.Array)
		_, slice := t.Underlying().(*types.Slice)
		switch p := stack[i-1].(type) {
		case *ast.ParenExpr:
			continue
		case *ast.UnaryExpr:
			if p.Op == token.AND {
				s.goes(stack[:i], part, 0)
			}
			return
		case *ast.SliceExpr:
			if p.X == cur && array {
				s.goes(stack[:i], part, 0)
			}
			return
		case *ast.IndexExpr:
			if p.X == cur && (array || slice) {
				continue
			}
			return
		case *ast.SelectorExpr:
			if sel := s.info.Selections[p]; isPointer(t) || sel == nil {
				return
			} else if sel.Kind() == types.FieldVal {
				continue
			}
			fn, _ := s.info.Uses[p.Sel].(*types.Func)
			if fn == nil || !isPointer(receiverOf(fn)) || s.x.stdPkg(fn.Pkg()) {
				return
			}
			if at := callAt(stack, i-1); at >= 0 {
				s.call(stack[:at+1], -1, part)
			} else {
				s.bound(p, part)
				s.goes(stack[:i], within, 0) // a function that reads the pointer
			}
			return
		default:
			return
		}
	}
}

// results follows what the call at the top of stack may give, by the types
// of sig, of a value the pointer is in.
func (s *scan) results(stack []ast.Node, sig *types.Signature) {
	for i := range sig.Results().Len() {
		for _, got := range s.read(within, sig.Results().At(i).Type()) {
			s.goes(stack, got, i)
		}
	}
}

// assignRead: l is given what is read out of a value that has it.
func (s *scan) assignRead(l ast.Expr, as shape, pos token.Pos) {
	for _, got := range s.read(as, s.info.TypeOf(l)) {
		s.assign(l, got, pos)
	}
}

// stays: it is somewhere that is not known.
func (s *scan) stays(as shape) {
	s.out.held = s.out.held || as.shared()
	s.out.stays = s.out.stays || as.shared()
}

// at is the shape of a value put in a place of type t: only the pointer
// itself as an `error` or an `io.Writer` is a copy.
func (s shape) at(x *extractor, t types.Type) shape {
	if nt, ok := types.Unalias(t).(*types.Named); ok && s == whole {
		if iface, ok := nt.Underlying().(*types.Interface); ok && iface.NumMethods() > 0 && (nt.Obj().Pkg() == nil || x.stdPkg(nt.Obj().Pkg())) {
			return copied
		}
	}
	return s
}

// hasElements: t is a slice, a map or an array whose elements may be
// pointers or have some in them.
func hasElements(t types.Type) bool {
	if t == nil {
		return false
	}
	switch t.Underlying().(type) {
	case *types.Slice, *types.Map, *types.Array:
		_, plain := elemType(t).Underlying().(*types.Basic)
		return !plain
	}
	return false
}

// written: the element at the top of stack is assigned to.
func written(stack []ast.Node) bool {
	if len(stack) < 2 {
		return false
	}
	e := stack[len(stack)-1]
	switch p := stack[len(stack)-2].(type) {
	case *ast.AssignStmt:
		for _, l := range p.Lhs {
			if l == e {
				return true
			}
		}
	case *ast.IncDecStmt:
		return true
	}
	return false
}

// literalType is what a composite literal makes, a T for the `{..}` in
// `[]*T{{..}}`.
func (s *scan) literalType(lit ast.Node) types.Type {
	t := typeOf(s.info, lit.(*ast.CompositeLit)).Underlying()
	if p, ok := t.(*types.Pointer); ok {
		t = p.Elem().Underlying()
	}
	return t
}

// literal: the composite literal at the top of stack has it in it.
func (s *scan) literal(stack []ast.Node, as shape) {
	if as.shared() && !s.fails(stack) {
		s.out.held = true
		s.inOther(as, typeOf(s.info, stack[len(stack)-1].(ast.Expr)))
	}
	s.goes(stack, as.in(), 0)
}

// inOther: a value of type t has it. When that is of the type the pointer
// points at, or a pointer to one, it stays there for all that is known: a
// pointer of that type that is read out of something is the followed one or
// one with nothing of it (mayHold).
func (s *scan) inOther(as shape, t types.Type) {
	if s.same(t) {
		s.stays(as)
	}
}

// same: t is the type the pointer points at, or a pointer to it.
func (s *scan) same(t types.Type) bool {
	name := pointee(s.of)
	return name != nil && (name == pointee(t) || name == declared(t))
}

// fails: the node at the top of stack is in a constructor's `return nil,
// err`, which gives the pointer to nobody.
func (s *scan) fails(stack []ast.Node) bool {
	if s.made == nil || litOf(stack) != nil {
		return false
	}
	for _, n := range stack {
		if ret, ok := n.(*ast.ReturnStmt); ok {
			return isNil(ret.Results[0], s.info)
		}
	}
	return false
}

// returned: the value at the top of stack is a result of ret, or result res
// of the call it is.
func (s *scan) returned(stack []ast.Node, ret *ast.ReturnStmt, as shape, res int) {
	if litOf(stack) != nil {
		s.out.held = s.out.held || as.shared()
		for j, r := range ret.Results {
			if r == stack[len(stack)-1] && len(ret.Results) > 1 {
				res = j
			}
		}
		s.litGives[given{res, as}] = true
		return
	}
	var results []types.Type
	if list := s.owner.d.Type.Results; list != nil {
		for _, f := range list.List {
			for range max(len(f.Names), 1) {
				results = append(results, s.info.TypeOf(f.Type))
			}
		}
	}
	for j, r := range ret.Results {
		if r == stack[len(stack)-1] && len(ret.Results) == len(results) {
			res = j
		}
	}
	if res >= len(results) {
		return // code that does not compile
	}
	as = as.at(s.x, results[res])
	if s.made == nil {
		s.out.gives[given{res, as}] = true
	} else if v := localOf(ret.Results[0], s.info); v != nil && s.made[v] && (res > 0 || !as.shared()) {
		s.outside(as, stack[len(stack)-1].Pos())
	}
}

// assign: a value with some of it is given to l.
func (s *scan) assign(l ast.Expr, as shape, pos token.Pos) {
	if id, ok := l.(*ast.Ident); ok && id.Name == "_" {
		return
	}
	as = as.at(s.x, s.info.TypeOf(l))
	if v := localOf(l, s.info); v != nil {
		if s.params[v] || s.inside(v) {
			s.local(v, as)
		} else {
			s.put(origin{root: v}, as, pos)
		}
		return
	}
	switch e := unparen(l).(type) { // what it is a part of
	case *ast.SelectorExpr:
		if s.info.Selections[e] != nil {
			l = e.X
		}
	case *ast.IndexExpr:
		l = e.X
	case *ast.StarExpr:
		l = e.X
	}
	s.store(l, as, pos)
}

// inside: v is declared in the function's body, or is a result of it.
func (s *scan) inside(v *types.Var) bool {
	return s.owner.d.Type.Pos() <= v.Pos() && v.Pos() < s.owner.d.Body.End()
}

// store: a value with some of it is put in a part of what place has.
func (s *scan) store(place ast.Expr, as shape, pos token.Pos) {
	s.storeAt(s.rootOf(place), as, pos)
}

func (s *scan) storeAt(at origin, as shape, pos token.Pos) {
	if at.root != nil || !at.fresh {
		s.put(at, as, pos)
	} else if as.shared() {
		s.stays(as)
	} else if !at.made { // `current().num = &a.n`
		s.outside(as, pos)
	}
}

// put notes that some of it is in a part of what a variable has, or in a
// place that is not known. What a variable of the function has is gone with
// it, unless that is put somewhere, so the variable is followed; it does not
// matter what else that has by now, for what is found must not depend on the
// order it is found in.
func (s *scan) put(at origin, as shape, pos token.Pos) {
	v := at.root
	s.out.held = s.out.held || as.shared()
	if at.far {
		s.stays(as)
	}
	if v != nil && at.deep {
		earliest(s.deep, put{v, as}, pos)
		if s.has[v][within] || as.shared() {
			s.itself(as, pos)
		}
	} else if v != nil {
		s.inOther(as, v.Type())
	}
	behind := at.far || at.behind
	// A parameter that is a struct is the function's own, but not what that
	// points at.
	given := s.params[v] && (behind || refers(v.Type()))
	switch {
	case v == nil || isPkgVar(v) || s.made != nil && (given || !s.inside(v)):
		s.outside(as, pos)
		return
	case given || !s.inside(v):
		earliest(s.out.puts, put{v, as}, pos)
		return
	}
	_, known := s.placed[put{v, as}]
	known = known && (!behind || s.behind[put{v, as}])
	earliest(s.placed, put{v, as}, pos)
	s.behind[put{v, as}] = s.behind[put{v, as}] || behind
	own := s.has[v][whole] || s.has[v][part]
	if own {
		s.itself(as, pos)
	}
	if known {
		return
	}
	values, all := s.valuesOf(v)
	all = all || s.params[v]
	// `o := defaults(); o.err = a`: a struct is a new one wherever its value
	// is from, but not what it points at.
	copies := !refers(v.Type()) && !behind
	for _, from := range values {
		if !from.fresh {
			from.behind = from.behind || behind
			s.put(from, as, pos)
		} else if from.kept {
			s.outside(as, pos)
		}
		all = all && (!from.fresh || copies || from.made && !from.far)
	}
	switch { // something else may have what v is a pointer to
	case all:
	case as.shared():
		s.stays(as)
	default: // `h := current(); h.err = a`
		s.outside(as, pos)
	}
	if !own {
		s.local(v, as.in())
	}
}

// itself: some of it is put in the value it points at, which has it then
// wherever that goes. An address of a part of it is no news there.
func (s *scan) itself(as shape, pos token.Pos) {
	if as.shared() {
		s.stays(as)
	} else if as == copied {
		s.outside(as, pos)
	}
}

// outside: some of it is where the caller's value is not.
func (s *scan) outside(as shape, pos token.Pos) {
	if s.made == nil {
		earliest(s.out.puts, put{nil, as}, pos)
		return
	}
	s.out.held, s.out.stays = true, true
	if as.shared() {
		return
	}
	hit := keptUse{pos, keptPart}
	if as == copied {
		hit.construct = keptOutside
	}
	if s.hit == nil || pos < s.hit.pos || pos == s.hit.pos && hit.construct < s.hit.construct {
		s.hit = &hit
	}
}

// valuesOf are the values v is given in the function's body, also as an
// element of one it ranges over; all when there is no other.
func (s *scan) valuesOf(v *types.Var) (values []origin, all bool) {
	all = v.Kind() == types.ResultVar
	of := func(name ast.Expr, j int, names int, from []ast.Expr) {
		if localOf(name, s.info) != v {
			return
		}
		all = true
		if len(from) == 0 { // `var v T`
			return
		}
		if len(from) != names {
			j = 0
		}
		values = append(values, s.rootOf(from[j]))
	}
	ast.Inspect(s.owner.d.Body, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.AssignStmt:
			for j, l := range n.Lhs {
				of(l, j, len(n.Lhs), n.Rhs)
			}
		case *ast.ValueSpec:
			for j, name := range n.Names {
				of(name, j, len(n.Names), n.Values)
			}
		case *ast.RangeStmt:
			if n.Value != nil && localOf(n.Value, s.info) == v {
				of(n.Value, 0, 1, []ast.Expr{n.X})
				last := &values[len(values)-1]
				last.far = last.far || refers(v.Type())
			}
		}
		return true
	})
	return values, all
}

// origin is where the value of an expression is from.
type origin struct {
	// root is the variable it is a part of, through pointers and elements
	// too. fresh: it is a new value, or the result of a function other than
	// a method, or of a method that makes it; made when it is known to be
	// new. An address put in one that is not is followed from there. kept: it
	// is new, but the function that made it put it somewhere else too.
	root              *types.Var
	fresh, made, kept bool
	// far: a pointer, a slice or a map is on the way to it, and something
	// else may have the same. deep: what is on the way may be the followed
	// pointer itself or a value of the type that points at. Of root the
	// function knows what it has. behind: something is put that far into the
	// variable whose value is from here.
	far, deep, behind bool
}

// refers: two values of type t may be one.
func refers(t types.Type) bool {
	switch t.Underlying().(type) {
	case *types.Basic, *types.Struct, *types.Array:
		return false
	}
	return true
}

// rootOf finds the origin of e. The result of a method is taken for a part
// of what it is called on when it is not known to be new.
func (s *scan) rootOf(e ast.Expr) (at origin) {
	through := func(e ast.Expr) {
		if tv := s.info.Types[e]; tv.IsValue() {
			at.far = at.far || refers(tv.Type)
			at.deep = at.deep || s.may.be(tv.Type, s.of) || s.same(tv.Type)
		}
	}
	for {
		switch t := e.(type) {
		case *ast.ParenExpr:
			e = t.X
		case *ast.Ident:
			at.root, _ = s.info.ObjectOf(t).(*types.Var)
			at.fresh = isNil(t, s.info)
			at.made = at.fresh
			return at
		case *ast.SelectorExpr:
			if s.info.Selections[t] == nil {
				at.root, _ = s.info.Uses[t.Sel].(*types.Var)
				return at
			}
			through(t)
			e = t.X
		case *ast.IndexExpr:
			through(t)
			e = t.X
		case *ast.StarExpr:
			through(t)
			e = t.X
		case *ast.SliceExpr:
			e = t.X
		case *ast.TypeAssertExpr:
			e = t.X
		case *ast.UnaryExpr: // where that is
			e = unparen(t.X)
			switch t := e.(type) {
			case *ast.SelectorExpr:
				if s.info.Selections[t] != nil {
					e = t.X
				}
			case *ast.IndexExpr:
				e = t.X
			case *ast.StarExpr:
				e = t.X
			}
		case *ast.CallExpr:
			name := builtinName(t, s.info)
			if tv, ok := s.info.Types[t.Fun]; (ok && tv.IsType() || name == "append") && len(t.Args) > 0 {
				e = t.Args[0]
				continue
			}
			fn := calleeOf(t, s.info)
			if fn != nil {
				if made, kept := s.keepsResult(fn.Origin()); made {
					at.fresh, at.made, at.kept = true, !kept, kept
					return at
				}
			}
			se, ok := unparen(t.Fun).(*ast.SelectorExpr)
			if name != "" || !ok || fn == nil || s.x.stdPkg(fn.Pkg()) || s.info.Selections[se] == nil {
				at.fresh, at.made = true, name != ""
				return at
			}
			through(t)
			e = se.X
		default: // a literal
			at.fresh, at.made = true, true
			return at
		}
	}
}

// argOf is argument k of a call: all are one in `both(two(a))`; nil for a
// variadic parameter that gets none.
func argOf(call *ast.CallExpr, k int, info *types.Info) ast.Expr {
	if len(call.Args) == 1 {
		if _, all := info.TypeOf(call.Args[0]).(*types.Tuple); all {
			k = 0
		}
	}
	if k >= len(call.Args) {
		return nil
	}
	return call.Args[k]
}

// argument: argument k of the call at the top of stack has it.
func (s *scan) argument(stack []ast.Node, call *ast.CallExpr, k int, as shape) {
	arg := argOf(call, k, s.info)
	if tv, ok := s.info.Types[call.Fun]; ok && tv.IsType() {
		if _, basic := tv.Type.Underlying().(*types.Basic); !basic {
			s.goes(stack, as.at(s.x, tv.Type), 0)
		}
		return
	}
	spread := call.Ellipsis.IsValid() && k == len(call.Args)-1
	switch builtinName(call, s.info) {
	case "":
	case "append":
		if spread && !hasElements(s.info.TypeOf(arg)) {
			return // copies them
		}
		if k > 0 && !spread {
			as = as.at(s.x, elemType(s.info.TypeOf(call))).in()
			s.out.held = s.out.held || as.shared()
		}
		if to, ok := unparen(call.Args[0]).(*ast.SliceExpr); ok && k > 0 {
			s.store(to.X, as, arg.Pos()) // `append(xs[:0], a)` writes into xs
		}
		s.goes(stack, as, 0)
		return
	case "copy":
		if k == 1 && hasElements(s.info.TypeOf(arg)) {
			s.store(call.Args[0], as, arg.Pos())
		}
		return
	case "new": // `new(a)`, a pointer to a variable that has it
		s.out.held = s.out.held || as.shared()
		s.goes(stack, as.in(), 0)
		return
	default:
		return
	}
	fn := calleeOf(call, s.info)
	if fn == nil || !s.x.stdPkg(fn.Pkg()) || types.IsInterface(receiverOf(fn)) {
		s.call(stack, k, as)
		return
	}
	switch key := stdKey(fn); {
	case flagVars[key]:
		s.flag(stack, as, arg.Pos())
	case !keepsArgs[key] || key == "fmt.Errorf" && !wraps(call, k, s.info):
		if as == within {
			s.lent(stack, call, arg, fn)
		}
	case key == "bufio.Scanner.Buffer" || key == "bufio.Scanner.Split":
		scanner := unparen(call.Fun).(*ast.SelectorExpr).X
		if v := localOf(scanner, s.info); v != nil && s.inside(v) {
			s.local(v, as.in())
		} else {
			s.store(scanner, as, arg.Pos())
		}
	default: // `bufio.NewWriter(a)` has it
		if as == whole {
			as = copied
		}
		s.goes(stack, as, 0)
	}
}

// lent: a standard function that keeps nothing gets a value that has it, and
// may give back something of that (`slices.Collect(maps.Values(m))`) or call
// a function with it (`slices.SortFunc`).
func (s *scan) lent(stack []ast.Node, call *ast.CallExpr, it ast.Expr, fn *types.Func) {
	if sig, ok := s.info.TypeOf(call.Fun).(*types.Signature); ok && fn.Pkg().Path() != "fmt" {
		s.results(stack, sig)
	}
	for _, arg := range call.Args {
		sig, ok := typeOf(s.info, arg).Underlying().(*types.Signature)
		if !ok || arg == it {
			continue
		}
		lit, _ := unparen(arg).(*ast.FuncLit)
		for i := range sig.Params().Len() {
			for _, got := range s.read(within, sig.Params().At(i).Type()) {
				if lit == nil {
					s.stays(got)
				} else {
					s.local(sig.Params().At(i), got)
				}
			}
		}
	}
}

// wraps: `fmt.Errorf` keeps argument k of the call, an error for a `%w`;
// it writes the others into the text at once.
func wraps(call *ast.CallExpr, k int, info *types.Info) bool {
	t := info.TypeOf(argOf(call, k, info))
	if k == 0 || t == nil {
		return false
	}
	if call.Ellipsis.IsValid() || k >= len(call.Args) {
		return true
	}
	if !types.Implements(t, types.Universe.Lookup("error").Type().Underlying().(*types.Interface)) {
		return false
	}
	format := info.Types[call.Args[0]].Value
	if format == nil || format.Kind() != constant.String {
		return true
	}
	text := constant.StringVal(format)
	if strings.ContainsAny(text, "[*") {
		return strings.Contains(text, "w")
	}
	arg := 0
	for i := 0; i < len(text); i++ {
		if text[i] != '%' {
			continue
		}
		for i++; i < len(text) && strings.IndexByte("+-# 0123456789.", text[i]) >= 0; i++ {
		}
		if i == len(text) || text[i] == '%' {
			continue
		}
		if arg++; arg == k {
			return text[i] == 'w'
		}
	}
	return false
}

// flag: it is made a flag's by the call at the top of stack.
func (s *scan) flag(stack []ast.Node, as shape, pos token.Pos) {
	switch {
	case s.parsed(stack):
	case s.made == nil:
		earliest(s.out.flags, as, pos)
	default:
		s.outside(as, pos)
	}
}

// parsed: `flag.Parse` runs after the call at the top of stack: in a later
// statement of a block it is in, by itself or in a function that calls it.
func (s *scan) parsed(stack []ast.Node) bool {
	after := stack[len(stack)-1].End()
	for i := len(stack) - 1; i >= 0; i-- {
		switch n := stack[i].(type) {
		case *ast.FuncLit:
			return false
		case *ast.BlockStmt:
			if s.x.parses(n.List, after, s.info) {
				return true
			}
		case *ast.CaseClause:
			if s.x.parses(n.Body, after, s.info) {
				return true
			}
		}
	}
	return false
}

// callsParse: every call of the project's function fn calls `flag.Parse`.
func (x *extractor) callsParse(fn *types.Func) bool {
	got, seen := x.parsers[fn]
	if fd, ok := x.declOf[fn]; ok && !seen {
		x.parsers[fn] = false // while it is read
		got = x.parses(fd.d.Body.List, token.NoPos, fd.p.info)
		x.parsers[fn] = got
	}
	return got
}

// parses: one of the statements that start after pos calls `flag.Parse`
// whenever it runs.
func (x *extractor) parses(list []ast.Stmt, pos token.Pos, info *types.Info) bool {
	found := false
	var read func(n ast.Node)
	read = func(n ast.Node) {
		ast.Inspect(n, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.FuncLit:
				return false
			case *ast.BinaryExpr:
				if n.Op == token.LAND || n.Op == token.LOR {
					read(n.X)
					return false
				}
			case *ast.CallExpr:
				fn := calleeOf(n, info)
				if fn == nil {
					return true
				}
				if x.stdPkg(fn.Pkg()) {
					found = found || stdKey(fn) == "flag.Parse"
				} else {
					found = found || x.callsParse(fn.Origin())
				}
			}
			return !found
		})
	}
	for _, stmt := range list {
		if stmt.Pos() <= pos || found {
			continue
		}
		switch stmt := stmt.(type) {
		case *ast.ExprStmt, *ast.AssignStmt, *ast.DeclStmt, *ast.ReturnStmt:
			read(stmt)
		case *ast.BlockStmt:
			found = x.parses(stmt.List, token.NoPos, info)
		case *ast.IfStmt:
			if stmt.Init != nil {
				read(stmt.Init)
			}
			read(stmt.Cond)
		case *ast.SwitchStmt:
			if stmt.Init != nil {
				read(stmt.Init)
			}
			if stmt.Tag != nil {
				read(stmt.Tag)
			}
		}
		if _, ok := stmt.(*ast.ReturnStmt); ok {
			break
		}
	}
	return found
}

// call follows argument k (-1 for the receiver) of the call at the top of
// stack into the project's functions it may run.
func (s *scan) call(stack []ast.Node, k int, as shape) {
	call := stack[len(stack)-1].(*ast.CallExpr)
	sigs, known := s.x.callees(call, s.info)
	expr := isMethodExpr(call.Fun, s.info)
	at := call.Fun.Pos()
	if k >= 0 {
		at = argOf(call, k, s.info).Pos()
	}
	if !known {
		s.stays(as)
	}
	for _, sig := range sigs {
		n := k
		if expr {
			n--
		}
		got, v := as, sig.Recv()
		if n >= 0 {
			last := sig.Params().Len() - 1
			if sig.Variadic() && n >= last {
				n = last
				if !call.Ellipsis.IsValid() {
					got = got.at(s.x, elemType(sig.Params().At(n).Type())).in()
				}
			}
			if n >= sig.Params().Len() {
				continue // Go does not compile it (a module with cgo)
			}
			v = sig.Params().At(n)
			got = got.at(s.x, v.Type())
		} else if v == nil || as.copiedBy(v.Type(), s.info.TypeOf(unparen(call.Fun).(*ast.SelectorExpr).X)) {
			continue
		}
		if len(s.read(got, v.Type())) > 0 {
			s.through(stack, call, sig, expr, v, got, at)
		}
	}
}

// bound: the method fun is used as a value. It does what it does with its
// receiver when that is called, with arguments that are not known here.
func (s *scan) bound(fun *ast.SelectorExpr, as shape) {
	fn := s.info.Uses[fun.Sel].(*types.Func)
	if s.x.stdPkg(fn.Pkg()) && !types.IsInterface(receiverOf(fn)) {
		return
	}
	sigs, known := s.x.callees(&ast.CallExpr{Fun: fun}, s.info)
	if !known {
		s.stays(as)
	}
	for _, sig := range sigs {
		v := sig.Recv()
		if v == nil || as.copiedBy(v.Type(), s.info.TypeOf(fun.X)) || len(s.read(as, v.Type())) == 0 {
			continue
		}
		k := s.param(v, as, s.of)
		s.out.held = s.out.held || k.held && as.shared()
		s.out.stays = s.out.stays || k.stays && as.shared()
		for _, p := range k.sortedPuts() {
			if p.into == v {
				s.store(fun.X, as.does(p.as), fun.Pos())
			} else {
				s.put(origin{}, as.does(p.as), fun.Pos())
			}
		}
	}
}

// through adds what a function whose parameter v got it as as, in the call
// at the top of stack, does with it.
func (s *scan) through(stack []ast.Node, call *ast.CallExpr, sig *types.Signature, expr bool, v *types.Var, as shape, at token.Pos) {
	k := s.param(v, as, s.of)
	s.out.held = s.out.held || k.held && as.shared()
	s.out.stays = s.out.stays || k.stays && as.shared()
	where := func(pos token.Pos) token.Pos {
		if as.shared() {
			return pos
		}
		return at
	}
	for _, p := range k.sortedPuts() {
		pos := k.puts[p]
		to, got := p.into, as.does(p.as)
		if to == nil {
			s.put(origin{}, got, where(pos))
			continue
		}
		if to == v && as == whole {
			s.itself(got, where(pos))
			continue
		}
		n := -1
		if to != sig.Recv() {
			for n = 0; n < sig.Params().Len() && sig.Params().At(n) != to; n++ {
			}
			if n == sig.Params().Len() { // of the function a literal is in
				s.put(origin{root: to}, got, where(pos))
				continue
			}
		}
		if expr {
			n++
		}
		var arg ast.Expr
		if se, ok := unparen(call.Fun).(*ast.SelectorExpr); n >= 0 {
			if arg = argOf(call, n, s.info); arg == nil {
				continue
			}
		} else if ok && calleeOf(call, s.info) != nil {
			arg = se.X
		} else { // of a method value
			s.put(origin{}, got, where(pos))
			continue
		}
		at := s.rootOf(arg)
		at.far = at.far || !refers(to.Type()) // in what the struct points at
		s.storeAt(at, got, where(pos))
	}
	for _, got := range sortedKeys(k.flags, cmp.Compare[shape]) {
		s.flag(stack, as.does(got), where(k.flags[got]))
	}
	for _, g := range sortedGives(k.gives) {
		s.goes(stack, as.does(g.as), g.result)
	}
}

// does is the shape of what a function calls t when it got the pointer as
// s: one that got a value it is in is read as such (follower.param).
func (s shape) does(t shape) shape {
	if s == within {
		return t
	}
	return s.of(t)
}

// receiverOf is the type of fn's receiver, or nil's for a function.
func receiverOf(fn *types.Func) types.Type {
	if recv := fn.Type().(*types.Signature).Recv(); recv != nil {
		return recv.Type()
	}
	return types.Typ[types.UntypedNil]
}

// callees are the project's functions, as they are declared, that a call
// may run: the one it names, every method an interface's may be, or every
// literal and function used as a value of the type of the function value
// it calls (`for _, option := range options { option(a) }`). It does not
// tell all of them when a method of a generic type may be one, or a method
// expression that is used as a value.
func (x *extractor) callees(call *ast.CallExpr, info *types.Info) ([]*types.Signature, bool) {
	own := func(fn *types.Func) *types.Signature { return fn.Origin().Type().(*types.Signature) }
	var found []*types.Signature
	if fn := calleeOf(call, info); fn != nil {
		if !types.IsInterface(receiverOf(fn)) {
			return []*types.Signature{own(fn)}, true
		}
		if isMethodExpr(call.Fun, info) {
			return nil, false
		}
		if x.stdPkg(fn.Pkg()) { // `io.Reader`: no supported type keeps it
			for _, m := range x.methodsNamed[fn.Name()] {
				if m.Id() == fn.Id() && types.Identical(m.Type(), fn.Type()) {
					found = append(found, own(m))
				}
			}
			return found, !x.genericNamed[fn.Name()]
		}
		if iface := x.declaredIn(fn); iface != nil {
			for _, m := range x.implementers(iface, fn) {
				found = append(found, own(m))
			}
		}
		return found, len(found) > 0 && !x.genericNamed[fn.Name()]
	}
	t := info.TypeOf(call.Fun)
	if t == nil {
		return nil, false
	}
	sig, ok := t.Underlying().(*types.Signature)
	if !ok {
		return nil, false
	}
	if x.litOwner == nil {
		x.indexValues()
	}
	for _, value := range x.funcValues {
		if types.Identical(value, sig) {
			found = append(found, value)
		}
	}
	known := len(found) > 0
	for _, value := range x.unknownValues {
		known = known && !types.Identical(value, sig)
	}
	return found, known
}

// isMethodExpr: `T.Method`, a function with the receiver as its first
// parameter.
func isMethodExpr(fun ast.Expr, info *types.Info) bool {
	se, ok := unparen(fun).(*ast.SelectorExpr)
	if !ok {
		return false
	}
	sel := info.Selections[se]
	return sel != nil && sel.Kind() == types.MethodExpr
}

// indexValues notes the type of every function literal and, as if it were a
// function, where its parameters are used, and of every function and method
// that is used as a value. The parameters of a generic one and of a method
// expression are not looked up (unknownValues).
func (x *extractor) indexValues() {
	x.litOwner = map[*types.Var]funcDecl{}
	called := map[*ast.Ident]bool{}
	used := map[*types.Func]bool{}
	for _, p := range x.m.order {
		for _, f := range p.files {
			ast.Inspect(f.ast, func(n ast.Node) bool {
				switch n := n.(type) {
				case *ast.CallExpr: // before the name it calls
					switch fun := unparen(n.Fun).(type) {
					case *ast.Ident:
						called[fun] = true
					case *ast.SelectorExpr:
						called[fun.Sel] = true
					}
				case *ast.SelectorExpr:
					if isMethodExpr(n, p.info) && !called[n.Sel] {
						called[n.Sel] = true
						x.unknownValues = append(x.unknownValues, p.info.TypeOf(n))
					}
				case *ast.Ident:
					fn, ok := p.info.Uses[n].(*types.Func)
					if !ok || called[n] || used[fn] {
						return true
					}
					value := fn.Type().(*types.Signature)
					if inst, ok := p.info.Instances[n]; ok {
						x.unknownValues = append(x.unknownValues, inst.Type)
					} else if fn.Origin() != fn || value.RecvTypeParams().Len() > 0 {
						x.unknownValues = append(x.unknownValues, value)
					} else {
						used[fn] = true
						x.funcValues = append(x.funcValues, value)
					}
				case *ast.FuncLit:
					if sig, ok := p.info.TypeOf(n).(*types.Signature); ok {
						x.funcValues = append(x.funcValues, sig)
						for i := 0; i < sig.Params().Len(); i++ {
							x.litOwner[sig.Params().At(i)] = funcDecl{p, &ast.FuncDecl{Type: n.Type, Body: n.Body}}
						}
					}
				}
				return true
			})
		}
	}
}

// sortedVars are the variables in the order of the source.
func sortedVars(vars map[*types.Var]bool) []*types.Var {
	var all []*types.Var
	for v := range vars {
		all = append(all, v)
	}
	sort.Slice(all, func(i, j int) bool { return all[i].Pos() < all[j].Pos() })
	return all
}

// fileAt is the path of the file pos is in.
func (x *extractor) fileAt(pos token.Pos) string {
	for _, p := range x.m.order {
		for _, f := range p.files {
			if f.ast.FileStart <= pos && pos < f.ast.FileEnd {
				return f.rel
			}
		}
	}
	return ""
}

func elemType(t types.Type) types.Type {
	if t == nil {
		return nil
	}
	switch t := t.Underlying().(type) {
	case *types.Slice:
		return t.Elem()
	case *types.Array:
		return t.Elem()
	case *types.Map:
		return t.Elem()
	}
	return nil
}
