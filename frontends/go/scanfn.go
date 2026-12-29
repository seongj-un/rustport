package main

import (
	"go/ast"
	"go/constant"
	"go/types"
	"slices"
	"sort"
	"strconv"
	"strings"
	"unicode/utf8"
)

// scanStd are fmt's scanning functions, with the index of the first
// argument they read a value into (issue #312). Before it come the reader
// or the text, then the format.
var scanStd = map[string]int{
	"fmt.Scan": 0, "fmt.Scanln": 0, "fmt.Scanf": 1,
	"fmt.Fscan": 1, "fmt.Fscanln": 1, "fmt.Fscanf": 2,
	"fmt.Sscan": 1, "fmt.Sscanln": 1, "fmt.Sscanf": 2,
}

// scanWrites: argument k of a call of the standard function key is what a
// scanning function changes: a variable it reads into, or the reader.
func scanWrites(key string, k int) bool {
	first, ok := scanStd[key]
	return ok && (k >= first || k == 0 && strings.HasPrefix(key, "fmt.Fscan"))
}

// scanCall notes a call of one of scanStd and stops one the runtime cannot
// make: a reader other than os.Stdin and a *bufio.Reader (what Go's scanner
// can put back is up to the reader's own methods), a target that is not
// the address of a bool, number, string or []byte, or a verb that Go reads
// into the target and the runtime refuses.
func (x *extractor) scanCall(p *pkg, f *file, call *ast.CallExpr) {
	fn := calleeOf(call, p.info)
	if fn == nil || !x.stdPkg(fn.Pkg()) {
		return
	}
	key := stdKey(fn)
	first, ok := scanStd[key]
	if !ok {
		return
	}
	x.scans[key] = true
	stop := func(at ast.Expr, what string) {
		x.m.unsupported(f.rel, at.Pos(), stdOutside+" ("+key+" "+what+")")
	}
	typeName := func(e ast.Expr) string { return shortType(p.info.TypeOf(e)) }
	if strings.HasPrefix(key, "fmt.Fscan") && len(call.Args) > 0 && !scanSource(p, call.Args[0]) {
		stop(call.Args[0], "from "+typeName(call.Args[0]))
	}
	if call.Ellipsis.IsValid() {
		stop(call.Args[len(call.Args)-1], "with a slice of targets")
		return
	}
	var verbs []rune
	known := true
	if strings.HasSuffix(key, "canf") && first <= len(call.Args) {
		verbs, known = scanVerbs(p, call.Args[first-1])
	}
	text := false
	for i, arg := range call.Args[min(first, len(call.Args)):] {
		b := scanTarget(p.info.TypeOf(arg))
		if b == nil {
			stop(arg, "into "+typeName(arg))
			continue
		}
		text = text || b.Info()&types.IsString != 0
		// Go checks the verb of a *float64 but not of a *temp (`type temp
		// float64`), which it reads by reflection.
		if i < len(verbs) && b.Info()&types.IsFloat != 0 && definedTarget(p.info.TypeOf(arg)) && !strings.ContainsRune("beEfFgGv", verbs[i]) {
			stop(arg, strconv.Quote("%"+string(verbs[i]))+" into "+typeName(arg))
		}
	}
	// %x and %q can make a string that is not UTF-8.
	if text && (!known || slices.ContainsFunc(verbs, func(v rune) bool { return strings.ContainsRune("xXq", v) })) {
		x.lossy[key] = true
	}
}

// shortType is t with its packages' names, only its outer part where t is
// long: a generic function that returns a struct of two T makes the text of
// its type twice as long at each call of its own result (issue #326).
func shortType(t types.Type) string {
	return outerType(t, 8)
}

// outerType is shortType with at most depth `*` and `[]` before the rest of
// a long type: with all of them each use of a type of 80,000 `[]` took the
// time of their square (issue #343).
func outerType(t types.Type, depth int) string {
	if left := 64; fewParts(t, &left) {
		return types.TypeString(t, func(q *types.Package) string { return q.Name() })
	}
	if depth == 0 {
		return "..."
	}
	switch t := types.Unalias(t).(type) {
	case *types.Pointer:
		return "*" + outerType(t.Elem(), depth-1)
	case *types.Slice:
		return "[]" + outerType(t.Elem(), depth-1)
	case *types.Named:
		return t.Obj().Pkg().Name() + "." + t.Obj().Name() + "[...]"
	case *types.Struct:
		return "struct{...}"
	}
	return "..."
}

