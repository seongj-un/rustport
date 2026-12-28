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

/// Reads one `-ast-dump=json` tree and keeps only the top-level
/// declarations whose file `keep` takes (it gets the file as clang printed
/// it: `main.c`, `./table.h`, `/usr/include/stdio.h`), as (what `keep`
/// returned, the declaration), in order. Each declaration is read on its
/// own and the others (the system headers', most of the tree) are dropped
/// at once, so the whole tree is never in memory (issue #28).
pub fn top_level_decls(
    json: &[u8],
    keep: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<(String, Value)>, serde_json::Error> {
    use serde::Deserializer as _;
    let mut tu = Tu {
        keep,
        walker: Walker::default(),
        out: Vec::new(),
    };
    let mut de = serde_json::Deserializer::from_slice(json);
    (&mut de).deserialize_map(&mut tu)?;
    de.end()?;
    Ok(tu.out)
}

/// The translation unit being read by [`top_level_decls`].
struct Tu<'k> {
    keep: &'k dyn Fn(&str) -> Option<String>,
    walker: Walker,
    out: Vec<(String, Value)>,
}

impl Tu<'_> {
    /// One top-level declaration: kept when its file is, walked either way
    /// (the file of the next one may be printed only here).
    fn take(&mut self, node: Value) {
        let mut first = None;
        let mut seen = false;
        self.walker.walk(&node, &mut |n, pos| {
            if !seen && std::ptr::eq(n, &node) {
                first = pos.cloned();
                seen = true;
            }
        });
        if let Some(file) = first.and_then(|p| p.file).and_then(|raw| (self.keep)(&raw)) {
            self.out.push((file, node));
        }
    }
}

impl<'de> serde::de::Visitor<'de> for &mut Tu<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a clang translation unit")
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == "inner" {
                map.next_value_seed(Inner(&mut *self))?;
            } else {
                map.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

/// The `inner` list of the translation unit, read one node at a time.
struct Inner<'a, 'k>(&'a mut Tu<'k>);

impl<'de> serde::de::DeserializeSeed<'de> for Inner<'_, '_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Inner<'_, '_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the declarations of a translation unit")
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(node) = seq.next_element::<Value>()? {
            self.0.take(node);
        }
        Ok(())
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

/// The child nodes. clang puts those of an initializer list with elements
/// left out (`int a[4] = {rand()}`) under `array_filler`: the value of the
/// rest, then the elements up to the last one given.
pub fn children(node: &Value) -> &[Value] {
    ["inner", "array_filler"]
        .iter()
        .find_map(|key| node.get(key).and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// The byte range a declaration spans in its file: from the beginning of
/// its `range` to the end of its last token (for an end inside a macro
/// expansion, the end of the macro's name where it is used).
pub fn byte_range(node: &Value) -> Option<(usize, usize)> {
    range_at(node, "expansionLoc")
}

/// The same where a macro's definition writes the node, which may be in
/// another file. `None` for a node no macro writes.
pub fn spelled_range(node: &Value) -> Option<(usize, usize)> {
    let begin = node.get("range")?.get("begin")?;
    begin.get("spellingLoc")?;
    range_at(node, "spellingLoc")
}

/// The byte range of a node by the locations clang calls `which` in a macro.
fn range_at(node: &Value, which: &str) -> Option<(usize, usize)> {
    let range = node.get("range")?;
    let at = |loc: &Value| -> Option<(u64, u64)> {
        let loc = loc.get(which).unwrap_or(loc);
        Some((loc.get("offset")?.as_u64()?, loc.get("tokLen")?.as_u64()?))
    };
    let (start, _) = at(range.get("begin")?)?;
    let (last, len) = at(range.get("end")?)?;
    let end = last.checked_add(len)?;
    (start <= end).then_some((start as usize, end as usize))
}
