//! Interfaces that stand for objects of the program's classes (issue
//! #157).
//!
//! `interface Sink { write(line: string): void }`, where the program gives
//! an object of `class Memory` for a `Sink`, is a trait. A value of it is
//! `Rc<dyn Sink>`: a copy of it is another name for the same object, as in
//! JavaScript, so a type that holds one can still be `Clone`
//! ([`RTy::Trait`]). The class keeps its methods as they are; its `impl`,
//! written here, calls them and makes up for what they lack of the
//! trait's signature: a parameter the class leaves out, an error it cannot
//! throw. A property is a method that gives the class's field.
//!
//! What cannot be made up for refuses the interface with the reason.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::rc::Rc;

use super::{Decl, DeclBody, Declared, RTy, Types, cut, on_the_way};
use crate::ir::{self, Item, Type};
use crate::skeleton::{method_names, names, returns_class, ts_method_name};
use crate::text::escape_controls;

/// How many classes the comment on a trait names.
const SHOWN: usize = 6;

/// A parameter in Rust.
pub struct ParamForm {
    pub name: String,
    /// Its type, without the `Option` of one the caller may leave out.
    pub ty: RTy,
    /// As the function takes it, without that `Option`.
    inner: String,
    /// The caller may leave it out.
    optional: bool,
}

impl ParamForm {
    pub fn code(&self) -> String {
        if self.optional {
            format!("Option<{}>", self.inner)
        } else {
            self.inner.clone()
        }
    }
}

/// What a function takes and gives back in Rust.
pub struct FunctionForm {
    pub params: Vec<ParamForm>,
    /// The owned type; `()` for nothing, and where it was not asked for.
    pub returns: String,
    pub throws: bool,
}

impl FunctionForm {
    /// The parameters after a receiver.
    fn after_self(&self) -> String {
        (self.params.iter())
            .map(|p| format!(", {}: {}", p.name, p.code()))
            .collect()
    }

    /// The parameters.
    pub fn listed(&self) -> String {
        let params: Vec<String> = (self.params.iter())
            .map(|p| format!("{}: {}", p.name, p.code()))
            .collect();
        params.join(", ")
    }

    /// The signature of a constructor.
    pub fn constructor(&self) -> String {
        let made = match self.throws {
            true => "Result<Self, Exception>",
            false => "Self",
        };
        format!("pub fn new({}) -> {made}", self.listed())
    }

    /// ` -> T`, with the `Result` of a function that throws.
    pub fn arrow(&self) -> String {
        match (self.throws, self.returns.as_str()) {
            (true, returns) => format!(" -> Result<{returns}, Exception>"),
            (false, "()") => String::new(),
            (false, returns) => format!(" -> {returns}"),
        }
    }
}

/// Whether using an object by the interface may change it.
pub(super) fn is_mutable(interface: &ir::Interface, objects: &ir::ClassObjects) -> bool {
    !objects.changed.is_empty() || interface.methods.iter().any(|m| m.mutates_this)
}

/// The type of a value of `interface`, whose trait is `path`.
///
/// `&mut dyn Sink` borrows the object for the whole call, and the object
/// in a `RefCell` cannot be borrowed twice: where a function does more than
/// use its parameter, that would stop a program that goes on in TypeScript.
pub(super) fn value_type(interface: &ir::Interface, path: String) -> Result<RTy, String> {
    let objects = interface.objects.as_ref();
    let mutable = objects.is_some_and(|o| is_mutable(interface, o));
    match objects.and_then(|o| o.lent.as_deref()) {
        Some(place) if mutable => Err(format!(
            "interface {}: 다른 이름도 가진 객체를 부르는 동안 내내 빌려주는 자리가 있음({place})",
            interface.name
        )),
        _ => Ok(RTy::Trait { path, mutable }),
    }
}

/// A property a trait gives by value: nothing can be changed in it.
fn by_value(ty: &RTy) -> bool {
    match ty {
        RTy::Str => true,
        RTy::Option(t, _) => by_value(t),
        other => other.is_copy(),
    }
}

