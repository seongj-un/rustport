package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"sort"
)

// addressKept is the stop for an address of a package variable, or of a
// part of one, that may outlive the use it is made for.
const addressKept = "address of a package variable kept beyond the call that borrows it"

// keepsArgs are the names in supportedStd that keep an argument after
// they return: a reader or writer they wrap, a buffer or split function, a
// flag's destination, a wrapped error. Every other supported name only
// uses its arguments during the call (a name outside supportedStd is
// unsupported already). The runtime takes those by value or as its own
// go::Ptr, which cannot point into a package variable's storage.
var keepsArgs = map[string]bool{
	"bufio.NewReader": true, "bufio.NewScanner": true, "bufio.NewWriter": true,
	"bufio.Scanner.Buffer": true, "bufio.Scanner.Split": true,
	"errors.Join": true, "fmt.Errorf": true,
	"flag.BoolVar": true, "flag.Float64Var": true, "flag.Int64Var": true, "flag.IntVar": true,
	"flag.StringVar": true,
}

// stdKey names a standard function as supportedStd does, after its
// package path: "unicode/utf8.EncodeRune", "os.File.Read".
func stdKey(fn *types.Func) string {
	key := fn.Pkg().Path() + "."
	if recv := fn.Type().(*types.Signature).Recv(); recv != nil {
		t := recv.Type()
		if p, ok := t.(*types.Pointer); ok {
			t = p.Elem()
		}
		if n, ok := types.Unalias(t).(*types.Named); ok {
			key += n.Obj().Name() + "."
		}
	}
	return key + fn.Name()
}

func isPkgVar(v *types.Var) bool {
	return v != nil && v.Pkg() != nil && v.Parent() == v.Pkg().Scope()
}

// rootVar is the variable whose storage e denotes, or a part of it,
// through fields, elements, slices, dereferences and addresses
// (`cfg.Ports[0]`, `(*p).n`, `pkg.Var`); nil for anything else.
func rootVar(info *types.Info, e ast.Expr) *types.Var {
	for depth := 0; depth < 64; depth++ {
		switch t := e.(type) {
		case *ast.ParenExpr:
			e = t.X
		case *ast.Ident:
			v, _ := info.Uses[t].(*types.Var)
			return v
		case *ast.SelectorExpr:
			if sel := info.Selections[t]; sel != nil {
				if sel.Kind() != types.FieldVal {
					return nil
				}
				e = t.X
				continue
			}
			v, _ := info.Uses[t.Sel].(*types.Var) // `pkg.Var`
			return v
		case *ast.IndexExpr:
			if tx := info.TypeOf(t.X); tx == nil {
				return nil
			} else if _, m := tx.Underlying().(*types.Map); m {
				return nil
			}
			e = t.X
		case *ast.SliceExpr:
			e = t.X
		case *ast.StarExpr:
			e = t.X
		case *ast.UnaryExpr:
			if t.Op != token.AND {
				return nil
			}
			e = t.X
		default:
			return nil
		}
	}
	return nil
}

// addressOf: e makes an address into the storage of a variable, which it
// returns: `&v` or `&v.f` (not `&T{..}`, a new value), slicing an array
// or what an array pointer points at (`arr[:]`, `ptr[:]`), or a method
// with a pointer receiver selected on a variable that is no pointer
// (`ctr.Inc` takes `&ctr`), whose method it returns too.
func addressOf(info *types.Info, e ast.Expr) (*types.Var, *types.Func) {
	switch e := e.(type) {
	case *ast.UnaryExpr:
		if e.Op != token.AND {
			return nil, nil
		}
		if _, fresh := unparen(e.X).(*ast.CompositeLit); fresh {
			return nil, nil
		}
		return rootVar(info, e.X), nil
	case *ast.SliceExpr:
		t := info.TypeOf(e.X)
		if t == nil {
			return nil, nil
		}
		if p, ok := t.Underlying().(*types.Pointer); ok {
			t = p.Elem()
		}
		if _, arr := t.Underlying().(*types.Array); arr {
			return rootVar(info, e.X), nil
		}
	case *ast.SelectorExpr:
		sel := info.Selections[e]
		if sel == nil || sel.Kind() != types.MethodVal {
			return nil, nil
		}
		fn, _ := sel.Obj().(*types.Func)
		if fn == nil {
			return nil, nil
		}
		recv := fn.Type().(*types.Signature).Recv()
		if recv == nil {
			return nil, nil
		}
		if _, ptr := recv.Type().(*types.Pointer); !ptr {
			return nil, nil
		}
		if t := info.TypeOf(e.X); t == nil {
			return nil, nil
		} else if _, already := t.Underlying().(*types.Pointer); already {
			return nil, nil
		}
		return rootVar(info, e.X), fn
	}
	return nil, nil
}

