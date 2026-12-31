package main

import (
	"go/ast"
	"go/token"
	"go/types"
	"slices"
)

// With two registries of one type, a command of the first may run the
// second (`tool remote add`). By the types it looks as if the second one's
// command `add` were in both, and the second were used again. checkInPlace
// tells them apart when every value of a command's type is made where it is
// put in one package variable and none is taken from there to another
// place. What is not known to be so stops as before (issue #231).

// apart finds the commands that one package variable alone has.
type apart struct {
	x *extractor
	// holders are the types with a value of a shared interface in them,
	// carries remembers has.
	holders map[*types.TypeName]bool
	carries map[types.Type]bool
	params  map[*types.Var]bool
	// receivers are the receivers of the commands' methods, kept remembers
	// keeps.
	receivers map[*types.Var]*types.TypeName
	kept      map[*types.Var]bool
	only      map[*types.TypeName]*types.Var
	elsewhere map[*types.TypeName]bool
	// moves: some such value is taken from one place to another.
	moves bool
}

// keptApart are the commands' types whose values one package variable alone
// has, with that variable.
func (x *extractor) keptApart() map[*types.TypeName]*types.Var {
	a := &apart{x: x, holders: x.handleHolders(), carries: map[types.Type]bool{}, params: map[*types.Var]bool{},
		receivers: map[*types.Var]*types.TypeName{}, kept: map[*types.Var]bool{},
		only: map[*types.TypeName]*types.Var{}, elsewhere: map[*types.TypeName]bool{}}
	for fn := range x.declOf {
		if t := receiverType(fn); x.registered[t] {
			a.receivers[fn.Type().(*types.Signature).Recv()] = t
		}
	}
	for _, p := range x.m.order {
		for _, f := range p.files {
			withStack(f.ast, func(n ast.Node, stack []ast.Node) {
				if !a.moves {
					a.read(n, stack, p.info)
				}
			})
		}
	}
	if a.moves {
		return map[*types.TypeName]*types.Var{}
	}
	for t := range a.elsewhere {
		delete(a.only, t)
	}
	return a.only
}

// has: a value of type t has one of a shared interface in it, or a pointer
// to one that has.
func (a *apart) has(t types.Type) bool {
	if both, ok := t.(*types.Tuple); ok && both.Len() > 0 { // `cmd, ok := r.cmds[name]`
		t = both.At(0).Type()
	}
	if t == nil {
		return true
	}
	got, ok := a.carries[t]
	if !ok {
		got = slices.ContainsFunc(a.x.namedIn(t), func(named *types.Named) bool {
			return a.x.isShared(named) || a.holders[named.Obj()]
		})
		a.carries[t] = got
	}
	return got
}

// read looks at one node of the program.
func (a *apart) read(n ast.Node, stack []ast.Node, info *types.Info) {
	fresh := func(name ast.Expr) bool { // a local variable it declares
		id, ok := name.(*ast.Ident)
		return ok && (id.Name == "_" || info.Defs[id] != nil && localOf(id, info) != nil)
	}
	switch n := n.(type) {
	case *ast.FuncType:
		for _, field := range n.Params.List {
			for _, name := range field.Names {
				if v, ok := info.Defs[name].(*types.Var); ok {
					a.params[v] = true
				}
			}
		}
	case *ast.AssignStmt:
		for k, e := range n.Rhs[:min(len(n.Lhs), len(n.Rhs))] {
			a.put(e, n.Lhs[k], fresh(n.Lhs[k]), info)
		}
	case *ast.ValueSpec:
		for k, e := range n.Values[:min(len(n.Names), len(n.Values))] {
			a.put(e, nil, fresh(n.Names[k]), info)
		}
	case *ast.ReturnStmt:
		for _, e := range n.Results {
			a.put(e, nil, false, info)
		}
	case *ast.SendStmt:
		a.put(n.Value, nil, false, info)
	case *ast.CompositeLit:
		for _, e := range n.Elts {
			if kv, ok := e.(*ast.KeyValueExpr); ok {
				if v := localOf(kv.Key, info); v == nil || !v.IsField() {
					a.put(kv.Key, nil, false, info)
				}
				e = kv.Value
			}
			a.put(e, nil, false, info)
		}
	case *ast.CallExpr:
		args := n.Args
		switch builtinName(n, info) {
		case "len", "cap", "make", "new", "delete", "clear":
			return
		case "append":
			args = args[min(1, len(args)):] // the first with what is done with it
		}
		for _, e := range args {
			a.put(e, nil, false, info)
		}
	case *ast.RangeStmt:
		a.moves = a.moves || n.Tok == token.ASSIGN && a.has(info.TypeOf(n.X))
	case *ast.TypeAssertExpr:
		a.moves = a.moves || a.has(info.TypeOf(n.X))
	case *ast.UnaryExpr:
		if _, made := unparen(n.X).(*ast.CompositeLit); n.Op == token.AND && !made {
			a.moves = a.moves || a.has(info.TypeOf(n.X))
		}
	case *ast.SelectorExpr:
		sel := info.Selections[n]
		if sel == nil || sel.Kind() == types.FieldVal || calls(stack) {
			return
		}
		a.moves = a.moves || a.has(sel.Recv()) // `run := cmd.Run`
	case *ast.Ident:
		switch obj := info.Uses[n].(type) {
		case *types.TypeName:
			if a.x.registered[obj] {
				a.made(obj, stack, info)
			}
		case *types.Var:
			if obj.IsField() || isPkgVar(obj) {
				return
			}
			if sel, ok := stack[len(stack)-2].(*ast.SelectorExpr); a.receivers[obj] != nil && (!ok || sel.X != n) {
				a.elsewhere[a.receivers[obj]] = true // `commands[name] = c` in a method of it
			}
			for _, around := range stack {
				if lit, ok := around.(*ast.FuncLit); ok && (obj.Pos() < lit.Pos() || obj.Pos() >= lit.End()) {
					a.moves = a.moves || a.has(obj.Type()) // the literal may run anywhere
				}
			}
		}
	}
}