/// Whether `ty` holds an object type without a name, which is a struct of
/// the module it is written in.
fn has_unnamed(ty: &Type) -> bool {
    let mut found = false;
    ir::walk_type(ty, &mut |t| {
        found |= matches!(t, Type::Object { .. } | Type::Intersection { .. });
    });
    found
}

/// The names of a trait's methods: a property's first, then the methods'.
fn member_names(interface: &ir::Interface) -> (Vec<String>, Vec<String>) {
    let mut taken = BTreeSet::new();
    let mut take = |name: String, also: bool| {
        let name = names::unique(name, |n| {
            taken.contains(n) || also && taken.contains(&changing(n))
        });
        if also {
            taken.insert(changing(&name));
        }
        taken.insert(name.clone());
        name
    };
    let fields = (interface.fields.iter())
        .map(|f| take(names::value(names::snake(&f.name)), true))
        .collect();
    let methods = (interface.methods.iter())
        .map(|m| take(ts_method_name(&m.function.name), false))
        .collect();
    (fields, methods)
}

/// The method that gives a property to change.
fn changing(name: &str) -> String {
    format!("{}_mut", names::bare(name))
}

/// A type in a member of the trait of an interface, or in the member of a
/// class that an `impl` of it calls.
pub(super) struct TraitName {
    /// (Rust module, Rust name) of the interface.
    pub of: Rc<(String, String)>,
    /// The steps from it to the member, as a reason has them: `interface
    /// Shape`, `메서드 grow`.
    steps: Vec<Rc<str>>,
    /// Where in the member: `매개변수 by: `.
    place: String,
    /// The Rust text of the type and the module it is written in.
    pub text: String,
    pub module: String,
}

impl TraitName {
    /// Why the interface is refused when the type is, for `reason`: what
    /// [`Types::close_traits`] would say.
    pub fn reason(&self, reason: &str) -> String {
        let reason = format!("{}{reason}", self.place);
        (self.steps.iter().rev()).fold(reason, |reason, step| on_the_way(step, &reason))
    }
}

impl<'p> Types<'p> {
    /// Keeps the types in `form`, the parts of the method `f` in the code of
    /// `module`, for [`Types::trait_names`].
    fn note_names(
        &mut self,
        of: &Rc<(String, String)>,
        steps: &[Rc<str>],
        f: &ir::Function,
        form: &FunctionForm,
        module: &str,
    ) {
        let params = (f.params.iter().zip(&form.params)).map(|(p, form)| {
            let place = if p.rest {
                String::new()
            } else {
                format!("매개변수 {}: ", p.name)
            };
            (place, form.ty.owned())
        });
        let returns = ("반환 타입: ".to_string(), form.returns.clone());
        for (place, text) in params.chain([returns]) {
            self.trait_names.push(TraitName {
                of: of.clone(),
                steps: steps.to_vec(),
                place,
                text,
                module: module.to_string(),
            });
        }
    }

    /// The parameters and the return type of `f` in the code of `module`.
    /// Without `returns`, the return type is left out (a constructor's).
    pub fn function_form(
        &mut self,
        f: &ir::Function,
        file: &str,
        module: &str,
        returns: bool,
    ) -> Result<FunctionForm, String> {
        if !f.type_params.is_empty() {
            return Err(format!(
                "제네릭 함수(타입 매개변수 {}의 제약은 중간 표현에 없음)",
                f.type_params.join(", ")
            ));
        }
        // An `async` function of TypeScript is a plain one (issue #269): the
        // frontend stops where something would go on beside it.
        if f.is_async && self.python {
            return Err("async 함수".into());
        }
        let hint = names::pascal(&f.name);
        let mut params: Vec<ParamForm> = Vec::new();
        for p in &f.params {
            let (ty, inner) = if p.rest {
                match &p.ty {
                    Type::Array { element } => {
                        let elem = self.value(element, file, module, &hint)?;
                        let slice = format!("&[{}]", elem.owned());
                        (RTy::Vec(Box::new(elem)), slice)
                    }
                    other => {
                        return Err(format!(
                            "배열이 아닌 나머지 매개변수({})",
                            super::describe(other)
                        ));
                    }
                }
            } else {
                let hint = format!("{hint}{}", names::pascal(&p.name));
                let ty = self
                    .value(&p.ty, file, module, &hint)
                    .map_err(|e| format!("매개변수 {}: {e}", p.name))?;
                let inner = match &ty {
                    RTy::Json => "&impl serde::Serialize".to_string(),
                    other if p.kept => other.owned(),
                    other => other.param(p.mutated),
                };
                (ty, inner)
            };
            let optional =
                !p.rest && (p.optional || p.default.is_some()) && !matches!(ty, RTy::Option(..));
            let name = names::unique(names::value(names::snake(&p.name)), |n| {
                params.iter().any(|p| p.name == n)
            });
            params.push(ParamForm {
                name,
                ty,
                inner,
                optional,
            });
        }
        let returns = if returns {
            let ty = self
                .value(&f.returns, file, module, &hint)
                .map_err(|e| format!("반환 타입: {e}"))?;
            if matches!(ty, RTy::Json) {
                return Err("반환 타입이 unknown/any".into());
            }
            ty.owned()
        } else {
            "()".into()
        };
        Ok(FunctionForm {
            params,
            returns,
            throws: f.throws,
        })
    }