// checkAddresses stops every address of a package variable, or of a part
// of one, that may outlive the use it is made for (review of PR #66: one
// rule instead of a stop per shape). The skeleton keeps each package
// variable in storage of its own and a go::Ptr holds its own value, so
// such an address can only be lent for the length of a call, as a Rust
// borrow of the variable's state: the receiver of a method call, an
// argument of a standard function that does not keep it (keepsArgs), or
// an argument of a project function that does not keep its parameter
// (keepsParam). Returned, assigned, put in a composite literal, bound to a
// local, given to a function value or an interface method, or kept by the
// callee, it would point into a copy.
func (x *extractor) checkAddresses(p *pkg, f *file) {
	var stack []ast.Node
	ast.Inspect(f.ast, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		e, ok := n.(ast.Expr)
		if !ok {
			return true
		}
		v, method := addressOf(p.info, e)
		if !isPkgVar(v) {
			return true
		}
		if method == nil && x.flagDestination(p.info, stack, v) {
			x.flagTargets[v] = append(x.flagTargets[v], flagTarget{f.rel, e.Pos()})
			return true
		}
		x.otherAddressed[v] = true
		if !x.addressUseStays(p.info, stack, method) {
			x.m.unsupported(f.rel, e.Pos(), addressKept)
		}
		return true
	})
}

// flagVars are the flag functions that keep a pointer to the value they
// set (keepsArgs) and that the runtime has (`go::flag::string_var` and the
// rest, which take a `&go::Ptr<T>`), by stdKey.
var flagVars = map[string]bool{
	"flag.StringVar": true, "flag.IntVar": true,
	"flag.BoolVar": true, "flag.Float64Var": true,
}

// flagTarget is one `flag.XVar(&v, ..)` call's address of v.
type flagTarget struct {
	rel string
	pos token.Pos
}

// flagDestination: the address at the top of stack is `&v` of the
// variable v itself (not a field or element of it), given as the first
// argument of a flag.*Var call.
func (x *extractor) flagDestination(info *types.Info, stack []ast.Node, v *types.Var) bool {
	u, ok := stack[len(stack)-1].(*ast.UnaryExpr)
	if !ok || u.Op != token.AND {
		return false
	}
	switch op := unparen(u.X).(type) {
	case *ast.Ident:
		if info.Uses[op] != v {
			return false
		}
	case *ast.SelectorExpr:
		if info.Selections[op] != nil || info.Uses[op.Sel] != v {
			return false
		}
	default:
		return false
	}
	var cur ast.Node = u
	for i := len(stack) - 2; i >= 0; i-- {
		switch p := stack[i].(type) {
		case *ast.ParenExpr:
			cur = p
			continue
		case *ast.CallExpr:
			fn := calleeOf(p, info)
			return len(p.Args) > 0 && p.Args[0] == cur && fn != nil && x.stdPkg(fn.Pkg()) &&
				flagVars[stdKey(fn)]
		}
		return false
	}
	return false
}

