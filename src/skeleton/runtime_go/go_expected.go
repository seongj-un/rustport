//go:build ignore

// Writes expected.rs: what Go prints and returns for the inputs the Go
// runtime is tested on (src/skeleton/runtime_go/tests.rs).
//
//	go run src/skeleton/runtime_go/go_expected.go > src/skeleton/runtime_go/expected.rs
//
// Run it with the Go of the stage (1.27.5) and commit the result; the
// tests then hold Go's real output, fixed. It is not part of the runtime
// that converted crates get.
package main

import (
	"bufio"
	"cmp"
	"errors"
	"flag"
	"fmt"
	"io"
	"io/fs"
	"maps"
	"math"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"unicode"
	"unicode/utf8"
)

var out = bufio.NewWriter(os.Stdout)

func p(format string, a ...any) { fmt.Fprintf(out, format, a...) }

// rs is a Rust string literal for s.
func rs(s string) string {
	if !utf8.ValidString(s) {
		panic("invalid UTF-8: " + strconv.Quote(s))
	}
	var b strings.Builder
	b.WriteByte('"')
	for _, r := range s {
		switch {
		case r == '"':
			b.WriteString(`\"`)
		case r == '\\':
			b.WriteString(`\\`)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\t':
			b.WriteString(`\t`)
		case r == '\r':
			b.WriteString(`\r`)
		case r < 0x20 || r == 0x7f || !unicode.IsPrint(r):
			fmt.Fprintf(&b, `\u{%x}`, r)
		default:
			b.WriteRune(r)
		}
	}
	b.WriteByte('"')
	return b.String()
}

// rb is a Rust byte string literal for b.
func rb(b []byte) string {
	var s strings.Builder
	s.WriteString(`b"`)
	for _, c := range b {
		switch {
		case c == '"' || c == '\\':
			fmt.Fprintf(&s, `\%c`, c)
		case c >= 0x20 && c < 0x7f:
			s.WriteByte(c)
		default:
			fmt.Fprintf(&s, `\x%02x`, c)
		}
	}
	s.WriteByte('"')
	return s.String()
}

// rf is a Rust f64 expression that is exactly f.
func rf(f float64) string {
	switch {
	case math.IsNaN(f):
		return "f64::NAN"
	case math.IsInf(f, 1):
		return "f64::INFINITY"
	case math.IsInf(f, -1):
		return "f64::NEG_INFINITY"
	}
	return strconv.FormatFloat(f, 'e', -1, 64) + "_f64"
}

func rf32(f float32) string {
	return strconv.FormatFloat(float64(f), 'e', -1, 32) + "_f32 as f64"
}

// ------------------------------------------------------------------ fmt

type arg struct {
	v  any
	rs string
}

func I(v int) arg       { return arg{v, fmt.Sprintf(`A::I(%d, "int")`, v)} }
func I64(v int64) arg   { return arg{v, fmt.Sprintf(`A::I(%d, "int64")`, v)} }
func R(v rune) arg      { return arg{v, fmt.Sprintf(`A::I(%d, "int32")`, v)} }
func U8(v uint8) arg    { return arg{v, fmt.Sprintf(`A::U(%d, "uint8")`, v)} }
func U(v uint) arg      { return arg{v, fmt.Sprintf(`A::U(%d, "uint")`, v)} }
func F(v float64) arg   { return arg{v, fmt.Sprintf(`A::F(%s, "float64")`, rf(v))} }
func F32(v float32) arg { return arg{v, fmt.Sprintf(`A::F(%s, "float32")`, rf32(v))} }
func S(v string) arg    { return arg{v, "A::S(" + rs(v) + ")"} }
func B(v bool) arg      { return arg{v, fmt.Sprintf("A::B(%t)", v)} }
func By(v []byte) arg   { return arg{v, "A::Bytes(" + rb(v) + ")"} }
func E(msg string) arg  { return arg{errors.New(msg), "A::Err(" + rs(msg) + ")"} }
func Nil() arg          { return arg{nil, "A::Nil"} }

type item struct {
	Name string
	Qty  int
}

type op int

func (o op) String() string {
	switch o {
	case 0:
		return "add"
	case 1:
		return "sub"
	}
	return "op?"
}

type celsius float64

type label string

type rec struct {
	Op   op
	Err  error
	Tags []string
}

type pair struct {
	op op
	n  int
}

func Op(v op) arg {
	return arg{v, fmt.Sprintf(`A::Stringer("main.op", %s, &A::I(%d, "int"))`, rs(v.String()), int(v))}
}

const itemRs = `A::Struct("main.item", &[("Name", A::S("pen")), ("Qty", A::I(3, "int"))])`

