package main

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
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
	// held: something else may have the pointer when the function is
	// done, whatever that is.
	held bool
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

func (k *keeping) size() int {
	n := len(k.puts) + len(k.gives) + len(k.flags)
	if k.held {
		n++
	}
	return n
}

// earliest notes pos for key when there is none before it.
func earliest[K comparable](at map[K]token.Pos, key K, pos token.Pos) {
	if had, ok := at[key]; !ok || pos < had {
		at[key] = pos
	}
}

// follower follows a pointer through the variables and functions that get
// it. What is found of a parameter is kept, for a function has many
// callers; functions that call each other are read again until nothing
// more is found.
type follower struct {
	x       *extractor
	found   map[*types.Var]*keeping
	final   map[*types.Var]bool
	visited map[*types.Var]bool
	grew    bool
}

func (f *follower) settle(read func()) {
	for {
		f.visited, f.grew = map[*types.Var]bool{}, false
		read()
		if !f.grew {
			break
		}
	}
	for v := range f.visited {
		f.final[v] = true
	}
}

// param is what the project's function (or literal) whose parameter or
// receiver v is does with the pointer v gets.
func (f *follower) param(v *types.Var) *keeping {
	k := f.found[v]
	if k == nil {
		k = newKeeping()
		f.found[v] = k
	}
	if f.final[v] || f.visited[v] {
		return k
	}
	f.visited[v] = true
	owner, ok := f.x.paramOwner()[v]
	if !ok {
		owner, ok = f.x.litOwner[v]
	}
	before := k.size()
	if ok {
		f.scan(owner, k).local(v, whole)
	} else {
		k.held = true
	}
	f.grew = f.grew || k.size() != before
	return k
}

