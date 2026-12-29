//! Java types as Rust, and one method's signature.

use std::fmt::Write as _;

use crate::ir::{Function, Param, Type, TypeBound, WildcardBound};

use super::decls::{Decls, Form, Id};
use super::naming::{self, Names};
use super::{library, source};
use crate::skeleton::{names, types::RESERVED_TYPE_NAMES};

/// A method or constructor as Rust.
#[derive(Debug, Clone)]
pub(super) struct Sig {
    /// `<T: jvm::Object>`, or nothing.
    pub generics: String,
    /// The names and their types as written.
    pub params: Vec<(String, String)>,
    /// `i32`; `()` for `void`.
    pub returns: String,
    pub raises: bool,
}

impl Sig {
    /// `pub fn add(&self, name: &jvm::JString) -> i32`.
    pub fn text(&self, public: bool, name: &str, receiver: bool) -> String {
        let mut text = format!(
            "{}fn {name}{}(",
            if public { "pub " } else { "" },
            self.generics
        );
        let own = receiver.then(|| "&self".to_string());
        let params = self.params.iter().map(|(name, ty)| format!("{name}: {ty}"));
        text.push_str(&own.into_iter().chain(params).collect::<Vec<_>>().join(", "));
        text.push(')');
        match (self.raises, self.returns.as_str()) {
            (true, ty) => {
                let _ = write!(text, " -> Result<{ty}, jvm::Throwable>");
            }
            (false, "()") => {}
            (false, ty) => {
                let _ = write!(text, " -> {ty}");
            }
        }
        text
    }

    /// A name for what a `match` in the body binds: none of the parameters.
    pub fn free(&self, name: &str) -> String {
        names::unique(name.to_string(), |n| {
            self.params.iter().any(|(p, _)| p == n)
        })
    }

    /// The arguments that hand every parameter on.
    pub fn arguments(&self) -> String {
        let names: Vec<&str> = self.params.iter().map(|(n, _)| n.as_str()).collect();
        names.join(", ")
    }
}

/// The types as one module of the crate writes them.
pub(super) struct Types<'g, 'p> {
    pub decls: &'g Decls<'p>,
    pub names: &'g Names,
    pub module: &'g str,
}

impl Types<'_, '_> {
    /// A type as a value of its own. Why not, for one that has none.
    pub fn owned(&self, ty: &Type) -> Result<String, String> {
        Ok(match ty {
            Type::JvmInt { bits } => format!("i{bits}"),
            Type::JvmFloat { bits } => format!("f{bits}"),
            Type::JvmChar => "u16".into(),
            Type::Boolean => "bool".into(),
            Type::String => "jvm::JString".into(),
            Type::Void => "()".into(),
            Type::JvmBoxed { of } => self.owned(of)?,
            Type::JvmArray { element } => format!("jvm::Array<{}>", self.owned(element)?),
            Type::JvmNullable { target } => format!("Option<{}>", self.owned(target)?),
            Type::JvmWildcard { target, .. } => match target {
                Some(target) => self.owned(target)?,
                None => "jvm::V".into(),
            },
            Type::TypeParam { name } => type_param(name),
            Type::Named { .. } => {
                let (id, args) = self.decls.named(ty).ok_or("a type without a declaration")?;
                let mut text = self.names.path(self.decls, self.module, id, "");
                let params = self.decls[id].type_params();
                if !params.is_empty() {
                    let mut all = Vec::new();
                    for i in 0..params.len() {
                        all.push(match args.get(i) {
                            Some(arg) => self.owned(arg)?,
                            None => "jvm::V".into(),
                        });
                    }
                    let _ = write!(text, "<{}>", all.join(", "));
                }
                text
            }
            Type::Runtime { name, args } => {
                let args: Vec<String> = args
                    .iter()
                    .map(|a| self.owned(a))
                    .collect::<Result<_, _>>()?;
                library::rust_type(name, &args)?
            }
            other => return Err(format!("a type the rules do not know: {other:?}")),
        })
    }