    /// Writes the trait of every interface with [`ir::Interface::objects`]
    /// and an `impl` of it for each of its classes. Gives back those the
    /// rules cannot write, by (Rust module, Rust name), with the reasons.
    pub(super) fn close_traits(&mut self) -> Vec<((String, String), String)> {
        let program = self.program;
        let mut refused = Vec::new();
        for module in &program.modules {
            for item in &module.items {
                let Item::Interface(interface) = item else {
                    continue;
                };
                let Some(objects) = &interface.objects else {
                    continue;
                };
                let key = (module.file.clone(), interface.name.clone());
                let declared = self.declared[&key].clone();
                if !matches!(declared.result, Some(Ok(_))) {
                    continue;
                }
                match self.trait_code(&module.file, &declared, interface, objects) {
                    Ok(codes) => {
                        for (module, code) in codes {
                            self.decls.entry(module).or_default().push(Decl {
                                name: String::new(),
                                type_params: Vec::new(),
                                bounded: Vec::new(),
                                plain: true,
                                reads: false,
                                body: DeclBody::Text(code),
                            });
                        }
                    }
                    Err(reason) => refused.push((
                        (declared.module, declared.name),
                        on_the_way(&format!("interface {}", interface.name), &reason),
                    )),
                }
            }
        }
        refused
    }

    /// The trait and the `impl` for each class, each with its module.
    fn trait_code(
        &mut self,
        file: &str,
        declared: &Declared,
        interface: &'p ir::Interface,
        objects: &'p ir::ClassObjects,
    ) -> Result<Vec<(String, String)>, String> {
        let module = &declared.module;
        let (fields, methods) = member_names(interface);
        let mut members = String::new();
        let of = Rc::new((module.clone(), declared.name.clone()));
        let step: Rc<str> = format!("interface {}", interface.name).into();
        for (field, name) in interface.fields.iter().zip(&fields) {
            let ty = self.property(field, file, module, &interface.name)?;
            self.trait_names.push(TraitName {
                of: of.clone(),
                steps: vec![step.clone(), format!("필드 {}", field.name).into()],
                place: String::new(),
                text: ty.owned(),
                module: module.clone(),
            });
            let changes = objects.changed.contains(&field.name);
            for (head, _) in property_methods(name, &ty, "", changes) {
                let _ = writeln!(members, "    {head};");
            }
        }
        for (method, name) in interface.methods.iter().zip(&methods) {
            let form = self
                .function_form(&method.function, file, module, true)
                .map_err(|e| on_the_way(&format!("메서드 {}", method.function.name), &e))?;
            if form.params.iter().any(|p| matches!(p.ty, RTy::Json)) {
                return Err(format!(
                    "메서드 {}: 타입이 unknown/any인 매개변수",
                    method.function.name
                ));
            }
            let member = format!("메서드 {}", method.function.name);
            let steps = [step.clone(), member.into()];
            self.note_names(&of, &steps, &method.function, &form, module);
            let _ = writeln!(members, "    {};", method_head(method, name, &form));
        }
        let rust = &declared.name;
        let mut codes = vec![(
            module.clone(),
            format!(
                "{}pub trait {rust} {{\n{members}}}\n",
                trait_comment(rust, interface, objects)
            ),
        )];
        for class in &objects.classes {
            let code = self
                .trait_impl(file, declared, interface, objects, class, (&of, &step))
                .map_err(|e| on_the_way(&format!("클래스 {}", class.name), &e))?;
            codes.push(code);
        }
        Ok(codes)
    }

