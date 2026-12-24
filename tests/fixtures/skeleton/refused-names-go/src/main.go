// Names the checks of the crate refuse wherever they stand (issue #169).
package main

import "fmt"

type config struct {
	include []string
	unsafe  bool
	extern  int
}

func (c *config) macro(include string) int {
	c.include = append(c.include, include)
	return len(c.include) + c.extern
}

func include(c config, unsafe int) int {
	extern := unsafe + c.extern
	return extern + len(c.include)
}

func main() {
	c := config{unsafe: true, extern: 1}
	fmt.Println(c.macro("a"), c.macro("b"), include(c, 3), c.unsafe)
}