// settleFlagTargets: a package variable whose address only ever goes to
// flag.*Var as its destination is kept in the runtime's shared go::Ptr,
// the pointer the runtime's flag functions write (issue #67: Go CLIs
// commonly register `var name string` with `flag.StringVar(&name, ..)`).
// Its constant is marked FlagTarget, a cell computed once (not Plain, and
// not Mutated: every write goes through the shared pointer). A variable
// whose address is also used elsewhere stops at its flag calls, since its
// storage cannot be both a borrowed state and a shared pointer.
func (x *extractor) settleFlagTargets() {
	var vars []*types.Var
	for v := range x.flagTargets {
		vars = append(vars, v)
	}
	sort.Slice(vars, func(i, j int) bool { return vars[i].Pos() < vars[j].Pos() })
	for _, v := range vars {
		if x.otherAddressed[v] {
			for _, t := range x.flagTargets[v] {
				x.m.unsupported(t.rel, t.pos, addressKept)
			}
			continue
		}
		if c := x.constOf[v]; c != nil {
			c.FlagTarget = true
			c.Mutated = false
			c.Plain = false
		}
	}
}

// addressUseStays checks the address at the top of stack: a method
// selected on the variable is lent to its body when called.
func (x *extractor) addressUseStays(info *types.Info, stack []ast.Node, method *types.Func) bool {
	if method != nil && calledAt(stack, len(stack)-1) {
		return x.receiverStays(method)
	}
	return x.addressStays(info, stack, nil)
}

// calledAt: stack[i] is the function a call calls.
func calledAt(stack []ast.Node, i int) bool {
	cur := stack[i]
	for j := i - 1; j >= 0; j-- {
		switch p := stack[j].(type) {
		case *ast.ParenExpr:
			cur = p
			continue
		case *ast.CallExpr:
			return p.Fun == cur
		}
		return false
	}
	return false
}

// addressStays: the address the expression at the top of stack makes (or
// holds: a parameter given one) is used where it cannot outlive the use:
// read through (`*p`, `p.f`, `p[i]`, `range p`), compared, called (a
// function value), resliced where the result stays too, given to a call
// that does not keep it (argStays), or the receiver of a method whose
// body does not keep it. `self` is the parameter whose uses are checked,
// which may be resliced into itself (`p = p[1:]`).
func (x *extractor) addressStays(info *types.Info, stack []ast.Node, self *types.Var) bool {
	i := len(stack) - 1
	cur, ok := stack[i].(ast.Expr)
	if !ok {
		return false
	}
	for i--; i >= 0; i-- {
		par, ok := stack[i].(*ast.ParenExpr)
		if !ok {
			break
		}
		cur = par
	}
	if i < 0 {
		return false
	}
	switch p := stack[i].(type) {
	case *ast.StarExpr:
		return p.X == cur
	case *ast.IndexExpr:
		return p.X == cur
	case *ast.RangeStmt:
		return p.X == cur
	case *ast.BinaryExpr:
		return p.Op == token.EQL || p.Op == token.NEQ
	case *ast.SelectorExpr:
		if p.X != cur {
			return false
		}
		sel := info.Selections[p]
		if sel == nil {
			return false
		}
		if sel.Kind() == types.FieldVal {
			return true
		}
		fn, _ := sel.Obj().(*types.Func)
		if fn == nil || sel.Kind() != types.MethodVal {
			return false
		}
		recv := fn.Type().(*types.Signature).Recv()
		if recv == nil {
			return false
		}
		_, ptr := recv.Type().(*types.Pointer)
		if !ptr && !types.IsInterface(recv.Type()) {
			return true // a value receiver gets a copy
		}
		if calledAt(stack, i) {
			return x.receiverStays(fn)
		}
		// A method value holds the address: where does it go?
		return x.addressStays(info, stack[:i+1], nil)
	case *ast.SliceExpr:
		if p.X != cur {
			return false
		}
		return x.addressStays(info, stack[:i+1], self)
	case *ast.CallExpr:
		if p.Fun == cur {
			return true
		}
		for k, arg := range p.Args {
			if arg == cur {
				return x.argStays(info, p, k)
			}
		}
		return false
	case *ast.AssignStmt:
		for _, l := range p.Lhs {
			if l == cur {
				return true // the parameter is given another value
			}
		}
		if len(p.Lhs) != len(p.Rhs) {
			return false
		}
		for j, r := range p.Rhs {
			if r != cur {
				continue
			}
			id, ok := unparen(p.Lhs[j]).(*ast.Ident)
			return ok && (id.Name == "_" || self != nil && info.Uses[id] == self)
		}
	}
	return false
}