var fmtCases = []struct {
	format string
	args   []arg
}{
	{"%d", []arg{I(42)}}, {"%d", []arg{I(-42)}}, {"%5d|", []arg{I(42)}}, {"%-5d|", []arg{I(42)}},
	{"%05d", []arg{I(-42)}}, {"%+d", []arg{I(42)}}, {"% d", []arg{I(42)}}, {"%x", []arg{I(255)}},
	{"%X", []arg{I(255)}}, {"%#x", []arg{I(255)}}, {"%#o", []arg{I(8)}}, {"%o", []arg{I(8)}},
	{"%O", []arg{I(8)}}, {"%b", []arg{I(5)}}, {"%#b", []arg{I(5)}}, {"%08.3d|", []arg{I(7)}},
	{"%.0d|", []arg{I(0)}}, {"%5.0d|", []arg{I(0)}}, {"%c", []arg{R('A')}}, {"%c", []arg{R(0x1F600)}},
	{"%q", []arg{R('x')}}, {"%q", []arg{R(0x263A)}}, {"%+q", []arg{R(0x263A)}}, {"%q", []arg{R('\n')}},
	{"%U", []arg{R(0x1F600)}}, {"%#U", []arg{R(0x263A)}}, {"%#U", []arg{R(7)}}, {"%v", []arg{I64(math.MinInt64)}},
	{"%d", []arg{U(math.MaxUint64)}}, {"%x", []arg{I(-255)}}, {"%t", []arg{I(1)}}, {"%s", []arg{I(5)}},
	{"%6.2d|", []arg{I(3)}}, {"%-08d|", []arg{I(5)}}, {"%0-8d|", []arg{I(5)}}, {"%x", []arg{U8(200)}},
	{"%d", []arg{U8(200)}}, {"%v", []arg{R('a')}}, {"%T", []arg{I(1)}}, {"%T", []arg{R('a')}},
	{"%T", []arg{U8(1)}}, {"%+05d", []arg{I(3)}}, {"% 05d", []arg{I(-3)}}, {"%#X", []arg{I(-255)}},
	{"%v", []arg{F(3)}}, {"%v", []arg{F(0.1)}}, {"%v", []arg{F(1e21)}}, {"%v", []arg{F(1e20)}},
	{"%v", []arg{F(123456)}}, {"%v", []arg{F(1234567)}}, {"%v", []arg{F(0.0001)}}, {"%v", []arg{F(0.00001)}},
	{"%f", []arg{F(3.14159)}}, {"%.2f", []arg{F(2.675)}}, {"%.2f", []arg{F(0.125)}}, {"%.1f", []arg{F(0.25)}},
	{"%8.3f|", []arg{F(-3.14159)}}, {"%-8.2f|", []arg{F(1.5)}}, {"%08.2f", []arg{F(-1.5)}}, {"%+.1f", []arg{F(2)}},
	{"% .1f", []arg{F(2)}}, {"%e", []arg{F(1234.5678)}}, {"%.2e", []arg{F(0.000123)}}, {"%E", []arg{F(1e100)}},
	{"%g", []arg{F(0.000012345)}}, {"%.3g", []arg{F(1234.5678)}}, {"%.3g", []arg{F(1)}}, {"%g", []arg{F(100000)}},
	{"%g", []arg{F(1e6)}}, {"%G", []arg{F(1e-7)}}, {"%#g", []arg{F(1)}}, {"%#.3g", []arg{F(1)}},
	{"%#.0f", []arg{F(2)}}, {"%#e", []arg{F(1)}}, {"%.0f", []arg{F(2.5)}}, {"%.0f", []arg{F(3.5)}},
	{"%v", []arg{F(math.NaN())}}, {"%5.1f|", []arg{F(math.NaN())}}, {"%+v", []arg{F(math.NaN())}}, {"%05v", []arg{F(math.Inf(1))}},
	{"%v", []arg{F(math.Inf(-1))}}, {"%f", []arg{F(math.Copysign(0, -1))}}, {"%v", []arg{F32(0.1)}}, {"%v", []arg{F32(16777216)}},
	{"%.30f", []arg{F(0.1)}}, {"%d", []arg{F(3.5)}}, {"%6.2f%%", []arg{F(12.345)}}, {"%10.4v|", []arg{F(3.14159265)}},
	{"%.3v", []arg{F(1234.5678)}}, {"%v", []arg{F(5e-324)}}, {"%v", []arg{F(math.MaxFloat64)}}, {"%.2f", []arg{F(1e15)}},
	{"%T", []arg{F(1)}}, {"%T", []arg{F32(1)}}, {"%g", []arg{F32(0.3)}}, {"%.1e", []arg{F(9.96)}},
	{"%s", []arg{S("hello")}}, {"%q", []arg{S("hi\n\"x\"")}}, {"%10s|", []arg{S("abc")}}, {"%-10s|", []arg{S("abc")}},
	{"%.2s", []arg{S("héllo")}}, {"%5.1s|", []arg{S("abc")}}, {"%x", []arg{S("hi")}}, {"% x", []arg{S("hi")}},
	{"%#x", []arg{S("hi")}}, {"%# X", []arg{S("hi")}}, {"%X", []arg{S("héllo")}}, {"%q", []arg{S("héllo\t")}},
	{"%+q", []arg{S("héllo")}}, {"%#q", []arg{S("back`tick")}}, {"%#q", []arg{S("plain")}}, {"%v|", []arg{S("")}},
	{"%3s|", []arg{S("")}}, {"%d", []arg{S("x")}}, {"%05s", []arg{S("ab")}}, {"%08q", []arg{S("a")}},
	{"%c", []arg{S("x")}}, {"%s", []arg{By([]byte("bytes"))}}, {"%v", []arg{By([]byte{1, 2})}}, {"%x", []arg{By([]byte{0xde, 0xad})}},
	{"%q", []arg{By([]byte("q"))}}, {"%T", []arg{By([]byte("q"))}}, {"%6s|", []arg{S("日本語")}}, {"%-6q|", []arg{S("é")}},
	{"%.3x", []arg{S("abcdef")}}, {"%q", []arg{S("\x00\u00ad\u2028")}}, {"%+q", []arg{S("😀")}}, {"%x", []arg{S("")}},
	{"%t", []arg{B(true)}}, {"%v", []arg{B(false)}}, {"%5t|", []arg{B(true)}}, {"%d", []arg{B(true)}},
	{"%v", []arg{{[]int{1, 2, 3}, `A::Slice("[]int", &[A::I(1, "int"), A::I(2, "int"), A::I(3, "int")])`}}},
	{"%v", []arg{{[]string{"a", "b"}, `A::Slice("[]string", &[A::S("a"), A::S("b")])`}}},
	{"%q", []arg{{[]string{"a", "b"}, `A::Slice("[]string", &[A::S("a"), A::S("b")])`}}},
	{"%d", []arg{{[]int{1, 2}, `A::Slice("[]int", &[A::I(1, "int"), A::I(2, "int")])`}}},
	{"%x", []arg{{[]int{10, 255}, `A::Slice("[]int", &[A::I(10, "int"), A::I(255, "int")])`}}},
	{"%v", []arg{{[]int{}, `A::Slice("[]int", &[])`}}},
	{"%v", []arg{{[]int(nil), `A::NilOf("[]int")`}}},
	{"%v", []arg{{map[string]int{"b": 2, "a": 1, "c": 3}, `A::Map("map[string]int", &[(A::S("b"), A::I(2, "int")), (A::S("a"), A::I(1, "int")), (A::S("c"), A::I(3, "int"))])`}}},
	{"%v", []arg{{map[int]string{3: "c", 1: "a"}, `A::Map("map[int]string", &[(A::I(3, "int"), A::S("c")), (A::I(1, "int"), A::S("a"))])`}}},
	{"%v", []arg{{map[float64]int{math.NaN(): 1, -1: 2, 2.5: 3}, `A::Map("map[float64]int", &[(A::F(f64::NAN, "float64"), A::I(1, "int")), (A::F(-1e+00_f64, "float64"), A::I(2, "int")), (A::F(2.5e+00_f64, "float64"), A::I(3, "int"))])`}}},
	{"%v", []arg{{map[string]int(nil), `A::NilOf("map[string]int")`}}},
	{"%v", []arg{{item{"pen", 3}, itemRs}}},
	{"%+v", []arg{{item{"pen", 3}, itemRs}}},
	{"%v", []arg{{&item{"pen", 3}, "A::Ptr(&" + itemRs + ")"}}},
	{"%+v", []arg{{&item{"pen", 3}, "A::Ptr(&" + itemRs + ")"}}},
	{"%s", []arg{{item{"pen", 3}, itemRs}}},
	{"%d", []arg{{item{"pen", 3}, itemRs}}},
	{"%v", []arg{{(*item)(nil), `A::NilOf("*main.item")`}}},
	{"%v", []arg{{rec{0, nil, []string{"x"}}, `A::Struct("main.rec", &[("Op", A::Stringer("main.op", "add", &A::I(0, "int"))), ("Err", A::Nil), ("Tags", A::Slice("[]string", &[A::S("x")]))])`}}},
	{"%+v", []arg{{rec{1, errors.New("bad"), nil}, `A::Struct("main.rec", &[("Op", A::Stringer("main.op", "sub", &A::I(1, "int"))), ("Err", A::Err("bad")), ("Tags", A::NilOf("[]string"))])`}}},
	{"%v", []arg{{pair{1, 2}, `A::Struct("main.pair", &[("op", A::Named("main.op", &A::I(1, "int"))), ("n", A::I(2, "int"))])`}}},
	{"%v", []arg{{map[string][]int{"x": {1}, "a": nil}, `A::Map("map[string][]int", &[(A::S("x"), A::Slice("[]int", &[A::I(1, "int")])), (A::S("a"), A::NilOf("[]int"))])`}}},
	{"%v", []arg{Op(1)}}, {"%s", []arg{Op(1)}}, {"%d", []arg{Op(1)}}, {"%q", []arg{Op(1)}},
	{"%x", []arg{Op(1)}}, {"%5v|", []arg{Op(1)}}, {"%T", []arg{Op(1)}}, {"%t", []arg{Op(1)}},
	{"%v", []arg{{[]op{0, 1}, `A::Slice("[]main.op", &[A::Stringer("main.op", "add", &A::I(0, "int")), A::Stringer("main.op", "sub", &A::I(1, "int"))])`}}},
	{"%v", []arg{{celsius(21.5), `A::Named("main.celsius", &A::F(2.15e+01_f64, "float64"))`}}},
	{"%.1f", []arg{{celsius(21.5), `A::Named("main.celsius", &A::F(2.15e+01_f64, "float64"))`}}},
	{"%T", []arg{{celsius(21.5), `A::Named("main.celsius", &A::F(2.15e+01_f64, "float64"))`}}},
	{"%v", []arg{{label("tag"), `A::Named("main.label", &A::S("tag"))`}}},
	{"%v", []arg{E("boom")}}, {"%s", []arg{E("boom")}}, {"%q", []arg{E("boom")}}, {"%10v|", []arg{E("boom")}},
	{"%d", []arg{E("boom")}}, {"%v", []arg{Nil()}}, {"%d", []arg{Nil()}}, {"%T", []arg{Nil()}},
	{"%T", []arg{E("boom")}}, {"%w", []arg{E("boom")}}, {"%x", []arg{E("hi")}},
	{"%d %d", []arg{I(1)}}, {"%d", []arg{I(1), I(2)}}, {"%d", []arg{I(1), S("x"), Nil()}}, {"%!", nil},
	{"%", nil}, {"%[2]d %[1]d", []arg{I(1), I(2)}}, {"%[3]d", []arg{I(1)}}, {"%[1]d %d", []arg{I(5), I(6)}},
	{"%*d", []arg{I(5), I(42)}}, {"%-*d|", []arg{I(5), I(42)}}, {"%*d|", []arg{I(-5), I(42)}}, {"%.*f", []arg{I(2), F(3.14159)}},
	{"%*d", []arg{S("x"), I(1)}}, {"%.*d", []arg{S("x"), I(1)}}, {"%z", []arg{I(1)}}, {"%[0]d", []arg{I(1)}},
	{"%d%%", []arg{I(5)}}, {"%%%d", []arg{I(5)}}, {"%[2]*[1]d|", []arg{I(12), I(5)}}, {"%v %[1]T", []arg{F(3.5)}},
	{"%[2]d", []arg{I(1), I(2)}}, {"é%dß", []arg{I(1)}}, {"%é", []arg{I(1)}}, {"%[x]d", []arg{I(1)}},
	{"%.d|", []arg{I(0)}}, {"%5.d|", []arg{I(7)}}, {"no verbs", []arg{I(1)}}, {"%v %v", []arg{Nil(), I(1)}},
	{"%-5x|", []arg{S("é")}}, {"%3c|", []arg{R('z')}}, {"%-4q|", []arg{R('z')}}, {"%#v", []arg{I(42)}},
	{"%#v", []arg{S("q")}}, {"%#v", []arg{B(true)}}, {"%x", []arg{I64(-9223372036854775808)}}, {"%o", []arg{I(-8)}},
}