    /// The Rust type of a property, `Option` of one that may be missing.
    fn property(
        &mut self,
        field: &'p ir::Field,
        file: &str,
        module: &str,
        owner: &str,
    ) -> Result<RTy, String> {
        let hint = format!("{}{}", names::pascal(owner), names::pascal(&field.name));
        let ty = self
            .value(&field.ty, file, module, &hint)
            .map_err(|e| on_the_way(&format!("필드 {}", field.name), &e))?;
        Ok(match ty {
            RTy::Option(..) => ty,
            other if field.optional => RTy::Option(Box::new(other), true),
            other => other,
        })
    }

    fn trait_impl(
        &mut self,
        file: &str,
        declared: &Declared,
        interface: &'p ir::Interface,
        objects: &'p ir::ClassObjects,
        class_ref: &'p ir::ClassRef,
        (of, first): (&Rc<(String, String)>, &Rc<str>),
    ) -> Result<(String, String), String> {
        let key = (class_ref.file.clone(), class_ref.name.clone());
        let Some(Item::Class(class)) = self.program.item(&key.0, &key.1) else {
            return Err("클래스 선언을 찾지 못함".into());
        };
        let home = self.declared[&key].clone();
        if let Some(Err(reason)) = &home.result {
            return Err(reason.clone());
        }
        // An unnamed object type is a struct of its own in each module.
        let apart = home.module != declared.module;
        let unnamed = |ty: &Type| apart && has_unnamed(ty);
        let (fields, methods) = member_names(interface);
        let mut members = String::new();
        for (field, name) in interface.fields.iter().zip(&fields) {
            let step = format!("필드 {}", field.name);
            if unnamed(&field.ty) {
                return Err(format!("{step}: 다른 파일에 있는 이름 없는 객체 타입"));
            }
            let ty = self.property(field, file, &home.module, &interface.name)?;
            let changes = objects.changed.contains(&field.name);
            let value = self
                .class_property(class, &home, field, &ty, changes)
                .map_err(|e| on_the_way(&step, &e))?;
            for (head, body) in property_methods(name, &ty, &value, changes) {
                let _ = writeln!(members, "    {head} {{\n        {body}\n    }}");
            }
        }
        let own_names = method_names(class, false);
        let second: Rc<str> = format!("클래스 {}", class.name).into();
        for (method, name) in interface.methods.iter().zip(&methods) {
            let f = &method.function;
            let step = format!("메서드 {}", f.name);
            let found = (class.methods.iter().zip(&own_names))
                .find(|(m, _)| m.function.name == f.name && !m.is_static && m.accessor.is_none());
            let Some((own, own_name)) = found else {
                return Err(format!("{step}이(가) 없음"));
            };
            let types = |f: &'p ir::Function| {
                (f.params.iter().map(|p| &p.ty)).chain(std::iter::once(&f.returns))
            };
            if types(f).any(unnamed) {
                return Err(format!("{step}: 다른 파일에 있는 이름 없는 객체 타입"));
            }
            let form = self
                .function_form(f, file, &home.module, true)
                .map_err(|e| on_the_way(&step, &e))?;
            let own_form = self
                .function_form(&own.function, &class_ref.file, &home.module, true)
                .map_err(|e| on_the_way(&step, &e))?;
            let steps = [first.clone(), second.clone(), step.as_str().into()];
            self.note_names(of, &steps, &own.function, &own_form, &home.module);
            let borrows = own.returns_this
                || own.mutates_this && returns_class(self.program, &own.function.returns);
            let path = format!("{}::{own_name}", home.name);
            let body =
                delegate(&form, &own_form, &path, borrows).map_err(|e| on_the_way(&step, &e))?;
            let _ = writeln!(
                members,
                "    {} {{\n        {body}\n    }}",
                method_head(method, name, &form)
            );
        }
        let path = if apart {
            format!("crate::{}::{}", declared.module, declared.name)
        } else {
            declared.name.clone()
        };
        let code = format!("impl {path} for {} {{\n{members}}}\n", home.name);
        Ok((home.module, code))
    }

    /// How `class` gives a property of an interface: `self.name` of a
    /// field, `Class::name(self)` of a getter.
    fn class_property(
        &mut self,
        class: &'p ir::Class,
        home: &Declared,
        field: &ir::Field,
        ty: &RTy,
        changes: bool,
    ) -> Result<String, String> {
        let differs = |own: &str| {
            let (own, wanted) = (cut(own, 100), cut(&ty.owned(), 100));
            format!("클래스의 타입 {own}이(가) interface의 {wanted}과(와) 다름")
        };
        let mut own = class.fields.iter().filter(|f| !f.is_static);
        if own.any(|f| f.name == field.name) {
            let all = &self.class_fields[&(home.module.clone(), home.name.clone())];
            let own = all.iter().find(|f| f.ts_name == field.name);
            let own = own.expect("a field of the class");
            let (rust_name, own_ty) = (&own.rust_name, &own.ty);
            if own_ty.owned() != ty.owned() {
                return Err(differs(&own_ty.owned()));
            }
            // A `Box` may close a circle there, and the types differ then.
            if !by_value(ty) && self.reaches(&field.ty, &class.name) {
                return Err("클래스 자신에 닿는 타입".into());
            }
            return Ok(format!("self.{rust_name}"));
        }
        let names = method_names(class, false);
        let getter = (class.methods.iter().zip(&names)).find(|(m, _)| {
            m.function.name == field.name && !m.is_static && m.accessor == Some(ir::Accessor::Get)
        });
        let Some((getter, name)) = getter else {
            return Err("클래스에 없음".into());
        };
        let f = &getter.function;
        if changes || getter.mutates_this || f.throws || !by_value(ty) {
            return Err("값을 바꾸거나 던지거나 객체를 주는 getter".into());
        }
        let file = (self.declared.iter())
            .find(|(_, d)| d.module == home.module && d.name == home.name)
            .map(|((file, _), _)| file.clone())
            .unwrap_or_default();
        let form = self.function_form(f, &file, &home.module, true)?;
        if form.returns != ty.owned() {
            return Err(differs(&form.returns));
        }
        Ok(format!("{}::{name}(self)", home.name))
    }

    /// Whether `ty` names the class `name`, straight or through the fields
    /// of what it names. By the name alone, which errs towards yes.
    fn reaches(&self, ty: &Type, name: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut open = Vec::new();
        let named = |ty: &Type, open: &mut Vec<(String, String)>| {
            ir::walk_type(ty, &mut |t| {
                if let Type::Named { name, file, .. } = t {
                    open.push((file.clone(), name.clone()));
                }
            });
        };
        named(ty, &mut open);
        while let Some(key) = open.pop() {
            if key.1 == name {
                return true;
            }
            if !seen.insert(key.clone()) {
                continue;
            }
            match self.program.item(&key.0, &key.1) {
                Some(Item::Class(c)) => c.fields.iter().for_each(|f| named(&f.ty, &mut open)),
                Some(Item::Interface(i)) if i.objects.is_none() => {
                    i.fields.iter().for_each(|f| named(&f.ty, &mut open));
                }
                Some(Item::TypeAlias(a)) => named(&a.ty, &mut open),
                _ => {}
            }
        }
        false
    }
}