// argStays: argument k of call does not keep what it is given: a
// conversion to a string (a copy), `len`, `cap`, `copy`, `clear`, the
// elements `append(dst, s...)` copies, a standard function that keeps no
// argument, or a project function that does not keep that parameter. A
// function value, an interface method, a method expression and a
// variadic parameter are not looked into.
func (x *extractor) argStays(info *types.Info, call *ast.CallExpr, k int) bool {
	if tv, ok := info.Types[call.Fun]; ok && tv.IsType() {
		b, ok := tv.Type.Underlying().(*types.Basic)
		return ok && b.Info()&types.IsString != 0
	}
	if id, ok := unparen(call.Fun).(*ast.Ident); ok {
		if b, ok := info.Uses[id].(*types.Builtin); ok {
			switch b.Name() {
			case "len", "cap", "copy", "clear":
				return true
			case "append":
				return k > 0 && call.Ellipsis.IsValid()
			}
			return false
		}
	}
	if se, ok := unparen(call.Fun).(*ast.SelectorExpr); ok {
		if sel := info.Selections[se]; sel != nil && sel.Kind() == types.MethodExpr {
			return false
		}
	}
	fn := calleeOf(call, info)
	if fn == nil || fn.Pkg() == nil {
		return false
	}
	sig := fn.Type().(*types.Signature)
	if recv := sig.Recv(); recv != nil && types.IsInterface(recv.Type()) {
		return false
	}
	if x.stdPkg(fn.Pkg()) {
		return !keepsArgs[stdKey(fn)]
	}
	if k >= sig.Params().Len() || sig.Variadic() && k >= sig.Params().Len()-1 {
		return false
	}
	return !x.keepsParam(fn.Origin().Type().(*types.Signature).Params().At(k))
}

// receiverStays: a call of method fn does not keep its receiver's
// address: a supported standard method (none keeps its receiver), or a
// project method whose body does not keep it (keepsParam).
func (x *extractor) receiverStays(fn *types.Func) bool {
	recv := fn.Type().(*types.Signature).Recv()
	if recv == nil || types.IsInterface(recv.Type()) {
		return false
	}
	if x.stdPkg(fn.Pkg()) {
		return true
	}
	return !x.keepsParam(fn.Origin().Type().(*types.Signature).Recv())
}

// keepsParam: the project function or method whose parameter (or
// receiver) v is may keep the address it is given past the call: some use
// of v, or of an address into what v points at, does not stay
// (addressStays), or a function literal that reads v goes where it may be
// kept, or it lends the address to a parameter that keeps it. A parameter
// whose body is not found keeps it. All parameters are judged together
// once (computeKeeps); while their bodies are read, a parameter an address
// is lent to is only noted.
func (x *extractor) keepsParam(v *types.Var) bool {
	if x.lending {
		x.lentTo = append(x.lentTo, v)
		return false
	}
	if !x.keepsDone {
		x.computeKeeps()
	}
	got, ok := x.keeps[v]
	return !ok || got
}