func fmtTables() {
	p("pub const FORMATS: &[(&str, &[A], &str)] = &[\n")
	for _, c := range fmtCases {
		vals := make([]any, len(c.args))
		rss := make([]string, len(c.args))
		for i, a := range c.args {
			vals[i] = a.v
			rss[i] = a.rs
		}
		got := fmt.Sprintf(c.format, vals...)
		p("    (%s, &[%s], %s),\n", rs(c.format), strings.Join(rss, ", "), rs(got))
	}
	p("];\n\n")

	prints := [][]arg{
		{I(1), I(2)}, {S("a"), S("b")}, {S("a"), I(1), S("b")}, {I(1), S("a"), I(2), I(3)},
		{Nil(), Nil()}, {Op(1), I(2)}, {F(3), B(true)}, {E("boom"), S("x")},
		{{label("a"), `A::Named("main.label", &A::S("a"))`}, {label("b"), `A::Named("main.label", &A::S("b"))`}},
		{}, {F(0.5), F(2)},
	}
	p("pub const PRINTS: &[(&[A], &str, &str)] = &[\n")
	for _, c := range prints {
		vals := make([]any, len(c))
		rss := make([]string, len(c))
		for i, a := range c {
			vals[i] = a.v
			rss[i] = a.rs
		}
		p("    (&[%s], %s, %s),\n", strings.Join(rss, ", "), rs(fmt.Sprint(vals...)), rs(fmt.Sprintln(vals...)))
	}
	p("];\n\n")
}

// -------------------------------------------------------------- strconv

func result[T any](v T, err error) string {
	if err != nil {
		return "err:" + err.Error()
	}
	return fmt.Sprintf("ok:%v", v)
}

type call struct {
	op   string
	a, b string
	n, m int
}