    /// Whether Rust copies a value of the type as it is.
    pub fn is_copy(&self, ty: &Type) -> bool {
        match ty {
            Type::JvmInt { .. } | Type::JvmFloat { .. } | Type::JvmChar | Type::Boolean => true,
            Type::JvmBoxed { of } | Type::JvmNullable { target: of } => self.is_copy(of),
            Type::Named { .. } => {
                let named = self.decls.named(ty);
                named.is_some_and(|(id, _)| {
                    matches!(self.decls[id].form, Form::Enum | Form::Body(_))
                })
            }
            _ => false,
        }
    }

    /// A parameter of a method: a method only looks at what it gets.
    fn looked_at(&self, ty: &Type) -> Result<String, String> {
        let owned = self.owned(ty)?;
        Ok(if self.is_copy(ty) {
            owned
        } else {
            format!("&{owned}")
        })
    }

    /// The type parameters of a class, interface or method with their
    /// bounds.
    pub fn params(
        &self,
        params: &[String],
        bounds: &[TypeBound],
    ) -> Result<Vec<(String, String)>, String> {
        params
            .iter()
            .map(|p| {
                let mut bound = "jvm::Object".to_string();
                for ty in bounds
                    .iter()
                    .filter(|b| b.name == *p)
                    .flat_map(|b| &b.bounds)
                {
                    match ty {
                        Type::Named { .. } => {
                            let _ = write!(bound, " + Into<{}>", self.owned(ty)?);
                        }
                        // Every object answers `compare_to`.
                        Type::Runtime { name, .. } if name == "java.lang.Comparable" => {}
                        Type::Runtime { name, .. } if name == "java.lang.Object" => {}
                        Type::Runtime { name, .. } if name == "java.lang.Enum" => {
                            bound = "jvm::Enum".into();
                        }
                        Type::Runtime { name, .. } => {
                            return Err(format!("a type parameter that extends {name}"));
                        }
                        Type::TypeParam { name } => {
                            let _ = write!(bound, " + Into<{}>", type_param(name));
                        }
                        other => return Err(format!("a type parameter that extends {other:?}")),
                    }
                }
                Ok((type_param(p), bound))
            })
            .collect()
    }

    /// The type parameters of a declaration.
    pub fn generics(&self, id: Id) -> Result<Vec<(String, String)>, String> {
        let decl = &self.decls[id];
        self.params(decl.type_params(), &decl.jvm.type_bounds)
    }

    /// A method, or a constructor when `keeps` its arguments: those go into
    /// the object. `before` are parameters of the rules' own.
    pub fn signature(
        &self,
        f: &Function,
        keeps: bool,
        returns: Option<&str>,
        before: Vec<(String, String)>,
    ) -> Result<Sig, String> {
        let bounds = f.jvm.as_ref().map_or(&[][..], |j| &j.type_bounds);
        let mut generics = self.params(&f.type_params, bounds)?;
        let mut params = before;
        for Param { name, ty, .. } in &f.params {
            let (ty, extra) = self.wildcards(ty, generics.len())?;
            generics.extend(extra);
            let text = if keeps {
                self.owned(&ty)?
            } else {
                self.looked_at(&ty)?
            };
            let taken = |n: &str| params.iter().any(|(p, _)| p == n);
            params.push((names::unique(naming::value(name), taken), text));
        }
        Ok(Sig {
            generics: angle(&generics, true),
            params,
            returns: match returns {
                Some(text) => text.to_string(),
                None => self.owned(&f.returns)?,
            },
            raises: !f.raises.is_empty(),
        })
    }

