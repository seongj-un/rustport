//! What of the runtime the bodies of a program need, for the outline of the
//! runtime in a prompt (`fill::runtime_java`).

use std::collections::BTreeSet;

use crate::ir::Program;

use super::decls::Decls;
use super::library;
use super::source::{Kind, Token};

/// The part of the runtime that stands for the JDK a program uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Used {
    pub functions: BTreeSet<Function>,
    /// The types of the values: `List`, `BufferedReader`.
    pub types: BTreeSet<String>,
}

/// A function of the runtime.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Function {
    /// The file of `src/jvm/` that has it (`mod` is `src/jvm.rs`): `list`.
    /// That of `ArrayList` may only write what a `List` calls.
    pub file: &'static str,
    /// `remove_at`.
    pub name: String,
    /// The type of the object it is called on, if the runtime has one.
    pub of: Option<String>,
}

/// From the JDK members the program uses and the JDK types its files import
/// or name. A type that is only named (`for (Map.Entry<..> e : ..)`) is of
/// use too: the members say nothing about a local variable no method is
/// called on, and `import java.util.*;` says no type.
pub(super) fn used(program: &Program, decls: &Decls) -> Used {
    let mut used = Used::default();
    for member in &program.library_calls {
        let one = of_member(member);
        used.functions.extend(one.functions);
        used.types.extend(one.types);
    }
    for import in program.modules.iter().flat_map(|m| &m.imports) {
        used.types.extend(type_name(&import.from));
    }
    let all: Vec<&Token> = decls.ids().flat_map(|id| &decls[id].tokens).collect();
    let words = all.iter().filter(|t| t.kind == Kind::Word);
    let mut words: BTreeSet<&str> = words.map(|t| t.text).collect();
    // A class of the program hides the JDK's of its name.
    for own in decls.ids().filter_map(|id| decls[id].simple()) {
        words.remove(own);
    }
    let named = words.iter().filter_map(|word| library::java_type(word));
    used.types.extend(named.filter_map(type_name));
    if words.contains("System") {
        used.functions.extend(standard_streams(&all));
    }
    used
}

/// `jvm::system::out()` for a `System.out` that is a value: one that is
/// printed to at once (`System.out.println(x)`, `System.out::println`) is
/// none.
fn standard_streams<'t>(code: &'t [&Token]) -> impl Iterator<Item = Function> + 't {
    let value = |w: &&[&Token]| {
        let stream = w[0].is("System") && w[1].is(".") && (w[2].is("out") || w[2].is("err"));
        stream && !w[3].is(".") && !w[3].is("::")
    };
    code.windows(4).filter(value).map(|w| Function {
        file: "system",
        name: w[2].text.to_string(),
        of: Some("PrintStream".into()),
    })
}

fn of_member(member: &str) -> Used {
    let place = library::place(member).filter(|(file, _)| !file.is_empty());
    // `System.out.println(x)` is a function of `system`: nothing of the
    // `PrintStream` it is in Java.
    let whole = place.as_ref().is_none_or(|(file, _)| *file != "system");
    let java = library::split(member).filter(|_| whole);
    let of = java.and_then(|(java, _)| type_name(java));
    let types = of.clone().into_iter().collect();
    let function = place.map(|(file, name)| Function { file, name, of });
    Used {
        functions: function.into_iter().collect(),
        types,
    }
}

/// `List` for `java.util.ArrayList`; `None` for a JDK class without values of
/// its own (`Math`), and for what the runtime does not have.
fn type_name(java: &str) -> Option<String> {
    let rust = library::rust_type(java, &[]).ok()?;
    let name = rust.strip_prefix("jvm::")?.split('<').next()?;
    Some(name.to_string())
}

/// For the tests of the outline: each member the front end lets a program
/// use, with what a program that uses only it needs.
#[cfg(test)]
pub(crate) fn of_each_member() -> Vec<(String, Used)> {
    let members = library::allowed().into_iter().map(|(member, _)| member);
    let there = members.filter(|member| library::has(member));
    there.map(|m| (m.clone(), of_member(&m))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(calls: &[&str], imports: &[&str]) -> Used {
        let imports: Vec<_> = imports
            .iter()
            .map(|from| serde_json::json!({ "from": from, "file": null, "names": [] }))
            .collect();
        let program = serde_json::json!({
            "schema_version": 2, "lang": "java", "frontend": "",
            "modules": [{ "file": "Main.java", "imports": imports, "items": [], "statements": [] }],
            "unsupported": [], "library_calls": calls,
        });
        let program = serde_json::from_value(program).unwrap();
        used(&program, &Decls::new(&program))
    }

    fn told(used: &Used) -> (Vec<String>, Vec<&str>) {
        let functions = used.functions.iter();
        (
            functions
                .map(|f| format!("{}::{}", f.file, f.name))
                .collect(),
            used.types.iter().map(String::as_str).collect(),
        )
    }

    #[test]
    fn a_member_gives_its_function_and_the_type_of_its_object() {
        let used = of(
            &[
                "java.util.ArrayList.new()",
                "java.util.List.remove(int)",
                "java.lang.Integer.parseInt(String)",
                "java.lang.String.valueOf(int)",
            ],
            &[],
        );
        assert_eq!(
            told(&used),
            (
                vec![
                    "array_list::new".to_string(),
                    "integer::parse_int".to_string(),
                    "list::remove_at".to_string(),
                    "mod::string_of".to_string(),
                ],
                vec!["JString", "List"]
            )
        );
    }

    /// `System.out.println` is no use of a `PrintStream`; a `PrintStream`
    /// that is closed is.
    #[test]
    fn printing_to_the_standard_output_needs_no_stream() {
        let print = "java.io.PrintStream.println(String)";
        let used_out = of(&["java.lang.System.out", print], &[]);
        assert_eq!(
            told(&used_out),
            (vec!["system::out_println".into()], vec![])
        );
        let closed = of(&[print, "java.io.PrintStream.close()"], &[]);
        assert_eq!(told(&closed).1, ["PrintStream"]);
        let on: Vec<_> = closed.functions.iter().map(|f| f.of.as_deref()).collect();
        assert_eq!(on, [Some("PrintStream"), None]);
        assert_eq!(
            told(&of(&[print], &["java.io.PrintStream"])).1,
            ["PrintStream"]
        );
    }

    /// A call that is a cast or a call of a lambda has no function, and its
    /// type is still of use.
    #[test]
    fn a_member_without_a_function_still_gives_its_type() {
        let used = of(&["java.util.function.Function.apply(Object)"], &[]);
        assert_eq!(told(&used), (vec![], vec!["Func1"]));
        let used = of(&["java.lang.Integer.intValue()"], &[]);
        assert_eq!(used, Used::default());
    }

    #[test]
    fn an_import_gives_its_type_and_what_the_runtime_lacks_gives_nothing() {
        let imports = ["java.util.TreeMap", "java.util.Map.Entry", "java.util.*"];
        assert_eq!(told(&of(&[], &imports)).1, ["Entry", "TreeMap"]);
        let used = of(&["java.lang.Thread.start()"], &["java.lang.Thread"]);
        assert_eq!(used, Used::default());
    }
}