func calls() {
	var cs []call
	for _, s := range []string{"42", "-42", "+7", "", "-", "12a", " 1", "9223372036854775807", "9223372036854775808",
		"-9223372036854775808", "-9223372036854775809", "1_000", "0x1f", "007", "99999999999999999999"} {
		cs = append(cs, call{"atoi", s, "", 0, 0})
	}
	for _, c := range []call{
		{"parse_int", "0x1f", "", 0, 64}, {"parse_int", "0b101", "", 0, 64}, {"parse_int", "0o17", "", 0, 64},
		{"parse_int", "017", "", 0, 64}, {"parse_int", "1_000", "", 0, 64}, {"parse_int", "1__0", "", 0, 64},
		{"parse_int", "_10", "", 0, 64}, {"parse_int", "ff", "", 16, 64}, {"parse_int", "FF", "", 16, 8},
		{"parse_int", "-80", "", 16, 8}, {"parse_int", "-81", "", 16, 8}, {"parse_int", "z", "", 36, 64},
		{"parse_int", "1", "", 1, 64}, {"parse_int", "1", "", 37, 64}, {"parse_int", "1", "", 10, 65},
		{"parse_int", "-0x10", "", 0, 64}, {"parse_int", "0x", "", 0, 64}, {"parse_int", "128", "", 10, 8},
		{"parse_uint", "255", "", 10, 8}, {"parse_uint", "256", "", 10, 8}, {"parse_uint", "-1", "", 10, 64},
		{"parse_uint", "18446744073709551615", "", 10, 64}, {"parse_uint", "18446744073709551616", "", 10, 64},
	} {
		cs = append(cs, c)
	}
	for _, s := range []string{"3.14", "1e10", "-0", ".5", "5.", "1e", "inf", "-Infinity", "+inf", "nan", "NaN",
		"+nan", "1e400", "-1e400", "1e-400", "0x1p-2", "0x1.8p3", "0x1p", "1_000.5", "1__0", "abc", "",
		"4.9e-324", "1.7976931348623157e308", "0.1", "123456789012345678901234567890", "+.5e-3", "infx", "1.5E3"} {
		cs = append(cs, call{"parse_float", s, "", 0, 64})
	}
	for _, s := range []string{"0.1", "3.4e39", "16777217", "1e-46"} {
		cs = append(cs, call{"parse_float", s, "", 0, 32})
	}
	for _, s := range []string{"true", "T", "1", "FALSE", "f", "yes", "", "True", "tRUE"} {
		cs = append(cs, call{"parse_bool", s, "", 0, 0})
	}
	for _, s := range []string{"\"hi\"", "`raw\\n`", "'x'", "\"a\\tb\\u00e9\\U0001F600\\x41\\101\"", "\"bad", "'ab'",
		"\"\\q\"", "''", "\"'\"", "'\"'", "\"\\'\"", "x", `"\xea\xb0\x80\352\260\200"`, `'\xea\xb0\x80'`, `'\x41'`,
		`'\u00e9'`, `'\\'`, `'\''`, `'\"'`, `"\400"`, `"\ud800"`, `"\x4"`, `"\x4g"`, `"\12"`} {
		cs = append(cs, call{"unquote", s, "", 0, 0})
	}
	for _, s := range []string{"plain", "tab\there", "quote\"", "é and ☺", "\x07\x7f", "line\nbreak", "😀", "\u00a0", "\ufeff"} {
		cs = append(cs, call{"quote", s, "", 0, 0})
	}
	for _, v := range []int{0, 255, -255, 35, 1 << 40} {
		for _, base := range []int{2, 8, 10, 16, 36} {
			cs = append(cs, call{"format_int", strconv.Itoa(v), "", base, 0})
		}
	}

	p("/// (operation, input, second input, n, m, Go's result).\n")
	p("pub const CALLS: &[(&str, &str, &str, i64, i64, &str)] = &[\n")
	for _, c := range cs {
		var got string
		switch c.op {
		case "atoi":
			got = result(strconv.Atoi(c.a))
		case "parse_int":
			got = result(strconv.ParseInt(c.a, c.n, c.m))
		case "parse_uint":
			got = result(strconv.ParseUint(c.a, c.n, c.m))
		case "parse_float":
			v, err := strconv.ParseFloat(c.a, c.m)
			if err != nil {
				got = "err:" + err.Error()
			} else {
				got = "ok:" + strconv.FormatFloat(v, 'g', -1, 64)
			}
		case "parse_bool":
			got = result(strconv.ParseBool(c.a))
		case "unquote":
			got = result(strconv.Unquote(c.a))
		case "quote":
			got = strconv.Quote(c.a) + " " + strconv.QuoteToASCII(c.a) + " " + strconv.FormatBool(strconv.CanBackquote(c.a))
		case "format_int":
			v, _ := strconv.ParseInt(c.a, 10, 64)
			got = strconv.FormatInt(v, c.n)
		}
		p("    (%q, %s, %s, %d, %d, %s),\n", c.op, rs(c.a), rs(c.b), c.n, c.m, rs(got))
	}
	p("];\n\n")

	p("/// (value, format, precision, bit size, strconv.FormatFloat).\n")
	p("pub const FORMAT_FLOAT: &[(f64, u8, i64, u32, &str)] = &[\n")
	values := []float64{0, math.Copysign(0, -1), 1, -1, 0.1, 1.0 / 3, 2.5, 3.5, 1234.5678, 1e21, 1e20, 123456789,
		1e-5, 1e-4, 5e-324, math.MaxFloat64, math.Inf(1), math.NaN(), 0.000123456, 9.995, 100, 1e23, 2.675}
	for _, v := range values {
		for _, f := range []byte{'e', 'E', 'f', 'g', 'G'} {
			for _, prec := range []int{-1, 0, 1, 3, 17} {
				p("    (%s, b'%c', %d, 64, %s),\n", rf(v), f, prec, rs(strconv.FormatFloat(v, f, prec, 64)))
			}
		}
		p("    (%s, b'b', -1, 64, %s),\n", rf(v), rs(strconv.FormatFloat(v, 'b', -1, 64)))
		p("    (%s, b'g', -1, 32, %s),\n", rf(v), rs(strconv.FormatFloat(v, 'g', -1, 32)))
	}
	// Two shortest forms are equally near (issue #196), 2^-24 with only one
	// that reads back; the last two are not halfway.
	for _, v := range []float64{992800745259014.25, -992800745259014.25, 992800745259014.75, 100000000000000.125,
		100000000000000.375, 0x1p-25, 0x1p-24, 0x1p-23, 0x1p-44} {
		p("    (%s, b'g', -1, 64, %s),\n", rf(v), rs(strconv.FormatFloat(v, 'g', -1, 64)))
	}
	for _, v := range []float32{1048576.25, 1048576.75, -1048576.25, 131072.125, 131072.375, 0x1p-12, 65536.125, 0x1p-11} {
		p("    (%s, b'g', -1, 32, %s),\n", rf32(v), rs(strconv.FormatFloat(float64(v), 'g', -1, 32)))
	}
	p("];\n\n")

	p("/// (rune, strconv.QuoteRune, strconv.QuoteRuneToASCII).\n")
	p("pub const QUOTE_RUNE: &[(i32, &str, &str)] = &[\n")
	for _, r := range []rune{'a', '\'', '"', '\\', '\n', 0, 0x7f, 0xe9, 0x263a, 0x1f600, 0xd800, 0x110000, -1, 0xad} {
		p("    (%d, %s, %s),\n", r, rs(strconv.QuoteRune(r)), rs(strconv.QuoteRuneToASCII(r)))
	}
	p("];\n\n")
}

// -------------------------------------------------------------- strings

func strs(v any) string { return fmt.Sprintf("%q", v) }