    /// `List<? extends Shape>` takes a list of any class below: a type
    /// parameter of its own. So does `List<?>`. Everywhere else a wildcard
    /// is its bound.
    fn wildcards(&self, ty: &Type, from: usize) -> Result<(Type, Vec<(String, String)>), String> {
        let (nullable, inner) = match ty {
            Type::JvmNullable { target } => (true, &**target),
            other => (false, other),
        };
        let Type::Runtime { name, args } = inner else {
            return Ok((ty.clone(), Vec::new()));
        };
        if library::function_arity(name).is_some() || name == "java.util.Comparator" {
            return Ok((ty.clone(), Vec::new()));
        }
        let mut extra = Vec::new();
        let mut open = Vec::new();
        for arg in args {
            let bound = match arg {
                Type::JvmWildcard { target: None, .. } => Some("jvm::Object".to_string()),
                Type::JvmWildcard {
                    bound: WildcardBound::Extends,
                    target: Some(target),
                } => match &**target {
                    Type::Runtime { name, .. } if name == "java.lang.Object" => {
                        Some("jvm::Object".into())
                    }
                    Type::Named { .. } => {
                        let (id, _) = self
                            .decls
                            .named(target)
                            .ok_or("a type without a declaration")?;
                        let narrow =
                            !self.decls[id].subs.is_empty() || self.decls[id].form == Form::Open;
                        let into = format!("jvm::Object + Into<{}>", self.owned(target)?);
                        narrow.then_some(into)
                    }
                    _ => None,
                },
                _ => None,
            };
            open.push(match bound {
                Some(bound) => {
                    let name = format!("W{}", from + extra.len());
                    extra.push((name.clone(), bound));
                    Type::TypeParam { name }
                }
                None => arg.clone(),
            });
        }
        let open = Type::Runtime {
            name: name.clone(),
            args: open,
        };
        let open = match nullable {
            true => Type::JvmNullable {
                target: Box::new(open),
            },
            false => open,
        };
        Ok((open, extra))
    }

    /// `expr`, of type `from`, as a `to`.
    pub fn convert(&self, expr: &str, from: &Type, to: &Type) -> Result<String, String> {
        fn inside(ty: &Type) -> Option<&Type> {
            match ty {
                Type::JvmNullable { target } => Some(target),
                _ => None,
            }
        }
        match (inside(from), inside(to)) {
            // `T?` of a class with a `String?` for its `T` is an `Option` in
            // an `Option`, and both are the one `null`.
            (Some(a), Some(b)) if inside(a).is_some() && inside(b).is_none() => {
                return self.convert(&format!("{expr}.flatten()"), a, to);
            }
            (Some(a), Some(b)) if inside(a).is_none() && inside(b).is_some() => {
                return Ok(format!("{}.map(Some)", self.convert(expr, from, b)?));
            }
            (Some(a), Some(b)) => {
                let one = self.convert("x", a, b)?;
                return Ok(match one == "x" {
                    true => expr.to_string(),
                    false => format!("{expr}.map(|x| {one})"),
                });
            }
            (None, Some(b)) => return Ok(format!("Some({})", self.convert(expr, from, b)?)),
            (Some(_), None) => {
                return Err("a method that may give null for one that never does".into());
            }
            (None, None) => {}
        }
        Ok(match (from, to) {
            // Type parameters of two methods that override each other.
            (Type::TypeParam { .. }, Type::TypeParam { .. }) => expr.to_string(),
            (_, Type::Runtime { name, .. }) if name == "java.lang.Object" => {
                match self.owned(from)? == "jvm::V" {
                    true => expr.to_string(),
                    false => format!("jvm::v(&{expr})"),
                }
            }
            _ => match (self.owned(from)?, self.owned(to)?) {
                (from, to) if from == to => expr.to_string(),
                (from, to) if differ_in_null(&from, &to) => {
                    return Err(format!(
                        "a method that gives a {from} for one that gives a {to}"
                    ));
                }
                _ => format!("{expr}.into()"),
            },
        })
    }