func (f *follower) scan(owner funcDecl, out *keeping) *scan {
	s := &scan{
		follower: f, owner: owner, info: owner.p.info, out: out,
		params: map[*types.Var]bool{}, has: map[*types.Var]map[shape]bool{},
		lits: map[*ast.FuncLit]map[shape]bool{}, litGives: map[shape]bool{},
		placed: map[put]bool{}, went: map[visit]bool{},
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
	owner  funcDecl
	info   *types.Info
	out    *keeping
	params map[*types.Var]bool
	// has are the function's own variables that have some of it by now.
	has map[*types.Var]map[shape]bool
	// lits are the function literals that read it, and litGives what those
	// give back.
	lits     map[*ast.FuncLit]map[shape]bool
	litGives map[shape]bool
	placed   map[put]bool
	went     map[visit]bool
	// made are the locals a constructor returns, nil for any other
	// function; hit is its first use that Rust cannot share.
	made map[*types.Var]bool
	hit  *keptUse
}

// local follows v, a variable of the function that has some of the pointer.
func (s *scan) local(v *types.Var, as shape) {
	if s.has[v][as] {
		return
	}
	if s.has[v] == nil {
		s.has[v] = map[shape]bool{}
	}
	s.has[v][as] = true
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
			inner = as.in()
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
		inner = as.in() // a function that reads v
	}
	s.goes(stack, inner, 0)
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
	case *ast.ExprStmt, *ast.DeferStmt, *ast.GoStmt, *ast.StarExpr, *ast.BinaryExpr, *ast.SwitchStmt, *ast.CaseClause:
	case *ast.UnaryExpr:
		if _, lit := unparen(p.X).(*ast.CompositeLit); lit && p.Op == token.AND {
			s.goes(up, as, 0)
		}
	case *ast.SelectorExpr:
		sel := s.info.Selections[p]
		if sel == nil || sel.Kind() != types.MethodVal {
			return // a field: another value
		}
		fn := sel.Obj().(*types.Func)
		if t := receiverOf(fn); isPointer(t) && !isPointer(s.info.TypeOf(p.X)) || as.copiedBy(t, s.info.TypeOf(p.X)) {
			return // address has it, or nothing does
		}
		if at := callAt(stack, i-1); at < 0 {
			s.goes(up, as.in(), 0)
		} else if !s.x.stdPkg(fn.Pkg()) || types.IsInterface(receiverOf(fn)) {
			s.call(stack[:at+1], -1, as)
		}
	case *ast.IndexExpr:
		if p.X == cur {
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
		if p.Type != nil {
			s.goes(up, as, 0)
		} else {
			s.out.held = s.out.held || as.shared()
		}
	case *ast.RangeStmt:
		if p.X == cur && p.Value != nil && as != part && hasElements(s.info.TypeOf(p.X)) {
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
			s.assign(p.Lhs[j], as, cur.Pos())
		}
	case *ast.ValueSpec:
		for j, r := range p.Values {
			if r != cur {
				continue
			}
			if len(p.Names) != len(p.Values) {
				j = res
			}
			s.assign(p.Names[j], as, cur.Pos())
		}
	case *ast.ReturnStmt:
		s.returned(stack[:i+1], p, as, res)
	case *ast.CallExpr:
		if p.Fun == cur {
			for got := range s.litGives {
				s.goes(up, got, 0)
			}
			return
		}
		for k, arg := range p.Args {
			if arg == cur {
				s.argument(up, p, max(k, res), as)
			}
		}
	default:
		s.out.held = s.out.held || as.shared()
	}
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

// hasElements: t is a slice or a map whose elements may be pointers or have
// some in them.
func hasElements(t types.Type) bool {
	if t == nil {
		return false
	}
	switch t.Underlying().(type) {
	case *types.Slice, *types.Map:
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
	t := s.info.TypeOf(lit.(*ast.CompositeLit)).Underlying()
	if p, ok := t.(*types.Pointer); ok {
		t = p.Elem().Underlying()
	}
	return t
}

// literal: the composite literal at the top of stack has it in it.
func (s *scan) literal(stack []ast.Node, as shape) {
	if as.shared() && !s.fails(stack) {
		s.out.held = true
	}
	s.goes(stack, as.in(), 0)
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
		s.litGives[as] = true
		return
	}
	var results []types.Type
	for _, f := range s.owner.d.Type.Results.List {
		for range max(len(f.Names), 1) {
			results = append(results, s.info.TypeOf(f.Type))
		}
	}
	for j, r := range ret.Results {
		if r == stack[len(stack)-1] && len(ret.Results) == len(results) {
			res = j
		}
	}
	as = as.at(s.x, results[res])
	if s.made == nil {
		s.out.gives[given{res, as}] = true
	} else if v := localOf(ret.Results[0], s.info); v != nil && s.made[v] && !as.shared() {
		s.outside(as, stack[len(stack)-1].Pos())
	}
}

// assign: a value with some of it is given to l.
func (s *scan) assign(l ast.Expr, as shape, pos token.Pos) {
	if id, ok := l.(*ast.Ident); ok && id.Name == "_" {
		return
	}
	as = as.at(s.x, s.info.TypeOf(l))
	v := localOf(l, s.info)
	if v == nil {
		s.store(l, as, pos)
	} else if s.params[v] || s.inside(v) {
		s.local(v, as)
	} else {
		s.put(v, as, pos)
	}
}

// inside: v is declared in the function's body, or is a result of it.
func (s *scan) inside(v *types.Var) bool {
	return s.owner.d.Type.Pos() <= v.Pos() && v.Pos() < s.owner.d.Body.End()
}

// store: a value with some of it is put in place, a field or an element.
func (s *scan) store(place ast.Expr, as shape, pos token.Pos) {
	root, fresh := s.rootOf(place)
	if root == nil && fresh {
		s.out.held = s.out.held || as.shared()
		return
	}
	s.put(root, as, pos)
}

// put notes that some of it is in a part of what v has, nil for a place
// that is not known. An address in the value itself is no news, for that is
// followed. What else v has by now does not matter: what is found must not
// depend on the order it is found in.
func (s *scan) put(v *types.Var, as shape, pos token.Pos) {
	s.out.held = s.out.held || as.shared()
	switch {
	case v == nil || isPkgVar(v) || s.made != nil && (s.params[v] || !s.inside(v)):
		s.outside(as, pos)
	case s.params[v] || !s.inside(v):
		earliest(s.out.puts, put{v, as}, pos)
	case s.has[v][whole] || s.has[v][part]:
		if as == copied {
			s.outside(as, pos)
		}
	case !s.placed[put{v, as}]:
		s.placed[put{v, as}] = true
		values := s.valuesOf(v)
		for _, e := range values {
			if root, fresh := s.rootOf(e); !fresh {
				s.put(root, as, pos)
			} else if len(values) == 1 {
				s.local(v, as.in())
			}
		}
		if len(values) != 1 {
			s.local(v, as.in())
		}
	}
}

// outside: some of it is where the caller's value is not.
func (s *scan) outside(as shape, pos token.Pos) {
	if s.made == nil {
		earliest(s.out.puts, put{nil, as}, pos)
	} else if !as.shared() {
		s.out.held = true
		construct := keptPart
		if as == copied {
			construct = keptOutside
		}
		if s.hit == nil || pos < s.hit.pos {
			s.hit = &keptUse{pos, construct}
		}
	}
}

// valuesOf are the values v is given in the function's body, also as an
// element of one it ranges over.
func (s *scan) valuesOf(v *types.Var) []ast.Expr {
	var values []ast.Expr
	of := func(name ast.Expr, j int, names int, all []ast.Expr) {
		if localOf(name, s.info) != v || len(all) == 0 {
			return
		}
		if len(all) != names {
			j = 0
		}
		values = append(values, all[j])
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
			if n.Value != nil {
				of(n.Value, 0, 1, []ast.Expr{n.X})
			}
		}
		return true
	})
	return values
}

