//! C type names as clang prints them (`const struct entry *const *`, `int
//! (*)(const void *, const void *)`, `char[32]`), parsed into a small tree.
//! Only type names (abstract declarators) appear in clang's `qualType`, so
//! there is no declared name to skip.

/// A parsed C type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CType {
    /// Specifiers: a builtin (`unsigned long`), a tag (`struct entry`) or a
    /// typedef name (`size_t`), with `const` on it.
    Base { name: Base, is_const: bool },
    /// `target *`; `is_const` for `* const` (the pointer itself).
    Pointer { target: Box<CType>, is_const: bool },
    /// `element[len]`; `len` is `None` for `[]`.
    Array {
        element: Box<CType>,
        len: Option<u64>,
    },
    /// `returns (params)`; `variadic` also for `returns ()`, whose
    /// parameters C does not check.
    Function {
        returns: Box<CType>,
        params: Vec<CType>,
        variadic: bool,
    },
}

/// The specifiers of a [`CType::Base`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base {
    /// A builtin type, its words in one order: `char`, `signed char`,
    /// `unsigned char`, `short`, `unsigned short`, `int`, `unsigned int`,
    /// `long`, `unsigned long`, `long long`, `unsigned long long`, `float`,
    /// `double`, `long double`, `void`, `_Bool`.
    Builtin(&'static str),
    Struct(String),
    Union(String),
    Enum(String),
    /// A typedef name (`size_t`, `FILE`, a project typedef), and `bool`:
    /// clang writes it for `_Bool` in C23 and where a macro makes it that,
    /// and for a type the program gives the name to.
    Typedef(String),
    /// `struct (unnamed struct at main.c:3:9)` and the like: the text in
    /// the parentheses.
    Unnamed(String),
}

