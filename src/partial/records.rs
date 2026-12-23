//! Records across the Python boundary (`docs/partial.md`): a dataclass or
//! `typing.NamedTuple` of the program whose instances are their fields
//! alone (`partial_facts.py` says so: no own `__init__`, `__post_init__`,
//! attribute hooks, other bases), whose struct the rules wrote with exactly
//! those fields, each of a boundary type (another record too, without a
//! cycle). A record crosses as its core struct; the bind crate reads its
//! fields from the Python instance and makes a new instance of the class
//! from the core's value.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use syn::{Fields, GenericArgument, Item, PathArguments, Type};

use crate::partial::Facts;
use crate::partial::bind_py::{self, BoundField, BoundRecord, CORE_LIB, RecordKind, Resolver};
use crate::skeleton::{Skeleton, names};

/// The records of a program, by id (`geom.py:Point`), and why each other
/// module-level class is not one.
#[derive(Debug, Clone, Default)]
pub struct Records {
    pub records: BTreeMap<String, BoundRecord>,
    pub not: BTreeMap<String, String>,
    /// `module::Name` of each record's struct to its bind path, as
    /// [`Resolver`] reads it.
    pub paths: BTreeMap<String, String>,
}

impl Records {
    /// A resolver for a signature in `module`, of a method of `owner`.
    pub fn resolver<'a>(&'a self, module: &'a str, owner: Option<&'a str>) -> Resolver<'a> {
        Resolver {
            module,
            owner,
            records: &self.paths,
        }
    }

    /// The records by their bind path (`partial_core::geom::Point`), as
    /// [`bind_py::accepts`] takes them.
    pub fn by_path(&self) -> BTreeMap<String, BoundRecord> {
        self.records
            .values()
            .map(|r| (r.rust_path.clone(), r.clone()))
            .collect()
    }
}

/// A struct the rules rendered: its fields' Rust names, Python names and
/// types.
struct StructFields {
    fields: Vec<(String, String, Type)>,
}

/// Every struct of a rendered module by name (one pass over its items).
fn structs_of(file: &syn::File) -> BTreeMap<String, StructFields> {
    let mut out = BTreeMap::new();
    for item in &file.items {
        let Item::Struct(s) = item else { continue };
        if let Some(fields) = struct_fields(s) {
            out.insert(s.ident.to_string(), fields);
        }
    }
    out
}

/// A struct's fields: Rust name, Python name, type.
fn struct_fields(s: &syn::ItemStruct) -> Option<StructFields> {
    let Fields::Named(named) = &s.fields else {
        return Some(StructFields { fields: Vec::new() });
    };
    let mut fields = Vec::new();
    for field in &named.named {
        let rust_name = field.ident.as_ref()?.to_string();
        let mut python = names::bare(&rust_name).to_string();
        for attr in &field.attrs {
            if !attr.path().is_ident("serde") {
                continue;
            }
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("rename") {
                    let value: syn::LitStr = meta.value()?.parse()?;
                    python = value.value();
                } else if meta.input.peek(syn::Token![=]) {
                    let _: syn::Expr = meta.value()?.parse()?;
                }
                Ok(())
            });
        }
        fields.push((rust_name, python, field.ty.clone()));
    }
    Some(StructFields { fields })
}

/// The project type paths a field type names (`Point`,
/// `crate::geom::Point`), by their `module::Name` key in `module`.
fn named_keys(ty: &Type, resolver: &Resolver, out: &mut BTreeSet<String>) {
    match ty {
        Type::Path(p) => {
            let path: Vec<String> = p
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            if let Some(key) = resolver.key(&path.join("::")) {
                out.insert(key);
            }
            for segment in &p.path.segments {
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(t) = arg {
                            named_keys(t, resolver, out);
                        }
                    }
                }
            }
        }
        Type::Tuple(t) => t.elems.iter().for_each(|t| named_keys(t, resolver, out)),
        Type::Reference(r) => named_keys(&r.elem, resolver, out),
        Type::Slice(s) => named_keys(&s.elem, resolver, out),
        _ => {}
    }
}

/// Whether a field type has a `Box`: the rules write one only where a class
/// holds itself by value, through others or not (issue #154). A project
/// class called `Box` has another name in Rust.
fn holds_itself(ty: &Type) -> bool {
    match ty {
        Type::Path(p) => p.path.segments.iter().any(|s| match &s.arguments {
            _ if s.ident == "Box" => true,
            PathArguments::AngleBracketed(args) => args
                .args
                .iter()
                .any(|arg| matches!(arg, GenericArgument::Type(t) if holds_itself(t))),
            _ => false,
        }),
        Type::Tuple(t) => t.elems.iter().any(holds_itself),
        _ => false,
    }
}