// fewParts: the text of t names at most *left types, which it takes from
// left. It stops at the first one over, as t may have millions.
func fewParts(t types.Type, left *int) bool {
	*left--
	if *left < 0 {
		return false
	}
	var parts []types.Type
	switch t := t.(type) {
	case *types.Map:
		parts = []types.Type{t.Key(), t.Elem()}
	case interface{ Elem() types.Type }:
		parts = []types.Type{t.Elem()}
	case *types.Struct:
		for f := range t.Fields() {
			parts = append(parts, f.Type())
		}
	case *types.Signature:
		parts = []types.Type{t.Params(), t.Results()}
	case *types.Tuple:
		for v := range t.Variables() {
			parts = append(parts, v.Type())
		}
	case *types.Interface:
		for m := range t.ExplicitMethods() {
			parts = append(parts, m.Type())
		}
		for e := range t.EmbeddedTypes() {
			parts = append(parts, e)
		}
	case interface{ TypeArgs() *types.TypeList }:
		for a := range t.TypeArgs().Types() {
			parts = append(parts, a)
		}
	}
	for _, part := range parts {
		if !fewParts(part, left) {
			return false
		}
	}
	return true
}

// scanSource: e is a reader the runtime can scan: os.Stdin itself or a
// *bufio.Reader, whatever that one reads.
func scanSource(p *pkg, e ast.Expr) bool {
	if se, ok := unparen(e).(*ast.SelectorExpr); ok {
		if v, ok := p.info.Uses[se.Sel].(*types.Var); ok && v.Pkg() != nil && v.Pkg().Path() == "os" && v.Name() == "Stdin" && isPkgVar(v) {
			return true
		}
	}
	ptr, ok := types.Unalias(p.info.TypeOf(e)).(*types.Pointer)
	if !ok {
		return false
	}
	named, ok := types.Unalias(ptr.Elem()).(*types.Named)
	return ok && named.Obj().Pkg() != nil && named.Obj().Pkg().Path() == "bufio" && named.Obj().Name() == "Reader"
}

// scanTarget is the basic type a target of type t is read as (string for a
// []byte), nil when the runtime cannot read into it.
func scanTarget(t types.Type) *types.Basic {
	if t == nil {
		return nil
	}
	ptr, ok := types.Unalias(t).(*types.Pointer)
	if !ok {
		return nil
	}
	if _, ok := types.Unalias(ptr.Elem()).(*types.TypeParam); ok {
		return nil
	}
	switch u := ptr.Elem().Underlying().(type) {
	case *types.Basic:
		if u.Kind() != types.Uintptr && u.Info()&(types.IsBoolean|types.IsInteger|types.IsFloat|types.IsString) != 0 {
			return u
		}
	case *types.Slice:
		if types.Identical(u.Elem(), types.Typ[types.Uint8]) {
			return types.Typ[types.String]
		}
	}
	return nil
}

// definedTarget: t points at a type of its own (`type temp float64`), not at
// float64 itself or an alias of it.
func definedTarget(t types.Type) bool {
	ptr, ok := types.Unalias(t).(*types.Pointer)
	if !ok {
		return false
	}
	_, ok = types.Unalias(ptr.Elem()).(*types.Named)
	return ok
}

// scanVerbs are the verbs of a format, one for each target in order, and
// whether the format is a constant whose verbs are known.
func scanVerbs(p *pkg, format ast.Expr) ([]rune, bool) {
	tv := p.info.Types[format]
	if tv.Value == nil || tv.Value.Kind() != constant.String {
		return nil, false
	}
	var verbs []rune
	rest := constant.StringVal(tv.Value)
	for {
		_, after, found := strings.Cut(rest, "%")
		if !found {
			return verbs, true
		}
		after = strings.TrimLeft(after, "0123456789")
		verb, size := utf8.DecodeRuneInString(after)
		if size > 0 && verb != '%' {
			verbs = append(verbs, verb)
		}
		rest = after[size:]
	}
}

// libraryCalls are the scanning functions the program calls, sorted: the
// prompts describe the runtime's only to such a program.
func (x *extractor) libraryCalls() []string {
	var out []string
	for key := range x.scans {
		out = append(out, key)
	}
	sort.Strings(out)
	return out
}
