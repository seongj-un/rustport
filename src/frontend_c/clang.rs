//! Reading clang's JSON syntax tree (`-Xclang -ast-dump=json`).
//!
//! clang prints a location's `file` (and `line`) only when it differs from
//! the location printed before it, in the order the JSON is written; the
//! byte `offset` is always there. So the file of a node is known only by
//! walking every location in text order, which [`Walker`] does
//! (`serde_json` keeps the key order: the `preserve_order` feature).
//! `includedFrom` objects carry a `file` but no `offset` and are not
//! locations.

use serde_json::Value;

/// Where a node is: its file as clang printed it (`main.c`, `./table.h`,
/// `/usr/include/stdio.h`) and the byte offset in that file. For a macro
/// expansion, the place it was expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pos {
    pub file: Option<String>,
    pub offset: u64,
}

/// Follows the last printed file through the tree.
#[derive(Debug, Default)]
pub struct Walker {
    file: Option<String>,
}

impl Walker {
    /// Takes in a location object (bare, or with `spellingLoc` and
    /// `expansionLoc`) and returns where it is.
    pub fn location(&mut self, loc: &Value) -> Option<Pos> {
        let obj = loc.as_object()?;
        if obj.contains_key("spellingLoc") || obj.contains_key("expansionLoc") {
            let mut found = None;
            for (key, value) in obj {
                let pos = self.location(value);
                if key == "expansionLoc" {
                    found = pos;
                }
            }
            return found;
        }
        let offset = obj.get("offset")?.as_u64()?;
        if let Some(file) = obj.get("file").and_then(Value::as_str) {
            self.file = Some(file.to_string());
        }
        Some(Pos {
            file: self.file.clone(),
            offset,
        })
    }

    /// Walks `node` and everything in it in text order, calling `visit`
    /// on each node (pre-order) with where it starts: its `loc`, or else
    /// the beginning of its `range`.
    pub fn walk(&mut self, node: &Value, visit: &mut dyn FnMut(&Value, Option<&Pos>)) {
        let Some(obj) = node.as_object() else {
            return;
        };
        let mut at: Option<Pos> = None;
        let mut visited = false;
        for (key, value) in obj {
            match key.as_str() {
                "loc" => {
                    if let Some(pos) = self.location(value) {
                        at = Some(pos);
                    }
                }
                "range" => {
                    if let Some(range) = value.as_object() {
                        for (end, loc) in range {
                            let pos = self.location(loc);
                            if end == "begin" && at.is_none() {
                                at = pos;
                            }
                        }
                    }
                }
                "inner" => {
                    if !visited {
                        visit(node, at.as_ref());
                        visited = true;
                    }
                    if let Some(children) = value.as_array() {
                        for child in children {
                            self.walk(child, visit);
                        }
                    }
                }
                _ => self.skip(value),
            }
        }
        if !visited {
            visit(node, at.as_ref());
        }
    }

    /// Takes in the locations inside a value that is not a node child
    /// (none in clang 18's output, but a later clang may add some).
    fn skip(&mut self, value: &Value) {
        match value {
            Value::Object(obj) => {
                if obj.contains_key("offset") && obj.contains_key("col") {
                    self.location(value);
                    return;
                }
                for v in obj.values() {
                    self.skip(v);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| self.skip(v)),
            _ => {}
        }
    }
}

/// The `kind` of a node.
pub fn kind(node: &Value) -> &str {
    node.get("kind").and_then(Value::as_str).unwrap_or("")
}

pub fn name(node: &Value) -> Option<&str> {
    node.get("name").and_then(Value::as_str)
}

/// `type.qualType` and, when clang gives one, `type.desugaredQualType`.
pub fn qual_type(node: &Value) -> Option<(&str, Option<&str>)> {
    let ty = node.get("type")?;
    Some((
        ty.get("qualType")?.as_str()?,
        ty.get("desugaredQualType").and_then(Value::as_str),
    ))
}

pub fn children(node: &Value) -> &[Value] {
    node.get("inner")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// The byte range a declaration spans in its file: from the beginning of
/// its `range` to the end of its last token (for an end inside a macro
/// expansion, the end of the macro's name where it is used).
pub fn byte_range(node: &Value) -> Option<(usize, usize)> {
    let range = node.get("range")?;
    let at = |loc: &Value| -> Option<(u64, u64)> {
        let loc = loc.get("expansionLoc").unwrap_or(loc);
        Some((loc.get("offset")?.as_u64()?, loc.get("tokLen")?.as_u64()?))
    };
    let (start, _) = at(range.get("begin")?)?;
    let (last, len) = at(range.get("end")?)?;
    let end = last.checked_add(len)?;
    (start <= end).then_some((start as usize, end as usize))
}