func stringCalls() {
	type sc struct {
		op      string
		a, b, c string
		n       int
	}
	var cs []sc
	for _, c := range []sc{
		{"split_n", "a,b,c", ",", "", -1}, {"split_n", "a,b,c", ",", "", 2}, {"split_n", "", ",", "", -1},
		{"split_n", "abc", "", "", -1}, {"split_n", "abc", "", "", 2}, {"split_n", "a,,b", ",", "", -1},
		{"split_n", ",a,", ",", "", -1}, {"split_n", "a b", ",", "", 0}, {"split_n", "héllo", "", "", -1},
		{"split_n", "aaa", "aa", "", -1}, {"split_n", "", "", "", -1}, {"split_after", "a,b,c", ",", "", 0},
		{"fields", "  a b\tc\n", "", "", 0}, {"fields", "", "", "", 0}, {"fields", "   ", "", "", 0},
		{"fields", "a\u00a0b\u3000c", "", "", 0}, {"fields", "x\u200by", "", "", 0},
		{"replace", "aaaa", "a", "b", 2}, {"replace", "aaaa", "a", "b", -1}, {"replace", "abc", "", "-", -1},
		{"replace", "abc", "", "-", 2}, {"replace", "héllo", "l", "L", -1}, {"replace", "abc", "x", "y", -1},
		{"replace", "abc", "b", "", -1}, {"replace", "", "", "x", -1},
		{"case", "Hello Wörld ß ǅ ı İ ﬀ", "", "", 0}, {"case", "ǈ Σσς ᾳ", "", "", 0}, {"case", "ÀÉÎõü ĳ Ǳ", "", "", 0},
		{"trim_space", "\t a b \n\u3000", "", "", 0}, {"trim_space", "\u0085x\u00a0", "", "", 0},
		{"equal_fold", "Go", "GO", "", 0}, {"equal_fold", "σ", "Σ", "", 0}, {"equal_fold", "ς", "Σ", "", 0},
		{"equal_fold", "K", "\u212a", "", 0}, {"equal_fold", "ß", "SS", "", 0}, {"equal_fold", "a", "ab", "", 0},
		{"index", "chicken", "ken", "", 0}, {"index", "chicken", "dmr", "", 0}, {"index", "héllo", "l", "", 0},
		{"index", "aaa", "", "", 0}, {"index", "banana", "ana", "", 0}, {"index", "five", "", "", 0},
		{"trim", "xxhixx", "x", "", 0}, {"trim", "  hi  ", " ", "", 0}, {"trim", "¡¡hi!!", "!¡", "", 0},
		{"trim", "prefix-body-suffix", "prefix-", "-suffix", 0},
		{"cut", "k=v=w", "=", "", 0}, {"cut", "kv", "=", "", 0}, {"repeat", "ab", "", "", 3},
		{"join", "a|b|c", ", ", "", 0}, {"index_any", "golang", "ny", "", 0}, {"index_rune", "chicken", "k", "", 0},
		{"has", "golang", "go", "ng", 0}, {"compare", "a", "b", "", 0}, {"compare", "b", "a", "", 0},
		{"title_map", "hello world", "", "", 0},
	} {
		cs = append(cs, c)
	}
	p("/// (operation, a, b, c, n, Go's result as %%q or %%v).\n")
	p("pub const STRINGS: &[(&str, &str, &str, &str, i64, &str)] = &[\n")
	for _, c := range cs {
		var got string
		switch c.op {
		case "split_n":
			got = strs(strings.SplitN(c.a, c.b, c.n))
		case "split_after":
			got = strs(strings.SplitAfter(c.a, c.b))
		case "fields":
			got = strs(strings.Fields(c.a))
		case "replace":
			got = strs(strings.Replace(c.a, c.b, c.c, c.n))
		case "case":
			got = strs([]string{strings.ToUpper(c.a), strings.ToLower(c.a)})
		case "trim_space":
			got = strs(strings.TrimSpace(c.a))
		case "equal_fold":
			got = fmt.Sprint(strings.EqualFold(c.a, c.b))
		case "index":
			got = fmt.Sprint(strings.Index(c.a, c.b), strings.LastIndex(c.a, c.b), strings.Count(c.a, c.b), strings.Contains(c.a, c.b))
		case "trim":
			got = strs([]string{strings.Trim(c.a, c.b), strings.TrimLeft(c.a, c.b), strings.TrimRight(c.a, c.b),
				strings.TrimPrefix(c.a, c.b), strings.TrimSuffix(c.a, c.c)})
		case "cut":
			before, after, found := strings.Cut(c.a, c.b)
			got = fmt.Sprintf("%q %q %v", before, after, found)
		case "repeat":
			got = strs(strings.Repeat(c.a, c.n))
		case "join":
			got = strs(strings.Join(strings.Split(c.a, "|"), c.b))
		case "index_any":
			got = fmt.Sprint(strings.IndexAny(c.a, c.b), strings.ContainsAny(c.a, c.b))
		case "index_rune":
			r, _ := utf8.DecodeRuneInString(c.b)
			got = fmt.Sprint(strings.IndexRune(c.a, r), strings.ContainsRune(c.a, r), strings.IndexByte(c.a, c.b[0]))
		case "has":
			got = fmt.Sprint(strings.HasPrefix(c.a, c.b), strings.HasSuffix(c.a, c.c))
		case "compare":
			got = fmt.Sprint(strings.Compare(c.a, c.b))
		case "title_map":
			got = strs(strings.Map(func(r rune) rune {
				if r == 'o' {
					return -1
				}
				return unicode.ToUpper(r)
			}, c.a))
		}
		p("    (%q, %s, %s, %s, %d, %s),\n", c.op, rs(c.a), rs(c.b), rs(c.c), c.n, rs(got))
	}
	p("];\n\n")
}

// ------------------------------------------------------ unicode, utf8

func unicodeTables() {
	var runes []rune
	for r := rune(0); r < 0x300; r++ {
		runes = append(runes, r)
	}
	for r := rune(0x300); r <= unicode.MaxRune; r += 1999 {
		runes = append(runes, r)
	}
	runes = append(runes, 0x1e9e, 0x2c65, 0x130, 0x131, 0x17f, 0xff21, 0x10400, 0x1f600, 0x212a, 0x3000,
		0x2028, 0x1680, 0x200b, 0xfeff, 0x0660, 0x00b2, 0x2167, 0x1c5, 0x1f88, -1, 0x110000)
	p("pub const UNICODE_VERSION_GO: &str = %q;\n\n", unicode.Version)
	p("/// (rune, class bits: print 1 letter 2 digit 4 number 8 punct 16 upper 32\n")
	p("/// lower 64 space 128, ToUpper, ToLower).\n")
	p("pub const RUNES: &[(i32, u32, i32, i32)] = &[\n")
	for _, r := range runes {
		var bits uint32
		for i, f := range []func(rune) bool{unicode.IsPrint, unicode.IsLetter, unicode.IsDigit, unicode.IsNumber,
			unicode.IsPunct, unicode.IsUpper, unicode.IsLower, unicode.IsSpace} {
			if f(r) {
				bits |= 1 << i
			}
		}
		p("    (%d, %d, %d, %d),\n", r, bits, unicode.ToUpper(r), unicode.ToLower(r))
	}
	p("];\n\n")

	p("/// (bytes, DecodeRune, DecodeLastRune, FullRune, Valid, RuneCount).\n")
	p("pub const UTF8: &[(&[u8], (i32, usize), (i32, usize), bool, bool, usize)] = &[\n")
	for _, s := range []string{"", "a", "é", "\xe2\x82\xac", "\xf0\x9f\x98\x80", "\xc3", "\xe2\x82", "\xed\xa0\x80",
		"\xc0\x80", "\xf4\x90\x80\x80", "\xff", "a\xc3", "\xe0\x80", "\xf0\x8f", "\xf4\x8f", "\xe2\x28", "x\xe2\x82\xac"} {
		b := []byte(s)
		r, n := utf8.DecodeRune(b)
		lr, ln := utf8.DecodeLastRune(b)
		p("    (%s, (%d, %d), (%d, %d), %t, %t, %d),\n", rb(b), r, n, lr, ln, utf8.FullRune(b), utf8.Valid(b), utf8.RuneCount(b))
	}
	p("];\n\n")
	p("/// (rune, utf8.RuneLen, utf8.ValidRune).\n")
	p("pub const RUNE_LEN: &[(i32, i64, bool)] = &[\n")
	for _, r := range []rune{-1, 0, 0x7f, 0x80, 0x7ff, 0x800, 0xd800, 0xdfff, 0xffff, 0x10000, 0x10ffff, 0x110000} {
		p("    (%d, %d, %t),\n", r, utf8.RuneLen(r), utf8.ValidRune(r))
	}
	p("];\n\n")
}

// ---------------------------------------------------------------- bufio

// chunks gives at most three bytes per Read, so tokens cross reads.
type chunks struct{ b []byte }

func (c *chunks) Read(p []byte) (int, error) {
	if len(c.b) == 0 {
		return 0, io.EOF
	}
	n := copy(p[:min(len(p), 3)], c.b)
	c.b = c.b[n:]
	return n, nil
}

func short(s string) string {
	if len(s) > 40 {
		return fmt.Sprintf("<%d bytes>", len(s))
	}
	return s
}

type recorder struct{ sizes []int }

func (r *recorder) Write(p []byte) (int, error) {
	r.sizes = append(r.sizes, len(p))
	return len(p), nil
}

