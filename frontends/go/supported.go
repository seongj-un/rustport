package main

// supportedStd lists the standard library names the Go runtime (rustport's
// src/skeleton/runtime_go, copied into a converted crate as src/go.rs and
// src/go/) stands in for, by package path. Package-level names are listed
// as written ("Printf"); methods and fields of standard types as
// "Type.Name" ("Scanner.Scan"). A package that is not a key here is outside
// stage 4 as a whole; a name missing from its list is
// "standard library function outside the v1 runtime". rustport's
// tests/skeleton_go.rs checks that every name here has its Rust
// counterpart.
var supportedStd = map[string][]string{
	"bufio": {
		"ErrTooLong", "MaxScanTokenSize", "NewReader", "NewScanner", "NewWriter",
		"Reader", "Reader.ReadRune", "Reader.ReadString",
		"ScanLines", "ScanRunes", "ScanWords",
		"Scanner", "Scanner.Buffer", "Scanner.Bytes", "Scanner.Err", "Scanner.Scan", "Scanner.Split", "Scanner.Text",
		"Writer", "Writer.Available", "Writer.Buffered", "Writer.Flush", "Writer.Write", "Writer.WriteByte",
		"Writer.WriteRune", "Writer.WriteString",
	},
	"cmp":    {"Compare", "Less"},
	"errors": {"Is", "Join", "New", "Unwrap"},
	"flag": {
		"Arg", "Args", "Bool", "BoolVar", "Float64", "Float64Var", "Int", "Int64", "Int64Var", "IntVar",
		"NArg", "NFlag", "Parse", "Parsed", "PrintDefaults", "String", "StringVar", "Usage",
		// flag.CommandLine.Output() and SetOutput (issue #78); the set's
		// other methods are not in the runtime.
		"CommandLine", "FlagSet.Output", "FlagSet.SetOutput",
	},
	"fmt": {
		"Errorf", "Fprint", "Fprintf", "Fprintln", "Print", "Printf", "Println", "Sprint", "Sprintf", "Sprintln",
		"Stringer", "Stringer.String",
		// With the readers and targets scanCall allows (issue #312).
		"Fscan", "Fscanf", "Fscanln", "Scan", "Scanf", "Scanln", "Sscan", "Sscanf", "Sscanln",
	},
	"io":   {"EOF", "ReadAll", "Reader", "Reader.Read", "WriteString", "Writer", "Writer.Write"},
	"maps": {"Keys", "Values"},
	"math": {
		"Abs", "Ceil", "E", "Exp", "Floor", "Inf", "IsInf", "IsNaN", "Log", "Log10", "Log2", "Max",
		"MaxFloat64", "MaxInt", "MaxInt16", "MaxInt32", "MaxInt64", "MaxInt8", "MaxUint32", "MaxUint8",
		"Min", "MinInt", "MinInt16", "MinInt32", "MinInt64", "MinInt8", "Mod", "NaN", "Pi", "Pow", "Round",
		"SmallestNonzeroFloat64", "Sqrt", "Trunc",
	},
	"os": {
		"Args", "Create", "ErrExist", "ErrNotExist", "Exit", "File", "File.Close", "File.Name", "File.Read",
		"File.Write", "File.WriteString", "FileMode", "Getenv", "IsExist", "IsNotExist", "LookupEnv",
		"Mkdir", "MkdirAll", "ModePerm", "O_APPEND", "O_CREATE", "O_EXCL", "O_RDONLY", "O_RDWR", "O_TRUNC",
		"O_WRONLY", "Open", "OpenFile", "PathError", "PathError.Err", "PathError.Error", "PathError.Op",
		"PathError.Path", "PathError.Unwrap", "ReadFile", "Stderr", "Stdin", "Stdout", "WriteFile",
	},
	"slices": {
		"BinarySearch", "Collect", "Contains", "ContainsFunc", "Equal", "Index", "IndexFunc", "Max", "Min",
		"Reverse", "Sort", "SortFunc", "SortStableFunc", "Sorted",
	},
	"sort": {
		"Float64s", "Ints", "IntsAreSorted", "Search", "SearchInts", "SearchStrings", "Slice", "SliceIsSorted",
		"SliceStable", "Strings", "StringsAreSorted",
		// The runtime's sort::Interface, sort and is_sorted (issue #55).
		"Interface", "IsSorted", "Sort",
	},
	"strconv": {
		"Atoi", "ErrRange", "ErrSyntax", "FormatBool", "FormatFloat", "FormatInt", "FormatUint", "IntSize",
		"Itoa", "NumError", "NumError.Err", "NumError.Error", "NumError.Func", "NumError.Num", "NumError.Unwrap",
		"ParseBool", "ParseFloat", "ParseInt", "ParseUint", "Quote", "QuoteRune", "Unquote",
	},
	"strings": {
		"Builder", "Builder.Grow", "Builder.Len", "Builder.Reset", "Builder.String", "Builder.Write",
		"Builder.WriteByte", "Builder.WriteRune", "Builder.WriteString",
		"Compare", "Contains", "ContainsAny", "ContainsRune", "Count", "Cut", "EqualFold", "Fields",
		"FieldsFunc", "HasPrefix", "HasSuffix", "Index", "IndexAny", "IndexByte", "IndexRune", "Join",
		"LastIndex", "Map", "NewReader", "Reader", "Repeat", "Replace", "ReplaceAll", "Split", "SplitAfter",
		"SplitN", "ToLower", "ToUpper", "Trim", "TrimFunc", "TrimLeft", "TrimPrefix", "TrimRight", "TrimSpace",
		"TrimSuffix",
	},
	"unicode": {
		"IsDigit", "IsLetter", "IsLower", "IsNumber", "IsPrint", "IsPunct", "IsSpace", "IsUpper",
		"ToLower", "ToUpper",
	},
	"unicode/utf8": {
		"DecodeLastRuneInString", "DecodeRuneInString", "EncodeRune", "RuneCount", "RuneCountInString",
		"RuneError", "RuneLen", "UTFMax", "ValidString",
	},
}

