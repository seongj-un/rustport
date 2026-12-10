// Package store writes through a project helper: the record belongs to
// Save, the call that makes the file.
package store

import "os"

// Perm is the permission of saved files.
const Perm = 0o600

func Save(name, data string) error {
	return os.WriteFile(name, []byte(data), Perm)
}