func bufioTables() {
	// The input is pre + count times ch + post.
	type scase struct {
		pre      string
		ch       byte
		count    int
		post     string
		split    byte
		cap, max int
	}
	cases := []scase{
		{"a\nb\r\nc", 'x', 0, "", 'l', 0, 0}, {"a\n\nb\n", 'x', 0, "", 'l', 0, 0}, {"", 'x', 0, "", 'l', 0, 0},
		{"\n", 'x', 0, "", 'l', 0, 0}, {"x\r", 'x', 0, "", 'l', 0, 0}, {"x\r\r\n", 'x', 0, "", 'l', 0, 0},
		{"  hello  world	\n foo ", 'x', 0, "", 'w', 0, 0}, {"é\u2003x\u00a0y\u200bz", 'x', 0, "", 'w', 0, 0},
		{"aé😀", 'x', 0, "", 'r', 0, 0}, {"a\xffb\xe2\x82", 'x', 0, "", 'r', 0, 0},
		{"", 'x', 70000, "\nok\n", 'l', 0, 0}, {"abc\n", 'y', 40, "\nz\n", 'l', 16, 32},
		{"hello world\n", 'x', 0, "", 'l', 4, 100}, {"", 'q', 5000, "", 'l', 0, 0},
		{"", 'w', 65535, "\n", 'l', 0, 0}, {"", 'w', 65536, "\n", 'l', 0, 0}, {"", 'v', 65536, "", 'l', 0, 0},
		{"a\n", 'u', 65534, "\r\nb", 'l', 0, 0},
	}
	p("/// (input before, repeated byte, count, input after, split l/w/r, Buffer\n")
	p("/// capacity and max (0: none), tokens (over 40 bytes: their length), Err).\n")
	p("pub const SCAN: &[(&[u8], u8, usize, &[u8], u8, usize, usize, &[&str], &str)] = &[\n")
	for _, c := range cases {
		in := c.pre + strings.Repeat(string(c.ch), c.count) + c.post
		s := bufio.NewScanner(&chunks{[]byte(in)})
		switch c.split {
		case 'w':
			s.Split(bufio.ScanWords)
		case 'r':
			s.Split(bufio.ScanRunes)
		}
		if c.max > 0 {
			s.Buffer(make([]byte, 0, c.cap), c.max)
		}
		var toks []string
		for s.Scan() {
			toks = append(toks, rs(short(s.Text())))
		}
		e := ""
		if s.Err() != nil {
			e = s.Err().Error()
		}
		p("    (%s, b'%c', %d, %s, b'%c', %d, %d, &[%s], %s),\n", rb([]byte(c.pre)), c.ch, c.count, rb([]byte(c.post)),
			c.split, c.cap, c.max, strings.Join(toks, ", "), rs(e))
	}
	p("];\n\n")

	p("/// (write sizes, Flush at the end, sizes of the writes that reached the\n/// underlying writer).\n")
	p("pub const WRITER: &[(&[usize], bool, &[usize])] = &[\n")
	for _, c := range []struct {
		writes []int
		flush  bool
	}{{[]int{10, 5000}, true}, {[]int{5000}, false}, {[]int{4096, 1}, false}, {[]int{4096}, false},
		{[]int{100, 200}, false}, {[]int{100, 200}, true}, {[]int{4000, 4000, 4000}, true}, {[]int{0}, true}} {
		r := &recorder{}
		w := bufio.NewWriter(r)
		for _, n := range c.writes {
			w.Write(make([]byte, n))
		}
		if c.flush {
			w.Flush()
		}
		p("    (&%s, %t, &%s),\n", strings.ReplaceAll(fmt.Sprint(c.writes), " ", ", "), c.flush,
			strings.ReplaceAll(fmt.Sprint(r.sizes), " ", ", "))
	}
	p("];\n\n")

	p("/// (input, times 'z' before it, delimiter, ReadString results with their\n/// errors).\n")
	p("pub const READ_STRING: &[(&str, usize, u8, &[(&str, &str)])] = &[\n")
	for _, c := range []struct {
		in    string
		zs    int
		delim byte
	}{{"a,b,,c", 0, ','}, {"", 0, '\n'}, {"x\n", 0, '\n'}, {"\nend", 5000, '\n'}, {"é😀|x", 0, '|'}} {
		r := bufio.NewReader(&chunks{[]byte(strings.Repeat("z", c.zs) + c.in)})
		var parts []string
		for {
			s, err := r.ReadString(c.delim)
			e := ""
			if err != nil {
				e = err.Error()
			}
			parts = append(parts, fmt.Sprintf("(%s, %s)", rs(short(s)), rs(e)))
			if err != nil {
				break
			}
		}
		p("    (%s, %d, %d, &[%s]),\n", rs(c.in), c.zs, c.delim, strings.Join(parts, ", "))
	}
	p("];\n\n")
}

// ----------------------------------------------------------------- flag

func flagTables() {
	cases := [][]string{
		{}, {"-n", "5", "a", "b"}, {"-n=7", "-q", "-format", "csv", "x"}, {"-x"}, {"-n"}, {"-n", "abc"},
		{"-n", "99999999999999999999"}, {"-ratio", "x"}, {"-q=maybe"}, {"-h"}, {"-help"}, {"--n", "3"},
		{"--", "-q"}, {"-", "x"}, {"---q"}, {"-=x"}, {"a", "-q"}, {"-q", "false"}, {"-label", "x y"},
		{"-ratio=1e3", "-v=false"}, {"-n", "0x10"}, {"-format="},
	}
	p("/// (arguments, what Parse wrote, its error, Args, values as\n/// \"format|n|q|ratio|label|v\").\n")
	p("pub const FLAGS: &[(&[&str], &str, &str, &[&str], &str)] = &[\n")
	for _, args := range cases {
		var buf strings.Builder
		f := flag.NewFlagSet("prog", flag.ContinueOnError)
		f.SetOutput(&buf)
		format := f.String("format", "text", "output `format`: text or csv")
		n := f.Int("n", 10, "number of rows")
		q := f.Bool("q", false, "quiet output")
		ratio := f.Float64("ratio", 0.5, "threshold ratio\nsecond line")
		lbl := f.String("label", "", "label")
		v := f.Bool("v", true, "verbose")
		err := f.Parse(args)
		e := ""
		if err != nil {
			e = err.Error()
		}
		rargs := make([]string, len(args))
		for i, a := range args {
			rargs[i] = rs(a)
		}
		rest := make([]string, len(f.Args()))
		for i, a := range f.Args() {
			rest[i] = rs(a)
		}
		vals := fmt.Sprintf("%s|%d|%t|%g|%s|%t", *format, *n, *q, *ratio, *lbl, *v)
		p("    (&[%s], %s, %s, &[%s], %s),\n", strings.Join(rargs, ", "), rs(buf.String()), rs(e),
			strings.Join(rest, ", "), rs(vals))
	}
	p("];\n\n")
}

// ------------------------------------------- errors, os, math, sorting

func pairs(name string, kv [][2]string) {
	p("pub const %s: &[(&str, &str)] = &[\n", name)
	for _, x := range kv {
		p("    (%s, %s),\n", rs(x[0]), rs(x[1]))
	}
	p("];\n\n")
}

