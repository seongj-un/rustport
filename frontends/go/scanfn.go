package main

import (
	"go/ast"
	"go/constant"
	"go/types"
	"sort"
	"strings"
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
// can put back is up to the reader's own methods), or a target that is not
// the address of a bool, number, string or []byte.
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
	text := false
	for _, arg := range call.Args[min(first, len(call.Args)):] {
		b := scanTarget(p.info.TypeOf(arg))
		if b == nil {
			stop(arg, "into "+typeName(arg))
			continue
		}
		text = text || b.Info()&types.IsString != 0
	}
	if text && strings.HasSuffix(key, "canf") && bytesFormat(p, call.Args[first-1]) {
		x.lossy[key] = true
	}
}

// shortType is t with its packages' names, only its outer part where t is
// long: a generic function that returns a struct of two T makes the text of
// its type twice as long at each call of its own result (issue #326).
func shortType(t types.Type) string {
	if left := 64; fewParts(t, &left) {
		return types.TypeString(t, func(q *types.Package) string { return q.Name() })
	}
	switch t := types.Unalias(t).(type) {
	case *types.Pointer:
		return "*" + shortType(t.Elem())
	case *types.Slice:
		return "[]" + shortType(t.Elem())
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

// bytesFormat: format reads or may read a string with %x or %q, which can
// make one that is not UTF-8.
func bytesFormat(p *pkg, format ast.Expr) bool {
	tv := p.info.Types[format]
	if tv.Value == nil || tv.Value.Kind() != constant.String {
		return true
	}
	parts := strings.Split(strings.ReplaceAll(constant.StringVal(tv.Value), "%%", ""), "%")
	for _, part := range parts[1:] {
		if verb := strings.TrimLeft(part, "0123456789"); verb != "" && strings.Contains("xXq", verb[:1]) {
			return true
		}
	}
	return false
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