impl CType {
    /// Whether the type itself is `const` (`const int`, `char *const`).
    pub fn is_const(&self) -> bool {
        match self {
            CType::Base { is_const, .. } | CType::Pointer { is_const, .. } => *is_const,
            CType::Array { element, .. } => element.is_const(),
            CType::Function { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Punct(char),
    /// `(unnamed struct at x.c:1:2)` and `(anonymous ...)` in one piece.
    Unnamed(String),
}

fn tokens(text: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok::Word(chars[start..i].iter().collect()));
        } else if c == '('
            && ["(unnamed ", "(anonymous "]
                .iter()
                .any(|p| text[byte_at(&chars, i)..].starts_with(p))
        {
            let start = i + 1;
            let mut depth = 1;
            i += 1;
            while i < chars.len() && depth > 0 {
                match chars[i] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            if depth != 0 {
                return None;
            }
            out.push(Tok::Unnamed(chars[start..i - 1].iter().collect()));
        } else if c == '.' && chars.get(i + 1) == Some(&'.') && chars.get(i + 2) == Some(&'.') {
            out.push(Tok::Word("...".into()));
            i += 3;
        } else if "*()[],".contains(c) {
            out.push(Tok::Punct(c));
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn byte_at(chars: &[char], i: usize) -> usize {
    chars[..i].iter().map(|c| c.len_utf8()).sum()
}

/// Parses a C type name as clang prints it; `None` when it is not one this
/// parser knows (`_Atomic(int)`, `__int128`, GNU attributes).
pub fn parse(text: &str) -> Option<CType> {
    let toks = tokens(text)?;
    let mut p = Parser { toks: &toks, at: 0 };
    let ty = p.type_name()?;
    (p.at == toks.len()).then_some(ty)
}

struct Parser<'t> {
    toks: &'t [Tok],
    at: usize,
}

const QUALIFIERS: &[&str] = &[
    "const",
    "volatile",
    "restrict",
    "__restrict",
    "__restrict__",
];

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn punct(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Punct(c))
    }

    fn type_name(&mut self) -> Option<CType> {
        let base = self.specifiers()?;
        self.declarator(base)
    }

    fn specifiers(&mut self) -> Option<CType> {
        let mut words: Vec<String> = Vec::new();
        let mut is_const = false;
        let mut tag: Option<Base> = None;
        while let Some(Tok::Word(w)) = self.peek() {
            let w = w.clone();
            if QUALIFIERS.contains(&w.as_str()) {
                is_const |= w == "const";
                self.at += 1;
                continue;
            }
            if matches!(w.as_str(), "struct" | "union" | "enum") {
                self.at += 1;
                let name = match self.peek()? {
                    Tok::Word(n) => n.clone(),
                    Tok::Unnamed(text) => {
                        let text = text.clone();
                        self.at += 1;
                        tag = Some(Base::Unnamed(text));
                        continue;
                    }
                    Tok::Punct(_) => return None,
                };
                self.at += 1;
                tag = Some(match w.as_str() {
                    "struct" => Base::Struct(name),
                    "union" => Base::Union(name),
                    _ => Base::Enum(name),
                });
                continue;
            }
            if w == "..." {
                break;
            }
            let builtin_word = matches!(
                w.as_str(),
                "signed"
                    | "unsigned"
                    | "char"
                    | "short"
                    | "int"
                    | "long"
                    | "float"
                    | "double"
                    | "void"
                    | "_Bool"
            );
            if !builtin_word && (tag.is_some() || !words.is_empty()) {
                break;
            }
            words.push(w);
            self.at += 1;
            if !builtin_word {
                // A typedef name stands alone (qualifiers aside).
                tag = Some(Base::Typedef(words.pop().expect("just pushed")));
            }
        }
        let name = match (tag, words.is_empty()) {
            (Some(tag), true) => tag,
            (None, false) => Base::Builtin(builtin(&words)?),
            _ => return None,
        };
        Some(CType::Base { name, is_const })
    }

    /// An abstract declarator around `base`: pointers, then a nested
    /// declarator in parentheses, then array and function suffixes.
    fn declarator(&mut self, base: CType) -> Option<CType> {
        let mut ty = base;
        while self.punct('*') {
            self.at += 1;
            let mut is_const = false;
            while let Some(Tok::Word(w)) = self.peek() {
                if !QUALIFIERS.contains(&w.as_str()) {
                    break;
                }
                is_const |= w == "const";
                self.at += 1;
            }
            ty = CType::Pointer {
                target: Box::new(ty),
                is_const,
            };
        }
        // `(` opens a nested declarator when a pointer, array or another
        // parenthesis follows; otherwise it is a parameter list.
        let nested = self.punct('(')
            && matches!(
                self.toks.get(self.at + 1),
                Some(Tok::Punct('*' | '(' | '['))
            );
        let mut inner: Option<(usize, usize)> = None;
        if nested {
            let start = self.at + 1;
            let end = self.matching(self.at)?;
            inner = Some((start, end));
            self.at = end + 1;
        }
        let mut suffixes = Vec::new();
        loop {
            if self.punct('[') {
                self.at += 1;
                let len = match self.peek() {
                    Some(Tok::Word(n)) => {
                        let n = n.parse::<u64>().ok()?;
                        self.at += 1;
                        Some(n)
                    }
                    _ => None,
                };
                if !self.punct(']') {
                    return None;
                }
                self.at += 1;
                suffixes.push(Suffix::Array(len));
            } else if self.punct('(') {
                let end = self.matching(self.at)?;
                let (params, variadic) = self.params(self.at + 1, end)?;
                self.at = end + 1;
                suffixes.push(Suffix::Function(params, variadic));
            } else {
                break;
            }
        }
        for suffix in suffixes.into_iter().rev() {
            ty = match suffix {
                Suffix::Array(len) => CType::Array {
                    element: Box::new(ty),
                    len,
                },
                Suffix::Function(params, variadic) => CType::Function {
                    returns: Box::new(ty),
                    params,
                    variadic,
                },
            };
        }
        if let Some((start, end)) = inner {
            let mut p = Parser {
                toks: &self.toks[start..end],
                at: 0,
            };
            ty = p.declarator(ty)?;
            if p.at != end - start {
                return None;
            }
        }
        Some(ty)
    }

    /// The index of the `)` closing the `(` at `open`.
    fn matching(&self, open: usize) -> Option<usize> {
        let mut depth = 0;
        for (i, t) in self.toks.iter().enumerate().skip(open) {
            match t {
                Tok::Punct('(') => depth += 1,
                Tok::Punct(')') => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn params(&self, start: usize, end: usize) -> Option<(Vec<CType>, bool)> {
        let toks = &self.toks[start..end];
        if toks.is_empty() || toks == [Tok::Word("void".into())] {
            return Some((Vec::new(), toks.is_empty()));
        }
        let mut params = Vec::new();
        let mut variadic = false;
        let mut depth = 0;
        let mut from = 0;
        for i in 0..=toks.len() {
            let split = match toks.get(i) {
                None => true,
                Some(Tok::Punct('(' | '[')) => {
                    depth += 1;
                    false
                }
                Some(Tok::Punct(')' | ']')) => {
                    depth -= 1;
                    false
                }
                Some(Tok::Punct(',')) => depth == 0,
                _ => false,
            };
            if split {
                let part = &toks[from..i];
                if part == [Tok::Word("...".into())] {
                    variadic = true;
                } else {
                    let mut p = Parser { toks: part, at: 0 };
                    let ty = p.type_name()?;
                    if p.at != part.len() {
                        return None;
                    }
                    params.push(ty);
                }
                from = i + 1;
            }
        }
        Some((params, variadic))
    }
}

enum Suffix {
    Array(Option<u64>),
    Function(Vec<CType>, bool),
}

/// The builtin type the words name, in one spelling; `None` for a
/// combination C does not have.
fn builtin(words: &[String]) -> Option<&'static str> {
    let mut signed = false;
    let mut unsigned = false;
    let mut longs = 0;
    let mut short = false;
    let mut base: Option<&str> = None;
    for w in words {
        match w.as_str() {
            "signed" => signed = true,
            "unsigned" => unsigned = true,
            "long" => longs += 1,
            "short" => short = true,
            "int" => {}
            other => {
                if base.replace(other).is_some() {
                    return None;
                }
            }
        }
    }
    if signed && unsigned {
        return None;
    }
    Some(match (base, unsigned, longs, short) {
        (Some("char"), false, 0, false) if signed => "signed char",
        (Some("char"), false, 0, false) => "char",
        (Some("char"), true, 0, false) => "unsigned char",
        (Some("void"), false, 0, false) if !signed => "void",
        (Some("_Bool"), false, 0, false) if !signed => "_Bool",
        (Some("float"), false, 0, false) if !signed => "float",
        (Some("double"), false, 0, false) if !signed => "double",
        (Some("double"), false, 1, false) if !signed => "long double",
        (None, false, 0, true) => "short",
        (None, true, 0, true) => "unsigned short",
        (None, false, 0, false) => "int",
        (None, true, 0, false) => "unsigned int",
        (None, false, 1, false) => "long",
        (None, true, 1, false) => "unsigned long",
        (None, false, 2, false) => "long long",
        (None, true, 2, false) => "unsigned long long",
        _ => return None,
    })
}

/// Width in bits and sign of a builtin integer type on x86_64 Linux.
pub fn builtin_int(name: &str) -> Option<(u8, bool)> {
    Some(match name {
        "char" => (8, false),
        "signed char" => (8, true),
        "unsigned char" => (8, false),
        "short" => (16, true),
        "unsigned short" => (16, false),
        "int" => (32, true),
        "unsigned int" => (32, false),
        "long" | "long long" => (64, true),
        "unsigned long" | "unsigned long long" => (64, false),
        _ => return None,
    })
}

/// Width and sign of the integer typedefs of the C standard headers
/// (`<stddef.h>`, `<stdint.h>`, `<sys/types.h>` as glibc declares them).
pub fn standard_int(name: &str) -> Option<(u8, bool)> {
    Some(match name {
        "size_t" | "uintptr_t" | "uintmax_t" | "uint64_t" | "uint_least64_t" | "uint_fast64_t"
        | "uint_fast16_t" | "uint_fast32_t" => (64, false),
        "ssize_t" | "ptrdiff_t" | "intptr_t" | "intmax_t" | "int64_t" | "int_least64_t"
        | "int_fast64_t" | "int_fast16_t" | "int_fast32_t" | "time_t" | "clock_t" | "off_t" => {
            (64, true)
        }
        "uint32_t" | "uint_least32_t" => (32, false),
        "int32_t" | "int_least32_t" | "wchar_t" | "wint_t" => (32, true),
        "uint16_t" | "uint_least16_t" => (16, false),
        "int16_t" | "int_least16_t" => (16, true),
        "uint8_t" | "uint_least8_t" | "uint_fast8_t" => (8, false),
        "int8_t" | "int_least8_t" | "int_fast8_t" => (8, true),
        _ => return None,
    })
}