// fileOutside are standard functions that change files in a way the
// runtime has no function for (stage 4 decision 5).
var fileOutside = map[string]bool{
	"os.Chdir": true, "os.Chmod": true, "os.Chown": true, "os.Chtimes": true, "os.CreateTemp": true,
	"os.Lchown": true, "os.Link": true, "os.MkdirTemp": true, "os.Remove": true, "os.RemoveAll": true,
	"os.Rename": true, "os.Symlink": true, "os.Truncate": true, "os.File.Chmod": true,
	"os.File.Chown": true, "os.File.Truncate": true, "os.File.Chdir": true,
}

// lossyText are the runtime's functions that turn bytes from outside into
// text. A Go string keeps bytes that are not UTF-8; the runtime's String
// cannot (issue #103, "알려진 한계" in docs/convert-go.md), so a program that
// uses one gets a note (lossyNotes).
var lossyText = map[string]bool{
	"bufio.Reader.ReadString": true, "bufio.Scanner.Text": true,
	"flag.Parse": true, "os.Args": true, "os.Getenv": true, "os.LookupEnv": true,
	"strings.Builder.Write": true, "strings.Builder.WriteByte": true,
}

// localTime are the names that read the local or current time.
var localTime = map[string]bool{
	"time.Now": true, "time.Since": true, "time.Until": true, "time.Local": true, "time.Time.Local": true,
	"time.LoadLocation": true, "time.Tick": true, "time.After": true, "time.Sleep": true,
}

// fileMakers are the calls that make a file or folder, with the index of
// their permission argument (-1: none, the mode is fixed).
var fileMakers = map[string]int{
	"os.WriteFile": 2, "os.OpenFile": 2, "os.MkdirAll": 1, "os.Mkdir": 1, "os.Create": -1,
}

var supportedSet = func() map[string]bool {
	set := map[string]bool{}
	for pkg, names := range supportedStd {
		for _, n := range names {
			set[pkg+"."+n] = true
		}
	}
	return set
}()