// rootOf is the variable that e is a part of, through pointers and
// elements too; fresh when e is a new value. The result of a method is
// taken for a part of what it is called on when it is not known to be new,
// and any other function's for a new one: an address put there is followed
// from there.
func (s *scan) rootOf(e ast.Expr) (root *types.Var, fresh bool) {
	for {
		switch t := e.(type) {
		case *ast.ParenExpr:
			e = t.X
		case *ast.Ident:
			v, _ := s.info.ObjectOf(t).(*types.Var)
			return v, isNil(t, s.info)
		case *ast.SelectorExpr:
			if s.info.Selections[t] == nil {
				v, _ := s.info.Uses[t.Sel].(*types.Var)
				return v, false
			}
			e = t.X
		case *ast.IndexExpr:
			e = t.X
		case *ast.SliceExpr:
			e = t.X
		case *ast.StarExpr:
			e = t.X
		case *ast.TypeAssertExpr:
			e = t.X
		case *ast.UnaryExpr:
			e = t.X
		case *ast.CallExpr:
			if tv, ok := s.info.Types[t.Fun]; ok && tv.IsType() || builtinName(t, s.info) == "append" {
				e = t.Args[0]
				continue
			}
			se, ok := unparen(t.Fun).(*ast.SelectorExpr)
			fn := calleeOf(t, s.info)
			if !ok || fn == nil || s.x.stdPkg(fn.Pkg()) || s.info.Selections[se] == nil {
				return nil, true
			}
			if fd, ok := s.x.declOf[fn.Origin()]; ok {
				if _, made := s.x.returnsNew(fd.p, fd.d, fn.Origin().Type().(*types.Signature)); made {
					return nil, true
				}
			}
			e = se.X
		default: // a literal
			return nil, true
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
		s.goes(stack, as, 0)
		return
	case "copy":
		if k == 1 && hasElements(s.info.TypeOf(arg)) {
			s.store(call.Args[0], as, arg.Pos())
		}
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
	case as.shared():
		s.out.held = true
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
		s.out.held = s.out.held || as.shared()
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
			v = sig.Params().At(n)
			got = got.at(s.x, v.Type())
		} else if v == nil || as.copiedBy(v.Type(), s.info.TypeOf(unparen(call.Fun).(*ast.SelectorExpr).X)) {
			continue
		}
		s.through(stack, call, sig, expr, s.param(v), got, at)
	}
}

// through adds what a function that got it in the call at the top of stack
// does with it.
func (s *scan) through(stack []ast.Node, call *ast.CallExpr, sig *types.Signature, expr bool, k *keeping, as shape, at token.Pos) {
	s.out.held = s.out.held || k.held && as.shared()
	where := func(pos token.Pos) token.Pos {
		if as == whole {
			return pos
		}
		return at
	}
	for p, pos := range k.puts {
		to, got := p.into, as.of(p.as)
		if to == nil {
			s.put(nil, got, where(pos))
			continue
		}
		n := -1
		if to != sig.Recv() {
			for n = 0; n < sig.Params().Len() && sig.Params().At(n) != to; n++ {
			}
			if n == sig.Params().Len() { // of the function a literal is in
				s.put(to, got, where(pos))
				continue
			}
		}
		if expr {
			n++
		}
		if se, ok := unparen(call.Fun).(*ast.SelectorExpr); n >= 0 {
			if arg := argOf(call, n, s.info); arg != nil {
				s.store(arg, got, where(pos))
			}
		} else if ok && calleeOf(call, s.info) != nil {
			s.store(se.X, got, where(pos))
		} else { // of a method value
			s.put(nil, got, where(pos))
		}
	}
	for got, pos := range k.flags {
		s.flag(stack, as.of(got), where(pos))
	}
	for g := range k.gives {
		s.goes(stack, as.of(g.as), g.result)
	}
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