// convTables: Go's conversions of a float to each integer type, at the
// edges of every width, past them, NaN and the infinities (issue #77).
func convTables() {
	vals := []float64{math.NaN(), math.Inf(1), math.Inf(-1), math.Copysign(0, -1), 0.5, -0.5, 2.5, -2.5, -1,
		127.9, 128, -128.5, -129, 255.9, 256, 300, 32767.5, 32768, -32769, 65535, 65536,
		2147483647.9, 2147483648, -2147483648.5, -2147483649, 3e9, -3e9, 4294967295.5, 4294967296, 1e10, -1e10,
		9.2e18, 9223372036854774784, 9223372036854775807, -9223372036854775808, -9223372036854777856, -9.3e18,
		1.7e19, 18446744073709549568, 18446744073709551615, 1.9e19, 1e20, -1e20, math.MaxFloat64,
		math.SmallestNonzeroFloat64}
	p("/// (x, whether x is a float32, then Go's int64(x), int32, int16, int8, uint64,\n")
	p("/// uint32, uint16 and uint8 of it) on %s/%s.\n", runtime.GOOS, runtime.GOARCH)
	p("pub const FLOAT_TO_INT: &[(f64, bool, i64, i32, i16, i8, u64, u32, u16, u8)] = &[\n")
	for _, f := range vals {
		p("    (%s, false, %d, %d, %d, %d, %d, %d, %d, %d),\n", rf(f),
			int64(f), int32(f), int16(f), int8(f), uint64(f), uint32(f), uint16(f), uint8(f))
		g := float32(f)
		p("    (%s, true, %d, %d, %d, %d, %d, %d, %d, %d),\n", rf(float64(g)),
			int64(g), int32(g), int16(g), int8(g), uint64(g), uint32(g), uint16(g), uint8(g))
	}
	p("];\n\n")
}

func errorTables() {
	var kv [][2]string
	add := func(k string, v any) { kv = append(kv, [2]string{k, fmt.Sprint(v)}) }
	base := errors.New("boom")
	wrap := fmt.Errorf("load %s: %w", "a.txt", base)
	add("wrap", wrap)
	add("wrap.is.base", errors.Is(wrap, base))
	add("wrap.unwrap.is.base", errors.Unwrap(wrap) == base)
	add("wrap.type", fmt.Sprintf("%T", wrap))
	two := fmt.Errorf("%w + %w", base, io.EOF)
	add("two", two)
	add("two.is.eof", errors.Is(two, io.EOF))
	add("two.unwrap.nil", errors.Unwrap(two) == nil)
	add("two.type", fmt.Sprintf("%T", two))
	plain := fmt.Errorf("plain %v", base)
	add("plain.is.base", errors.Is(plain, base))
	add("plain.type", fmt.Sprintf("%T", plain))
	nilw := fmt.Errorf("x %w", nil)
	add("nilw", nilw)
	add("nilw.unwrap.nil", errors.Unwrap(nilw) == nil)
	badw := "%w"
	add("sprintf.w", fmt.Sprintf(badw, base))
	joined := errors.Join(base, nil, io.EOF)
	add("join", joined)
	add("join.is.eof", errors.Is(joined, io.EOF))
	add("join.nil", errors.Join(nil, nil) == nil)
	_, aerr := strconv.Atoi("12a")
	add("atoi", aerr)
	add("atoi.is.syntax", errors.Is(aerr, strconv.ErrSyntax))
	add("atoi.type", fmt.Sprintf("%T", aerr))
	_, rerr := os.ReadFile("/nonexistent-rustport/x")
	add("readfile", rerr)
	add("readfile.is.notexist", errors.Is(rerr, fs.ErrNotExist))
	add("readfile.isnotexist", os.IsNotExist(rerr))
	add("readfile.type", fmt.Sprintf("%T", rerr))
	deep := fmt.Errorf("outer: %w", fmt.Errorf("mid: %w", base))
	add("deep", deep)
	add("deep.is.base", errors.Is(deep, base))
	add("new.equal", errors.New("boom") == base)
	add("is.self", errors.Is(base, base))
	add("eof", io.EOF)
	pairs("ERRORS", kv)
}

