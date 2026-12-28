// Types named like the ones of Rust that the skeleton writes (issue #326).
package main

import (
	"fmt"
	"os"
	"strings"
)

type Result struct {
	name  string
	parts []Vec
}

type Vec struct{ x, y int }

type HashMap struct{ sizes map[string]int }

// Unexported ones become the same names: `Option`, `Box`.
type option int

type box interface{ size() int }

const wide option = 2

// `N` is a function in Rust, and `P` is not: constants of these names stand
// beside the second only.
type N int

const n = 5

type P struct{ at N }

const p N = n + 1

// The model writes this one.
type Q struct{ next func(N) N }

const q = "q"

func (r *Result) add(v Vec) { r.parts = append(r.parts, v) }

func (v Vec) size() int { return v.x * v.y }

func (o option) scale(n int) int { return int(o) * n }

func parse(text string) (Result, error) {
	if text == "" {
		return Result{}, fmt.Errorf("empty")
	}
	r := Result{name: text}
	for _, word := range strings.Fields(text) {
		r.add(Vec{len(word), 1})
	}
	return r, nil
}

func tally(results []Result, by map[string]Vec) HashMap {
	h := HashMap{sizes: map[string]int{}}
	for _, r := range results {
		h.sizes[r.name] = len(r.parts) + by[r.name].size()
	}
	return h
}

func total(boxes []box, o option) int {
	n := 0
	for _, b := range boxes {
		n += b.size()
	}
	return o.scale(n)
}

func main() {
	r, err := parse(strings.Join(os.Args[1:], " "))
	if err != nil {
		fmt.Println("error:", err)
		return
	}
	h := tally([]Result{r}, map[string]Vec{r.name: {2, 3}})
	fmt.Println(r.name, r.parts, h.sizes[r.name], total([]box{Vec{2, 2}}, wide))
	step := Q{next: func(i N) N { return i + n }}
	fmt.Println(q, step.next(P{p}.at))
}
