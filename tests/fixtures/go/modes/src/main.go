// Fixture for the Go frontend's file mode records (tests/frontend_go.rs):
// where the permission bits of every file-making call come from.
package main

import (
	"fmt"
	"os"
	"strconv"

	"modes/internal/store"
)

const dirPerm = 0o750

const filePerm os.FileMode = 0o600

var sharedPerm os.FileMode = 0o640

type config struct {
	Perm os.FileMode
	Dir  string
}

func main() {
	literal()
	named("x")
	param("y", 0o644)
	local("z", true)
	member(config{Perm: 0o600, Dir: "d"})
	global()
	converted("w")
	expression("v", 0o022)
	fromCall("u")
	fromEnv("t")
	unknownIndex("s", []os.FileMode{0o600})
	create("r")
	openFile("q")
	store.Save("p", "data")
	_ = valueUse
	fmt.Println("done")
}

func literal() error {
	return os.MkdirAll("out", 0o755)
}

func named(p string) error {
	if err := os.MkdirAll(p, dirPerm); err != nil {
		return err
	}
	return os.WriteFile(p+"/a.txt", []byte("a"), filePerm)
}

func param(p string, perm os.FileMode) error {
	return os.WriteFile(p, nil, perm)
}

func local(p string, secret bool) error {
	perm := os.FileMode(0o644)
	if secret {
		perm = 0o600
	}
	return os.WriteFile(p, nil, perm)
}

func member(c config) error {
	return os.MkdirAll(c.Dir, c.Perm)
}

func global() error {
	return os.WriteFile("g", nil, sharedPerm)
}

func converted(p string) error {
	return os.Mkdir(p, os.FileMode(dirPerm))
}

func expression(p string, umask os.FileMode) error {
	return os.WriteFile(p, nil, 0o666&^umask)
}

func modeFor(secret bool) os.FileMode {
	if secret {
		return 0o600
	}
	return 0o644
}

func fromCall(p string) error {
	return os.WriteFile(p, nil, modeFor(true))
}

func fromEnv(p string) error {
	bits, _ := strconv.ParseUint(os.Getenv("MODE"), 8, 32)
	return os.WriteFile(p, nil, os.FileMode(bits))
}

func unknownIndex(p string, perms []os.FileMode) error {
	return os.WriteFile(p, nil, perms[0])
}

func create(p string) error {
	f, err := os.Create(p)
	if err != nil {
		return err
	}
	return f.Close()
}

func openFile(p string) error {
	f, err := os.OpenFile(p, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		return err
	}
	defer f.Close()
	_, err = f.WriteString("line\n")
	return err
}

func readOnly(p string) ([]byte, error) {
	return os.ReadFile(p)
}

func valueUse() {
	write := os.WriteFile
	_ = write("v", nil, 0o600)
}