// calls: the selector at the top of stack is what a call calls.
func calls(stack []ast.Node) bool {
	cur := stack[len(stack)-1]
	for i := len(stack) - 2; i >= 0; i-- {
		switch at := stack[i].(type) {
		case *ast.ParenExpr:
			cur = at
			continue
		case *ast.CallExpr:
			return at.Fun == cur
		}
		return false
	}
	return false
}

// put: the value e is put in the place to, or in one that is not known.
// local: a variable that it declares, and whose uses are looked at too.
func (a *apart) put(e, to ast.Expr, local bool, info *types.Info) {
	e = unparen(e)
	if a.moves || !a.has(info.TypeOf(e)) {
		return
	}
	switch v := e.(type) {
	case *ast.CompositeLit, *ast.FuncLit:
		return
	case *ast.UnaryExpr:
		if v.Op == token.AND {
			return // read tells
		}
	case *ast.CallExpr:
		if builtinName(v, info) == "append" {
			if len(v.Args) == 0 { // code that does not compile
				a.moves = true
				return
			}
			a.put(v.Args[0], to, local, info)
		}
		return // what it was given or gives back was put somewhere itself
	case *ast.Ident:
		if p, ok := info.Uses[v].(*types.Var); ok && a.params[p] && types.IsInterface(p.Type()) {
			return
		}
		a.moves = true
		return
	}
	if from := ownerOf(e, info); local || to != nil && from != nil && localOf(to, info) == nil && ownerOf(to, info) == from {
		return // `r.list = append(r.list, c)`
	}
	a.moves = true
}

// ownerOf is the variable whose place e is, through its fields, elements
// and what they point at; nil for anything else.
func ownerOf(e ast.Expr, info *types.Info) *types.Var {
	for {
		switch p := e.(type) {
		case *ast.ParenExpr:
			e = p.X
		case *ast.StarExpr:
			e = p.X
		case *ast.IndexExpr:
			e = p.X
		case *ast.SliceExpr:
			e = p.X
		case *ast.SelectorExpr:
			if sel := info.Selections[p]; sel == nil {
				e = p.Sel
			} else if sel.Kind() == types.FieldVal {
				e = p.X
			} else {
				return nil
			}
		case *ast.Ident:
			v, _ := info.Defs[p].(*types.Var)
			if v == nil {
				v, _ = info.Uses[p].(*types.Var)
			}
			return v
		default:
			return nil
		}
	}
}