/// `geom.Point` for class `Point` of `geom.py` (`pkg.geom.Point` for
/// `pkg/geom.py`, `pkg.Point` for `pkg/__init__.py`).
pub fn python_type(file: &str, name: &str) -> String {
    let mut module = file.trim_end_matches(".py").replace('/', ".");
    if module == "__init__" {
        module.clear();
    } else if let Some(stripped) = module.strip_suffix(".__init__") {
        module = stripped.to_string();
    }
    if module.is_empty() {
        name.to_string()
    } else {
        format!("{module}.{name}")
    }
}

/// The records among `facts`'s classes, from the structs `skeleton`
/// rendered. Linear in the classes and their fields: one pass reads the
/// structs, one walk drops a class whose field names a class that is not
/// a record, and one walk in dependency order keeps the rest (a cycle is
/// never reached, so it is dropped).
pub fn records(facts: &Facts, skeleton: &Skeleton) -> Records {
    let mut out = Records::default();
    let rendered = skeleton.render_alone().files;
    let mut parsed: BTreeMap<String, BTreeMap<String, StructFields>> = BTreeMap::new();
    // Every candidate: a dataclass or NamedTuple with nothing against it
    // and a struct of its fields.
    struct Candidate {
        id: String,
        module: String,
        rust_name: String,
        fields: Vec<(String, String, Type)>,
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut paths: BTreeMap<String, String> = BTreeMap::new();
    for class in &facts.classes {
        if !class.is_record() {
            let why = if class.why_not.is_empty() {
                "dataclass·NamedTuple이 아닙니다".to_string()
            } else {
                class.why_not.join("; ")
            };
            out.not.insert(class.id.clone(), why);
            continue;
        }
        let Some((module, rust_name)) = skeleton
            .classes
            .get(&(class.file.clone(), class.name.clone()))
        else {
            out.not.insert(
                class.id.clone(),
                "규칙이 이 클래스의 구조체를 만들지 못했습니다".to_string(),
            );
            continue;
        };
        let structs = parsed.entry(module.clone()).or_insert_with(|| {
            rendered
                .get(&format!("src/{module}.rs"))
                .and_then(|text| syn::parse_file(text).ok())
                .map(|file| structs_of(&file))
                .unwrap_or_default()
        });
        let Some(found) = structs.remove(rust_name) else {
            out.not.insert(
                class.id.clone(),
                "규칙이 쓴 구조체를 찾지 못했습니다".to_string(),
            );
            continue;
        };
        let python: Vec<&str> = found.fields.iter().map(|(_, p, _)| p.as_str()).collect();
        if python != class.fields.iter().map(String::as_str).collect::<Vec<_>>() {
            out.not.insert(
                class.id.clone(),
                format!(
                    "구조체의 필드가 클래스의 필드와 다릅니다(클래스: {}; 구조체: {})",
                    class.fields.join(", "),
                    python.join(", ")
                ),
            );
            continue;
        }
        paths.insert(
            format!("{module}::{rust_name}"),
            format!("{CORE_LIB}::{module}::{rust_name}"),
        );
        candidates.push(Candidate {
            id: class.id.clone(),
            module: module.clone(),
            rust_name: rust_name.clone(),
            fields: found.fields,
        });
    }
    // Each candidate's fields against every candidate: a field of another
    // type, or naming a class that is no candidate, rules it out.
    let index: BTreeMap<String, usize> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (format!("{}::{}", c.module, c.rust_name), i))
        .collect();
    let n = candidates.len();
    let mut failed: Vec<Option<String>> = vec![None; n];
    let mut deps: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    let mut circle = vec![false; n];
    for (i, c) in candidates.iter().enumerate() {
        let resolver = Resolver {
            module: &c.module,
            owner: Some(&c.rust_name),
            records: &paths,
        };
        for (rust_name, _, ty) in &c.fields {
            if holds_itself(ty) {
                circle[i] = true;
                continue;
            }
            if let Err(why) = bind_py::leaf(ty, &resolver) {
                failed[i] = Some(format!(
                    "필드 타입이 경계를 넘지 않습니다: {}: {why}",
                    names::bare(rust_name)
                ));
                break;
            }
            let mut keys = BTreeSet::new();
            named_keys(ty, &resolver, &mut keys);
            deps[i].extend(keys.iter().filter_map(|k| index.get(k).copied()));
        }
    }
    let mut users: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, list) in deps.iter().enumerate() {
        for &d in list {
            users[d].push(i);
        }
    }
    // A class holding one that failed fails too.
    let mut queue: VecDeque<usize> = (0..n).filter(|&i| failed[i].is_some()).collect();
    while let Some(d) = queue.pop_front() {
        for &u in &users[d] {
            if failed[u].is_none() {
                failed[u] = Some(format!(
                    "필드가 경계를 넘지 않는 클래스를 담습니다: {}",
                    candidates[d].id
                ));
                queue.push_back(u);
            }
        }
    }
    // The rest in dependency order; what a walk never reaches is in a
    // cycle (`class Tree: children: "list[Tree]"`) or holds one. A class
    // with a `Box` is in one, so it waits for ever.
    let mut waiting: Vec<usize> = deps
        .iter()
        .zip(&circle)
        .map(|(deps, &circle)| deps.len() + usize::from(circle))
        .collect();
    let mut ready: VecDeque<usize> = (0..n)
        .filter(|&i| failed[i].is_none() && waiting[i] == 0)
        .collect();
    let mut done = vec![false; n];
    while let Some(i) = ready.pop_front() {
        done[i] = true;
        for &u in &users[i] {
            waiting[u] -= 1;
            if waiting[u] == 0 && failed[u].is_none() {
                ready.push_back(u);
            }
        }
    }
    for (i, c) in candidates.iter().enumerate() {
        if let Some(why) = &failed[i] {
            out.not.insert(c.id.clone(), why.clone());
            continue;
        }
        if !done[i] {
            out.not.insert(
                c.id.clone(),
                "필드가 돌고 돌아 자기 클래스를 담습니다(재귀 구조는 경계를 넘지 않습니다)"
                    .to_string(),
            );
            continue;
        }
        out.paths.insert(
            format!("{}::{}", c.module, c.rust_name),
            format!("{CORE_LIB}::{}::{}", c.module, c.rust_name),
        );
    }
    let classes: BTreeMap<&str, &crate::partial::ClassFacts> =
        facts.classes.iter().map(|c| (c.id.as_str(), c)).collect();
    for (i, c) in candidates.iter().enumerate() {
        if !done[i] || failed[i].is_some() {
            continue;
        }
        let resolver = Resolver {
            module: &c.module,
            owner: Some(&c.rust_name),
            records: &out.paths,
        };
        let class = classes[c.id.as_str()];
        let fields = c
            .fields
            .iter()
            .map(|(rust_name, python, ty)| BoundField {
                name: python.clone(),
                rust_name: rust_name.clone(),
                owned: bind_py::leaf(ty, &resolver).expect("checked above"),
            })
            .collect();
        out.records.insert(
            c.id.clone(),
            BoundRecord {
                id: c.id.clone(),
                file: class.file.clone(),
                name: class.name.clone(),
                python_type: python_type(&class.file, &class.name),
                rust_path: format!("{CORE_LIB}::{}::{}", c.module, c.rust_name),
                kind: if class.kind == "named_tuple" {
                    RecordKind::NamedTuple
                } else {
                    RecordKind::Dataclass
                },
                fields,
            },
        );
    }
    out
}