/// The methods that give a property, each with its body: `value` is the
/// expression for it.
fn property_methods(name: &str, ty: &RTy, value: &str, changes: bool) -> Vec<(String, String)> {
    let owned = ty.owned();
    let mut all = vec![if !by_value(ty) {
        (format!("fn {name}(&self) -> &{owned}"), format!("&{value}"))
    } else {
        let copied = ty.is_copy() || value.ends_with("(self)");
        let clone = if copied { "" } else { ".clone()" };
        (
            format!("fn {name}(&self) -> {owned}"),
            format!("{value}{clone}"),
        )
    }];
    if changes {
        all.push((
            format!("fn {}(&mut self) -> &mut {owned}", changing(name)),
            format!("&mut {value}"),
        ));
    }
    all
}

fn method_head(method: &ir::Method, name: &str, form: &FunctionForm) -> String {
    let receiver = if method.mutates_this {
        "&mut self"
    } else {
        "&self"
    };
    format!("fn {name}({receiver}{}){}", form.after_self(), form.arrow())
}

/// The body of a trait's method that calls the class's own: `Memory::write(
/// self, line)`. `borrows`: that one gives a part of the object back.
fn delegate(
    of_trait: &FunctionForm,
    own: &FunctionForm,
    path: &str,
    borrows: bool,
) -> Result<String, String> {
    let mut args = String::from("self");
    for (i, p) in own.params.iter().enumerate() {
        let arg = match of_trait.params.get(i) {
            None if p.optional => "None".to_string(),
            None => return Err(format!("interface에 없는 매개변수 {}", p.name)),
            Some(given) if given.code() == p.code() => given.name.clone(),
            Some(given) if !given.optional && p.optional && given.inner == p.inner => {
                format!("Some({})", given.name)
            }
            // `&mut T` where the class only reads.
            Some(given)
                if given.ty == p.ty
                    && !given.optional
                    && !p.optional
                    && !matches!(p.ty, RTy::Option(..))
                    && given.inner.starts_with("&mut ")
                    && p.inner.starts_with('&') =>
            {
                given.name.clone()
            }
            Some(given) => {
                return Err(format!(
                    "매개변수 {}: 클래스의 타입 {}이(가) interface의 {}과(와) 다름",
                    p.name,
                    cut(&p.code(), 100),
                    cut(&given.code(), 100)
                ));
            }
        };
        args.push_str(", ");
        args.push_str(&arg);
    }
    let call = format!("{path}({args})");
    let nothing = of_trait.returns == "()";
    let same = of_trait.returns == own.returns && !borrows;
    if !same && !nothing {
        return Err(if borrows {
            "객체의 일부를 돌려주는 메서드".into()
        } else {
            format!(
                "클래스의 반환 타입 {}이(가) interface의 {}과(와) 다름",
                cut(&own.returns, 100),
                cut(&of_trait.returns, 100)
            )
        });
    }
    match (of_trait.throws, own.throws) {
        (true, true) if same => Ok(call),
        (true, true) => Ok(format!("{call}.map(|_| ())")),
        (true, false) if nothing => Ok(format!("{call};\n        Ok(())")),
        (true, false) => Ok(format!("Ok({call})")),
        (false, false) if same => Ok(call),
        (false, false) => Ok(format!("{call};")),
        (false, true) => Err("클래스의 메서드만 던짐".into()),
    }
}

