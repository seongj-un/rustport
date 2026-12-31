package main

import (
	"go/ast"
	"go/types"
	"slices"
)

// To take a pointer out of a field and put it in another place uses nothing
// of the value it points at: `c.subs = append(c.subs, sub)`, `len(c.subs)`,
// `Group{r: g.r}`. checkInPlace counts the pointers something goes through
// (`c.subs[0].name`, `g.r.Add(..)`, `show(g.r)`), and a place it does not
// know (issue #231).

// copies follows the pointers that functions take out of fields and package
// variables through their local variables. A field or a package variable one
// is put in is read by its own name when it is used.
type copies struct {
	info *types.Info // of the function being read
	// held are the types of what is put in a local variable, to the ones
	// that what it has is put in.
	held map[*types.Var][]types.Type
	to   map[*types.Var][]*types.Var
	// points remembers pointers.
	points map[types.Type]bool
}

// read fills behind and gives of the function or the variables that d
// declares, whose own run is given, and of the literals in it.
func (c *copies) read(d ast.Decl, info *types.Info, own *runs, does map[any]*runs) {
	c.info = info
	// A bare `return` gives the named results back.
	results := func(t *ast.FuncType, run *runs) {
		if t.Results == nil {
			return
		}
		for _, field := range t.Results.List {
			for _, name := range field.Names {
				if v, ok := info.Defs[name].(*types.Var); ok && c.pointers(v.Type()) {
					mark(&run.gives, any(v))
				}
			}
		}
	}
	var body ast.Node = d
	if fd, ok := d.(*ast.FuncDecl); ok {
		results(fd.Type, own)
		body = fd.Body // a literal in its type never runs: `[len([1]func(){..})]int`
	}
	withStack(body, func(n ast.Node, stack []ast.Node) {
		if lit, ok := n.(*ast.FuncLit); ok {
			results(lit.Type, does[lit])
		}
		id, ok := n.(*ast.Ident)
		if !ok {
			return
		}
		v, ok := info.Uses[id].(*types.Var)
		if !ok || !c.pointers(v.Type()) {
			return
		}
		if kv, ok := stack[len(stack)-2].(*ast.KeyValueExpr); ok && kv.Key == id && v.IsField() {
			return // `Group{r: ..}`
		}
		run := own
		for _, n := range slices.Backward(stack) {
			if lit, ok := n.(*ast.FuncLit); ok {
				run = does[lit]
				break
			}
		}
		c.follow(stack, v, run)
	})
}

// having are the local variables that may have a pointer of one of the types.
func (c *copies) having(pointed func(types.Type) bool) map[*types.Var]bool {
	var todo []*types.Var
	for v, held := range c.held {
		if slices.ContainsFunc(held, pointed) {
			todo = append(todo, v)
		}
	}
	found := map[*types.Var]bool{}
	for len(todo) > 0 {
		v := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if !found[v] {
			found[v] = true
			todo = append(todo, c.to[v]...)
		}
	}
	return found
}

// pointers: a value of type t has a pointer to a type of the project.
func (c *copies) pointers(t types.Type) bool {
	t = types.Unalias(t)
	if got, ok := c.points[t]; ok {
		return got
	}
	c.points[t] = false
	if !namesParts(t) {
		c.points[t] = isPointer(t) || slices.ContainsFunc(partsOf(t), c.pointers)
	}
	return c.points[t]
}

// namesParts: what a value of type t has is read by names of its own, the
// fields of a struct with a name. The elements of a `type List []*Command`
// are not. A generic type is not looked into.
func namesParts(t types.Type) bool {
	named, ok := t.(*types.Named)
	if !ok {
		return false
	}
	switch named.Underlying().(type) {
	case *types.Slice, *types.Array, *types.Map, *types.Pointer:
		return named.TypeArgs().Len() > 0
	}
	return true
}

// typeOf is the type of e, of its value for `sub, ok := c.subs[name]`.
func (c *copies) typeOf(e ast.Expr) types.Type {
	switch t := c.info.TypeOf(e).(type) {
	case nil:
		return types.Typ[types.Invalid]
	case *types.Tuple:
		if t.Len() > 0 {
			return t.At(0).Type()
		}
		return types.Typ[types.Invalid]
	default:
		return t
	}
}