    /// The call of a method that gives a `from`, where a `to` is wanted.
    pub fn answer(
        &self,
        call: &str,
        from: (&Type, bool),
        to: (&Type, bool),
    ) -> Result<String, String> {
        let plain = self.convert("x", from.0, to.0)? == "x";
        Ok(match (from.1, to.1) {
            (true, true) if plain => call.to_string(),
            (true, true) => format!("{call}.map(|x| {})", self.convert("x", from.0, to.0)?),
            (true, false) => self.convert(&format!("{call}.or_throw()"), from.0, to.0)?,
            (false, true) if *from.0 == Type::Void => format!("{{\n    {call};\n    Ok(())\n}}"),
            (false, true) => format!("Ok({})", self.convert(call, from.0, to.0)?),
            (false, false) => self.convert(call, from.0, to.0)?,
        })
    }
}

/// Whether two types, as Rust writes them, differ only in what may be `null`
/// in them: a `List<Option<JString>>` cannot be had from a `List<JString>`.
pub(super) fn differ_in_null(one: &str, other: &str) -> bool {
    fn without_options(ty: &str) -> String {
        let mut plain = String::new();
        let mut options = Vec::new();
        for part in ty.split_inclusive(['<', '>']) {
            let option = part.strip_suffix("Option<");
            let option = option.filter(|before| !before.ends_with(char::is_alphanumeric));
            match (option, part.strip_suffix('>')) {
                (Some(before), _) => {
                    plain.push_str(before);
                    options.push(true);
                }
                (_, Some(before)) if options.pop() == Some(true) => plain.push_str(before),
                _ => {
                    plain.push_str(part);
                    if part.ends_with('<') {
                        options.push(false);
                    }
                }
            }
        }
        plain
    }
    one != other && without_options(one) == without_options(other)
}

/// `<A: jvm::Object, B: jvm::Object>`, or `<A, B>` without the bounds.
pub(super) fn angle(params: &[(String, String)], bounds: bool) -> String {
    if params.is_empty() {
        return String::new();
    }
    let one = |(name, bound): &(String, String)| match bounds {
        true => format!("{name}: {bound}"),
        false => name.clone(),
    };
    format!(
        "<{}>",
        params.iter().map(one).collect::<Vec<_>>().join(", ")
    )
}

pub(super) fn type_param(name: &str) -> String {
    let plain = names::is_word(name)
        && name.starts_with(char::is_uppercase)
        && !RESERVED_TYPE_NAMES.contains(&name);
    if plain {
        name.to_string()
    } else {
        format!("{}Type", names::pascal(name))
    }
}

/// What a field of the type has before anything gives it a value; `None` for
/// `null` where the type says that it never is.
pub(super) fn default_value(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::JvmInt { .. } | Type::JvmChar => Some("0"),
        Type::JvmFloat { .. } => Some("0.0"),
        Type::Boolean => Some("false"),
        Type::JvmNullable { .. } => Some("None"),
        _ => None,
    }
}

/// The value of a literal written where a `ty` is wanted; `None` for any
/// other expression.
pub(super) fn literal(ty: &Type, tokens: &[source::Token]) -> Option<String> {
    let (negative, one) = match tokens {
        [one] => ("", one),
        [minus, one] if minus.is("-") => ("-", one),
        _ => return None,
    };
    if one.is("null") {
        return matches!(ty, Type::JvmNullable { .. }).then(|| "None".into());
    }
    let ty = match ty {
        Type::JvmNullable { target } => {
            return literal(target, tokens).map(|x| format!("Some({x})"));
        }
        Type::JvmBoxed { of } => of,
        other => other,
    };
    let number = one.text.replace('_', "");
    match (ty, one.kind) {
        (Type::Boolean, source::Kind::Word) => {
            (negative.is_empty() && matches!(one.text, "true" | "false")).then(|| one.text.into())
        }
        (Type::String, source::Kind::Text) => {
            source::text_of(one.text).map(|text| format!("{text:?}.into()"))
        }
        (Type::JvmInt { bits }, source::Kind::Number) => {
            integer(negative, number.trim_end_matches(['l', 'L']), *bits).map(|x| x.to_string())
        }
        (Type::JvmFloat { bits: 64 }, source::Kind::Number) => {
            // An `int` first where it is written as one: `010` is 8, and
            // `-0` is no negative zero.
            let value = if number.bytes().all(|b| b.is_ascii_digit()) {
                integer(negative, &number, 32)? as f64
            } else {
                let digits = number.trim_end_matches(['d', 'D']);
                format!("{negative}{digits}").parse().ok()?
            };
            value.is_finite().then(|| format!("{value:?}"))
        }
        _ => None,
    }
}