/// What the comment on a trait says: the classes, and how a value of it is
/// made and used.
fn trait_comment(rust: &str, interface: &ir::Interface, objects: &ir::ClassObjects) -> String {
    let mut classes: Vec<String> = (objects.classes.iter().take(SHOWN))
        .map(|c| format!("`{}`", escape_controls(&c.name)))
        .collect();
    if objects.classes.len() > SHOWN {
        classes.push(format!("{} more", objects.classes.len() - SHOWN));
    }
    let head = format!(
        "/// TypeScript `interface {}`, for objects of {}.\n",
        escape_controls(&interface.name),
        classes.join(", ")
    );
    if is_mutable(interface, objects) {
        format!(
            "{head}/// A value is `Rc<std::cell::RefCell<dyn {rust}>>`, made with\n/// `Rc::new(std::cell::RefCell::new(object))`; `Rc::clone` gives the same\n/// object, never a copy. Use it with `.borrow()`, or `.borrow_mut()` for\n/// `&mut self`, one call at a time. Compute its arguments in a `let` before\n/// it: they may use the same object.\n"
        )
    } else {
        format!(
            "{head}/// A value is `Rc<dyn {rust}>`, made with `Rc::new(object)`;\n/// `Rc::clone` gives the same object, never a copy.\n"
        )
    }
}