// computeKeeps judges every parameter and receiver of the project's
// functions as a fixed point (issue #67): first what each body does with
// it by itself (paramKeepsDirectly), noting the parameters it lends the
// address on to; then a parameter keeps it when it does so itself or lends
// it, through any chain, to one that does or to one without a body. A
// function that only passes the pointer back to itself (`fill(c, n-1)`)
// keeps nothing: the old check took a parameter being checked as keeping,
// which stopped every such recursion.
func (x *extractor) computeKeeps() {
	x.keepsDone = true
	owners := x.paramOwner()
	lends := map[*types.Var][]*types.Var{}
	var keeping []*types.Var
	for v, owner := range owners {
		x.lending, x.lentTo = true, nil
		kept := x.paramKeepsDirectly(v, owner)
		x.lending = false
		for _, w := range x.lentTo {
			if _, ok := owners[w]; !ok {
				kept = true
			}
		}
		lends[v] = x.lentTo
		x.keeps[v] = kept
		if kept {
			keeping = append(keeping, v)
		}
	}
	lentBy := map[*types.Var][]*types.Var{}
	for v, to := range lends {
		for _, w := range to {
			lentBy[w] = append(lentBy[w], v)
		}
	}
	for len(keeping) > 0 {
		w := keeping[len(keeping)-1]
		keeping = keeping[:len(keeping)-1]
		for _, v := range lentBy[w] {
			if !x.keeps[v] {
				x.keeps[v] = true
				keeping = append(keeping, v)
			}
		}
	}
}

// paramKeepsDirectly: the body of v's function keeps the address v holds
// by itself (see keepsParam); lending it to another parameter is noted by
// keepsParam meanwhile.
func (x *extractor) paramKeepsDirectly(v *types.Var, owner funcDecl) bool {
	return x.keptIn(v, owner, nil)
}

// keptIn: some use of v, a variable of owner, keeps the address it holds
// where it may outlive the use. The ones stays tells of are left out: a
// use, the address of a part (addressOf) or a function literal that reads
// v, at the top of the stack.
func (x *extractor) keptIn(v *types.Var, owner funcDecl, stays func(stack []ast.Node) bool) bool {
	info := owner.p.info
	kept := false
	litStays := map[*ast.FuncLit]bool{}
	var stack []ast.Node
	ast.Inspect(owner.d.Body, func(n ast.Node) bool {
		if n == nil {
			stack = stack[:len(stack)-1]
			return true
		}
		stack = append(stack, n)
		if kept {
			return true
		}
		e, ok := n.(ast.Expr)
		if !ok {
			return true
		}
		uses := false
		if id, ok := e.(*ast.Ident); ok && info.Uses[id] == v {
			uses = true
			if !(stays != nil && stays(stack)) && !x.addressStays(info, stack, v) {
				kept = true
			}
		} else if root, method := addressOf(info, e); root == v {
			uses = true
			if !(stays != nil && stays(stack)) && !x.addressUseStays(info, stack, method) {
				kept = true
			}
		}
		if !uses || kept {
			return true
		}
		// A function literal reading v holds it as long as it lives.
		for j, outer := range stack {
			lit, ok := outer.(*ast.FuncLit)
			if !ok {
				continue
			}
			lent, seen := litStays[lit]
			if !seen {
				lent = stays != nil && stays(stack[:j+1]) || x.addressStays(info, stack[:j+1], nil)
				litStays[lit] = lent
			}
			if !lent {
				kept = true
				break
			}
		}
		return true
	})
	return kept
}

// paramOwner maps each parameter and receiver of a project function or
// method to its declaration (built once).
func (x *extractor) paramOwner() map[*types.Var]funcDecl {
	if x.owners != nil {
		return x.owners
	}
	x.owners = map[*types.Var]funcDecl{}
	for _, fd := range x.allFuncs() {
		obj, _ := fd.p.info.Defs[fd.d.Name].(*types.Func)
		if obj == nil {
			continue
		}
		sig := obj.Type().(*types.Signature)
		if r := sig.Recv(); r != nil {
			x.owners[r] = fd
		}
		for i := 0; i < sig.Params().Len(); i++ {
			x.owners[sig.Params().At(i)] = fd
		}
	}
	return x.owners
}
