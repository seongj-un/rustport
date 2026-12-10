// Fixture for the Go frontend (tests/frontend_go.rs): every construct
// outside stage 4 is listed in `unsupported`, none is dropped.
package main

import (
	_ "embed"
	"encoding/json"
	"fmt"
	"os"
	"strings"
	"time"

	"example.com/dep"
)

//go:embed notes.txt
var notes string

type Base struct{ ID int }

type Derived struct {
	Base
	Name string
}

type ReadCloser interface {
	fmt.Stringer
	Close() error
}

func main() {
	ch := make(chan int, 1)
	go func() { ch <- 1 }()
	select {
	case v := <-ch:
		fmt.Println(v)
	}
	defer func() {
		if r := recover(); r != nil {
			fmt.Println("recovered")
		}
	}()
	i := 0
loop:
	if i < 3 {
		i++
		goto loop
	}
	data, _ := json.Marshal(map[string]int{"a": 1})
	fmt.Println(string(data), strings.Title("x"), time.Now().Year(), dep.Value)
	os.Remove("gone.txt")
	write := os.WriteFile
	_ = write
	println("builtin")
	var address uintptr = 1
	_ = address
}