/// Checks the core crate's record structs (`src` is its `src` folder)
/// against the plan's records before anything is built: each struct is
/// there, with exactly the plan's fields, each of the plan's type. The
/// bind crate names those types too, so a changed struct would not
/// compile; this says which field differs first (issue #92: a field whose
/// type the core changed made every call go back to the original as
/// `type`, which is never a core failure). One read of each module file.
pub fn check_core_structs(src: &std::path::Path, records: &[BoundRecord]) -> Result<(), String> {
    let paths: BTreeMap<String, String> = records
        .iter()
        .filter_map(|r| {
            let (module, name) = module_and_name(&r.rust_path)?;
            Some((format!("{module}::{name}"), r.rust_path.clone()))
        })
        .collect();
    let mut parsed: BTreeMap<String, BTreeMap<String, StructFields>> = BTreeMap::new();
    let mut problems = Vec::new();
    for record in records {
        let Some((module, name)) = module_and_name(&record.rust_path) else {
            problems.push(format!(
                "{}: 구조체 경로를 읽지 못했습니다",
                record.rust_path
            ));
            continue;
        };
        if !parsed.contains_key(module) {
            let file = src.join(format!("{module}.rs"));
            let structs = std::fs::read_to_string(&file)
                .ok()
                .and_then(|text| syn::parse_file(&text).ok())
                .map(|file| structs_of(&file))
                .unwrap_or_default();
            parsed.insert(module.to_string(), structs);
        }
        let Some(found) = parsed[module].get(name) else {
            problems.push(format!(
                "{}: src/{module}.rs에 구조체 {name}이 없습니다",
                record.id
            ));
            continue;
        };
        let resolver = Resolver {
            module,
            owner: Some(name),
            records: &paths,
        };
        let core: BTreeMap<&str, &Type> = found
            .fields
            .iter()
            .map(|(rust_name, _, ty)| (rust_name.as_str(), ty))
            .collect();
        for field in &record.fields {
            let shown = names::bare(&field.rust_name);
            match core.get(field.rust_name.as_str()) {
                None => problems.push(format!(
                    "{} 필드 {shown}: core 구조체에 없습니다",
                    record.id
                )),
                Some(ty) => {
                    let got = bind_py::leaf(ty, &resolver).unwrap_or_else(|t| t);
                    if got != field.owned {
                        problems.push(format!(
                            "{} 필드 {shown}: 계획의 타입은 {}인데 core 구조체는 {got}입니다",
                            record.id, field.owned
                        ));
                    }
                }
            }
        }
        for rust_name in core.keys() {
            if !record.fields.iter().any(|f| f.rust_name == *rust_name) {
                problems.push(format!(
                    "{} 필드 {}: 계획에 없는 필드가 core 구조체에 있습니다",
                    record.id,
                    names::bare(rust_name)
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// `(module, Name)` of `partial_core::module::Name`.
fn module_and_name(rust_path: &str) -> Option<(&str, &str)> {
    let rest = rust_path.strip_prefix(CORE_LIB)?.strip_prefix("::")?;
    let (module, name) = rest.split_once("::")?;
    (!name.contains("::")).then_some((module, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop() -> BoundRecord {
        BoundRecord {
            id: "depots.py:Stop".into(),
            file: "depots.py".into(),
            name: "Stop".into(),
            python_type: "depots.Stop".into(),
            rust_path: format!("{CORE_LIB}::depots::Stop"),
            kind: RecordKind::Dataclass,
            fields: vec![
                BoundField {
                    name: "name".into(),
                    rust_name: "name".into(),
                    owned: "String".into(),
                },
                BoundField {
                    name: "at".into(),
                    rust_name: "at".into(),
                    owned: format!("{CORE_LIB}::depots::Point"),
                },
            ],
        }
    }

    fn point() -> BoundRecord {
        BoundRecord {
            id: "depots.py:Point".into(),
            name: "Point".into(),
            python_type: "depots.Point".into(),
            rust_path: format!("{CORE_LIB}::depots::Point"),
            fields: vec![BoundField {
                name: "x".into(),
                rust_name: "x".into(),
                owned: "f64".into(),
            }],
            ..stop()
        }
    }

    /// The core's structs against the plan: the rules' structs pass; a
    /// field of another type (Argus's `Stop.name` as `Vec<String>`), a
    /// missing or an extra field and a missing struct are refused, each
    /// naming the field.
    #[test]
    fn core_structs_are_checked_against_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let check = |stop_body: &str| {
            std::fs::write(
                dir.path().join("depots.rs"),
                format!("pub struct Point {{ pub x: f64 }}\n{stop_body}\n"),
            )
            .unwrap();
            check_core_structs(dir.path(), &[point(), stop()])
        };
        assert_eq!(
            check("pub struct Stop { pub name: String, pub at: Point }"),
            Ok(())
        );
        assert_eq!(
            check("pub struct Stop { pub name: String, pub at: crate::depots::Point }"),
            Ok(())
        );
        let wrong = check("pub struct Stop { pub name: Vec<String>, pub at: Point }").unwrap_err();
        assert!(
            wrong.contains(
                "depots.py:Stop 필드 name: 계획의 타입은 String인데 core 구조체는 Vec<String>입니다"
            ),
            "{wrong}"
        );
        let missing = check("pub struct Stop { pub at: Point }").unwrap_err();
        assert!(
            missing.contains("필드 name: core 구조체에 없습니다"),
            "{missing}"
        );
        let extra =
            check("pub struct Stop { pub name: String, pub at: Point, pub w: i64 }").unwrap_err();
        assert!(extra.contains("필드 w: 계획에 없는 필드"), "{extra}");
        let gone = check("pub struct Other { pub name: String }").unwrap_err();
        assert!(gone.contains("구조체 Stop이 없습니다"), "{gone}");
        let other_record = check("pub struct Stop { pub name: String, pub at: Stop }").unwrap_err();
        assert!(other_record.contains("필드 at"), "{other_record}");
    }

    #[test]
    fn python_types_name_the_module() {
        assert_eq!(python_type("geom.py", "Point"), "geom.Point");
        assert_eq!(python_type("pkg/geom.py", "Point"), "pkg.geom.Point");
        assert_eq!(python_type("pkg/__init__.py", "Point"), "pkg.Point");
        assert_eq!(python_type("__init__.py", "Point"), "Point");
    }
}