/// The value of a decimal integer that fits. `010` is octal and `0x` may be
/// negative: the model reads those.
fn integer(negative: &str, digits: &str, bits: u8) -> Option<i128> {
    let plain = digits == "0" || !digits.starts_with('0');
    let value: i128 = format!("{negative}{digits}").parse().ok()?;
    let limit = 1i128 << (bits - 1);
    (plain && (-limit..limit).contains(&value)).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_is_a_value_of_its_type() {
        let show = |ty: &Type, java: &str| literal(ty, &source::tokens(java, 1));
        let int = Type::JvmInt { bits: 32 };
        for (java, rust) in [
            ("0", Some("0")),
            ("1_000", Some("1000")),
            ("-2147483648", Some("-2147483648")),
            ("2147483648", None),
            ("010", None),
            ("0x10", None),
            ("1 + 1", None),
            ("ONE", None),
            ("'a'", None),
        ] {
            assert_eq!(show(&int, java).as_deref(), rust, "{java}");
        }
        assert_eq!(show(&Type::JvmInt { bits: 64 }, "5L").unwrap(), "5");
        let double = Type::JvmFloat { bits: 64 };
        for (java, rust) in [
            ("1", Some("1.0")),
            ("-1.50e3d", Some("-1500.0")),
            ("1e999", None),
            // An `int` that becomes a `double`: octal with a 0 before it, and
            // there is no `-0` of those.
            ("010", None),
            ("0100", None),
            ("0_10", None),
            ("-010", None),
            ("00", None),
            ("0x10", None),
            ("0", Some("0.0")),
            ("-0", Some("0.0")),
            ("1_000", Some("1000.0")),
            // These are decimal whatever they start with.
            ("010d", Some("10.0")),
            ("010.5", Some("10.5")),
            ("010e1", Some("100.0")),
            ("0.5", Some("0.5")),
            ("-0.0", Some("-0.0")),
            ("-0d", Some("-0.0")),
        ] {
            assert_eq!(show(&double, java).as_deref(), rust, "{java}");
        }
        // A `float` rounds the decimal once, not by way of a `double`.
        assert_eq!(show(&Type::JvmFloat { bits: 32 }, "0.1f"), None);
        assert_eq!(
            show(&Type::String, r#""a\"b""#).unwrap(),
            r#""a\"b".into()"#
        );
        assert_eq!(show(&Type::Boolean, "true").unwrap(), "true");
        assert_eq!(show(&Type::String, "null"), None);
        let nullable = Type::JvmNullable {
            target: Box::new(Type::String),
        };
        assert_eq!(show(&nullable, "null").unwrap(), "None");
        assert_eq!(show(&nullable, r#""x""#).unwrap(), r#"Some("x".into())"#);
        let boxed = Type::JvmBoxed { of: Box::new(int) };
        assert_eq!(show(&boxed, "7").unwrap(), "7");
    }

    #[test]
    fn a_type_parameter_keeps_a_plain_name() {
        for (java, rust) in [
            ("T", "T"),
            ("KEY", "KEY"),
            ("t", "TType"),
            ("Vec", "VecType"),
            ("$T", "TType"),
        ] {
            assert_eq!(type_param(java), rust);
        }
    }
}
