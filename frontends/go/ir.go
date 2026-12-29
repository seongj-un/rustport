package main

// The intermediate representation as JSON, field for field what src/ir.rs
// reads (it refuses unknown fields). Fields only Go fills carry
// `omitempty`, so they stay out of the documents of the other languages.

// schemaVersion is ir::SCHEMA_VERSION.
const schemaVersion = 2

// Construct prefixes src/ir.rs gives a meaning to: convert stops before any
// model call when one of these is in `unsupported`.
const (
	fileOperationOutside = "file operation outside the v1 range"
	fileModeUnknown      = "file mode source unknown"
	localTimeOutside     = "local time outside the v1 range"
	stdOutside           = "standard library function outside the v1 runtime"
)

type Program struct {
	SchemaVersion int           `json:"schema_version"`
	Lang          string        `json:"lang"`
	Frontend      string        `json:"frontend"`
	Modules       []*Module     `json:"modules"`
	Unsupported   []Unsupported `json:"unsupported"`
	Notes         []string      `json:"notes,omitempty"`
	Entry         *string       `json:"entry,omitempty"`
	// LibraryCalls are the program's calls of the standard functions whose
	// runtime the prompts describe only to a program that calls them.
	LibraryCalls []string `json:"library_calls,omitempty"`
}

type Module struct {
	File       string     `json:"file"`
	Imports    []Import   `json:"imports"`
	Items      []Item     `json:"items"`
	Statements []Snippet  `json:"statements"`
	Package    *Package   `json:"package,omitempty"`
	FileModes  []FileMode `json:"file_modes,omitempty"`
}

// Package is the Go package a file belongs to.
type Package struct {
	// Dir is the package folder relative to the source folder, "." for
	// the module root.
	Dir string `json:"dir"`
	// Name is the name of the package clause.
	Name string `json:"name"`
	// Path is the import path.
	Path string `json:"path"`
	// InitRank is the package's place among the project packages in Go's
	// package initialization order (initRanks).
	InitRank *int `json:"init_rank,omitempty"`
}

type Import struct {
	From  string         `json:"from"`
	File  *string        `json:"file"`
	Names []ImportedName `json:"names"`
}

type ImportedName struct {
	Name     string `json:"name"`
	Alias    string `json:"alias"`
	TypeOnly bool   `json:"type_only"`
}

type Span struct {
	Line    int `json:"line"`
	Column  int `json:"column"`
	EndLine int `json:"end_line"`
}

type Snippet struct {
	Span   Span   `json:"span"`
	Source string `json:"source"`
	// File is set for a method written in another file than its type.
	File string `json:"file,omitempty"`
}

// Item is one of the declaration kinds, told apart by "item".
type Item interface{ itemName() string }

type TypeAlias struct {
	Item       string    `json:"item"` // "type_alias"
	Name       string    `json:"name"`
	Exported   bool      `json:"exported"`
	TypeParams []string  `json:"type_params"`
	Ty         Type      `json:"ty"`
	Snippet    Snippet   `json:"snippet"`
	Defined    bool      `json:"defined,omitempty"`
	Methods    []*Method `json:"methods,omitempty"`
	ByEffect   bool      `json:"by_effect,omitempty"` // as in Class
	InPlace    bool      `json:"in_place,omitempty"`  // as in Class
}

type Interface struct {
	Item       string    `json:"item"` // "interface"
	Name       string    `json:"name"`
	Exported   bool      `json:"exported"`
	TypeParams []string  `json:"type_params"`
	Fields     []Field   `json:"fields"`
	Snippet    Snippet   `json:"snippet"`
	Methods    []*Method `json:"methods,omitempty"`
	// Shared: a package variable may hold its values (findShared, issue
	// #104).
	Shared bool `json:"shared,omitempty"`
}

type Field struct {
	Name     string `json:"name"`
	Ty       Type   `json:"ty"`
	Optional bool   `json:"optional"`
	Readonly bool   `json:"readonly"`
}

type Class struct {
	Item        string       `json:"item"` // "class"
	Name        string       `json:"name"`
	Exported    bool         `json:"exported"`
	TypeParams  []string     `json:"type_params"`
	Extends     Type         `json:"extends"`
	ErrorChain  []string     `json:"error_chain"`
	Fields      []ClassField `json:"fields"`
	Constructor *Function    `json:"constructor"`
	Methods     []*Method    `json:"methods"`
	Snippet     Snippet      `json:"snippet"`
	// ByEffect: the receivers of its methods are what the methods do with
	// the value, not what the source says (byEffect, issue #231).
	ByEffect bool `json:"by_effect,omitempty"`
	// InPlace: some value of it has no pointer that its methods could take
	// (x.inPlace, issue #231).
	InPlace bool `json:"in_place,omitempty"`
}

type ClassField struct {
	Name        string  `json:"name"`
	Ty          Type    `json:"ty"`
	Optional    bool    `json:"optional"`
	Readonly    bool    `json:"readonly"`
	IsStatic    bool    `json:"is_static"`
	Private     bool    `json:"private"`
	Initializer *string `json:"initializer"`
}

type Method struct {
	Function    *Function `json:"function"`
	IsStatic    bool      `json:"is_static"`
	Private     bool      `json:"private"`
	MutatesThis bool      `json:"mutates_this"`
	// WritesReceiver: a call may change what other holders of the
	// receiver see (receiverWrites, issue #104).
	WritesReceiver bool `json:"writes_receiver,omitempty"`
	// KeepsReceiver: a call may leave the pointer it is called on
	// somewhere (keepsReceiver, issue #245).
	KeepsReceiver bool `json:"keeps_receiver,omitempty"`
}