// follow reads what is done with the pointers in the variable v, or in the
// field v of something, whose name is at the top of stack.
func (c *copies) follow(stack []ast.Node, v *types.Var, run *runs) {
	i := len(stack) - 1
	cur := stack[i].(ast.Expr)
	if sel, ok := stack[i-1].(*ast.SelectorExpr); ok && sel.Sel == cur {
		i--
		cur = sel
	}
	// What a local variable has is known when all of the function is read.
	var from any = v
	local := !v.IsField() && !isPkgVar(v)
	if !local {
		from = v.Type()
	}
	// into: it is put in the place dst.
	into := func(dst ast.Expr) {
		if id, ok := dst.(*ast.Ident); dst == nil || ok && id.Name == "_" {
			return
		}
		if c.hidden(c.typeOf(dst), c.typeOf(cur)) {
			mark(&run.behind, from)
			return
		}
		for {
			switch d := dst.(type) {
			case *ast.ParenExpr:
				dst = d.X
				continue
			case *ast.IndexExpr:
				if !isPointer(c.typeOf(d.X)) {
					dst = d.X
					continue
				}
			case *ast.SliceExpr:
				if !isPointer(c.typeOf(d.X)) {
					dst = d.X
					continue
				}
			case *ast.SelectorExpr:
				return
			case *ast.Ident:
				switch to := localOf(d, c.info); {
				case to == nil: // a package variable
				case local:
					c.to[v] = append(c.to[v], to)
				default:
					c.held[to] = append(c.held[to], v.Type())
				}
				return
			}
			mark(&run.behind, from)
			return
		}
	}
	for i--; i >= 0; i-- {
		switch at := stack[i].(type) {
		case *ast.ParenExpr:
			cur = at
			continue
		case *ast.IndexExpr:
			if at.Index == cur {
				return
			}
			if !isPointer(c.typeOf(cur)) {
				cur = at
				continue
			}
		case *ast.SliceExpr:
			if !isPointer(c.typeOf(cur)) {
				cur = at
				continue
			}
		case *ast.SelectorExpr:
			if sel := c.info.Selections[at]; sel != nil && sel.Kind() == types.FieldVal && !sel.Indirect() {
				return // the field has a name of its own
			}
		case *ast.BinaryExpr: // `c.parent != nil`
			return
		case *ast.CallExpr:
			switch builtinName(at, c.info) {
			case "len", "cap", "delete", "clear":
				return
			case "copy":
				if at.Args[0] != cur {
					into(at.Args[0])
				}
				return
			case "append":
				if s, ok := c.typeOf(at).Underlying().(*types.Slice); ok && !c.hidden(s.Elem(), c.typeOf(cur)) {
					cur = at
					continue
				}
			case "":
				if c.info.Types[at.Fun].IsType() && types.Identical(c.typeOf(at).Underlying(), c.typeOf(cur).Underlying()) {
					cur = at
					continue
				}
			}
		case *ast.KeyValueExpr:
			continue
		case *ast.CompositeLit:
			to, field := literalPart(at, stack[i+1], cur, c.info)
			if to != nil && !c.hidden(to, c.typeOf(cur)) {
				if field {
					return
				}
				cur = at
				continue
			}
		case *ast.AssignStmt:
			switch k := slices.Index(at.Rhs, cur); {
			case k < 0:
				return // another value is put in it
			case k < len(at.Lhs):
				into(at.Lhs[k])
				return
			}
		case *ast.ValueSpec:
			if k := slices.Index(at.Values, cur); k >= 0 && k < len(at.Names) {
				into(at.Names[k])
				return
			}
		case *ast.RangeStmt:
			if at.X != cur {
				return
			}
			if !isPointer(c.typeOf(cur)) {
				var parts []ast.Expr
				if m, ok := c.typeOf(cur).Underlying().(*types.Map); ok && c.pointers(m.Key()) {
					parts = append(parts, at.Key)
				}
				for _, part := range append(parts, at.Value) {
					if part != nil {
						into(part)
					}
				}
				return
			}
		case *ast.ReturnStmt:
			mark(&run.gives, from)
			return
		}
		break
	}
	mark(&run.behind, from)
}

// hidden: a value of type from is an interface's when it is put in a place
// of type to, whose uses do not tell what it is.
func (c *copies) hidden(to, from types.Type) bool {
	return to == types.Typ[types.Invalid] || types.IsInterface(to) && !types.IsInterface(from)
}

// literalPart is the type of the place that value has in the literal, by
// itself or in the key and value part, and whether that is a field; nil if
// it is not known.
func literalPart(lit *ast.CompositeLit, part ast.Node, value ast.Expr, info *types.Info) (t types.Type, field bool) {
	of := info.TypeOf(lit)
	if of == nil {
		return nil, false
	}
	of = of.Underlying()
	if ptr, ok := of.(*types.Pointer); ok { // `[]*Group{{..}}`
		of = ptr.Elem().Underlying()
	}
	kv, ok := part.(*ast.KeyValueExpr)
	switch of := of.(type) {
	case *types.Struct:
		if ok {
			if key, ok := kv.Key.(*ast.Ident); ok && info.Uses[key] != nil {
				return info.Uses[key].Type(), true
			}
		} else if k := slices.Index(lit.Elts, value); k >= 0 && k < of.NumFields() {
			return of.Field(k).Type(), true
		}
	case *types.Map:
		if ok && kv.Key == value {
			return of.Key(), false
		}
		return of.Elem(), false
	case *types.Slice:
		return of.Elem(), false
	case *types.Array:
		return of.Elem(), false
	}
	return nil, false
}
