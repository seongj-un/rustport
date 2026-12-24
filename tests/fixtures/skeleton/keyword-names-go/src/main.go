// Methods named like Rust keywords, on types the rules leave to the model,
// and package variables of such names (issue #241).
package main

import (
	"flag"
	"fmt"
)

// A function in a field: the model writes the type and its methods.
type store struct {
	name  string
	saved func(string)
}

func (s *store) Type() string { return s.name }

func (s *store) Do() { s.saved(s.name) }

func (s *store) Move(to string) { s.name = to }

func (s *store) Open() bool { return s.name != "" }

// The package has a function of the joined name.
type client struct{ send func(string) }

func (c *client) Type() string { c.send("type"); return "client" }

func clientType(c *client) string { return "a " + c.Type() }

// Two types and methods that join to one name.
type job struct{ step func() }

func (j *job) RunAll() { j.step() }

type jobRun struct{ step func() }

func (j *jobRun) All() { j.step() }

// Joined, these are names the checks of model code refuse.
type rt struct{ open func() bool }

func (r *rt) Open() bool { return r.open() }

type include struct{ read func() string }

func (i *include) Str() string { return i.read() }

// The model writes generic types too.
type Set[T comparable] struct{ items map[T]bool }

func (s Set[T]) Union(other Set[T]) Set[T] {
	all := Set[T]{items: map[T]bool{}}
	for _, set := range []Set[T]{s, other} {
		for item := range set.items {
			all.items[item] = true
		}
	}
	return all
}

func (s Set[T]) Len() int { return len(s.items) }

// The rules write functions, cells and states for package variables, whose
// names the package may use (issue #274): `init_value_of_table`,
// `TABLE_CELL` and `MATCH_STATE`.
type initValue struct{ read func() string }

func (i *initValue) OfTable() string { return i.read() }

var table = flag.String("table", "-", "what to print")

const tableCell = 3

const matchState = 4

// A digit outside ASCII begins no Rust name either.
type _۰a struct{ read func() int }

func (x *_۰a) N() int { return x.read() }

var in = flag.String("in", "-", "what to read")

var match = 0

func main() {
	flag.Parse()
	s := &store{name: *in, saved: func(name string) { fmt.Println("saved", name) }}
	s.Do()
	s.Move("b")
	fmt.Println(s.Type(), s.Open())
	c := &client{send: func(what string) { match++; fmt.Println(what) }}
	fmt.Println(clientType(c))
	(&job{step: func() { match++ }}).RunAll()
	(&jobRun{step: func() { match++ }}).All()
	r := &rt{open: func() bool { return match > 0 }}
	i := &include{read: func() string { return "text" }}
	fmt.Println(r.Open(), i.Str(), match)
	one, two := Set[int]{items: map[int]bool{1: true}}, Set[int]{items: map[int]bool{2: true}}
	fmt.Println(one.Union(two).Len())
	d := &_۰a{read: func() int { return 7 }}
	fmt.Println(d.N())
	v := &initValue{read: func() string { return *table }}
	fmt.Println(v.OfTable(), tableCell+matchState)
}