type Function struct {
	Item         string     `json:"item,omitempty"` // "function" as an item
	Name         string     `json:"name"`
	Exported     bool       `json:"exported"`
	TypeParams   []string   `json:"type_params"`
	Params       []Param    `json:"params"`
	Returns      Type       `json:"returns"`
	Generator    bool       `json:"generator"`
	IsAsync      bool       `json:"is_async"`
	Arrow        bool       `json:"arrow"`
	Throws       bool       `json:"throws"`
	Snippet      Snippet    `json:"snippet"`
	FileModes    []FileMode `json:"file_modes,omitempty"`
	ReturnsFresh bool       `json:"returns_fresh,omitempty"`
	ReturnsKept  bool       `json:"returns_kept,omitempty"`
	// MayBeNil: a result of a shared interface may be nil with no error
	// beside it (mayBeNil, issue #104).
	MayBeNil bool `json:"may_be_nil,omitempty"`
	// Reentrant: a call may reach a method of a value package variables
	// hold (findReentrant, issue #104).
	Reentrant bool `json:"reentrant,omitempty"`
}

type Param struct {
	Name        string  `json:"name"`
	Ty          Type    `json:"ty"`
	Optional    bool    `json:"optional"`
	Rest        bool    `json:"rest"`
	Default     *string `json:"default"`
	Pattern     *string `json:"pattern"`
	Mutated     bool    `json:"mutated"`
	NullChecked bool    `json:"null_checked,omitempty"`
	Owned       bool    `json:"owned,omitempty"`
}

type Const struct {
	Item      string     `json:"item"` // "const"
	Name      string     `json:"name"`
	Exported  bool       `json:"exported"`
	Ty        Type       `json:"ty"`
	Literal   any        `json:"literal"`
	Mutated   bool       `json:"mutated"`
	Snippet   Snippet    `json:"snippet"`
	FileModes []FileMode `json:"file_modes,omitempty"`
	Variable  bool       `json:"variable,omitempty"`
	// InitOrder is the place of a package variable's initial value in
	// its package's go/types Info.InitOrder.
	InitOrder *int `json:"init_order,omitempty"`
	// Plain: the initial value is the same whenever it is computed
	// (plainInit, or none), so it may be computed where it is read, or
	// once at the first use of a variable the code changes. Every other
	// package variable is computed before main, in InitOrder, as Go does
	// (issue #64).
	Plain bool `json:"plain,omitempty"`
	// ErrorText: the initial value is one `errors.New` of this constant
	// text and nothing else (errorsNewText); the rules write it as the
	// package's sentinel.
	ErrorText *string `json:"error_text,omitempty"`
	// FlagTarget: the variable's address only ever goes to flag.*Var as
	// its destination; the rules keep it in the runtime's shared go::Ptr
	// (issue #67).
	FlagTarget bool `json:"flag_target,omitempty"`
}

func (t *TypeAlias) itemName() string { return t.Name }
func (i *Interface) itemName() string { return i.Name }
func (c *Class) itemName() string     { return c.Name }
func (f *Function) itemName() string  { return f.Name }
func (c *Const) itemName() string     { return c.Name }

// FileMode is one call that makes a file or folder and where its
// permission bits come from (TypeScript issues #41 to #47, stage 4
// decision 7).
type FileMode struct {
	Call    string      `json:"call"`
	Line    int         `json:"line"`
	Options *string     `json:"options"`
	Mode    *ModeSource `json:"mode"`
	// The call is inside a func literal of the function (issue #69).
	InFunctionLiteral bool `json:"in_function_literal,omitempty"`
	// Bound is every permission bit the call can give (issue #71), when
	// every value of its argument is followed to constants.
	Bound *uint64 `json:"bound,omitempty"`
}

type ModeSource struct {
	Names    []string `json:"names"`
	Literals []uint64 `json:"literals"`
	Parts    []string `json:"parts"`
	From     []string `json:"from"`
}

type Unsupported struct {
	File      string `json:"file"`
	Line      int    `json:"line"`
	Column    int    `json:"column"`
	Construct string `json:"construct"`
	Excerpt   string `json:"excerpt"`
}

// Type is a JSON object told apart by "kind" (ir::Type).
type Type map[string]any

func kind(k string) Type { return Type{"kind": k} }

func goInt(bits int, signed bool, name string) Type {
	return Type{"kind": "go_int", "bits": bits, "signed": signed, "name": name}
}

func goFloat(bits int) Type { return Type{"kind": "go_float", "bits": bits} }

func goSlice(elem Type) Type { return Type{"kind": "go_slice", "element": elem} }

func goArray(elem Type, n int64) Type {
	return Type{"kind": "go_array", "element": elem, "len": n}
}

func goMap(key, value Type) Type { return Type{"kind": "go_map", "key": key, "value": value} }

func goPointer(target Type) Type { return Type{"kind": "go_pointer", "target": target} }

func tuple(elems []Type) Type { return Type{"kind": "tuple", "elements": elems} }

func named(name, file string, args []Type) Type {
	if args == nil {
		args = []Type{}
	}
	return Type{"kind": "named", "name": name, "file": file, "args": args}
}

func runtimeType(name string, args []Type) Type {
	if args == nil {
		args = []Type{}
	}
	return Type{"kind": "runtime", "name": name, "args": args}
}

func other(text string) Type { return Type{"kind": "other", "text": text} }