// made reads one place that names the type of a command. Values of it come
// from literals, and from places that name it another way.
func (a *apart) made(t *types.TypeName, stack []ast.Node, info *types.Info) {
	if fd, ok := stack[1].(*ast.FuncDecl); ok && fd.Recv != nil && stack[2] == ast.Node(fd.Recv) {
		return
	}
	if len(stack) > 3 {
		if v, ok := stack[2].(*ast.ValueSpec); ok && !slices.ContainsFunc(v.Names, func(name *ast.Ident) bool { return name.Name != "_" }) {
			return // `var _ Command = (*help)(nil)`
		}
	}
	i := len(stack) - 1
	if sel, ok := stack[i-1].(*ast.SelectorExpr); ok && sel.Sel == stack[i] { // `cmds.Help{}`
		i--
	}
	lit, ok := stack[i-1].(*ast.CompositeLit)
	if !ok || lit.Type != stack[i] {
		a.elsewhere[t] = true
		return
	}
	v := a.goesTo(stack[:i], info)
	if v == nil || !isPkgVar(v) || a.only[t] != nil && a.only[t] != v {
		a.elsewhere[t] = true
		return
	}
	a.only[t] = v
}

// goesTo is the variable that the value at the top of stack is put in, as
// a value of a shared interface; nil when it is not known.
func (a *apart) goesTo(stack []ast.Node, info *types.Info) *types.Var {
	cur := stack[len(stack)-1].(ast.Expr)
	// put reads what is done with it there. From a place of its own type
	// (`var help = &helpCmd{}`) it goes anywhere unseen.
	seen := func(to types.Type) bool { return to != nil && a.has(to) }
	for i := len(stack) - 2; i >= 0; i-- {
		switch at := stack[i].(type) {
		case *ast.ParenExpr:
			cur = at
			continue
		case *ast.KeyValueExpr:
			continue
		case *ast.UnaryExpr:
			if at.Op == token.AND {
				cur = at
				continue
			}
		case *ast.CompositeLit:
			if to, _ := literalPart(at, stack[i+1], cur, info); seen(to) {
				cur = at
				continue
			}
		case *ast.CallExpr:
			switch builtinName(at, info) {
			case "append":
				if t := info.TypeOf(at); t != nil {
					if s, ok := t.Underlying().(*types.Slice); ok && seen(s.Elem()) {
						cur = at
						continue
					}
				}
			case "":
				if info.Types[at.Fun].IsType() {
					if seen(info.TypeOf(at)) {
						cur = at
						continue
					}
				} else if to := a.receives(at, cur, info); seen(to) {
					return ownerOf(unparen(at.Fun).(*ast.SelectorExpr).X, info)
				}
			}
		case *ast.AssignStmt:
			if k := slices.Index(at.Rhs, cur); k >= 0 && k < len(at.Lhs) && seen(info.TypeOf(at.Lhs[k])) {
				return ownerOf(at.Lhs[k], info)
			}
		case *ast.ValueSpec:
			if k := slices.Index(at.Values, cur); k >= 0 && k < len(at.Names) && seen(info.TypeOf(at.Names[k])) {
				return ownerOf(at.Names[k], info)
			}
		}
		return nil
	}
	return nil
}

// receives is the type of the parameter that gets the argument arg, when
// the call is one of a method that puts it nowhere but in its receiver.
func (a *apart) receives(call *ast.CallExpr, arg ast.Expr, info *types.Info) types.Type {
	sel, ok := unparen(call.Fun).(*ast.SelectorExpr)
	if !ok || info.Selections[sel] == nil || info.Selections[sel].Kind() != types.MethodVal {
		return nil
	}
	fn := calleeOf(call, info)
	if fn == nil {
		return nil
	}
	of, ok := a.x.declOf[fn.Origin()]
	k := slices.Index(call.Args, arg)
	sig := fn.Origin().Type().(*types.Signature)
	if !ok || k < 0 || k >= sig.Params().Len() || sig.Variadic() && k == sig.Params().Len()-1 {
		return nil
	}
	p := sig.Params().At(k)
	if !a.keeps(p, sig.Recv(), of.d, of.p.info) {
		return nil
	}
	return p.Type()
}

// keeps: the method d does nothing with its parameter p but put it in the
// receiver, call its methods and compare it.
func (a *apart) keeps(p, recv *types.Var, d *ast.FuncDecl, info *types.Info) bool {
	if got, ok := a.kept[p]; ok {
		return got
	}
	a.kept[p] = false // while it is read
	only := true
	withStack(d.Body, func(n ast.Node, stack []ast.Node) {
		id, ok := n.(*ast.Ident)
		if !ok || !only || info.Uses[id] != p {
			return
		}
		switch at := stack[len(stack)-2].(type) {
		case *ast.BinaryExpr:
			return
		case *ast.SelectorExpr:
			if at.X == id && calls(stack[:len(stack)-1]) {
				return
			}
		}
		only = a.goesTo(stack, info) == recv
	})
	a.kept[p] = only
	return only
}