func osTables() {
	dir, err := os.MkdirTemp("", "go-expected-")
	if err != nil {
		panic(err)
	}
	defer os.RemoveAll(dir)
	var kv [][2]string
	add := func(k string, v any) {
		s := fmt.Sprint(v)
		kv = append(kv, [2]string{k, strings.ReplaceAll(s, dir, "{dir}")})
	}
	j := func(name string) string { return filepath.Join(dir, name) }
	_, e := os.ReadFile(j("missing"))
	add("readfile.missing", e)
	_, e = os.ReadFile(dir)
	add("readfile.dir", e)
	add("writefile", os.WriteFile(j("file"), []byte("data\n"), 0o644))
	add("mkdirall.under.file", os.MkdirAll(j("file/sub"), 0o755))
	add("mkdirall.file", os.MkdirAll(j("file"), 0o755))
	e = os.Mkdir(j("file"), 0o755)
	add("mkdir.exists", e)
	add("mkdir.exists.isexist", os.IsExist(e))
	add("writefile.nodir", os.WriteFile(j("nodir/x"), nil, 0o644))
	_, e = os.Open(j("missing"))
	add("open.missing", e)
	f, _ := os.Open(j("file"))
	add("close", f.Close())
	add("close.again", f.Close())
	_, e = f.Read(make([]byte, 4))
	add("read.closed", e)
	add("mkdirall.deep", os.MkdirAll(j("a/b/c/"), 0o755))
	st, _ := os.Stat(j("a/b/c"))
	add("mkdirall.deep.isdir", st.IsDir())
	_, e = os.OpenFile(j("file"), os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	add("openfile.excl", e)
	add("openfile.excl.isexist", os.IsExist(e))
	g, _ := os.OpenFile(j("file"), os.O_WRONLY|os.O_APPEND, 0)
	g.WriteString("more\n")
	g.Close()
	data, _ := os.ReadFile(j("file"))
	add("append.data", string(data))
	c, _ := os.Create(j("file"))
	c.Close()
	data, _ = os.ReadFile(j("file"))
	add("create.truncates", len(data))
	_, e = os.ReadFile(j("file/x"))
	add("readfile.notdir", e)
	// The mode the system got: Unix 0o7000 bits in the argument are not
	// passed, Go's ModeSetuid/ModeSetgid/ModeSticky are. Owner and special
	// bits only, so the umask does not matter.
	mode := func(name string) string {
		st, err := os.Stat(j(name))
		if err != nil {
			return err.Error()
		}
		return fmt.Sprintf("%o", st.Sys().(*syscall.Stat_t).Mode&0o7700)
	}
	os.WriteFile(j("w4755"), nil, 0o4755)
	add("mode.writefile.4755", mode("w4755"))
	os.WriteFile(j("w2755"), nil, 0o2755)
	add("mode.writefile.2755", mode("w2755"))
	os.WriteFile(j("wsetuid"), nil, os.ModeSetuid|0o700)
	add("mode.writefile.setuid", mode("wsetuid"))
	h, _ := os.OpenFile(j("o4700"), os.O_WRONLY|os.O_CREATE, 0o4700)
	h.Close()
	add("mode.openfile.4700", mode("o4700"))
	os.Mkdir(j("d1777"), 0o1777)
	add("mode.mkdir.1777", mode("d1777"))
	os.Mkdir(j("dsticky"), os.ModeSticky|0o700)
	add("mode.mkdir.sticky", mode("dsticky"))
	pairs("OS", kv)
}

func mathTables() {
	type mc struct {
		name string
		x, y float64
	}
	var cs []mc
	for _, xy := range [][2]float64{{2, 10}, {10, -2}, {1.1, 2}, {1.1, 2.5}, {2, 0.5}, {-8, 1.0 / 3}, {0, -1},
		{math.Copysign(0, -1), -3}, {1.5, 3}, {10, 15}, {10, -5}, {2.5, -1.5}, {7, 0.1}, {-2, 3}, {1.0001, 10000},
		{-1, math.Inf(1)}, {0.5, math.Inf(-1)}, {math.Inf(-1), 3}, {3, 0.7}, {1.07, 12}} {
		cs = append(cs, mc{"pow", xy[0], xy[1]})
	}
	for _, x := range []float64{1000, 0.001, 2, 1e15, 7, 100} {
		cs = append(cs, mc{"log10", x, 0})
	}
	for _, x := range []float64{8, 10, 0.1, 1024, 3, 0.75} {
		cs = append(cs, mc{"log2", x, 0})
	}
	for _, x := range []float64{1, 0.5, -2.3, 10, 1e-10, 0.6931471805599453, 2.5, -1} {
		cs = append(cs, mc{"exp", x, 0})
	}
	for _, x := range []float64{10, 2, 0.5, 1e-5, 12345.678, 3, 1.5, 0.1} {
		cs = append(cs, mc{"log", x, 0})
	}
	for _, x := range []float64{2, 0.01, 2.5, -2.5, 0.49999999999999994, -0.4, -1.5, 1.7, -1.7} {
		cs = append(cs, mc{"sqrt", x, 0}, mc{"round", x, 0}, mc{"floor", x, 0}, mc{"ceil", x, 0}, mc{"trunc", x, 0})
	}
	for _, xy := range [][2]float64{{7, 3}, {-7, 3}, {7.5, 2}, {1, 0}, {-0.5, 1}} {
		cs = append(cs, mc{"mod", xy[0], xy[1]})
	}
	for _, xy := range [][2]float64{{math.NaN(), 1}, {math.Copysign(0, -1), 0}, {0, math.Copysign(0, -1)},
		{math.Inf(1), math.NaN()}, {1, 2}, {math.NaN(), math.Inf(-1)}, {3, 2}} {
		cs = append(cs, mc{"max", xy[0], xy[1]}, mc{"min", xy[0], xy[1]})
	}
	p("/// (function, x, y, Go's result).\n")
	p("pub const MATH: &[(&str, f64, f64, f64)] = &[\n")
	for _, c := range cs {
		var r float64
		switch c.name {
		case "pow":
			r = math.Pow(c.x, c.y)
		case "log10":
			r = math.Log10(c.x)
		case "log2":
			r = math.Log2(c.x)
		case "exp":
			r = math.Exp(c.x)
		case "log":
			r = math.Log(c.x)
		case "sqrt":
			r = math.Sqrt(c.x)
		case "round":
			r = math.Round(c.x)
		case "floor":
			r = math.Floor(c.x)
		case "ceil":
			r = math.Ceil(c.x)
		case "trunc":
			r = math.Trunc(c.x)
		case "mod":
			r = math.Mod(c.x, c.y)
		case "max":
			r = math.Max(c.x, c.y)
		case "min":
			r = math.Min(c.x, c.y)
		}
		p("    (%q, %s, %s, %s),\n", c.name, rf(c.x), rf(c.y), rf(r))
	}
	p("];\n\n")
}

type byAge []item

func (a byAge) Len() int           { return len(a) }
func (a byAge) Less(i, j int) bool { return a[i].Qty < a[j].Qty }
func (a byAge) Swap(i, j int)      { a[i], a[j] = a[j], a[i] }

func sortTables() {
	var kv [][2]string
	add := func(k string, v any) { kv = append(kv, [2]string{k, fmt.Sprint(v)}) }
	fl := []float64{3, math.NaN(), -1, 2.5, math.NaN(), 0.5}
	sort.Float64s(fl)
	add("float64s", fl)
	ss := []string{"b", "B", "a", "é", "ab", ""}
	slices.Sort(ss)
	add("slices.sort", fmt.Sprintf("%q", ss))
	fs2 := []float64{2, math.NaN(), -3}
	slices.Sort(fs2)
	add("slices.sort.float", fs2)
	add("slices.max.nan", slices.Max([]float64{1, math.NaN(), 3}))
	add("slices.min.zero", slices.Min([]float64{0, math.Copysign(0, -1)}))
	add("slices.max.zero", slices.Max([]float64{math.Copysign(0, -1), 0}))
	add("slices.max.int", slices.Max([]int{3, 9, 2}))
	add("slices.min.str", slices.Min([]string{"b", "a", "c"}))
	i, ok := slices.BinarySearch([]int{1, 3, 5, 7}, 5)
	add("bsearch.found", fmt.Sprint(i, ok))
	i, ok = slices.BinarySearch([]int{1, 3, 5, 7}, 4)
	add("bsearch.missing", fmt.Sprint(i, ok))
	i, ok = slices.BinarySearch([]string{"a", "c"}, "b")
	add("bsearch.str", fmt.Sprint(i, ok))
	i, ok = slices.BinarySearch([]float64{math.NaN(), 1}, math.NaN())
	add("bsearch.nan", fmt.Sprint(i, ok))
	add("search.ints", sort.SearchInts([]int{1, 3, 5}, 4))
	add("search.strings", sort.SearchStrings([]string{"a", "c", "e"}, "e"))
	add("search", sort.Search(100, func(i int) bool { return i*i >= 50 }))
	people := []item{{"bob", 30}, {"al", 25}, {"cy", 35}, {"di", 25}}
	sort.Slice(people, func(i, j int) bool {
		if people[i].Qty != people[j].Qty {
			return people[i].Qty < people[j].Qty
		}
		return people[i].Name < people[j].Name
	})
	add("sort.slice", people)
	st := []item{{"x", 2}, {"y", 1}, {"z", 2}, {"w", 1}}
	sort.SliceStable(st, func(i, j int) bool { return st[i].Qty < st[j].Qty })
	add("sort.slicestable", st)
	iface := byAge{{"p", 5}, {"q", 1}, {"r", 3}, {"s", 4}, {"t", 2}}
	sort.Sort(iface)
	add("sort.sort", []item(iface))
	add("sort.issorted", sort.IsSorted(iface))
	strs2 := []string{"pear", "Apple", "apple", "banana"}
	sort.Strings(strs2)
	add("sort.strings", strs2)
	ints := []int{5, -1, 3, 3, 0}
	sort.Ints(ints)
	add("sort.ints", ints)
	add("ints.sorted", sort.IntsAreSorted(ints))
	add("cmp.nan", cmp.Compare(math.NaN(), 1))
	add("cmp.zero", cmp.Compare(math.Copysign(0, -1), 0))
	add("cmp.less.str", cmp.Less("a", "b"))
	add("cmp.nan.nan", cmp.Compare(math.NaN(), math.NaN()))
	sf := []item{{"b", 1}, {"a", 2}, {"c", 1}}
	slices.SortFunc(sf, func(a, b item) int { return cmp.Or(cmp.Compare(a.Qty, b.Qty), strings.Compare(a.Name, b.Name)) })
	add("slices.sortfunc", sf)
	add("slices.index", slices.Index([]string{"a", "b"}, "b"))
	add("slices.contains", slices.Contains([]int{1, 2}, 3))
	rv := []int{1, 2, 3}
	slices.Reverse(rv)
	add("slices.reverse", rv)
	add("slices.equal.nan", slices.Equal([]float64{math.NaN()}, []float64{math.NaN()}))
	add("slices.sorted.keys", slices.Sorted(maps.Keys(map[string]int{"z": 1, "a": 2, "m": 3})))
	pairs("SORTS", kv)
}

func main() {
	p("// Generated by go_expected.go with %s. Do not edit; run it again.\n\n", runtime.Version())
	fmtTables()
	calls()
	stringCalls()
	unicodeTables()
	bufioTables()
	flagTables()
	errorTables()
	osTables()
	mathTables()
	sortTables()
	convTables()
	out.Flush()
}
