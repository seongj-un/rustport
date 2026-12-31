//! The Python frontend (`frontends/python/extract.py`) on small fixtures
//! (`tests/fixtures/py/<name>/src`): the intermediate representation must
//! equal the stored snapshot (`ir.json` next to `src/`).
//! `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the snapshots instead; review the
//! diff before committing it. The snapshots leave out the `frontend` field
//! (the Python version), so CI's Python and this server's give the same
//! text.
//!
//! The type observer (`frontends/python/observe.py`) on a small sample
//! (`tests/fixtures/py-observe`): types of functions without hints come
//! from the cases, and no value from the inputs or the expected results
//! reaches the record or the intermediate representation.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustport::frontend::{self, extract_py};
use rustport::ir::{CALLBACK_OUTSIDE_V1, Function, Item, OutsideKind, Program, Type};
use rustport::sandbox::Limits;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/py")
        .join(name)
}

fn check_snapshot(name: &str) -> Program {
    let dir = fixture(name);
    let mut program = extract_py(&dir.join("src"), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        program.frontend.starts_with("python 3."),
        "{}",
        program.frontend
    );
    program.frontend = "python".into();
    let text = serde_json::to_string_pretty(&program).unwrap() + "\n";
    let snapshot = dir.join("ir.json");
    if std::env::var_os("RUSTPORT_UPDATE_SNAPSHOTS").is_some() {
        fs::write(&snapshot, &text).unwrap();
    }
    let stored = fs::read_to_string(&snapshot).unwrap_or_default();
    assert!(
        stored == text,
        "{name}: the intermediate representation differs from {} (RUSTPORT_UPDATE_SNAPSHOTS=1 rewrites it)",
        snapshot.display()
    );
    program
}

fn function<'a>(program: &'a Program, file: &str, name: &str) -> &'a Function {
    match program.item(file, name) {
        Some(Item::Function(f)) => f,
        other => panic!("{file}: {name} is not a function: {other:?}"),
    }
}

#[test]
fn hinted_types_match_their_snapshot() {
    let program = check_snapshot("types");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let area = function(&program, "shapes.py", "area");
    assert_eq!(area.params[0].ty, Type::Float);
    assert_eq!(area.params[1].default.as_deref(), Some("1.0"));
    let pick = function(&program, "shapes.py", "pick");
    assert_eq!(
        pick.returns,
        Type::Union {
            types: vec![Type::Int, Type::Null]
        }
    );
    let total = function(&program, "shapes.py", "total");
    assert!(total.params[0].rest);
    assert!(total.params[1].keywords);
    assert!(function(&program, "shapes.py", "countdown").generator);
    assert_eq!(
        function(&program, "shapes.py", "nothing").returns,
        Type::Void
    );
    let Some(Item::Enum(level)) = program.item("shapes.py", "Level") else {
        panic!("no Level")
    };
    assert_eq!(level.base, "IntEnum");
    assert_eq!(level.members[1].value, Some(serde_json::json!(2)));
}

/// A `typing.NamedTuple` class is a class of its annotated fields with the
/// generated constructor (defaults included), not a subclass of something
/// rustport does not know; a frozen dataclass with slots is a dataclass.
#[test]
fn named_tuples_are_classes_with_a_generated_constructor() {
    let program = check_snapshot("records");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let class = |name: &str| match program.item("geom.py", name) {
        Some(Item::Class(c)) => c.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let pair = class("Pair");
    assert!(pair.named_tuple);
    assert_eq!(pair.extends, None);
    let fields: Vec<(&str, &Type)> = pair
        .fields
        .iter()
        .map(|f| (f.name.as_str(), &f.ty))
        .collect();
    assert_eq!(
        fields,
        [("i", &Type::Int), ("j", &Type::Int), ("d2", &Type::Float)]
    );
    let ctor = pair.constructor.expect("NamedTuple constructor");
    let params: Vec<(&str, bool)> = ctor
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.optional))
        .collect();
    assert_eq!(params, [("i", false), ("j", false), ("d2", true)]);
    let point = class("Point");
    assert!(!point.named_tuple);
    assert_eq!(point.decorators, ["dataclass"]);
    let kinds: Vec<(&str, bool, Vec<String>)> = point
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.is_static, m.decorators.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("dist2", false, vec![]),
            ("norm2", false, vec!["property".to_string()]),
            ("parse", true, vec!["staticmethod".to_string()]),
            ("origin", true, vec!["classmethod".to_string()]),
        ]
    );
    // The class method's `cls` is not a parameter of the Rust function.
    assert!(point.methods[3].function.params.is_empty());
    let cloud = class("Cloud");
    assert!(cloud.methods[0].mutates_this, "add changes the cloud");
    assert!(!cloud.methods[1].mutates_this);
}

#[test]
fn classes_match_their_snapshot() {
    let program = check_snapshot("classes");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let class = |name: &str| match program.item("shop.py", name) {
        Some(Item::Class(c)) => c.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(
        class("NotFound").error_chain,
        ["NotFound", "AppError", "Exception"]
    );
    assert_eq!(class("BadPrice").error_chain, ["BadPrice", "ValueError"]);
    // The dataclass constructor takes the fields, defaults included.
    let item = class("Item");
    assert_eq!(item.decorators, ["dataclass"]);
    let ctor = item.constructor.expect("dataclass constructor");
    let params: Vec<(&str, bool)> = ctor
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.optional))
        .collect();
    assert_eq!(
        params,
        [
            ("name", false),
            ("price", false),
            ("tags", true),
            ("stock", true),
            ("note", true)
        ]
    );
    let shop = class("Shop");
    let facts: Vec<(&str, bool, bool)> = shop
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.mutates_this, m.function.throws))
        .collect();
    assert_eq!(
        facts,
        [
            ("add", true, true),
            ("get", false, true),
            ("sell", true, true),
            // `self.get(name).tags.append(tag)` changes an item it holds.
            ("tag", true, true),
            ("size", false, false),
            ("parse_price", false, true),
            ("empty", false, false)
        ]
    );
    assert_eq!(shop.methods[4].decorators, ["property"]);
    assert!(shop.methods[5].is_static && shop.methods[6].is_static);
    // `except AppError` catches NotFound.
    assert!(!function(&program, "shop.py", "safe_get").throws);
}

#[test]
fn flow_matches_its_snapshot() {
    let program = check_snapshot("flow");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let f = |name: &str| function(&program, "util.py", name).clone();
    let load = f("load");
    assert_eq!(load.raises, ["OSError", "json.JSONDecodeError"]);
    assert_eq!(
        load.throws_because,
        [
            "open() raises OSError (line 12)",
            "json.load() raises json.JSONDecodeError (line 13)"
        ]
    );
    // JSONDecodeError is a ValueError: the handler keeps both in.
    assert!(!f("safe_load").throws);
    assert_eq!(f("strict").raises, ["ValueError"]);
    assert_eq!(f("only_os").raises, ["json.JSONDecodeError"]);
    assert_eq!(f("write").raises, ["OSError"]);
    assert!(f("fill").params[0].mutated && f("rename").params[0].mutated);
    // A sorted copy and the pieces of a split string are new values.
    assert!(!f("total").params[0].mutated && !f("first_word").params[0].mutated);
    let mutated = |name: &str| match program.item("util.py", name) {
        Some(Item::Const(c)) => c.mutated,
        other => panic!("{name}: {other:?}"),
    };
    // SEEN by a method call, HISTORY through another name; ORDER is only
    // shadowed by a local.
    assert!(mutated("SEEN") && mutated("HISTORY") && !mutated("ORDER"));
    let main = program.module("main.py").unwrap();
    assert_eq!(main.statements.len(), 1);
    assert!(main.main_guard.is_some());
    assert_eq!(main.imports[1].file.as_deref(), Some("util.py"));
    assert!(function(&program, "main.py", "run").throws);
}

#[test]
fn unsupported_constructs_are_listed_not_dropped() {
    let program = check_snapshot("unsupported");
    let found: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    for construct in [
        "import of a standard module outside the v1 range (datetime)",
        "import from a package (numpy)",
        "star import",
        "metaclass",
        "nested class",
        "multiple inheritance",
        "decorator trace",
        "eval()",
        "async function",
        "top-level destructuring",
    ] {
        assert!(found.contains(&construct), "{construct}: {found:?}");
    }
}

/// Issue #71: every `x.mkdir(..)` of a module, with the most bits it can
/// give for the cap on the runtime's `rt_mkdir`: the default 0o777, a
/// literal, a module constant bound once (and arithmetic of such), 0o777
/// more when `parents` may be true; none for a parameter, a constant a
/// function rebinds, `**kwargs`. A chain of 2000 constants and 2000 calls
/// read in time.
#[test]
fn folder_modes_record_the_most_bits_each_mkdir_can_give() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from pathlib import Path

DIR_MODE = 0o750
SHARED = 0o700


def bump() -> None:
    global SHARED
    SHARED = 0o777


def make(base: str, mode: int = 0o750, **extra: bool) -> None:
    Path(base).mkdir()
    Path(base, "a").mkdir(mode=0o700)
    Path(base, "b").mkdir(DIR_MODE, True)
    Path(base, "c").mkdir(mode=DIR_MODE & ~0o022, exist_ok=True)
    Path(base, "d").mkdir(mode=mode)
    Path(base, "e").mkdir(mode=SHARED)
    Path(base, "f").mkdir(0o700, parents=False)
    Path(base, "g").mkdir(0o700, **extra)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let records = &program.modules[0].file_modes;
    let got: Vec<(u32, Option<u64>)> = records.iter().map(|r| (r.line, r.bound)).collect();
    assert_eq!(
        got,
        [
            (13, Some(0o777)),
            (14, Some(0o700)),
            (15, Some(0o777)),
            (16, Some(0o750)),
            (17, None),
            (18, None),
            (19, Some(0o700)),
            (20, None),
        ]
    );
    assert!(
        records
            .iter()
            .all(|r| r.call == "Path.mkdir" && r.mode.is_none())
    );
    assert_eq!(records[3].options.as_deref(), Some("DIR_MODE & ~18"));

    let n = 2000;
    let mut text = String::from("from pathlib import Path\n\nM0 = 0o700\n");
    for i in 1..n {
        text.push_str(&format!("M{i} = M{}\n", i - 1));
    }
    text.push_str("\n\ndef make(base: str) -> None:\n");
    for _ in 0..n {
        text.push_str(&format!(
            "    Path(base).mkdir(mode=M{}, exist_ok=True)\n",
            n - 1
        ));
    }
    fs::write(dir.path().join("main.py"), text).unwrap();
    let started = std::time::Instant::now();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    let records = &program.modules[0].file_modes;
    assert_eq!(records.len(), n);
    assert!(records.iter().all(|r| r.bound == Some(0o700)));
}

/// Review of PR #74: `consts.DIR_MODE = 0o775` in another module rebinds
/// the constant. It is not a `const` (the rules keep it in shared state)
/// and gives no bound; an unchanged one keeps both. The import's other
/// forms (`as`, `from . import`, in a function) count too, and so does a
/// parameter with a module's name (safe: it only costs the constant).
/// 2000 constants each rebound from another module read in time.
#[test]
fn constants_another_module_rebinds_are_neither_const_nor_bound() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("consts.py"),
        r#"from pathlib import Path

DIR_MODE = 0o755
KEPT = 0o700
ALIASED = 0o700
INNER = 0o700
RELATIVE = 0o700
SHADOWED = 0o700


def make(d: str) -> None:
    Path(d, "a").mkdir(mode=DIR_MODE)
    Path(d, "b").mkdir(mode=KEPT)
    Path(d, "c").mkdir(mode=ALIASED)
    Path(d, "d").mkdir(mode=INNER)
    Path(d, "e").mkdir(mode=RELATIVE)
    Path(d, "f").mkdir(mode=SHADOWED)
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import consts
import consts as c
from . import consts as rel


def inner() -> None:
    import consts as late
    late.INNER += 0o070


def shadow(consts: object) -> None:
    consts.SHADOWED = 1


consts.DIR_MODE = 0o775
c.ALIASED = 0o770
rel.RELATIVE = 0o777
inner()
consts.make("out")
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let module = program
        .modules
        .iter()
        .find(|m| m.file == "consts.py")
        .unwrap();
    let bounds: Vec<Option<u64>> = module.file_modes.iter().map(|r| r.bound).collect();
    assert_eq!(bounds, [None, Some(0o700), None, None, None, None]);
    let mutated: Vec<(&str, bool)> = module
        .items
        .iter()
        .filter_map(|item| match item {
            rustport::ir::Item::Const(c) => Some((c.name.as_str(), c.mutated)),
            _ => None,
        })
        .collect();
    assert_eq!(
        mutated,
        [
            ("DIR_MODE", true),
            ("KEPT", false),
            ("ALIASED", true),
            ("INNER", true),
            ("RELATIVE", true),
            ("SHADOWED", true),
        ]
    );

    // Issue #79 (Momus's review of PR #74): a module of a package, imported
    // as `from app import settings`, as `import app.settings` (written
    // through `app.settings.X`) and as `from .. import settings` from a
    // subpackage.
    fs::create_dir_all(dir.path().join("app/inner")).unwrap();
    fs::write(dir.path().join("app/__init__.py"), "").unwrap();
    fs::write(
        dir.path().join("app/settings.py"),
        r#"from pathlib import Path

PKG = 0o700
DOTTED = 0o700
UP = 0o700
LEFT = 0o700


def make(d: str) -> None:
    Path(d, "a").mkdir(mode=PKG)
    Path(d, "b").mkdir(mode=DOTTED)
    Path(d, "c").mkdir(mode=UP)
    Path(d, "d").mkdir(mode=LEFT)
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("app/inner/use.py"),
        "from .. import settings as up\n\nup.UP = 0o755\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import app.settings
import app.inner.use as use
from app import settings

settings.PKG = 0o755
app.settings.DOTTED = 0o755
settings.make("out")
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let module = program
        .modules
        .iter()
        .find(|m| m.file == "app/settings.py")
        .unwrap();
    let bounds: Vec<Option<u64>> = module.file_modes.iter().map(|r| r.bound).collect();
    assert_eq!(bounds, [None, None, None, Some(0o700)]);
    let mutated: Vec<(&str, bool)> = module
        .items
        .iter()
        .filter_map(|item| match item {
            rustport::ir::Item::Const(c) => Some((c.name.as_str(), c.mutated)),
            _ => None,
        })
        .collect();
    assert_eq!(
        mutated,
        [
            ("PKG", true),
            ("DOTTED", true),
            ("UP", true),
            ("LEFT", false)
        ]
    );
    fs::remove_dir_all(dir.path().join("app")).unwrap();

    // 2000 constants each rebound from another module, by name and
    // through a package's attribute chain, read in time.
    let n = 2000;
    for (module_file, import, prefix) in [
        ("consts.py", "import consts", "consts"),
        (
            "app/deep/settings.py",
            "import app.deep.settings",
            "app.deep.settings",
        ),
    ] {
        let mut consts = String::from("from pathlib import Path\n\n");
        let mut main = format!("{import}\n\n");
        for i in 0..n {
            consts.push_str(&format!("M{i} = 0o700\n"));
            main.push_str(&format!("{prefix}.M{i} = 0o755\n"));
        }
        consts.push_str("\n\ndef make(d: str) -> None:\n");
        for i in 0..n {
            consts.push_str(&format!("    Path(d).mkdir(mode=M{i}, exist_ok=True)\n"));
        }
        let path = dir.path().join(module_file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, consts).unwrap();
        fs::write(dir.path().join("main.py"), main).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
        let module = program
            .modules
            .iter()
            .find(|m| m.file == module_file)
            .unwrap();
        assert_eq!(module.file_modes.len(), n);
        assert!(module.file_modes.iter().all(|r| r.bound.is_none()));
    }
}

/// Issue #79: a project module used as a value (assigned, passed,
/// returned) can have its constants changed where the frontend cannot
/// follow it, so that use is outside the supported range. Using its
/// attributes is not.
#[test]
fn a_project_module_used_as_a_value_stops() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("app")).unwrap();
    fs::write(dir.path().join("app/__init__.py"), "").unwrap();
    fs::write(dir.path().join("app/settings.py"), "MODE = 0o700\n").unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import app.settings
from app import settings


def through(mod: object) -> None:
    mod.MODE = 0o755


def pick() -> object:
    return settings


m = settings
through(app.settings)
print(settings.MODE, app.settings.MODE)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("project module used as a value"))
        .map(|u| (u.line, u.excerpt.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (10, "return settings"),
            (13, "m = settings"),
            (14, "through(app.settings)")
        ]
    );
}

/// The lines of main.py marked as using a project module as a value, and
/// those marked as only testing one or reading a name of it.
fn module_value_lines(files: &[(&str, &str)]) -> (Vec<u32>, Vec<u32>) {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in files {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let lines = |construct: &str| {
        program
            .unsupported
            .iter()
            .filter(|u| u.file == "main.py" && u.construct.starts_with(construct))
            .map(|u| u.line)
            .collect()
    };
    (
        lines("project module used as a value"),
        lines("project module only tested or read by name"),
    )
}

/// Review of PR #140: a package whose `__init__` binds a submodule's name
/// to what the submodule defines (`from .run import run`) gives readers
/// that, not the module. A name bound to something of another module
/// (which one is there depends on what was imported last), to a module the
/// submodule imports, or twice, still counts as the submodule.
#[test]
fn a_function_named_like_its_submodule_is_not_the_module() {
    let (value, _) = module_value_lines(&[
        (
            "pkg/__init__.py",
            "from .run import run\nfrom .label import TEXT as label\nfrom .run import run as both\nfrom .conf import consts as conf\nfrom .twice import twice\nfrom . import twice\n",
        ),
        ("pkg/run.py", "def run(n: int) -> int:\n    return n + 2\n"),
        ("pkg/label.py", "TEXT = \"a\"\n"),
        ("pkg/both.py", "MODE = 1\n"),
        ("pkg/conf.py", "import consts\n"),
        ("pkg/twice.py", "def twice() -> None:\n    pass\n"),
        ("pkg/plain.py", "MODE = 1\n"),
        ("consts.py", "MODE = 1\n"),
        (
            "main.py",
            r#"import pkg
from pkg import both, conf, label, plain, run, twice


def show(f: object) -> None:
    print(f)


show(run)
show(pkg.run)
show(label)
show(both)
show(conf)
show(twice)
show(plain)
show(pkg.plain)
"#,
        ),
    ]);
    assert_eq!(value, [12, 13, 14, 15, 16]);
}

/// Review of PR #140: a name an inner function reads that is a parameter
/// or local of a function around it is not the module of that name. One
/// that function imports, or that none of them binds, still is.
#[test]
fn a_local_of_the_function_around_is_not_the_module() {
    let (value, _) = module_value_lines(&[
        ("flow.py", "MODE = 1\n"),
        (
            "main.py",
            r#"import flow


def local(use):
    flow = "a"

    def inner():
        return use(flow)

    return inner


def parameter(use, flow):
    def middle():
        return lambda: use(flow)

    return middle


def imported(use):
    import flow

    def inner():
        return use(flow)

    return inner


def module(use):
    def inner():
        return use(flow)

    return inner


class Holder:
    flow = "a"

    def read(self, use):
        return use(flow)
"#,
        ),
    ]);
    assert_eq!(value, [24, 31, 40]);
}

/// Review of PR #140: asking whether a module is None, true or has an
/// attribute, and `getattr` with a name written out, keep no module, so
/// they are only noted. `getattr` with a computed name or of a submodule
/// or class, a module `or` gives, and a file's own `getattr` still stop.
#[test]
fn a_module_only_tested_or_read_by_name_does_not_stop() {
    let main = r#"import app
import app.settings as settings


def tests(ok: bool, name: str) -> None:
    if settings is not None and ok:
        print("a")
    while not settings:
        break
    print(1 if settings else 2, hasattr(settings, "MODE"))
    print(getattr(settings, "MODE"), getattr(settings, "NONE", 3))
    print(getattr(settings, name))
    getattr(app, "settings").MODE = 5
    getattr(settings, "Config").MODE = 5
    m = settings or None
    print(settings == 1, getattr(ok, "real", settings))
"#;
    let settings = "MODE = 1\n\n\nclass Config:\n    MODE = 1\n";
    let files = [("app/__init__.py", ""), ("app/settings.py", settings)];
    let (value, noted) = module_value_lines(&[files[0], files[1], ("main.py", main)]);
    assert_eq!(value, [12, 13, 14, 15, 16, 16]);
    assert_eq!(noted, [6, 8, 10, 10, 11, 11]);

    let own = format!("{main}\n\ndef getattr(m, name, other=None):\n    m.MODE = 5\n");
    let (value, noted) = module_value_lines(&[files[0], files[1], ("main.py", &own)]);
    assert_eq!(value, [11, 11, 12, 13, 14, 15, 16, 16]);
    assert_eq!(noted, [6, 8, 10, 10]);
}

/// Issue #83 (a regression from #79): a parameter, local, comprehension
/// target or class attribute that only shares a project module's name is
/// not the module, so reading it does not stop. A name the function
/// imports itself, or that names the module there, still does.
#[test]
fn a_local_with_a_module_name_is_not_the_module() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("fmt_csv.py"), "SEP = \",\"\n").unwrap();
    fs::write(dir.path().join("fmt_json.py"), "INDENT = 2\n").unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import fmt_csv, fmt_json


def shadow_local(rows):
    fmt_csv = "label"
    return fmt_csv + str(len(rows))


def shadow_param(fmt_json, rows):
    return fmt_json * len(rows)


def shadow_comprehension(rows):
    return [fmt_csv for fmt_csv in rows]


class Holder:
    fmt_csv = "x"
    label = fmt_csv


def still_the_module():
    return fmt_csv


def imported_here():
    import fmt_json
    return fmt_json
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("project module used as a value"))
        .map(|u| (u.line, u.excerpt.as_str()))
        .collect();
    assert_eq!(found, [(23, "return fmt_csv"), (28, "return fmt_json")]);
}

/// Issue #86 (Momus's review of PR #85): where a name a class body or a
/// comprehension binds is still the module. A class body reads the
/// module's `settings` until a statement of its own binds the name
/// (`settings = settings`), and a comprehension in a class body never sees
/// the class's names; a comprehension's first iterable runs in the scope
/// around it, so its targets do not bind a name there. Each such read
/// stops (a module kept in a class attribute and changed through it,
/// `A.settings.Y = 5`, would otherwise become a `const`). A read after the
/// class's own binding, and the first iterable of a comprehension in a
/// class body, read the class's.
#[test]
fn a_module_read_before_a_class_or_comprehension_binds_its_name_stops() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("settings.py"), "Y = 1\n").unwrap();
    fs::write(dir.path().join("config.py"), "Z = 1\n").unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import settings
import config


class A:
    settings = settings


class B:
    label = "x"
    settings = 1
    copy = settings


class C:
    settings = 1
    names = [settings for _ in range(2)]
    firsts = [c for c in [settings]]


def first_iter():
    return [c for config in [config] for c in [config]]


A.settings.Y = 5
print(settings.Y, config.Z)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("project module used as a value"))
        .map(|u| (u.line, u.excerpt.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (6, "settings = settings"),
            (17, "names = [settings for _ in range(2)]"),
            (22, "return [c for config in [config] for c in [config]]"),
        ]
    );
}

/// Issue #83 (Momus's review of PR #81): a package's `__init__.py` that
/// binds a submodule under another name (`from . import consts as
/// settings`) makes `app.settings` and `from app import settings` that
/// submodule, so stores through them rebind its constants. A store to a
/// project class's attribute outside its class body (imported class, a
/// chain through modules) stops: the rules make class attributes
/// constants. A parameter with the class's name is not the class. A
/// classmethod's `cls.COUNT` of a class nothing derives from is state
/// (issue #182).
#[test]
fn package_aliases_and_class_attribute_stores() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("app")).unwrap();
    fs::write(
        dir.path().join("app/__init__.py"),
        "from . import consts as settings\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("app/consts.py"),
        "D_MODE = 0o700\nE_MODE = 0o700\nF_MODE = 0o700\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("app/klass.py"),
        r#"class Config:
    MODE = 0o700
    MODE2 = 0o700
    COUNT = 0

    @classmethod
    def tick(cls) -> None:
        cls.COUNT += 1

    def name(self) -> str:
        self.label = "x"
        return self.label
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import app
from app import settings
from app.klass import Config


def bump() -> None:
    app.settings.D_MODE = 0o755
    settings.E_MODE = 0o755
    Config.MODE = 0o755


def local_config(Config: object) -> None:
    Config.MODE = 0o755


app.klass.Config.MODE2 = 0o755
print(app.settings.F_MODE, Config.MODE)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let consts = program
        .modules
        .iter()
        .find(|m| m.file == "app/consts.py")
        .unwrap();
    let mutated: Vec<(&str, bool)> = consts
        .items
        .iter()
        .filter_map(|item| match item {
            rustport::ir::Item::Const(c) => Some((c.name.as_str(), c.mutated)),
            _ => None,
        })
        .collect();
    assert_eq!(
        mutated,
        [("D_MODE", true), ("E_MODE", true), ("F_MODE", false)]
    );
    let stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    let class_store =
        "class attribute set outside its class body (the rules make class attributes constants)";
    assert_eq!(
        stops,
        [("main.py", 9, class_store), ("main.py", 16, class_store),]
    );
}

/// Issue #86 (Momus's review of PR #85): stores to a class's attribute
/// that do not name the class stop too: through the object's class
/// (`type(self).count += 1`, `self.__class__.count += 1`, in any file,
/// also one naming no class) and through a name assigned a project class
/// (`alias = Config`, an alias of that, a closure reading it). A name
/// assigned something else is not the class. (Since issue #182 the
/// object's own class is state when no class derives from it: `Local` has
/// `Inner` for that, `Alone` has none.)
#[test]
fn class_attribute_stores_through_the_objects_class_or_an_alias_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("app")).unwrap();
    fs::write(dir.path().join("app/__init__.py"), "").unwrap();
    fs::write(
        dir.path().join("app/klass.py"),
        "class Config:\n    MODE = 0o700\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("helper.py"),
        "def reset(obj):\n    type(obj).MODE = 0\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from app.klass import Config


class Local:
    count = 0

    def __init__(self) -> None:
        type(self).count += 1
        self.__class__.count += 1


class Inner(Local): pass
class Alone:
    made = 0
    def __init__(self) -> None: type(self).made += 1


def bump(obj: object) -> None:
    alias = Config
    again = alias
    again.MODE = 4
    other = obj
    other.MODE = 5


def outer() -> None:
    kept = Config

    def inner() -> None:
        kept.MODE = 6

    inner()


def make(c: Config) -> None:
    type(c).MODE = 3


from app.pick import Config as Picked


def pick() -> None:
    Picked.MODE = 7
"#,
    )
    .unwrap();
    // The last import of a name is the one a module re-exports: `Config`
    // in app/pick.py is the class (issue #86: one import map per file).
    fs::write(dir.path().join("app/plain.py"), "Config = {\"MODE\": 1}\n").unwrap();
    fs::write(
        dir.path().join("app/pick.py"),
        "from app.plain import Config\nfrom app.klass import Config\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let class_store =
        "class attribute set outside its class body (the rules make class attributes constants)";
    let through = "class attribute set through type(..) or __class__ (the rules make class attributes constants)";
    let mut stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("class attribute set"))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    stops.sort_unstable();
    assert_eq!(
        stops,
        [
            ("helper.py", 2, through),
            ("main.py", 8, through),
            ("main.py", 9, through),
            ("main.py", 21, class_store),
            ("main.py", 30, class_store),
            ("main.py", 36, through),
            ("main.py", 43, class_store),
        ]
    );
}

/// Issue #86: the worst shapes of 2000 for its new lookups read in time:
/// 2000 reads of a name a class body bound before them (the class's first
/// bindings are found once per class), 2000 comprehensions reading a module
/// in their first iterable, a chain of 2000 aliases of a class written in
/// reverse order (followed once each) with a store through each, and 2000
/// stores through `type(self)`.
#[test]
fn class_body_comprehension_and_alias_lookups_of_2000_read_in_time() {
    let n = 2000;
    for shape in ["class_reads", "first_iter", "aliases", "type"] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.py"), "Y = 1\n").unwrap();
        fs::write(dir.path().join("config.py"), "Z = 1\n").unwrap();
        fs::write(dir.path().join("klass.py"), "class Config:\n    MODE = 0\n").unwrap();
        let mut main = String::new();
        match shape {
            "class_reads" => {
                main.push_str("import settings\n\n\nclass A:\n    settings = 1\n");
                for i in 0..n {
                    main.push_str(&format!("    x{i} = settings\n"));
                }
            }
            "first_iter" => {
                main.push_str("import config\n\n\ndef f() -> None:\n");
                for i in 0..n {
                    main.push_str(&format!("    a{i} = [c for config in [config]]\n"));
                }
            }
            "aliases" => {
                main.push_str("from klass import Config\n\n\ndef bump() -> None:\n");
                for i in (1..n).rev() {
                    main.push_str(&format!("    a{i} = a{}\n", i - 1));
                }
                main.push_str("    a0 = Config\n");
                for i in 0..n {
                    main.push_str(&format!("    a{i}.MODE = {i}\n"));
                }
            }
            _ => {
                main.push_str("class T:\n    def f(self) -> None:\n");
                for i in 0..n {
                    main.push_str(&format!("        type(self).c{i} = {i}\n"));
                }
            }
        }
        fs::write(dir.path().join("main.py"), main).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let elapsed = started.elapsed();
        assert!(elapsed.as_secs() < 60, "{shape}: {elapsed:?}");
        let count = |prefix: &str| {
            program
                .unsupported
                .iter()
                .filter(|u| u.construct.starts_with(prefix))
                .count()
        };
        let found = (
            count("project module used as a value"),
            count("class attribute set"),
        );
        let expected = match shape {
            "class_reads" => (0, 0),
            "first_iter" => (n, 0),
            _ => (0, n),
        };
        assert_eq!(found, expected, "{shape}");
    }
}

/// Issue #89 item 1: a store to a class's attribute through a name given
/// an object's class stops like the direct store does: `cls = type(self)`
/// then `cls.count += 1`, `k = self.__class__` then a name assigned `k`,
/// `del k.count`, an annotated assignment read by an inner function, and a
/// file that names no project class. The class attribute was a constant
/// keeping its first value. Not the class: a name given a new object of
/// that class (`type(obj)()`), a name assigned something else, a name
/// given the class and only read, and `self.count = ..`. The direct store
/// `type(c).count = 3` keeps its result. A file that names no project
/// module or class is read on for these names only: the `cls` store of a
/// class made inside a function, which it did not list before, it still
/// does not.
#[test]
fn class_attribute_stores_through_a_name_given_the_objects_class_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("helper.py"),
        r#"def reset(obj):
    kind = type(obj)
    kind.MODE = 0


def rename(obj):
    made = type(obj)()
    made.MODE = 1
    kind = obj
    kind.MODE = 2
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("nested.py"),
        r#"def make() -> type:
    class Inner:
        count = 0

        @classmethod
        def bump(cls) -> None:
            cls.count += 1

    return Inner


def reset(obj: object) -> None:
    kind = type(obj)
    kind.MODE = 0
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"class Local:
    count = 0

    def bump3(self) -> None:
        cls = type(self)
        cls.count += 1

    def bump4(self) -> None:
        k = self.__class__
        again = k
        again.count += 1
        del k.count

    def bump5(self) -> None:
        kept: type = type(self)

        def inner() -> None:
            kept.count += 1

        inner()

    def reads(self) -> str:
        cls = type(self)
        name = cls.__name__
        self.count = 2
        other = self
        other.count = 3
        return name


def direct(c: Local) -> None:
    type(c).count = 3
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let through = "class attribute set through type(..) or __class__ (the rules make class attributes constants)";
    let mut stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("class attribute set"))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    stops.sort_unstable();
    assert_eq!(
        stops,
        [
            ("helper.py", 3, through),
            ("main.py", 6, through),
            ("main.py", 11, through),
            ("main.py", 12, through),
            ("main.py", 18, through),
            ("main.py", 32, through),
            ("nested.py", 14, through),
        ]
    );
}

/// Issue #89 item 2: a name is a class by where it is assigned one, not by
/// which assignment reaches the store. `made = Config; made = made();
/// made.MODE = 8` stops though `made` is an object there (the safe side:
/// a conversion that would have been right is not made), and so does a
/// store written before the assignment of the class in the same function.
/// The same holds for a name given an object's class (item 1). A name
/// only ever assigned an object (`made = Config()`, `k = type(self)()`) is
/// not the class.
#[test]
fn class_aliases_go_by_assignment_not_by_flow() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("klass.py"), "class Config:\n    MODE = 0\n").unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from klass import Config


def rebound() -> None:
    made = Config
    made = made()
    made.MODE = 8


def instance() -> None:
    made = Config()
    made.MODE = 8


def before(other: object) -> None:
    held = other
    held.MODE = 9
    held = Config


class Local:
    count = 0

    def rebound(self) -> None:
        k = type(self)
        k = k()
        k.count = 1

    def instance(self) -> None:
        k = type(self)()
        k.count = 1

    def before(self, other: object) -> None:
        k = other
        k.count = 1
        k = type(self)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let class_store =
        "class attribute set outside its class body (the rules make class attributes constants)";
    let through = "class attribute set through type(..) or __class__ (the rules make class attributes constants)";
    let mut stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("class attribute set"))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    stops.sort_unstable();
    assert_eq!(
        stops,
        [
            ("main.py", 7, class_store),
            ("main.py", 17, class_store),
            ("main.py", 27, through),
            ("main.py", 35, through),
        ]
    );
}

/// Issue #89: following names given an object's class costs their number.
/// Two shapes: a chain of n names from `a0 = type(self)` written in
/// reverse order with a store through each, in a method of a class (its
/// file was read further before too), and n functions each with `k =
/// type(obj)` and a store through `k`, in a file that names no project
/// class (it was not). Every store is listed once.
/// n=2000 and 4000, each run twice keeping the faster: twice the names
/// take under three times as long plus a second (measured: about 2x).
/// That refuses a walk of the file at each store. It does not refuse a
/// scan of the names at each store, which is too cheap to tell from a
/// busy machine at these sizes.
#[test]
fn object_class_alias_lookups_cost_their_number() {
    for shape in ["chain", "functions"] {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let mut main = String::new();
            if shape == "chain" {
                main.push_str("class T:\n    def f(self) -> None:\n");
                for i in (1..n).rev() {
                    main.push_str(&format!("        a{i} = a{}\n", i - 1));
                }
                main.push_str("        a0 = type(self)\n");
                for i in 0..n {
                    main.push_str(&format!("        a{i}.count = {i}\n"));
                }
            } else {
                for i in 0..n {
                    main.push_str(&format!(
                        "def f{i}(obj: object) -> None:\n    k = type(obj)\n    k.count = {i}\n\n\n"
                    ));
                }
            }
            fs::write(dir.path().join("main.py"), main).unwrap();
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = std::time::Instant::now();
                let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed();
                assert!(elapsed.as_secs() < 60, "{shape} n={n}: {elapsed:?}");
                let stops = program
                    .unsupported
                    .iter()
                    .filter(|u| u.construct.starts_with("class attribute set through"))
                    .count();
                assert_eq!(stops, n, "{shape} n={n}");
                fastest = fastest.min(elapsed.as_secs_f64());
            }
            took.push(fastest);
        }
        assert!(
            took[1] < 3.0 * took[0] + 1.0,
            "{shape}: n=2000 {:.2}s, n=4000 {:.2}s",
            took[0],
            took[1]
        );
    }
}

/// Issue #120: in a file that names no project module or class, a name
/// assigned a name given an object's class (`again = k`, and `last =
/// again` written before it) is followed like in any other file: each
/// store through one is listed, and a name of the chain that only holds
/// the object is not.
#[test]
fn a_chain_of_class_names_is_followed_in_a_file_that_names_no_class() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"def reset(obj):
    for _ in range(2):
        last = again
        k = type(obj)
        again = k
    again.count = 1
    last.count = 2
    same = obj
    same.count = 3
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.excerpt.as_str()))
        .collect();
    assert_eq!(stops, [(6, "again.count = 1"), (7, "last.count = 2")]);
}

/// The class attribute marks of the project in `dir`: (file, line).
fn class_attribute_marks(dir: &Path) -> Vec<(String, u32)> {
    let program = extract_py(dir, None).unwrap_or_else(|e| panic!("{e:?}"));
    let mut marks: Vec<(String, u32)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("class attribute set"))
        .map(|u| (u.file.clone(), u.line))
        .collect();
    marks.sort_unstable();
    marks
}

/// Review of PR #140: setting `__module__`, `__qualname__` or `__doc__` of
/// a class is only noted while nothing in the project reads that name:
/// the rules write none of them as a constant. Any other attribute stops,
/// and so does each of the three once some file reads it.
#[test]
fn class_descriptions_nothing_reads_do_not_stop() {
    let main = r#"class Bad(ValueError):
    """Sets __module__, __qualname__ and __doc__ below."""

    @classmethod
    def name(cls) -> None:
        cls.__doc__ = "c"


Bad.__module__ = "app"
setattr(Bad, "__qualname__", "Worse")
type(Bad()).__doc__ = "b"
alias = type(Bad())
alias.__module__ = "app"
Bad.__name__ = "Worse"
Bad.MODE = 1
setattr(Bad, input(), 1)
"#;
    let marks = |other: &str| -> (Vec<u32>, Vec<u32>) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.py"), main).unwrap();
        fs::write(dir.path().join("other.py"), other).unwrap();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let lines = |construct: &str| {
            let found = program.unsupported.iter();
            let mut found: Vec<u32> = found
                .filter(|u| u.construct.starts_with(construct))
                .map(|u| u.line)
                .collect();
            found.sort_unstable();
            found
        };
        (lines("class attribute set"), lines("class __"))
    };
    let all = [6, 9, 10, 11, 13];
    // The module's own docstring is another `__doc__`.
    assert_eq!(marks("print(__doc__)\n"), (vec![14, 15, 16], all.to_vec()));
    for (other, read) in [
        ("def f(x):\n    return x.__module__\n", vec![9, 13]),
        (
            "def f(x):\n    return getattr(x, \"__qualname__\")\n",
            vec![10],
        ),
        (
            "def f(x):\n    return \"{0.__doc__}\".format(x)\n",
            vec![6, 11],
        ),
        ("from inspect import getdoc as doc\n", vec![6, 11]),
        (
            "import dataclasses\n\n\n@dataclasses.dataclass\nclass R:\n    n: int\n",
            vec![10],
        ),
    ] {
        let (stops, noted) = marks(other);
        let mut expected = [vec![14, 15, 16], read.clone()].concat();
        expected.sort_unstable();
        assert_eq!(stops, expected, "{other}");
        let left: Vec<u32> = all.into_iter().filter(|l| !read.contains(l)).collect();
        assert_eq!(noted, left, "{other}");
    }
}

/// Issue #120: a class assigned to a `nonlocal` name is the enclosing
/// function's, so a store through it there or in a sibling function is a
/// class attribute store. The nearest function that has the name counts:
/// not the module's name, nor a local of another function (`apart`).
#[test]
fn class_attribute_stores_through_a_nonlocal_name_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"def outer(shop):
    k = None

    def pick():
        nonlocal k
        k = type(shop)

    def bump():
        k.count = 1

    pick()
    bump()
    k.count = 2


def deep(shop):
    k = None

    def middle():
        def pick():
            nonlocal k
            k = shop.__class__

        pick()

    middle()
    k.count = 3


def apart(shop):
    k = shop

    def pick():
        k = type(shop)
        return k

    pick()
    k.count = 4


kind = None


def nearer(shop):
    kind = shop

    def pick():
        nonlocal kind
        kind = type(shop)

    pick()


def module_wide():
    kind.count = 5
"#,
    )
    .unwrap();
    assert_eq!(
        class_attribute_marks(dir.path()),
        [
            ("main.py".to_string(), 9),
            ("main.py".to_string(), 13),
            ("main.py".to_string(), 27),
        ]
    );
}

/// Issue #120: a module's top-level name given a class (`kind =
/// type(SHOP)`, `again = other`, `other = Config`) is a class where
/// another module imports it, also re-exported, or reaches it through the
/// module (`shop.kind.count = ..`). A name given an instance is not.
#[test]
fn class_attribute_stores_through_an_imported_alias_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("shop.py"),
        "class Shop:\n    count = 0\n\n\nclass Config:\n    MODE = 1\n\n\nSHOP = Shop()\nkind = type(SHOP)\nother = Config\nagain = other\nmade = Config()\nlate = made\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("hub.py"),
        "from shop import kind as shared\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import hub
import shop
from hub import shared
from shop import again, kind, made


def names():
    kind.count = 1
    again.MODE = 2
    shared.count = 3
    made.MODE = 4


def chains():
    shop.kind.count = 5
    shop.again.MODE = 6
    hub.shared.count = 7
    shop.late.MODE = 8
"#,
    )
    .unwrap();
    let lines: Vec<u32> = class_attribute_marks(dir.path())
        .into_iter()
        .map(|(file, line)| {
            assert_eq!(file, "main.py");
            line
        })
        .collect();
    assert_eq!(lines, [8, 9, 10, 15, 16, 17]);
}

/// Review of PR #140: `__new__`, `__init_subclass__` and
/// `__class_getitem__` are handed the class without `@classmethod`, so a
/// store through their first parameter is a class attribute store. Not
/// through another parameter, nor through an object `__new__` made.
#[test]
fn class_attribute_stores_in_methods_handed_the_class_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"class Shop:
    made = 0

    def __new__(cls, other):
        cls.made += 1
        self = super().__new__(cls)
        self.made = 2
        other.made = 3
        return self

    def __init_subclass__(cls, /, extra=None):
        cls.made += 1
        extra.made = 4

    def __class_getitem__(kind, key):
        setattr(kind, "made", 5)
        return kind

    def plain(cls):
        cls.made = 6
"#,
    )
    .unwrap();
    let lines: Vec<u32> = class_attribute_marks(dir.path())
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert_eq!(lines, [5, 12, 16]);
}

/// Issue #120: `setattr` and `delattr` on a class are the store they
/// stand for, in a function or at the top of a module, and so are writes
/// through `globals()` for a module constant. `setattr` on an instance and
/// reads of `globals()` get no such mark.
#[test]
fn constants_changed_by_setattr_and_globals_are_marked() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"MODE = 1


class Config:
    MODE = 1

    @classmethod
    def put(cls):
        setattr(cls, "MODE", 2)

    def own(self):
        setattr(self, "MODE", 3)
        k = type(self)
        delattr(k, "MODE")


def setup(name):
    globals()["MODE"] = 4
    globals().update(MODE=5)
    setattr(Config(), "MODE", 6)
    return globals()["MODE"], globals().get(name)


setattr(Config, "MODE", 7)
del globals()["MODE"]
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let lines = |prefix: &str| -> Vec<u32> {
        let mut lines: Vec<u32> = program
            .unsupported
            .iter()
            .filter(|u| u.construct.starts_with(prefix))
            .map(|u| u.line)
            .collect();
        lines.sort_unstable();
        lines
    };
    assert_eq!(lines(rustport::ir::CLASS_ATTRIBUTE_SET), [9, 14, 24]);
    assert_eq!(lines(rustport::ir::MODULE_GLOBAL_SET), [18, 19, 25]);
}

/// Issue #135: a string with an unpaired surrogate is marked where it
/// stands and its value is left out; the rest of the project is read. Two
/// escapes that would make a pair are two unpaired ones in Python. Each
/// shape sits beside the function `f`, which stays without a mark.
#[test]
fn a_string_with_an_unpaired_surrogate_is_marked_and_the_rest_is_read() {
    let after = "\n\ndef f(x: int) -> int:\n    return x + 1\n";
    for (what, text, line) in [
        ("constant", r#"BAD = "\ud800""#, 1),
        ("two halves", r#"BAD = "\ud83d\ude00""#, 1),
        ("last code point", r#"BAD = "\udfff""#, 1),
        ("dict key", r#"T = {"\ud800": 1}"#, 1),
        ("f-string part", r#"BAD = f"{1}\ud800""#, 1),
        ("f-string format", r#"BAD = f"{1:\ud800>3}""#, 1),
        (
            "default",
            "def g(x: str = \"\\ud800\") -> str:\n    return x",
            1,
        ),
        (
            "f-string format in a default",
            "def g(x: str = f\"{1:\\ud800>3}\") -> str:\n    return x",
            1,
        ),
        (
            "enum value",
            "from enum import Enum\n\n\nclass E(Enum):\n    A = \"\\ud800\"",
            5,
        ),
        (
            "Literal",
            "from typing import Literal\n\n\ndef g(x: Literal[\"a\", \"\\ud800\"]) -> str:\n    return x",
            4,
        ),
        (
            "Literal in a string annotation",
            "from typing import Literal\n\n\ndef g(x: \"Literal['\\\\ud800']\") -> str:\n    return x",
            4,
        ),
        (
            "annotation",
            "def g(x: \"\\ud800\") -> str:\n    return x",
            1,
        ),
        ("class attribute", "class C:\n    TAG = \"\\ud800\"", 2),
        (
            "pattern",
            "def g(x: str) -> int:\n    match x:\n        case \"\\ud800\":\n            return 1\n    return 0",
            3,
        ),
        ("statement", r#"print("\ud800".isascii())"#, 1),
        (
            "docstring something reads",
            "def g() -> None:\n    \"\"\"\\ud800\"\"\"\n\n\nprint(g.__doc__)",
            2,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.py"), format!("{text}{after}")).unwrap();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let marks: Vec<(u32, &str)> = program
            .unsupported
            .iter()
            .map(|u| (u.line, u.construct.as_str()))
            .collect();
        assert_eq!(
            marks,
            [(
                line,
                "unpaired surrogate in a string (a Rust String cannot hold it)"
            )],
            "{what}"
        );
        assert_eq!(function(&program, "main.py", "f").returns, Type::Int);
        if let Some(Item::Const(c)) = program.item("main.py", "BAD") {
            assert_eq!(c.literal, None, "{what}");
        }
    }
}

/// Review of PR #140: whether the project names `__doc__` is asked of the
/// sources once, not once per file with a surrogate. 2000 files of 20 KB,
/// each with one, take at most three times as long plus a second as the
/// same files with one in a single file (the same reading and parsing).
/// Each run twice keeping the faster.
#[test]
fn surrogates_in_2000_files_read_in_time() {
    let n = 2000;
    let mut took = Vec::new();
    for every in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let comment = format!("# {}\n", "x".repeat(20_000));
        for i in 0..n {
            let bad = if every || i == 0 { "\\ud800" } else { "a" };
            fs::write(
                dir.path().join(format!("m{i}.py")),
                format!("{comment}C = \"{bad}\"\n"),
            )
            .unwrap();
        }
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
            fastest = fastest.min(started.elapsed().as_secs_f64());
            assert_eq!(program.unsupported.len(), if every { n } else { 1 });
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "one file {:.2}s, every file {:.2}s",
        took[0],
        took[1]
    );
}

/// The values just outside the surrogates, an emoji written as itself, as
/// one escape and as a name, and a docstring nothing reads (issue #135)
/// get no mark, and the values reach the intermediate representation.
#[test]
fn strings_without_an_unpaired_surrogate_keep_their_values() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "\"\"\"\\ud800\"\"\"\nLOW = \"\\ud7ff\"\nHIGH = \"\\ue000\"\nFACE = \"\\U0001F600\"\nSAME = \"\u{1F600}\"\nNAMED = \"\\N{GRINNING FACE}\"\nTEXT = r\"\\ud800\"\n\n\ndef f() -> str:\n    \"\"\"\\ud800\"\"\"\n    return FACE\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    for (name, value) in [
        ("LOW", "\u{d7ff}"),
        ("HIGH", "\u{e000}"),
        ("FACE", "\u{1F600}"),
        ("SAME", "\u{1F600}"),
        ("NAMED", "\u{1F600}"),
        ("TEXT", "\\ud800"),
    ] {
        let Some(Item::Const(c)) = program.item("main.py", name) else {
            panic!("{name}");
        };
        assert_eq!(c.literal, Some(value.into()), "{name}");
    }
}

/// Issue #135: a source file whose name is not UTF-8 is listed and not
/// read (Python gives its bytes as surrogates); the other files are.
#[test]
fn a_file_name_that_is_not_utf8_is_listed_and_not_read() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9.py")),
        "BAD = 1\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        "def f(x: int) -> int:\n    return x\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let marks: Vec<(&str, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.construct.as_str()))
        .collect();
    assert_eq!(
        marks,
        [(
            "caf\\udce9.py",
            "unpaired surrogate in a file name (not UTF-8, the file is not read)"
        )]
    );
    let files: Vec<&str> = program.modules.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(files, ["main.py"]);
}

/// Issue #83 (Momus's review of PR #81): two top-level module imports
/// that bind one name (`import app` and `import app.klass` both bind
/// `app`) stop: their two `use .. as app;` lines would not compile
/// (E0252). One import per name, or `import app.klass as klass`, passes.
#[test]
fn two_module_imports_binding_one_name_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("app")).unwrap();
    fs::write(dir.path().join("app/__init__.py"), "NAME = \"app\"\n").unwrap();
    fs::write(dir.path().join("app/klass.py"), "SIZE = 1\n").unwrap();
    fs::write(dir.path().join("app/other.py"), "SIZE = 2\n").unwrap();
    fs::write(
        dir.path().join("both.py"),
        "import app\nimport app.klass\nimport app\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("subs.py"),
        "import app.klass\nimport app.other\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("fine.py"),
        "import app\nimport app.klass as klass\nfrom app import other\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        stops,
        [
            ("both.py", 2, "two module imports bind the name app"),
            ("subs.py", 2, "two module imports bind the name app"),
        ]
    );
}

/// Issue #83: the worst shapes of 2000 for the new lookups read in time:
/// 2000 functions whose parameters have module names (each read looks at
/// its function's symbols), 2000 stores through a package alias, 2000
/// stores to an imported class's attributes, 2000 attributes stored on
/// `self` in one method (each store asks whether its object is a class).
#[test]
fn module_alias_and_class_lookups_of_2000_read_in_time() {
    let n = 2000;
    for shape in ["shadow", "alias", "klass", "selfs"] {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("app")).unwrap();
        fs::write(
            dir.path().join("app/__init__.py"),
            "from . import consts as settings\n",
        )
        .unwrap();
        let mut consts = String::new();
        let mut klass = String::from("class Config:\n");
        for i in 0..n {
            consts.push_str(&format!("M{i} = {i}\n"));
            klass.push_str(&format!("    A{i} = {i}\n"));
        }
        fs::write(dir.path().join("app/consts.py"), consts).unwrap();
        fs::write(dir.path().join("app/klass.py"), klass).unwrap();
        let mut main = String::from(
            "import app\nfrom app import settings\nfrom app.klass import Config\n\n\n",
        );
        match shape {
            "shadow" => {
                for i in 0..n {
                    main.push_str(&format!(
                        "def f{i}(settings, app):\n    return settings, app\n\n\n"
                    ));
                }
            }
            "alias" => {
                main.push_str("def bump() -> None:\n");
                for i in 0..n {
                    main.push_str(&format!("    app.settings.M{i} = {}\n", i + 1));
                }
            }
            "klass" => {
                main.push_str("def bump() -> None:\n");
                for i in 0..n {
                    // Another type than the first value's: no state.
                    main.push_str(&format!("    Config.A{i} = \"{i}\"\n"));
                }
            }
            _ => {
                main.push_str("class Box:\n    def __init__(self) -> None:\n");
                for i in 0..n {
                    main.push_str(&format!("        self.x{i} = {i}\n"));
                }
            }
        }
        fs::write(dir.path().join("main.py"), main).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let elapsed = started.elapsed();
        assert!(elapsed.as_secs() < 60, "{shape}: {elapsed:?}");
        let stops = program.unsupported.len();
        let rebound = program
            .modules
            .iter()
            .find(|m| m.file == "app/consts.py")
            .unwrap()
            .items
            .iter()
            .filter(|item| matches!(item, rustport::ir::Item::Const(c) if c.mutated))
            .count();
        let expected = match shape {
            "klass" => (n, 0),
            "alias" => (0, n),
            _ => (0, 0),
        };
        assert_eq!((stops, rebound), expected, "{shape}");
    }
}

/// Issue #83 (Argus's review of PR #81): marking n unsupported constructs
/// in one file costs n, not n² (each mark split the whole file and
/// searched the list: 6.1 s at n=8000 where n=2000 took 0.6 s). Two
/// shapes, a module used as a value and a file removal per line, at
/// n=2000, 4000 and 8000: every mark is listed once, each run is in time,
/// and four times the marks take under four times as long plus half a
/// second (linear: about 3x; main's code: 8-10x). Each size runs twice
/// and keeps the faster run, so a busy machine slowing one run does not
/// fail the test.
#[test]
fn unsupported_marks_cost_their_number() {
    for (shape, line) in [
        ("value", "show(consts)  # {i}"),
        ("unlink", "Path('f{i}').unlink()"),
    ] {
        let mut took = Vec::new();
        for n in [2000usize, 4000, 8000] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("consts.py"), "MODE = 0o700\n").unwrap();
            let mut text = String::from(
                "import consts\nfrom pathlib import Path\n\n\ndef show(x):\n    return x\n\n\n",
            );
            for i in 0..n {
                text.push_str(&line.replace("{i}", &i.to_string()));
                text.push('\n');
            }
            fs::write(dir.path().join("main.py"), text).unwrap();
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = std::time::Instant::now();
                let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed();
                assert!(elapsed.as_secs() < 60, "{shape} n={n}: {elapsed:?}");
                assert_eq!(program.unsupported.len(), n, "{shape} n={n}");
                fastest = fastest.min(elapsed.as_secs_f64());
            }
            took.push(fastest);
        }
        assert!(
            took[2] < 4.0 * took[0] + 0.5,
            "{shape}: n=2000 {:.2}s, n=8000 {:.2}s",
            took[0],
            took[2]
        );
    }
}

/// Issue #86 (Argus's review of PR #85): names a package re-exports
/// (`pkg/__init__.py` with n lines `from .impl import fK`, `main.py` with n
/// lines `from pkg import fK`) cost their number, not n²: finding whether
/// each imported name is a project class scanned the package's whole
/// top level once per name (46 s at n=8000, 186 s at 16000). A class
/// re-exported the same way is still followed: a store to its attribute
/// stops once at every size. n=2000 and 8000, each run twice keeping the
/// faster: four times the names take under seven times as long plus a
/// second. The code before took 12 times as long; now it is 4.4 to 5.3
/// times, by the machine.
#[test]
fn reexported_names_cost_their_number() {
    let mut took = Vec::new();
    for n in [2000usize, 8000] {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("pkg")).unwrap();
        let mut init = String::from("from .impl import Config\n");
        let mut implementation = String::from("class Config:\n    MODE = 1\n");
        let mut main = String::from("from pkg import Config\n");
        for i in 0..n {
            init.push_str(&format!("from .impl import f{i}\n"));
            implementation.push_str(&format!("\n\ndef f{i}() -> int:\n    return {i}\n"));
            main.push_str(&format!("from pkg import f{i}\n"));
        }
        main.push_str(
            "\n\ndef bump() -> None:\n    Config.MODE = \"2\"\n\n\nprint(f0(), Config.MODE)\n",
        );
        fs::write(dir.path().join("pkg/__init__.py"), init).unwrap();
        fs::write(dir.path().join("pkg/impl.py"), implementation).unwrap();
        fs::write(dir.path().join("main.py"), main).unwrap();
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let stops: Vec<(&str, u32, &str)> = program
                .unsupported
                .iter()
                .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
                .collect();
            assert_eq!(
                stops,
                [(
                    "main.py",
                    n as u32 + 5,
                    "class attribute set outside its class body (the rules make class attributes constants)"
                )],
                "n={n}"
            );
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 7.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=8000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Issue #72 (Momus's review of PR #70): a module constant that another
/// binding of its name shadows anywhere (a parameter, `except .. as`,
/// `import .. as`, a match capture) gives no bound: `def make(d, mode=0o755)`
/// beside `mode = 0o700` makes 0755 folders, and a bound of 0o700 would
/// stop the right conversion at its write.
#[test]
fn folder_modes_leave_out_constants_another_binding_shadows() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from pathlib import Path
from os import sep as ALIAS

mode = 0o700
FAILED = 0o700
ALIAS = 0o700
CAPTURED = 0o700
PLAIN = 0o750


def make(d: str, mode: int = 0o755) -> None:
    Path(d).mkdir(mode=mode)


def uses(d: str) -> None:
    Path(d, "f").mkdir(mode=FAILED)
    Path(d, "a").mkdir(mode=ALIAS)
    Path(d, "c").mkdir(mode=CAPTURED)
    Path(d, "p").mkdir(mode=PLAIN)


def catch() -> None:
    try:
        pass
    except OSError as FAILED:
        print(FAILED)


def pick(v: object) -> None:
    match v:
        case {"mode": CAPTURED}:
            print(CAPTURED)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let got: Vec<(u32, Option<u64>)> = program.modules[0]
        .file_modes
        .iter()
        .map(|r| (r.line, r.bound))
        .collect();
    assert_eq!(
        got,
        [
            (12, None),
            (16, None),
            (17, None),
            (18, None),
            (19, Some(0o750)),
        ]
    );
    // `from m import *` may bind any name: no module constant at all.
    fs::write(
        dir.path().join("main.py"),
        "from pathlib import Path\nfrom os.path import *\n\nDIR_MODE = 0o700\n\n\ndef make(d: str) -> None:\n    Path(d).mkdir(mode=DIR_MODE)\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(program.modules[0].file_modes[0].bound, None);
}

#[test]
fn syntax_errors_stop_the_frontend() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("bad.py"), "def f(:\n    pass\n").unwrap();
    let err = extract_py(dir.path(), None).unwrap_err();
    assert!(
        err.message()
            .contains("Python 프런트엔드가 소스를 읽지 못했습니다"),
        "{}",
        err.message()
    );
    assert!(
        err.log().unwrap_or_default().contains("bad.py:1"),
        "{:?}",
        err.log()
    );
}

#[test]
fn the_frontend_reads_nothing_outside_the_source_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        dir.path().join("outside.py"),
        "SECRET_MARKER_7f3a = \"leak\"\n",
    )
    .unwrap();
    fs::write(
        src.join("main.py"),
        "from outside import SECRET_MARKER_7f3a\n\ncopy = SECRET_MARKER_7f3a\n",
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let text = serde_json::to_string(&program).unwrap();
    assert!(!text.contains("leak"), "{text}");
    assert!(
        program
            .unsupported
            .iter()
            .any(|u| u.construct == "import from a package (outside)"),
        "{:?}",
        program.unsupported
    );
}

/// Shapes from the PR #7 review (`tests/fixtures/py/review`).
#[test]
fn review_shapes_match_their_snapshot() {
    let program = check_snapshot("review");
    let throws = |file: &str, name: &str| function(&program, file, name).throws;
    let constant = |name: &str| match program.item("main.py", name) {
        Some(Item::Const(c)) => c.clone(),
        other => panic!("{name}: {other:?}"),
    };
    // Reassigned at the top level or through `global`: changed.
    assert!(constant("VERBOSE").mutated && constant("COUNT").mutated);
    assert!(!constant("LIMIT").mutated);
    // A method that raises, called on a local made from its class, on an
    // attribute of a known class, on a loop variable over a hinted list,
    // and on a receiver of unknown class whose method name only a project
    // class has. Iterating a local CSV reader raises too.
    for name in ["run", "refresh_all", "poke", "count_rows"] {
        assert!(throws("main.py", name), "{name}");
    }
    let class = |file: &str, name: &str| match program.item(file, name) {
        Some(Item::Class(c)) => c.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let service = class("store.py", "Service");
    assert!(service.methods[0].function.throws, "Service.refresh");
    // Subscripts and division raise where some handler names their
    // exception; IOError is OSError.
    assert!(throws("main.py", "price") && throws("main.py", "share"));
    for name in ["lookup", "split", "read_or_empty"] {
        assert!(!throws("main.py", name), "{name}");
    }
    // __post_init__ runs in the constructor: it raises, and the field it
    // sets is a field; `field(init=False)` is not a parameter.
    let line = class("store.py", "Line");
    let ctor = line.constructor.as_ref().unwrap();
    assert!(ctor.throws);
    let params: Vec<&str> = ctor.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(params, ["qty", "price"]);
    assert!(line.fields.iter().any(|f| f.name == "total"));
    // A dataclass's own __init__ is kept.
    let pair = class("store.py", "Pair");
    let params: Vec<&str> = pair
        .constructor
        .as_ref()
        .unwrap()
        .params
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(params, ["both"]);
}

/// Issue #188 (`tests/fixtures/py/sums`): the calls of the built-in `sum`
/// that may add floats are listed by line, and the comment at the end of
/// each line says what it adds. Sums of ints and of lists, a project's own
/// `sum` and a variable of that name are not listed.
#[test]
fn sums_that_may_add_floats_are_listed() {
    let program = check_snapshot("sums");
    let source = fs::read_to_string(fixture("sums").join("src/ledger.py")).unwrap();
    let listed = |word: &str| -> Vec<u32> {
        (1..)
            .zip(source.lines())
            .filter(|(_, l)| l.contains("sum") && l.contains(word))
            .map(|(n, _)| n)
            .collect()
    };
    let mut want = [listed("  # floats"), listed("  # not known")].concat();
    want.sort();
    assert_eq!(want.len(), 10, "{want:?}");
    let got: Vec<u32> = program.float_sums.iter().map(|l| l.line).collect();
    assert_eq!(got, want);
    assert_eq!(listed("  # ints").len(), 4);

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("own.py"),
        "def sum(xs):\n    return xs[0]\n\n\nprint(sum([0.1, 0.2]))\n",
    )
    .unwrap();
    fs::write(
        src.join("main.py"),
        "from own import sum\n\nprint(sum([0.1, 0.2]))\n",
    )
    .unwrap();
    assert!(extract_py(&src, None).unwrap().float_sums.is_empty());
}

/// Issue #250: the built-in `input` raises `EOFError`, which a function
/// that catches it does not pass on, and the lines that name it are listed.
/// What the module or a scope around the name binds is not the built-in,
/// here or for another built-in that raises.
#[test]
fn input_raises_and_its_lines_are_listed() {
    let src = common::repo().join("tests/fixtures/skeleton/asks-input/src");
    let program = extract_py(&src, None).unwrap();
    for (name, throws) in [
        ("ask_count", true),
        ("ask_pair", true),
        ("ask_price", true),
        ("read_rest", false),
        ("main", true),
    ] {
        let f = function(&program, "main.py", name);
        let raises = f.raises.iter().any(|r| r == "EOFError");
        assert_eq!((f.throws, raises), (throws, throws), "{name}: {f:?}");
    }
    let source = fs::read_to_string(src.join("main.py")).unwrap();
    let calls: Vec<u32> = (1..)
        .zip(source.lines())
        .filter(|(_, l)| l.contains("input(") && !l.contains("`input()`"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(calls.len(), 4);
    let listed = |p: &Program| p.inputs.iter().map(|l| l.line).collect::<Vec<_>>();
    assert_eq!(listed(&program), calls);

    // The lines listed, and what `f` raises where the module has one.
    let shapes: &[(&str, &[u32], Option<&str>)] = &[
        (
            "def f(input: str) -> int:\n    return len(input)\n",
            &[],
            Some(""),
        ),
        (
            "def f() -> str:\n    input = str\n    return input(3)\n",
            &[],
            Some(""),
        ),
        ("f = lambda input: input\nprint(f(1))\n", &[], None),
        (
            "def input() -> str:\n    return \"\"\n\n\nprint(input())\n",
            &[],
            None,
        ),
        ("class input:\n    pass\n\n\nprint(input())\n", &[], None),
        (
            "class A:\n    input = 1\n\n    def f(self) -> str:\n        return input()\n",
            &[5],
            None,
        ),
        (
            "class A:\n    input = str\n    text = input(1)\n",
            &[],
            None,
        ),
        ("ask = input\nprint(ask())\n", &[1], None),
        (
            "from own import input\n\n\ndef f() -> str:\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "import input\n\n\ndef f() -> str:\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "def g() -> str:\n    from own import input\n    return input()\n\n\nprint(input())\n",
            &[6],
            None,
        ),
        (
            "def f() -> str:\n    def input() -> str:\n        return \"\"\n    return input()\n\n\nprint(input())\n",
            &[7],
            Some(""),
        ),
        (
            "def g(input) -> str:\n    def f() -> str:\n        return input()\n    return f()\n",
            &[],
            None,
        ),
        (
            "def g() -> None:\n    global input\n    input = str\n\n\ndef f() -> str:\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "def f() -> str:\n    global input\n    return input()\n",
            &[3],
            Some("EOFError"),
        ),
        (
            "def f() -> None:\n    for input in [str]:\n        print(input(1))\n\n\nprint(input())\n",
            &[6],
            Some(""),
        ),
        ("for input in [str]:\n    print(input(1))\n", &[], None),
        (
            "with open(\"a\") as input:\n    print(input.read())\n",
            &[],
            None,
        ),
        (
            "def f() -> None:\n    try:\n        print(1)\n    except OSError as input:\n        print(input)\n",
            &[],
            Some(""),
        ),
        (
            "input = str\ndel input\n\n\ndef f() -> str:\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "def f() -> list:\n    return [input for input in [str]]\n",
            &[],
            Some(""),
        ),
        (
            "def f() -> list:\n    return [input() for _ in range(2)]\n",
            &[2],
            Some("EOFError"),
        ),
        (
            "def f(input=input) -> str:\n    return input()\n",
            &[1],
            Some("EOFError"),
        ),
        (
            "try:\n    input = raw_input\nexcept NameError:\n    pass\n\n\ndef f() -> str:\n    return input()\n",
            &[8],
            Some("EOFError"),
        ),
        (
            "try:\n    input = raw_input\nexcept NameError:\n    input = str\n\n\ndef f() -> str:\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "def f(int) -> str:\n    return int(\"3\")\n",
            &[],
            Some("ValueError"),
        ),
        (
            "open = str\n\n\ndef f() -> str:\n    return open(\"3\")\n",
            &[],
            Some(""),
        ),
        (
            "def f(xs) -> list:\n    return [lambda a: int(a), lambda b: float(b)]\n",
            &[],
            Some("ValueError"),
        ),
        // A comprehension beside the call, `:=` in one, and a class body
        // that binds the name later (issue #280).
        (
            "def f(xs) -> list:\n    return [input for input in xs] + [input() for _ in xs]\n",
            &[2],
            Some("EOFError"),
        ),
        (
            "def f(xs) -> str:\n    ys = [input := x for x in xs]\n    return input()\n",
            &[],
            Some(""),
        ),
        (
            "class A:\n    text = input()\n    input = 1\n    texts = [input() for _ in range(2)]\n",
            &[2, 4],
            None,
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let own = "def input() -> str:\n    return \"\"\n";
    fs::write(dir.path().join("own.py"), own).unwrap();
    for (text, lines, raises) in shapes {
        fs::write(dir.path().join("main.py"), text).unwrap();
        let program = extract_py(dir.path(), None).unwrap();
        assert_eq!(&listed(&program), lines, "{text}");
        if let Some(raises) = raises {
            let f = function(&program, "main.py", "f");
            assert_eq!(&f.raises.join(" "), raises, "{text}");
        }
    }

    // As deep as the frontend reads anywhere else.
    let sum = vec!["1"; 900].join(" + ");
    let text = format!("{own}\n\nx = {sum}\nprint(input())\n");
    fs::write(dir.path().join("main.py"), text).unwrap();
    assert!(listed(&extract_py(dir.path(), None).unwrap()).is_empty());
}

/// Issue #253: taking or finding an item that is not there raises, by the
/// type of the receiver, and by either type where it is not known. `pop`
/// counts as `d[k]` and `xs[i]` do, only where some handler names its error.
#[test]
fn a_missing_item_raises_by_the_type_of_the_receiver() {
    let head = "import os\n\nBOOKS: list[str] = []\n\n\n";
    let handler = |name: &str| {
        format!(
            "\n\ndef safe() -> None:\n    try:\n        print(1)\n    except {name}:\n        pass\n"
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let either = ["KeyError", "ValueError"];
    for (params, body, caught, want) in [
        (
            "xs: list[int]",
            "xs.remove(1)",
            "OSError",
            &["ValueError"][..],
        ),
        ("xs: set[int]", "xs.remove(1)", "OSError", &["KeyError"]),
        ("xs", "xs.remove(1)", "OSError", &either),
        ("", "BOOKS.remove('a')", "OSError", &["ValueError"]),
        // A type that is not one of these counts as an unknown one.
        ("xs: list[int] | None", "xs.remove(1)", "OSError", &either),
        (
            "xs: list[int] | None",
            "if xs is not None:\n        xs.remove(1)",
            "OSError",
            &either,
        ),
        ("s: str | None", "s.index('a')", "OSError", &["ValueError"]),
        ("b: bytes", "b.index(b'a')", "OSError", &["ValueError"]),
        // A parameter named like the module that the file imports.
        ("os: list[int]", "os.index(1)", "OSError", &["ValueError"]),
        ("p: str", "import os\n    os.remove(p)", "KeyError", &[]),
        ("xs: list[int]", "xs.index(1)", "OSError", &["ValueError"]),
        ("s: str", "s.index('a', 1)", "OSError", &["ValueError"]),
        ("s: str", "s.rindex('a')", "OSError", &["ValueError"]),
        ("xs: list[int]", "xs.pop()", "IndexError", &["IndexError"]),
        ("xs: list[int]", "xs.pop(0)", "LookupError", &["IndexError"]),
        ("xs: set[int]", "xs.pop()", "KeyError", &["KeyError"]),
        ("d: dict[str, int]", "d.pop('a')", "KeyError", &["KeyError"]),
        ("it", "next(it)", "OSError", &["StopIteration"]),
        // Nothing here can raise, or nothing names what it raises.
        ("xs: list[int]", "xs.pop()", "KeyError", &[]),
        ("d: dict[str, int]", "d.pop('a')", "IndexError", &[]),
        ("d: dict[str, int]", "d.pop('a', 0)", "KeyError", &[]),
        ("xs: set[int]", "xs.discard(1)", "KeyError", &[]),
        ("s: str", "s.find('a')", "ValueError", &[]),
        ("p: str", "os.remove(p)", "KeyError", &[]),
        (
            "xs: list[int]",
            "try:\n        xs.remove(1)\n    except ValueError:\n        pass",
            "OSError",
            &[],
        ),
    ] {
        let text = format!(
            "{head}def f({params}) -> None:\n    {body}\n{}",
            handler(caught)
        );
        fs::write(dir.path().join("main.py"), &text).unwrap();
        let program = extract_py(dir.path(), None).unwrap();
        let f = function(&program, "main.py", "f");
        assert_eq!(f.raises, want, "{text}");
        assert_eq!(f.throws, !want.is_empty(), "{text}");
    }
}

/// Issue #212 (`tests/fixtures/py-sums-later`): a list, set, dict or field
/// that starts with ints may be given floats later (`totals = [0, 0]`,
/// `totals[i] += price`), and only the ones that never are count as ints.
/// The comment at the end of each line says what its `sum` adds; "not
/// known" counts as floats.
#[test]
fn sums_of_values_put_in_later_are_listed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py-sums-later");
    let source = fs::read_to_string(src.join("main.py")).unwrap();
    let lines = |words: &[&str]| -> Vec<u32> {
        (1..)
            .zip(source.lines())
            .filter(|(_, l)| words.iter().any(|w| l.contains(w)))
            .map(|(n, _)| n)
            .collect()
    };
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.float_sums.iter().all(|l| l.file == "main.py"));
    let got: Vec<u32> = program.float_sums.iter().map(|l| l.line).collect();
    let want = lines(&["  # floats", "  # not known"]);
    assert_eq!(want.len(), 19);
    assert_eq!(got, want);
    assert_eq!(lines(&["  # ints"]).len(), 7);
}

/// Issue #280: a list, set or dict that one statement gives two names may be
/// given floats through either, `:=` in a comprehension binds a name of the
/// function around it, and a field may be reached by the text of its name.
/// A sum is listed there, and not where only ints go in.
#[test]
fn sums_of_what_is_reached_another_way_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let main = |text: &str| fs::write(dir.path().join("main.py"), text).unwrap();
    let listed = |rel: &str| {
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        program.float_sums.iter().any(|l| l.file == rel)
    };
    for (body, want) in [
        ("a = b = [0, 0]; b[0] += ps[0]; return sum(a)", true),
        ("a = b = [0, 0]; a[0] = ps[0]; return sum(b)", true),
        ("a = b = {1, 2}; a.add(ps[0]); return sum(b)", true),
        ("a = b = {1: 1}; a[1] = ps[0]; return sum(b.values())", true),
        (
            "a, b = c = ([0], [0]); c[0][0] = ps[0]; return sum(a)",
            true,
        ),
        ("a = (b := [0, 0]); a[0] = ps[0]; return sum(b)", true),
        ("g(a := [0, 0], ps); return sum(a)", true),
        ("(a := [0, 0]).append(ps[0]); return sum(a)", true),
        (
            "a = 0; b = [a := a + p for p in ps]; return sum([a, 1])",
            true,
        ),
        (
            "a = 0; b = [[a := p for p in ps] for _ in ps]; return sum([a, 1])",
            true,
        ),
        (
            "a = 0; return (lambda p: [a := p, sum([a, 1])])(ps[0])",
            true,
        ),
        ("a = [0, 0]; a[0] += 1; return sum(a)", false),
        ("a = b = 0; a += 1; return sum([a, b])", false),
        ("return sum(a) if (a := [1, 2]) else 0", false),
        (
            "a = 0; b = [a := n for n in range(3)]; return sum([a, 1])",
            false,
        ),
    ] {
        main(&format!("def f(ps: list[float]) -> float:\n    {body}\n"));
        assert_eq!(listed("main.py"), want, "{body}");
    }
    for (store, sum, want) in [
        ("self.xs = xs = [0]; xs[0] = p", "sum(c.xs)", true),
        ("self.xs = self.ys = [0]; self.ys[0] = p", "sum(c.xs)", true),
        ("getattr(self, 'xs')[0] = p", "sum(c.xs)", true),
        ("getattr(self, name)[0] = p", "sum(c.xs)", true),
        ("getattr(self, 'xs')[0] = 3", "sum(c.xs)", false),
        ("getattr(self, 'ys')[0] = p", "sum(c.xs)", false),
        ("self.__dict__['n'] = p", "sum([c.n, 1])", true),
        ("self.__dict__['n'] += p", "sum([c.n, 1])", true),
        ("self.__dict__[name] = p", "sum([c.n, 1])", true),
        ("self.__dict__['xs'][0] = p", "sum(c.xs)", true),
        ("self.__dict__.update(n=p)", "sum([c.n, 1])", true),
        ("self.__dict__['m'] = p", "sum([c.n, 1])", false),
        ("print(self.__dict__['n'])", "sum([c.n, 1])", false),
    ] {
        main(&format!(
            "class C:\n    def __init__(self) -> None:\n        self.xs = [0]\n        self.n = 0\n\n    def put(self, p: float, name: str) -> None:\n        {store}\n\n\ndef f(c: C) -> float:\n    return {sum}\n"
        ));
        assert_eq!(listed("main.py"), want, "{store}");
    }
    fs::write(
        dir.path().join("rates.py"),
        "HELD = [0]\nprint(sum(HELD))\n",
    )
    .unwrap();
    for (import, want) in [("rates", true), ("math", false)] {
        main(&format!("from {import} import *\n\nHELD[0] += 0.5\n"));
        assert_eq!(listed("rates.py"), want, "{import}");
    }
}

/// Issue #212: the type of a name is worked out once, not once for each
/// name that is made from it. Comprehensions inside each other that unpack
/// five names each took minutes at twelve levels, and as many classes with
/// a field of the same name are read in a time that grows with their
/// number. A type is followed 40 steps: past them the sum of ints is listed
/// too, which never makes a result wrong.
#[test]
fn sums_over_nested_comprehensions_and_2000_fields_read_in_time() {
    const LAST: usize = 10;
    let nested = |levels: usize, first: &str| {
        let mut rows = format!("[({first}, 2, 3, 4, 5)]");
        for i in 0..levels {
            let names = ["a", "b", "c", "d", "e"].map(|n| format!("{n}{i}"));
            let names = names.join(", ");
            rows = format!("[({names}) for {names} in {rows}]");
        }
        format!("print(sum(a + b + c + d + e for a, b, c, d, e in {rows}))\n")
    };
    let fields: String = (0..2000)
        .map(|i| {
            format!(
                "class C{i}:\n    def __init__(self) -> None:\n        self.total = 0\n\n    def add(self, n: int) -> None:\n        self.total += n\n\n\ndef f{i}(cs: list[C{i}]) -> int:\n    return sum(c.total for c in cs)\n\n\n"
            )
        })
        .collect();
    for (name, source, listed) in [
        ("nested ints", nested(LAST, "1"), 0),
        ("nested floats", nested(LAST, "1.5"), 1),
        ("one level more", nested(LAST + 1, "1"), 1),
        ("fields", fields, 0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.py"), source).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(program.float_sums.len(), listed, "{name}");
        let elapsed = started.elapsed();
        assert!(elapsed.as_secs() < 20, "{name}: {elapsed:?}");
    }
}

/// Issue #212: a field without a hint has the type of the first value put
/// in it. When the run saw floats there too, it is a number of either kind;
/// a hint `int` stays, and so does a field that held only ints.
#[test]
fn a_field_that_starts_as_an_int_and_took_floats_is_a_number() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "class Cart:
    def __init__(self) -> None:
        self.total = 0
        self.parts = [0]
        self.count = 0
        self.stated: int = 0

    def put(self, price: float) -> None:
        self.total += price
        self.parts.append(price)
        self.count += 1
        self.stated += price
",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {},
            "classes": {"main.py:Cart": {
                "total": ["float", "int"],
                "parts": ["list[float | int]"],
                "count": ["int"],
                "stated": ["float", "int"],
            }}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let fields = |observed: Option<&frontend::Observations>| -> Vec<Type> {
        let program = extract_py(dir.path(), observed).unwrap_or_else(|e| panic!("{e:?}"));
        match program.item("main.py", "Cart") {
            Some(Item::Class(c)) => c.fields.iter().map(|f| f.ty.clone()).collect(),
            other => panic!("{other:?}"),
        }
    };
    let list = |element: Type| Type::Array {
        element: Box::new(element),
    };
    let ints = [Type::Int, list(Type::Int), Type::Int, Type::Int];
    assert_eq!(fields(None), ints);
    assert_eq!(
        fields(Some(&observed)),
        [Type::Num, list(Type::Num), Type::Int, Type::Int]
    );
}

/// Issue #388: a program makes only the classes below its base exception,
/// and an object is recorded by its own class, so the type of a field that
/// the base class sets was not known, and every class below was refused with
/// it. What was seen in the objects of the classes below counts for it, all
/// of them together; a name that a class sets itself is its own. The class
/// with a field of a type no struct can have keeps what its own objects
/// showed.
#[test]
fn a_field_of_an_exception_has_the_type_seen_in_the_classes_below_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "class AppError(Exception):
    def __init__(self, message, code, hint=None):
        super().__init__(message)
        self.code = code
        self.hint = hint


class NotFound(AppError):
    pass


class NoPage(NotFound):
    pass


class Invalid(AppError):
    def __init__(self, name):
        super().__init__(f\"bad name: {name}\", 400)


class Own(AppError):
    def __init__(self):
        super().__init__(\"own\", 1)
        self.code = \"E1\"


class Held(Exception):
    def __init__(self, what):
        super().__init__(\"held\")
        self.what = what


class HeldError(Held):
    pass
",
    )
    .unwrap();
    let app = |code: &str, hint: &str| serde_json::json!({"code": [code], "hint": [hint]});
    let init =
        |params: serde_json::Value| serde_json::json!({"params": params, "returns": ["None"]});
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:AppError.__init__": init(serde_json::json!({
                    "message": ["str"], "code": ["int"], "hint": ["None", "str"]})),
                "main.py:Invalid.__init__": init(serde_json::json!({"name": ["str"]})),
                "main.py:Held.__init__": init(serde_json::json!({
                    "what": ["int", "main.NotFound"]})),
            },
            "classes": {
                "main.py:NoPage": app("int", "str"),
                "main.py:Invalid": app("int", "None"),
                "main.py:Own": app("str", "None"),
                "main.py:Held": {"what": ["int"]},
                "main.py:HeldError": {"what": ["main.NotFound"]},
            }
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(dir.path(), Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let skeleton = rustport::skeleton::generate(&program, "app");
    let code = &skeleton.modules[0].header;
    for (name, fields) in [
        ("AppError", "code: i64,\n    pub hint: Option<String>"),
        ("NotFound", "code: i64,\n    pub hint: Option<String>"),
        ("NoPage", "code: i64,\n    pub hint: Option<String>"),
        ("Invalid", "code: i64,\n    pub hint: Option<String>"),
        ("Own", "code: String,\n    pub hint: Option<String>"),
        ("Held", "what: i64"),
        ("HeldError", "what: i64"),
    ] {
        let expect =
            format!("pub struct {name} {{\n    pub message: String,\n    pub {fields},\n}}");
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let new = skeleton.slot("main_py::NoPage::new").unwrap();
    assert_eq!(
        new.signature.as_deref(),
        Some("pub fn new(message: &str, code: i64, hint: Option<&str>) -> Self")
    );
    assert_eq!(
        new.rule_body.as_deref(),
        Some(
            "{\n    let base = NotFound::new(message, code, hint);\n    NoPage {\n        message: base.message,\n        code: base.code,\n        hint: base.hint,\n    }\n}"
        )
    );
    assert_eq!(
        program.notes,
        [
            "main.py: Held.what: 상속한 클래스의 객체에서 본 타입까지 합치면(int, main.NotFound) 옮길 수 없어 이 클래스의 객체에서 본 타입만 씁니다"
        ]
    );
}

/// Review of PR #393: one field of a base exception whose type nothing says
/// (`details or {}`, `len(message)`, a `dict` hint without its values) took
/// every class below it out of the program, where each had been there
/// without the field. They are there again, and say what they are without.
#[test]
fn the_classes_below_an_exception_stay_without_a_field_that_has_no_type() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "class AppError(Exception):
    def __init__(self, message: str, code: int, details=None, extra: dict = None):
        super().__init__(message)
        self.code = code
        self.details = details or {}
        self.size = len(message)
        self.extra = extra


class NotFound(AppError):
    pass


class Invalid(AppError):
    def __init__(self, name: str):
        super().__init__(name, 400)
        self.name = name
",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let skeleton = rustport::skeleton::generate(&program, "app");
    let code = &skeleton.modules[0].header;
    for expect in [
        "pub struct NotFound {\n    pub message: String,\n    pub code: i64,\n}",
        "pub struct Invalid {\n    pub message: String,\n    pub code: i64,\n    pub name: String,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let new = skeleton.slot("main_py::Invalid::new").unwrap();
    assert_eq!(
        new.signature.as_deref(),
        Some("pub fn new(name: &str) -> Self")
    );
    let unknown = "타입 힌트도 실행 중 관찰한 타입도 없음";
    for name in ["NotFound", "Invalid"] {
        let note = format!(
            "main.py: {name}: 상위 클래스의 필드를 struct에 넣지 못했습니다: details({unknown}), size({unknown}), extra({unknown})"
        );
        assert!(skeleton.notes.contains(&note), "{:?}", skeleton.notes);
        let slot = skeleton.slot(&format!("main_py::{name}::new")).unwrap();
        let hints = slot.hints.join("\n");
        assert!(
            hints.ends_with("The struct has no place for `details`, `size`, `extra`."),
            "{hints}"
        );
    }
}

/// Issue #280: `rate = 0` in a class body stays the constant `0` that the
/// rules write, also when code outside the class gave an object a float of
/// that name (one of its own methods makes it a field, issue #398). The
/// report says so, where it said that the attribute took the number type.
#[test]
fn a_class_attribute_that_took_floats_is_noted_as_a_constant() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "class Rate:
    rate = 0
    seen = 0


def put(one: Rate, rate: float) -> None:
    one.rate = rate
",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {},
            "classes": {"main.py:Rate": {"rate": ["float", "int"], "seen": ["int"]}}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(dir.path(), Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    match program.item("main.py", "Rate") {
        Some(Item::Class(c)) => assert!(c.fields.iter().all(|f| f.ty == Type::Int)),
        other => panic!("{other:?}"),
    }
    let about = |name: &str| -> Vec<&String> {
        program.notes.iter().filter(|n| n.contains(name)).collect()
    };
    assert_eq!(
        about("Rate.rate"),
        ["main.py: Rate.rate: 실행 중 int와 float이 모두 왔지만 클래스 속성은 상수로 남습니다"]
    );
    assert!(about("Rate.seen").is_empty());
}

/// The program of issue #398, with more of its kind: what the class says is
/// the first value of an attribute that a method gives the object.
const OWN_VALUES: &str = "from dataclasses import dataclass
from typing import ClassVar


class ApiError(Exception):
    status_code = 500

    def __init__(self, message: str, status_code: int | None = None) -> None:
        super().__init__(message)
        if status_code is not None:
            self.status_code = status_code


class Bad(ApiError):
    status_code = 400


class Worse(Bad):
    pass


class Teapot(ApiError):
    status_code = None


class Named(ApiError):
    status_code = \"none\"


class Plain(Exception):
    status_code = 1


class Counter:
    count = 0
    label = None
    rate = 1
    kind = \"c\"
    size: ClassVar[int] = 3
    __step = 2

    def add(self) -> None:
        self.count += 1

    def name(self, label: str, rate: float) -> None:
        self.label = label
        self.rate, self.size = rate, 4

    def widen(self) -> None:
        self.__step = self.__step + 1


@dataclass
class Point:
    x: int = 0
    y = 5
    z = 6

    def move(self) -> None:
        self.x = 1
        self.y = 7
";

/// Issue #398: `status_code = 500` in the class and `self.status_code =
/// status_code` in its `__init__` was the constant alone, and what the
/// object got was lost without a word. It is a field that starts as the
/// value of the class, which stays a constant for `ApiError.status_code`.
#[test]
fn a_class_attribute_that_a_method_gives_the_object_is_a_field() {
    let program = program_of(&[("main.py", OWN_VALUES)]);
    let skeleton = rustport::skeleton::generate(&program, "app");
    let code = &skeleton.modules[0].header;
    let own = |field: &str| {
        format!(
            "    /// The value of the class itself, which the field `{field}` of an object starts with.\n"
        )
    };
    for expect in [
        "pub struct ApiError {\n    pub message: String,\n    pub status_code: i64,\n}".to_string(),
        format!("impl ApiError {{\n{}    pub const STATUS_CODE: i64 = 500;\n}}", own("status_code")),
        // Set again in the class alone: the field is the one above.
        "pub struct Bad {\n    pub message: String,\n    pub status_code: i64,\n}".to_string(),
        "impl Bad {\n    pub const STATUS_CODE: i64 = 400;\n}".to_string(),
        "pub struct Worse {\n    pub message: String,\n    pub status_code: i64,\n}".to_string(),
        // To a value that the field above cannot hold.
        "pub struct Teapot {\n    pub message: String,\n    pub status_code: Option<i64>,\n}".to_string(),
        format!("impl Teapot {{\n{}    pub const STATUS_CODE: Option<i64> = None;\n}}", own("status_code")),
        "pub struct Named {\n    pub message: String,\n    pub status_code: py::Value,\n}".to_string(),
        // No object has its own: as before.
        "pub struct Plain {\n    pub message: String,\n}".to_string(),
        "impl Plain {\n    pub const STATUS_CODE: i64 = 1;\n}".to_string(),
        "pub struct Counter {\n    pub count: i64,\n    pub label: Option<String>,\n    pub rate: py::Num,\n    pub size: i64,\n    #[serde(rename = \"__step\")]\n    pub step: i64,\n}".to_string(),
        "    pub const KIND: &'static str = \"c\";\n".to_string(),
        format!("{}    pub const LABEL: Option<String> = None;\n", own("label")),
        // A field of the dataclass, one of an object and one of the class.
        "pub struct Point {\n    pub x: i64,\n    pub y: i64,\n}".to_string(),
        "    pub const Z: i64 = 6;\n".to_string(),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    // The rules make an object without an `__init__`, and tell the model
    // what one starts with where a class below says another value.
    let slot = |id: &str| skeleton.slot(&format!("main_py::{id}::new")).unwrap();
    assert_eq!(slot("Counter").rule_body, None, "an int cannot be a Num");
    for (name, value) in [
        ("Bad", "400"),
        ("Worse", "400"),
        ("Teapot", "None"),
        ("Named", "'none'"),
    ] {
        let slot = slot(name);
        assert_eq!(slot.rule_body, None, "{name}");
        let hint = format!(
            " Its `status_code` starts as `{value}`, as a class below the one that sets it says."
        );
        assert!(slot.hints.concat().ends_with(&hint), "{:?}", slot.hints);
    }
    let point = class(&program, "main.py", "Point");
    let params = &point.constructor.as_ref().unwrap().params;
    assert_eq!(
        params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["x"]
    );
}

/// Issue #409: Python keeps `self.__size` as `_Shop__size`, and the record
/// had no `__size`: a private field without a hint had no type. An object
/// has a `__size` of each class that sets one, here with three types, and
/// each is under the class that spells it: `_Shop` drops the underscores of
/// its name, `__` has none to give, and `__kind__` is no private name.
#[test]
fn a_private_field_is_seen_in_the_class_that_spells_it() {
    let files = [
        (
            "base.py",
            "class _Shop:
    def __init__(self, size):
        self.__size = size
        self.__kind__ = \"shop\"
        self._Shop__plain = 1

    def size(self):
        return self.__size


class __:
    def __init__(self):
        self.__size = None
",
        ),
        (
            "main.py",
            "import sys

from base import _Shop, __


class Market(_Shop):
    def __init__(self, size, name):
        super().__init__(size)
        self.__size = name

    class Stall:
        def __init__(self):
            self.__size = [0.5]

        def first(self):
            return self.__size[0]

    def both(self):
        return self.size(), self.__size


class Street(Market):
    def rename(self):
        self.__size = True


market = Market(3, \"m\")
setattr(market, \"_Market__\" + sys.argv[1], 1)
street = Street(4, \"s\")
street.rename()
stall = Market.Stall()


def show(market, street, stall, odd):
    print(market.both(), street.both(), stall.first(), sorted(vars(street)), len(vars(odd)))


show(market, street, stall, __())
",
        ),
    ];
    let input = read_sample(&files, "[\"from_data\"]");
    assert_eq!(
        input.observed.unwrap().json["classes"],
        serde_json::json!({
            "base.py:_Shop": {"__size": ["int"]},
            "base.py:__": {"__size": ["None"]},
            "main.py:Market": {
                "__kind__": ["str"],
                "_Shop__plain": ["int"],
                "__size": ["str"],
            },
            "main.py:Market.Stall": {"__size": ["list[float]"]},
            "main.py:Street": {
                "__kind__": ["str"],
                "_Shop__plain": ["int"],
                "__size": ["bool"],
            },
        })
    );
    let size = |file: &str, name: &str| {
        let fields = &class(&input.program, file, name).fields;
        (fields.iter().find(|f| f.name == "__size")).map(|f| f.ty.clone())
    };
    assert_eq!(size("base.py", "_Shop"), Some(Type::Int));
    assert_eq!(size("main.py", "Market"), Some(Type::String));
}

/// Issue #409 with #398 and #388: `__code` of an exception and of the one
/// below it are two fields, also where one is the value of the class. The
/// struct below has no place for both, and the prompt says so.
#[test]
fn a_private_value_of_a_class_is_not_that_of_the_class_above() {
    let source = "class ApiError(Exception):
    __code = 500

    def __init__(self, message, code=None):
        super().__init__(message)
        if code is not None:
            self.__code = code

    def code(self):
        return self.__code


class Bad(ApiError):
    __code = \"bad\"

    def own(self):
        return self.__code


class Worse(ApiError):
    def __init__(self, message, codes):
        super().__init__(message, 422)
        self.__code = codes

    def own(self):
        return self.__code


for error in (ApiError(\"a\"), Bad(\"b\", 422), Worse(\"c\", [1])):
    print(error, error.code(), error.own() if isinstance(error, (Bad, Worse)) else None)
";
    let input = read_sample(&[("main.py", source)], "[]");
    let own = |ty: Type, of_class: bool, first: Option<&str>| {
        (
            "__code".to_string(),
            ty,
            of_class,
            first.map(str::to_string),
        )
    };
    assert_eq!(
        fields_of(&input.program, "ApiError"),
        [own(Type::Int, false, Some("500"))]
    );
    assert_eq!(
        fields_of(&input.program, "Bad"),
        [own(Type::String, true, Some("'bad'"))]
    );
    let list = Type::Array {
        element: Box::new(Type::Int),
    };
    assert_eq!(fields_of(&input.program, "Worse"), [own(list, false, None)]);
    let skeleton = rustport::skeleton::generate(&input.program, "app");
    let code = &skeleton.modules[0].header;
    for expect in [
        "pub struct ApiError {\n    pub message: String,\n    #[serde(rename = \"__code\")]\n    pub code: i64,\n}",
        "pub struct Bad {\n    pub message: String,\n    #[serde(rename = \"__code\")]\n    pub code: i64,\n}",
        "    pub const CODE: &'static str = \"bad\";\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // `Bad` has the `__code` of `ApiError`, which its own does not hide.
    let body = skeleton
        .slot("main_py::Bad::new")
        .unwrap()
        .rule_body
        .clone();
    let body = body.expect("the rules write it");
    assert!(body.contains("        code: base.code,\n"), "{body}");
}

/// The fields of class `name` of `main.py`: (name, type, whether it is the
/// class's alone, first value).
fn fields_of(program: &Program, name: &str) -> Vec<(String, Type, bool, Option<String>)> {
    (class(program, "main.py", name).fields.iter())
        .map(|f| {
            (
                f.name.clone(),
                f.ty.clone(),
                f.is_static,
                f.initializer.clone(),
            )
        })
        .collect()
}

/// Issue #398: which stores give the object a value of its own, and what
/// type it has with that of the class.
#[test]
fn what_a_method_stores_over_a_class_attribute_types_the_field() {
    let program = program_of(&[(
        "main.py",
        "from typing import ClassVar


class Kept:
    made = 0
    inner = 0
    told = 0
    gone = 0

    @classmethod
    def make(cls) -> None:
        cls.made = 1

    def wrap(self, other: \"Kept\") -> None:
        def put(self) -> None:
            self.inner = 1

        put(other)

    def tell(self) -> None:
        self.told: int

    def drop(self) -> None:
        del self.gone


class Set:
    plain = 1
    maybe = 1
    asked = 1
    both = 1
    text = \"a\"
    flag = False
    pair = 1
    same = None
    dynamic = 1
    bare: ClassVar = 1

    def put(self, n: int, m: int | None, d: int = None, on: bool = False) -> None:
        self.plain = n
        self.maybe = m
        if m is not None and on:
            self.asked = m
        if m:
            self.both = 1.5
        else:
            self.both = m
        self.text += f\"{n}\"
        self.flag = not on
        self.pair, self.same = d, None
        setattr(self, \"dynamic\", \"b\")
        self.bare = n


class Retry(Exception):
    tries = 0


class Again(Retry):
    def more(self) -> None:
        self.tries += 1


class Apart(Retry):
    def more(self) -> None:
        pass
",
    )]);
    let or = |types: &[Type]| Type::Union {
        types: types.to_vec(),
    };
    let own =
        |name: &str, ty: Type, first: &str| (name.to_string(), ty, false, Some(first.to_string()));
    for (name, _, of_class, first) in fields_of(&program, "Kept") {
        assert!(of_class && first.as_deref() == Some("0"), "{name}");
    }
    assert_eq!(
        fields_of(&program, "Set"),
        [
            own("plain", Type::Int, "1"),
            own("maybe", or(&[Type::Int, Type::Null]), "1"),
            own("asked", Type::Int, "1"),
            own("both", or(&[Type::Null, Type::Num]), "1"),
            own("text", Type::String, "'a'"),
            own("flag", Type::Boolean, "False"),
            own("pair", or(&[Type::Int, Type::Null]), "1"),
            own("same", Type::Null, "None"),
            own("dynamic", or(&[Type::String, Type::Int]), "1"),
            own("bare", Type::Int, "1"),
        ]
    );
    // An object of a class below an exception that sets it.
    let retry = ("tries".to_string(), Type::Int, true, Some("0".to_string()));
    assert_eq!(fields_of(&program, "Retry"), [retry]);
    assert_eq!(fields_of(&program, "Again"), [own("tries", Type::Int, "0")]);
    assert_eq!(fields_of(&program, "Apart"), []);
}

/// Issue #398: without a hint the run says what a method stores, and the
/// value of the class, which no object's `__dict__` has, counts with it. One
/// no run stored has the type of that value, with a note; `None` has none.
#[test]
fn the_run_types_what_is_stored_over_a_class_attribute() {
    let source = "class ApiError(Exception):
    code = 500
    hint = None
    size = 1

    def __init__(self, message, code=None):
        super().__init__(message)
        self.code = code

    def more(self, hint, size):
        self.hint = hint
        self.size = size


class Bad(ApiError):
    code = 400


class Odd:
    never = None

    def put(self, never):
        self.never = never


def main():
    for error in (Bad(\"b\", 422), Bad(\"c\")):
        print(error, error.code, Bad.code, error.hint)
    error.hint_of = Odd().never


main()
";
    let input = read_sample(&[("main.py", source)], "[]");
    let or_none = |ty: Type| Type::Union {
        types: vec![Type::Null, ty],
    };
    let own =
        |name: &str, ty: Type, first: &str| (name.to_string(), ty, false, Some(first.to_string()));
    assert_eq!(
        fields_of(&input.program, "ApiError"),
        [
            own("code", or_none(Type::Int), "500"),
            own("hint", Type::Unknown, "None"),
            own("size", Type::Int, "1"),
        ]
    );
    let about: Vec<&String> = (input.program.notes.iter())
        .filter(|n| n.contains("클래스 본문의 값"))
        .collect();
    assert_eq!(
        about,
        [
            "main.py: ApiError.size: 넣는 값의 타입을 힌트로도 실행 중 관찰로도 다 알 수 없어 클래스 본문의 값(1)과 아는 값의 타입으로 둡니다"
        ]
    );
    let skeleton = rustport::skeleton::generate(&input.program, "app");
    for refused in ["ApiError: 필드 hint", "Odd: 필드 never"] {
        let note = format!("main.py: {refused}: 타입 힌트도 실행 중 관찰한 타입도 없음");
        assert!(skeleton.notes.contains(&note), "{:?}", skeleton.notes);
    }
}

/// Issues #201 and #280: which names of an enum are members, and under which
/// name (checked with CPython 3.12.13, 3.13.15 and 3.14.7). `A` is 1 in
/// `Level`, not 101. A class whose own name starts with an underscore does
/// take `__base`, under its private name.
#[test]
fn enum_names_with_two_underscores_are_members_as_in_python() {
    let dir = tempfile::tempdir().unwrap();
    let members = |name: &str, body: &[&str]| -> (Vec<String>, Vec<u32>) {
        let body: String = body.iter().map(|l| format!("    {l}\n")).collect();
        let text = format!("from enum import Enum, auto\n\nclass {name}(Enum):\n{body}");
        fs::write(dir.path().join("main.py"), text).unwrap();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let names = match program.item("main.py", name) {
            Some(Item::Enum(e)) => e.members.iter().map(|m| m.name.clone()).collect(),
            other => panic!("{other:?}"),
        };
        for u in &program.unsupported {
            assert_eq!(u.construct, "enum member other than NAME = value");
        }
        (names, program.unsupported.iter().map(|u| u.line).collect())
    };
    let base = [
        "__base = 100",
        "__doc__ = 'levels'",
        "A = auto()",
        "_B = auto()",
        "__ = 50",
        "___ = 60",
    ];
    for (class, want) in [
        ("Level", &["A", "_B", "__", "___"][..]),
        ("_Level", &["_Level__base", "A", "_B", "__", "___"]),
        ("__Level", &["_Level__base", "A", "_B", "__", "___"]),
        ("_", &["__base", "A", "_B", "__", "___"]),
    ] {
        assert_eq!(
            members(class, &base),
            (want.iter().map(|w| w.to_string()).collect(), vec![]),
            "{class}"
        );
    }
    // What changes how the enum behaves stops, as `def __str__` does.
    let stops = [
        "A = 1",
        "__str__ = lambda self: 'a'",
        "__hash__ = None",
        "_ignore_ = ['T']",
        "_order_ = 'A'",
        "__order__ = 'A'",
        "shown = lambda self: 'a'",
        "__slots__ = ()",
    ];
    assert_eq!(
        members("Level", &stops),
        (vec!["A".to_string()], (5..=10).collect())
    );
}

/// Commands (`tests/fixtures/py/commands`): the subparsers object is typed
/// as the parser it belongs to (the runtime adds commands on the parser),
/// and a function that adds arguments or commands changes its parameter.
#[test]
fn commands_match_their_snapshot() {
    let program = check_snapshot("commands");
    let param = |name: &str| function(&program, "notes_cli.py", name).params[0].clone();
    // `add_clear` has the typeshed form `_SubParsersAction[ArgumentParser]`.
    for name in ["add_common", "add_commands", "add_clear"] {
        let p = param(name);
        assert!(p.mutated, "{name}");
        assert_eq!(
            serde_json::to_value(&p.ty).unwrap(),
            serde_json::json!({"kind": "runtime", "name": "argparse.ArgumentParser", "args": []}),
            "{name}"
        );
    }
    assert!(!function(&program, "main.py", "run").params[0].mutated);
}

/// Shapes from the PR #10 and #11 reviews (`tests/fixtures/py/followup`).
#[test]
fn followup_shapes_match_their_snapshot() {
    let program = check_snapshot("followup");
    let throws = |name: &str| function(&program, "main.py", name).throws;
    // `d[k] += n` reads `d[k]` first: KeyError, which `restock` catches.
    assert!(throws("add"), "add");
    assert!(!throws("restock"), "restock");
    // Division by a non-zero number literal cannot raise; by a variable
    // it can (some handler names ZeroDivisionError).
    assert!(!throws("half") && !throws("halve"), "half, halve");
    assert!(throws("per") && !throws("safe_per"), "per, safe_per");
    // The class of an object a project function or a classmethod returns
    // comes from its return hint, so `get` (a builtin method name too)
    // reaches the project method that raises.
    assert!(throws("first_item"), "first_item");
    // A Counter or defaultdict the function makes itself has no KeyError
    // (some handler names KeyError, and `w[:1]` stays out of it); a dict it
    // makes does, so does a local made by a call of unknown kind.
    assert!(!throws("tally") && !throws("group"), "tally, group");
    assert!(throws("bump") && throws("bump_hinted"), "bump, bump_hinted");
    assert!(throws("recount"), "recount");
    assert!(throws("setting"), "setting");
    // A dataclass's generated __init__ takes the fields its body declares;
    // what __post_init__ or other methods assign are fields, not
    // parameters.
    let order = match program.item("store.py", "Order") {
        Some(Item::Class(c)) => c.clone(),
        other => panic!("Order: {other:?}"),
    };
    let ctor = order.constructor.as_ref().unwrap();
    let params: Vec<&str> = ctor.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(params, ["qty", "price"]);
    let fields: Vec<&str> = order.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["qty", "price", "total", "cache"]);
}

/// A program that catches only `IndexError`: a dict the function makes
/// raises `KeyError`, which nothing catches.
const CATCHES_INDEX: &str = r#"import sys


def load(words):
    return {w: 0 for w in words}


def bump_literal(words: list[str]) -> dict[str, int]:
    seen = {}
    for w in words:
        seen[w] += 1
    return seen


def bump_call(words: list[str]) -> dict[str, int]:
    seen = dict()
    for w in words:
        seen[w] += 1
    return seen


def bump_comp(words: list[str]) -> dict[str, int]:
    seen = {w: 0 for w in words}
    for w in words:
        seen[w] += 1
    return seen


def bump_hinted(words: list[str]) -> dict[str, int]:
    seen: dict[str, int] = load(words)
    for w in words:
        seen[w] += 1
    return seen


def bump_unknown(words: list[str]) -> dict[str, int]:
    seen = load(words)
    for w in words:
        seen[w] += 1
    return seen


def main() -> int:
    try:
        path = sys.argv[1]
    except IndexError:
        return 2
    print(path)
    return 0
"#;

/// A program that catches only `KeyError`: a list the function makes
/// raises `IndexError`, which nothing catches.
const CATCHES_KEY: &str = r#"def pick(words):
    return words


def first_literal(words: list[str]) -> str:
    xs = []
    xs.extend(words)
    return xs[0]


def first_call(words: list[str]) -> str:
    xs = list()
    xs.extend(words)
    return xs[0]


def first_comp(words: list[str]) -> str:
    xs = [w for w in words]
    return xs[0]


def first_unknown(words: list[str]) -> str:
    xs = pick(words)
    return xs[0]


def main() -> int:
    d = {"a": 1}
    try:
        return d["b"]
    except KeyError:
        return 1
"#;

/// Locals the function makes as containers (`{}`, `dict()`, a dict
/// comprehension, `[]`, `list()`, a list comprehension, or a hint on the
/// local) raise only their own lookup error; a local made by a call of
/// unknown kind raises whichever one the program catches.
#[test]
fn locals_made_as_containers_raise_only_their_lookup_error() {
    let dir = tempfile::tempdir().unwrap();
    let cases: [(&str, &str, &[&str], &[&str]); 2] = [
        (
            "catches-index",
            CATCHES_INDEX,
            &["bump_literal", "bump_call", "bump_comp", "bump_hinted"],
            &["bump_unknown"],
        ),
        (
            "catches-key",
            CATCHES_KEY,
            &["first_literal", "first_call", "first_comp"],
            &["first_unknown"],
        ),
    ];
    for (name, source, quiet, raising) in cases {
        let src = dir.path().join(name).join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("main.py"), source).unwrap();
        let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
        for f in quiet {
            assert!(!function(&program, "main.py", f).throws, "{name}: {f}");
        }
        for f in raising {
            assert!(function(&program, "main.py", f).throws, "{name}: {f}");
        }
    }
}

/// `open` that is not the runtime's (`tests/fixtures/py/opens`): a
/// classmethod, a module function and a project class named `File`.
#[test]
fn opens_match_their_snapshot() {
    let program = check_snapshot("opens");
    assert!(function(&program, "storage.py", "open").params[0].name == "path");
    assert!(function(&program, "fs.py", "fs").params[0].name == "fs");
}

/// A link to a file or a folder stops the frontend, as in the TypeScript
/// one; the file it points to is never read into the program.
#[test]
fn links_in_the_source_folder_stop_the_frontend() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("other.py"), "LINK_MARKER_3e9b = 1\n").unwrap();
    for (name, target) in [
        ("other.py", outside.join("other.py")),
        ("pkg", outside.clone()),
    ] {
        let src = dir.path().join(format!("src-{name}"));
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.py"), "x = 1\n").unwrap();
        std::os::unix::fs::symlink(&target, src.join(name)).unwrap();
        let err = extract_py(&src, None).unwrap_err();
        let log = err.log().unwrap_or_default();
        assert!(
            log.contains(&format!("links are not supported: {name}")),
            "{log}"
        );
        assert!(!log.contains("LINK_MARKER_3e9b"), "{log}");
    }
}

/// A source folder that is itself a link is refused, for TypeScript and
/// Python: the frontends would read (and the confined run be allowed to
/// read) the folder it names, and the sources go into prompts and
/// recordings.
#[test]
fn a_source_folder_that_is_a_link_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (lang, file, text) in [
        (
            rustport::lang::Lang::Python,
            "main.py",
            "SRC_LINK_MARKER_9d2c = 1\n",
        ),
        (
            rustport::lang::Lang::Ts,
            "main.ts",
            "export const SRC_LINK_MARKER_9d2c = 1;\n",
        ),
    ] {
        let outside = dir.path().join(format!("outside-{file}"));
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join(file), text).unwrap();
        let project = dir.path().join(format!("project-{file}"));
        fs::create_dir(&project).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("src")).unwrap();
        let err = match rustport::convert::read_input(&project, Some(lang)) {
            Ok(_) => panic!("{file}: a linked src folder was read"),
            Err(err) => err,
        };
        assert_eq!(err.kind(), rustport::error::ErrorKind::Usage, "{file}");
        assert!(err.message().contains("링크"), "{file}: {}", err.message());
        assert!(!err.message().contains("SRC_LINK_MARKER_9d2c"));
    }
    // The frontends refuse it too when called directly.
    let link = dir.path().join("project-main.py/src");
    let err = extract_py(&link, None).unwrap_err();
    assert!(err.message().contains("링크"), "{}", err.message());
    let link = dir.path().join("project-main.ts/src");
    let err = frontend::extract_ts(&link).unwrap_err();
    assert!(err.message().contains("링크"), "{}", err.message());
}

/// Markers the record must never hold: a value given as an argument, the
/// expected output (never read), and a number from an input file.
const MARKERS: &[&str] = &["MARKER_UNIT_7c1e", "EXPECTED_MARKER_5d2f", "1.5", "2.5"];

/// Issue #146: the reason a case left no record holds the last lines the
/// original wrote to stderr, with escape sequences and characters that turn
/// the line. The screen and the report showed them as they were.
#[test]
fn the_reason_of_a_case_without_a_record_is_one_plain_line() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("quiet");
    let write = |rel: &str, text: &str| {
        let path = sample.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "sample.toml",
        "name = \"quiet\"\nlang = \"python\"\ndescription = \"no record\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"quiet\"\n",
    );
    write("cases/basic/case.toml", "args = []\n");
    write(
        "src/main.py",
        "import os\nimport sys\n\nsys.stderr.write(\"a\\x1b[2K\\u202eb\\rc\\n\")\nsys.stderr.flush()\nos._exit(3)\n",
    );
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let observed = input.observed.expect("a Python sample is observed");
    assert_eq!(observed.missing.len(), 1, "{:?}", observed.missing);
    let why = &observed.missing[0];
    assert!(
        why.starts_with("basic: 기록이 없습니다") && why.ends_with("a\\u{1b}[2K\\u{202e}b\\rc"),
        "{why:?}"
    );
}

/// Issue #206: the version that ran the cases is what the original left in
/// `sys.version_info`. The screen shows it, and so does the report.
#[test]
fn the_version_of_the_cases_python_is_one_plain_line() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("turned");
    let write = |rel: &str, text: &str| {
        let path = sample.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "sample.toml",
        "name = \"turned\"\nlang = \"python\"\ndescription = \"version\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"turned\"\n",
    );
    write("cases/basic/case.toml", "args = []\n");
    write(
        "src/main.py",
        "import sys\n\nsys.version_info = (3, \"\\x1b[2J\\u202e12\", \"3\\n\")\n",
    );
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let observed = input.observed.expect("a Python sample is observed");
    assert_eq!(observed.missing, Vec::<String>::new());
    assert_eq!(
        observed.python.as_deref(),
        Some("3.\\u{1b}[2J\\u{202e}12.3\\n")
    );
}

/// What `convert` reads of a sample with these source files, after its one
/// case ran with `args` under the observer.
fn read_sample(files: &[(&str, &str)], args: &str) -> rustport::convert::Input {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("made");
    let write = |rel: &str, text: &str| {
        let path = sample.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "sample.toml",
        "name = \"made\"\nlang = \"python\"\ndescription = \"made\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"made\"\n",
    );
    write("cases/basic/case.toml", &format!("args = {args}\n"));
    for (file, text) in files {
        write(&format!("src/{file}"), text);
    }
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let observed = input.observed.as_ref().unwrap();
    assert!(observed.missing.is_empty(), "{:?}", observed.missing);
    input
}

/// The base exception of the programs of issue #402, in a file of its own.
const APP_ERROR: &str = "class AppError(Exception):
    def __init__(self, message, code):
        super().__init__(message)
        self.code = code
";

/// The classes in the record of a run of these files and `errors.py`, and
/// the types the rules wrote, by file.
fn observed_classes(
    files: &[(&str, &str)],
) -> (
    serde_json::Value,
    std::collections::BTreeMap<String, String>,
) {
    let input = read_sample(&[&[("errors.py", APP_ERROR)], files].concat(), "[]");
    let skeleton = rustport::skeleton::generate(&input.program, "app");
    let headers = skeleton.modules.into_iter().map(|m| (m.ts_file, m.header));
    (
        input.observed.unwrap().json["classes"].clone(),
        headers.collect(),
    )
}

/// The struct of an exception with a `code` of type `ty`.
fn with_code(name: &str, ty: &str) -> String {
    format!("pub struct {name} {{\n    pub message: String,\n    pub code: {ty},\n}}")
}

/// Issue #402: the observer kept an attribute only when the file of the
/// object's class spells it, and `self.code = code` is in the file of the
/// parent: neither class had a `code`.
#[test]
fn a_field_that_only_the_file_of_the_parent_exception_spells_is_observed() {
    let (classes, code) = observed_classes(&[
        (
            "web.py",
            "from errors import AppError\n\n\nclass NotFound(AppError):\n    pass\n",
        ),
        (
            "main.py",
            "from web import NotFound\n\ntry:\n    raise NotFound(\"no page\", 404)\nexcept NotFound as e:\n    print(e, e.code)\n",
        ),
    ]);
    assert_eq!(
        classes,
        serde_json::json!({"web.py:NotFound": {"code": ["int"]}})
    );
    for (file, name) in [("errors.py", "AppError"), ("web.py", "NotFound")] {
        assert!(code[file].contains(&with_code(name, "i64")), "{code:?}");
    }
}

/// Issue #402: of two classes below one parent only `NotFound` showed its
/// `code`, for the word is in a comment of its file. `code` became an `i64`,
/// and nothing said that `Named` gives it `"E9"`.
#[test]
fn a_field_has_the_types_that_classes_of_every_file_give_it() {
    let (classes, code) = observed_classes(&[
        (
            "web.py",
            "from errors import AppError\n\n\nclass NotFound(AppError):\n    pass  # The code is a number.\n",
        ),
        (
            "named.py",
            "from errors import AppError\n\n\nclass Named(AppError):\n    pass\n",
        ),
        (
            "main.py",
            "from errors import AppError\nfrom named import Named\nfrom web import NotFound\n\nfor error in (NotFound(\"no page\", 404), Named(\"no name\", \"E9\")):\n    try:\n        raise error\n    except AppError as e:\n        print(e, e.code)\n",
        ),
    ]);
    assert_eq!(
        classes,
        serde_json::json!({
            "named.py:Named": {"code": ["str"]},
            "web.py:NotFound": {"code": ["int"]},
        })
    );
    for (file, name) in [
        ("errors.py", "AppError"),
        ("web.py", "NotFound"),
        ("named.py", "Named"),
    ] {
        assert!(
            code[file].contains(&with_code(name, "py::Value")),
            "{code:?}"
        );
    }
}

/// Issue #402: more files are read for the names of a class, and a name that
/// came from data stays out as before: one that no file of the project
/// spells, one that is only a part of a word there (`ota` of `total`), and
/// one that the file of a class outside the project spells (`metavar`).
#[test]
fn an_attribute_that_data_named_is_not_in_the_record() {
    let input = read_sample(
        &[
            (
                "base.py",
                "import argparse


class Row:
    def __init__(self, pairs):
        self.total = len(pairs)
        for key, value in pairs:
            setattr(self, key, value)


class Options(argparse.Namespace):
    depth = 1
",
            ),
            (
                "main.py",
                "import sys

from base import Options, Row


class Line(Row):
    pass


class Chosen(Options):
    pass


pairs = [pair.split(\"=\") for pair in sys.argv[1:]]
line = Line(pairs)
chosen = Chosen(**dict(pairs), depth=2)


def count(*held):
    return sum(len(vars(one)) for one in held)


print(count(line, chosen))
",
            ),
        ],
        r#"["marker_7c1e=1", "ota=2", "metavar=3"]"#,
    );
    let observed = input.observed.unwrap();
    assert_eq!(
        observed.json["classes"],
        serde_json::json!({
            "main.py:Chosen": {"depth": ["int"]},
            "main.py:Line": {"total": ["int"]},
        })
    );
    let record = observed.json.to_string();
    for name in ["marker_7c1e", "ota\"", "metavar"] {
        assert!(!record.contains(name), "{name}: {record}");
    }
}

/// Issue #402: the observer runs inside the program, so what it asks of a
/// class must not run the program's own code: here a metaclass has its own
/// `__mro__`, `__hash__` and `__getattribute__`, and what they were asked
/// for shows as the type of `asked`. A class without the name of its module,
/// or with something else there, is passed over.
#[test]
fn the_observer_does_not_run_a_metaclass_to_find_the_parents() {
    let input = read_sample(
        &[
            (
                "base.py",
                "asked = []


class Loud(type):
    def __getattribute__(cls, name):
        if name == \"__mro__\" or type.__getattribute__(cls, \"__name__\") == \"Base\":
            asked.append(name)
        return super().__getattribute__(name)

    def __hash__(cls):
        asked.append(\"hash\")
        return 1

    @property
    def __mro__(cls):
        asked.append(\"line\")
        return (cls,)


class Base(metaclass=Loud):
    def __init__(self, code):
        self.code = code


space = {}
exec(\"Bare = type('Bare', (), {})\", space)
Bare = space[\"Bare\"]


class Odd:
    __module__ = [\"no\", \"name\"]
",
            ),
            (
                "main.py",
                "import base


class Below(base.Base, base.Bare, base.Odd):
    pass


class Seen:
    def __init__(self, asked):
        self.asked = asked


for number in range(3):
    Below(number)
Seen(\" \".join(base.asked) or None)
",
            ),
        ],
        "[]",
    );
    assert_eq!(
        input.observed.unwrap().json["classes"],
        serde_json::json!({
            "main.py:Below": {"code": ["int"]},
            "main.py:Seen": {"asked": ["None"]},
        })
    );
}

#[test]
fn types_without_hints_come_from_the_cases_and_values_do_not() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py-observe");
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let observed = input.observed.expect("a Python sample is observed");
    // The version the runtime follows is the one that ran the cases.
    assert!(
        observed
            .python
            .as_deref()
            .is_some_and(|v| v.starts_with("3."))
    );
    assert_eq!(input.program.python, observed.python);
    assert_eq!(observed.cases, 2, "{:?}", observed.missing);
    assert!(observed.missing.is_empty(), "{:?}", observed.missing);
    assert!(
        observed
            .python
            .as_deref()
            .is_some_and(|v| v.starts_with("3.")),
        "{:?}",
        observed.python
    );
    let record = observed.json.to_string();
    let ir = serde_json::to_string(&input.program).unwrap();
    for marker in MARKERS {
        assert!(!record.contains(marker), "{marker} in the record: {record}");
        assert!(!ir.contains(marker), "{marker} in the IR: {ir}");
    }
    let program = &input.program;
    // An empty list and a list of floats merge into a list of floats; the
    // int 0 and the float mean into a number that is sometimes either.
    let mean = function(program, "calc.py", "mean");
    assert_eq!(
        mean.params[0].ty,
        Type::Array {
            element: Box::new(Type::Float)
        }
    );
    assert_eq!(mean.returns, Type::Num);
    assert_eq!(mean.observed_returns, ["float", "int"]);
    let scale = function(program, "calc.py", "scale");
    assert_eq!(scale.params[1].ty, Type::Int);
    let main = function(program, "main.py", "main");
    assert_eq!(
        main.params[0].ty,
        Type::Array {
            element: Box::new(Type::String)
        }
    );
    assert_eq!(main.returns, Type::Int);
    assert_eq!(
        function(program, "main.py", "describe").returns,
        Type::String
    );
    // An observed subparsers object is the parser (the runtime adds
    // commands on it), and adding a command changes it.
    let parser =
        serde_json::json!({"kind": "runtime", "name": "argparse.ArgumentParser", "args": []});
    let add_commands = function(program, "main.py", "add_commands");
    assert_eq!(
        serde_json::to_value(&add_commands.params[0].ty).unwrap(),
        parser
    );
    assert!(add_commands.params[0].mutated);
    assert_eq!(
        serde_json::to_value(&function(program, "main.py", "parser").returns).unwrap(),
        parser
    );
    assert!(program.notes.is_empty(), "{:?}", program.notes);
}

#[test]
fn a_hint_the_run_contradicts_is_kept_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "def half(n: int) -> int:\n    return n / 2\n\n\ndef rate(x: float) -> float:\n    return x\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:half": {"params": {"n": ["int"]}, "returns": ["float"]},
                "main.py:rate": {"params": {"x": ["float", "int"]}, "returns": ["float", "int"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let half = function(&program, "main.py", "half");
    assert_eq!(half.returns, Type::Int, "the hint wins");
    // int and float both seen where float is hinted: the number type.
    let rate = function(&program, "main.py", "rate");
    assert_eq!(rate.params[0].ty, Type::Num);
    assert_eq!(rate.returns, Type::Num);
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.contains("half") && n.contains("반환 힌트")),
        "{:?}",
        program.notes
    );
}

/// A hint that is a project type alias is the type it names: a hint
/// `Pair = tuple[float, float]` and the observed `tuple[float, float]` are
/// the same type, so there is no "hint and run differ" note (issue #26).
/// An alias of an alias resolves too; a real difference is still noted.
#[test]
fn a_type_alias_hint_matches_what_it_names() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "Pair = tuple[float, float]\nPoint = Pair\nNames = list[str]\n\n\ndef mid(a: Pair, b: Point) -> Pair:\n    return ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)\n\n\ndef names(n: Names) -> Names:\n    return n\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:mid": {
                    "params": {"a": ["tuple[float, float]"], "b": ["tuple[float, float]"]},
                    "returns": ["tuple[float, float]"]
                },
                "main.py:names": {"params": {"n": ["str"]}, "returns": ["list[str]"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        !program.notes.iter().any(|n| n.contains("mid")),
        "{:?}",
        program.notes
    );
    let differ: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.contains("names") && n.contains("다릅니다"))
        .collect();
    assert_eq!(differ.len(), 1, "{:?}", program.notes);
    assert!(differ[0].contains("매개변수 n"), "{differ:?}");
}

/// Issue #50: the model writes the regex crate, whose syntax and `$`
/// differ from Python's `re`. A pattern chosen at run time, flags chosen
/// at run time, and a fixed pattern with lookaround, a backreference, or
/// that Python refuses stop the conversion; fixed patterns without them
/// (also with `re.escape` parts, MULTILINE, `\Z`) pass.
#[test]
fn regular_expressions_the_regex_crate_cannot_match_stop() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "PAIR = r\"(\\w+) \\1\"",
        "WORD = r\"\\w+\\Z\"",
        "",
        "",
        "def main(word: str, s: str, flags: int) -> None:",
        "    print(re.compile(sys.argv[1]))",
        "    print(re.search(r\"end$\", s))",
        "    print(re.search(r\"end$\", s, re.M | re.I))",
        "    print(re.search(r\"(?m)end$\", s))",
        "    print(re.match(r\"^(?!no)\\w+\", s))",
        "    print(re.compile(r\"(?<n>x)\"))",
        "    print(re.sub(re.escape(word) + r\"\\b\", \"\", s))",
        "    print(re.findall(f\"^{re.escape(word)}\\\\Z\", s))",
        "    print(re.compile(PAIR))",
        "    print(re.split(r\",\", s, 0, flags))",
        "    print(re.fullmatch(WORD, s), re.findall(pattern=r\"(?:a|b$)\", string=s))",
        "",
        "",
        "if __name__ == \"__main__\":",
        "    main(sys.argv[1], sys.argv[2], 0)",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let got: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("regular expression"))
        .map(|u| format!("{} {}", u.line, u.construct))
        .collect();
    let why = "regular expression outside the v1 range";
    assert_eq!(
        got,
        [
            format!("9 {why}: pattern chosen at run time (re.compile)"),
            format!("13 {why}: lookaround (re.match)"),
            format!("14 {why}: a pattern Python refuses (unknown extension ?<n) (re.compile)"),
            format!("17 {why}: backreference (re.compile)"),
            format!("18 {why}: flags chosen at run time (re.split)"),
        ]
    );
    // `(?:a|b$)` for `re.findall`: the rules write it (issue #182).
    let carried: Vec<(u32, &str)> = program
        .regex_patterns
        .iter()
        .map(|p| (p.line, p.rust.as_str()))
        .collect();
    assert_eq!(carried, [(19, "(?:a|b(?m:$))")]);
    // `re.search(r"end$", s)` passes since issue #57, through the helper.
    let helper: Vec<u32> = program.regex_helper_calls.iter().map(|c| c.line).collect();
    assert_eq!(helper, [10]);
}

/// Issue #57: a `$` that is not MULTILINE at the end of a pattern used by
/// `re.search`/`re.match` passes when the runtime's helper gives Python's
/// match (rules A, B and C of `regex_difference`), and the frontend lists
/// those calls for the answer check. A bounded or lazy repeat before it,
/// `$` as an earlier alternative, and any other function get a pattern the
/// rules write (issue #182). A compiled pattern passes only when every use
/// is found and is a method the runtime has, with the text alone.
#[test]
fn dollar_patterns_pass_where_the_helper_matches_like_python() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "LINE = re.compile(r\"^(\\w+)\\s+(\\w+)$\")",
        "CMD = re.compile(r\"^(?:go|make)(?:\\s|$)\")",
        "TAIL = re.compile(r\"^\\S+\\s*$\")",
        "SUBBED = re.compile(r\"^\\d+$\")",
        "TABLE = [re.compile(r\"^\\d+$\")]",
        "AT = re.compile(r\"\\d$\")",
        "SHARED = re.compile(r\"\\w$\")",
        "",
        "",
        "def local(s: str) -> bool:",
        "    rx = re.compile(r\"^\\d+$\")",
        "    return bool(rx.match(s)) and bool(rx.fullmatch(s))",
        "",
        "",
        "def main(s: str) -> None:",
        "    m = LINE.match(s)",
        "    print(m, CMD.match(s), TAIL.search(s), local(s), re.compile(r\"a$\").search(s))",
        "    print(SUBBED.sub(\"n\", s), TABLE[0].match(s), AT.search(s, 1), re.search(r\"end$\", s))",
        "    print(re.match(r\"a\\s?$\", s), re.search(r\"a(?:$|\\s)\", s), re.search(r\"a\\s*?$\", s))",
        "    print(re.fullmatch(r\"\\d$\", s), re.findall(r\"\\s*$\", s), SHARED.search(s), re.search(r\"(?:a\\Z|b\\s*$)\", s))",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    fs::write(
        src.join("other.py"),
        "from main import SHARED\n\nprint(SHARED)\n",
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let got: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("regular expression"))
        .map(|u| format!("{} {}", u.line, u.construct))
        .collect();
    let why = "regular expression outside the v1 range: $ without MULTILINE";
    assert_eq!(
        got,
        [
            format!("8 {why} (re.compile, uses not followed)"),
            format!("9 {why} (re.compile used by .search with pos or endpos)"),
            format!("10 {why} (re.compile, uses not followed)"),
        ]
    );
    let space = "[[\\s\\x1c-\\x1f]\\x{0}]";
    let carried: Vec<(u32, Option<&str>, &str, &[u32])> = program
        .regex_patterns
        .iter()
        .map(|p| {
            (
                p.line,
                p.name.as_deref(),
                p.rust.as_str(),
                p.uses.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        carried,
        [
            (7, Some("SUBBED"), "\\A\\p{Nd}+(?m:$)", &[21][..]),
            (22, None, &format!("a{space}?(?m:$)"), &[22]),
            (22, None, &format!("a(?:(?m:$)|{space})"), &[22]),
            (22, None, &format!("a{space}*?(?m:$)"), &[22]),
            (23, None, &format!("{space}*(?m:$)"), &[23]),
            (23, None, &format!("(?:a\\z|b{space}*(?m:$))"), &[23]),
        ]
    );
    let helper: Vec<(&str, u32)> = program
        .regex_helper_calls
        .iter()
        .map(|c| (c.file.as_str(), c.line))
        .collect();
    assert_eq!(
        helper,
        [
            ("main.py", 15),
            ("main.py", 19),
            ("main.py", 20),
            ("main.py", 21)
        ]
    );
    // The skeleton marks the functions holding those calls; the prompt
    // and the answer check read the mark.
    let skeleton = rustport::skeleton::generate(&program, "dollar");
    let marked: Vec<&str> = skeleton
        .slots
        .iter()
        .filter(|s| s.regex_helper)
        .map(|s| s.ts_name.as_str())
        .collect();
    assert_eq!(marked, ["local", "main"]);
}

/// Issue #182: a pattern whose `$` is not MULTILINE, compiled once and
/// used by any method of the runtime's pattern, is translated for the
/// rules to write, with its group names and the lines that use it: a
/// module constant, a class attribute (then no field), a local, a call
/// used where it is written. What the translation cannot say exactly
/// stops with its reason: a group in a repeat (Python keeps what an
/// earlier turn matched), a MULTILINE `^` next to it, `\B`, a match of
/// nothing tried before a longer one for a method that looks again (not
/// for `.search`), lookaround, `pos`.
#[test]
fn compiled_dollar_patterns_are_translated_for_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import re

LINE = re.compile(r"^(\d{2}):(?P<rest>\s*(.*))$")
GROUPED = re.compile(r"^(?:(\w)-)*$")
MIXED = re.compile(r"(?m:^)a$")
LAZY = re.compile(r"a??$")
NOT_B = re.compile(r"\Ba$")
AHEAD = re.compile(r"a(?=b)$")
LAZY_ONCE = re.compile(r"a??$")


class Parser:
    ITEM = re.compile(r"[^,k]*$", re.I)
    size = 1

    def read(self, text: str) -> list[str]:
        return self.ITEM.split(text)


def read(text: str, start: int) -> None:
    rx = re.compile(r",\s*$|\bx\b")
    print(LINE.match(text), LINE.sub("", text), rx.findall(text))
    print(GROUPED.sub("", text), MIXED.sub("", text), LAZY.sub("", text))
    print(LAZY_ONCE.search(text), NOT_B.sub("", text), AHEAD.sub("", text))
    print(re.sub(r"\s+$", "", text), re.compile(r"-$").finditer(text, start))


read("a", 0)
print(Parser().read("a"))
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<String> = program
        .unsupported
        .iter()
        .map(|u| format!("{} {}", u.line, u.construct))
        .collect();
    let why = "regular expression outside the v1 range";
    assert_eq!(
        stops,
        [
            format!(
                "4 {why}: $ without MULTILINE, with a group in a repeat (re.compile used by .sub)"
            ),
            format!(
                "5 {why}: $ without MULTILINE, with a MULTILINE ^ or $ (re.compile used by .sub)"
            ),
            format!(
                "6 {why}: $ without MULTILINE, in a pattern that may match no text before a longer one (re.compile used by .sub)"
            ),
            format!("7 {why}: $ without MULTILINE, with \\B (re.compile used by .sub)"),
            format!("8 {why}: lookaround (re.compile)"),
            format!(
                "25 {why}: $ without MULTILINE (re.compile used by .finditer with pos or endpos)"
            ),
        ]
    );
    // Line, class, name, translated pattern, lines of its uses, repeats.
    type Carried<'a> = (
        u32,
        Option<&'a str>,
        Option<&'a str>,
        &'a str,
        &'a [u32],
        bool,
    );
    let carried: Vec<Carried> = program
        .regex_patterns
        .iter()
        .map(|p| {
            (
                p.line,
                p.class.as_deref(),
                p.name.as_deref(),
                p.rust.as_str(),
                p.uses.as_slice(),
                p.repeats,
            )
        })
        .collect();
    let space = "[[\\s\\x1c-\\x1f]\\x{0}]";
    assert_eq!(
        carried,
        [
            (
                3,
                None,
                Some("LINE"),
                &*format!("\\A(\\p{{Nd}}{{2}}):({space}*([^\\n\\x{{0}}]*))(?m:$)"),
                &[22][..],
                true
            ),
            // KELVIN SIGN is a `k` to IGNORECASE.
            (
                13,
                Some("Parser"),
                Some("ITEM"),
                "[^,Kk\\x{212a}]*(?m:$)",
                &[17],
                true
            ),
            (
                21,
                None,
                Some("rx"),
                &format!("(?:,{space}*(?m:$)|\\bx\\b)"),
                &[22],
                true
            ),
            (25, None, None, &format!("{space}+(?m:$)"), &[25], true),
        ]
    );
    assert_eq!(program.regex_patterns[0].groups, [("rest".to_string(), 2)]);
    assert!(program.regex_patterns[0].constant && !program.regex_patterns[1].constant);
    let lines: Vec<u32> = program.regex_helper_calls.iter().map(|c| c.line).collect();
    assert_eq!(
        lines,
        [24],
        "LAZY_ONCE.search is served by the helper or a pattern"
    );
    let class = program.modules[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) => Some(c),
            _ => None,
        })
        .unwrap();
    let fields: Vec<&str> = class.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["size"]);
}

/// Issue #182: a class attribute whose every store the frontend knows is
/// state (`mutated`, with its first value for the rules to write): a
/// counter through the class's name, a value through `cls` or the object's
/// class when nothing derives from it, a list with a hint that is only
/// filled. Where another class or object could get a value of its own
/// (`cls.x` with a subclass, `self.x`), the type changes, the first value
/// says no type, or the store goes through a module, the store stops the
/// conversion as before; an attribute nothing changes stays a constant.
#[test]
fn class_attributes_the_program_changes_are_state() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from typing import ClassVar

import shop


class Account:
    _count: ClassVar[int] = 1000
    names: ClassVar[list[str]] = []
    rate = 0.5
    label = "a\"b"
    limit = 10

    def __init__(self, name: str) -> None:
        Account._count += 1
        self.names.append(name)
        self.__class__.rate = self.rate * 2.0

    @classmethod
    def rename(cls, label: str) -> None:
        cls.label = label


class Base:
    made = 0

    @classmethod
    def make(cls) -> None:
        cls.made += 1


class Child(Base):
    pass


class Shadow:
    size = 0

    def grow(self) -> None:
        self.size += 1
        Shadow.size += 1


class Mean:
    value = 0

    def add(self) -> None:
        Mean.value += 0.5


class Single:
    instance = None

    def __init__(self) -> None:
        Single.instance = self


shop.Shop.sold += 1
Account("x")
Account.rename("b")
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("shop.py"),
        "class Shop:
    sold = 0
",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let state: Vec<(&str, &str, &str)> = program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .filter_map(|item| match item {
            Item::Class(c) => Some(c),
            _ => None,
        })
        .flat_map(|c| c.fields.iter().map(move |f| (c, f)))
        .filter(|(_, f)| f.mutated)
        .map(|(c, f)| {
            (
                c.name.as_str(),
                f.name.as_str(),
                f.initializer.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        state,
        [
            ("Account", "_count", "1000"),
            ("Account", "names", "[]"),
            ("Account", "rate", "0.5"),
            ("Account", "label", r#""a\"b""#),
        ]
    );
    let why =
        "class attribute set outside its class body (the rules make class attributes constants)";
    let stops: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        stops,
        [(28, why), (40, why), (47, why), (54, why), (57, why)]
    );
}

/// Issue #182: `from state import total` copies a module variable, and
/// `global total` in a function (or `state.seen = 5` in another module)
/// does not change the copy, while the rules keep one value: such an
/// import at the top of a module stops. An import in a function reads the
/// value of that time, and a list changed in place is one list.
#[test]
fn module_variables_copied_by_an_import_and_set_later_stop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("state.py"),
        r#"total = 0
names: list[str] = []
seen = 0
fixed = 1


def add(n: int) -> None:
    global total
    total += n
    names.append(str(n))
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import state
from state import add, fixed, names, total
from state import seen as shown

add(2)
state.seen = 5
print(total, state.total, names, fixed, shown)


def late() -> int:
    from state import total
    return total


print(late())
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    // `import *` copies every public name.
    fs::write(dir.path().join("star.py"), "from state import *\n").unwrap();
    let star = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let why = rustport::ir::MODULE_VARIABLE_COPIED;
    assert!(
        star.unsupported
            .iter()
            .any(|u| u.file == "star.py" && u.construct == format!("{why} (seen, total)")),
        "{:?}",
        star.unsupported
    );
    assert_eq!(
        stops,
        [
            ("main.py", 2, &*format!("{why} (total)")),
            ("main.py", 3, &*format!("{why} (seen)")),
        ]
    );
    let changed: Vec<&str> = program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .filter_map(|item| match item {
            Item::Const(c) if c.mutated => Some(c.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(changed, ["total", "names", "seen"]);
}

/// Issue #182: the rules write the state of a changed module variable
/// with the type of its first value. One that code gives another type (a
/// float added to `0`, `None` for a text, `/` of an int) has none of its
/// own: the model writes the function of the first value, whose type the
/// state takes. A local of the same name is not the variable.
#[test]
fn module_variables_given_another_type_have_none_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import sys

total = 0
count = 0
name = ""
flag = False
label = "a"
size = 1
rate = 1


def add(price: float, n: int) -> None:
    global total, count, name, flag, label, size
    total += price
    count = count + n
    name = None
    flag = not flag
    label = label + str(n)
    size = size / 2


def local(price: float) -> float:
    count = price
    return count


rate = rate + len(sys.argv)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let types: Vec<(&str, &Type)> = program.modules[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) if c.mutated => Some((c.name.as_str(), &c.ty)),
            _ => None,
        })
        .collect();
    assert_eq!(
        types,
        [
            ("total", &Type::Unknown),
            ("count", &Type::Int),
            ("name", &Type::Unknown),
            ("flag", &Type::Boolean),
            ("label", &Type::String),
            ("size", &Type::Unknown),
            ("rate", &Type::Int),
        ]
    );
    let skeleton = rustport::skeleton::generate(&program, "kinds");
    let by_rules = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        (slot.signature.is_some(), slot.rule_body.is_some())
    };
    assert_eq!(by_rules("count"), (true, true));
    assert_eq!(by_rules("total"), (false, false));
}

/// Issue #59: a parameter of a module function every call of which (all
/// in the module) passes a fixed pattern is fixed, and so is a str method
/// (`replace`, `upper`, `join`, `format`, `%`) on fixed texts; the
/// frontend computes the value and checks it. A parameter given a value
/// read at run time, or of a function used as a value, is not. A `$`
/// pattern compiled in such a function goes back to a table, where its
/// uses cannot be followed.
#[test]
fn helper_parameters_and_str_methods_of_constants_are_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "BASE = r\"(?:ab|cd)\"",
        "",
        "",
        "def rule(name: str, pattern: str) -> tuple[str, re.Pattern]:",
        "    return (name, re.compile(pattern))",
        "",
        "",
        "def dynamic(pattern: str) -> re.Pattern:",
        "    return re.compile(pattern)",
        "",
        "",
        "def passed(pattern: str) -> re.Pattern:",
        "    return re.compile(pattern)",
        "",
        "",
        "RULES = (rule(\"one\", r\"^x\\d+\"), rule(\"two\", \"^\" + BASE + r\"\\w\"), rule(\"three\", pattern=BASE.upper()))",
        "WORD = re.compile(BASE.replace(\"ab\", \"ef\") + r\"\\d\")",
        "JOINED = re.compile(\"|\".join([BASE, r\"\\d+\"]))",
        "FORMATTED = re.compile(\"^%s-%d\" % (BASE, 3) + \"{}\".format(BASE))",
        "BAD = re.compile(BASE.replace(\"ab\", \"(?=x)\"))",
        "DYN = dynamic(sys.argv[1])",
        "KEEP = (passed, passed(r\"^\\d\"))",
        "ENDS = rule(\"four\", r\"\\d$\")",
        "",
        "",
        "def main(s: str) -> None:",
        "    print(RULES, WORD.search(s), JOINED, FORMATTED, BAD, DYN, KEEP, ENDS)",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let got: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("regular expression"))
        .map(|u| format!("{} {}", u.line, u.construct))
        .collect();
    let why = "regular expression outside the v1 range";
    assert_eq!(
        got,
        [
            format!("8 {why}: $ without MULTILINE (re.compile, uses not followed)"),
            format!("12 {why}: pattern chosen at run time (re.compile)"),
            format!("16 {why}: pattern chosen at run time (re.compile)"),
            format!("23 {why}: lookaround (re.compile)"),
        ]
    );
}

/// A module constant's name is a fixed pattern only where it is the
/// module's global bound once (symtable): a local, a parameter or a
/// comprehension target of that name, a `global` rebinding elsewhere or a
/// second binding inside a top-level `if` is a pattern chosen at run time.
/// `re.fullmatch` takes a `$` nothing follows (it is `\z`); one a pattern
/// follows is the rules' (issue #182), a group in a repeat stops.
#[test]
fn module_constant_patterns_must_be_the_one_global_binding() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "PATTERN = r\"\\d+\"",
        "SHADOW = r\"abc\"",
        "REASSIGNED = r\"abc\"",
        "FIXED = r\"\\w+\"",
        "ENDS = r\"end$\"",
        "if sys.argv[1:]:",
        "    REASSIGNED = sys.argv[1]",
        "",
        "",
        "def local(text: str) -> None:",
        "    PATTERN = sys.argv[2]",
        "    print(re.search(PATTERN, text))",
        "",
        "",
        "def param(text: str, PATTERN: str) -> None:",
        "    print(re.search(PATTERN, text))",
        "",
        "",
        "def change() -> None:",
        "    global SHADOW",
        "    SHADOW = sys.argv[2]",
        "",
        "",
        "def uses(text: str) -> None:",
        "    print(re.search(SHADOW, text), re.search(REASSIGNED, text))",
        "    print(re.search(FIXED, text), [re.search(FIXED, t) for t in text])",
        "    print(re.fullmatch(ENDS, text), re.fullmatch(r\"(a|b$)\", text))",
        "    print(re.fullmatch(r\"a$\\n\", text), re.fullmatch(r\"(a$)+\", text))",
        "",
        "",
        "def comp(texts: list[str]) -> None:",
        "    print([re.search(FIXED, t) for FIXED in texts])",
        "",
        "",
        "if __name__ == \"__main__\":",
        "    local(sys.argv[1])",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let got: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("regular expression"))
        .map(|u| format!("{} {}", u.line, u.construct))
        .collect();
    let why = "regular expression outside the v1 range";
    let run_time = |line: u32| format!("{line} {why}: pattern chosen at run time (re.search)");
    let dollar = format!("31 {why}: $ without MULTILINE, with a group in a repeat (re.fullmatch)");
    assert_eq!(
        got,
        [
            run_time(15),
            run_time(19),
            run_time(28),
            run_time(28),
            dollar,
            run_time(35),
        ]
    );
}

/// Two lambdas on one line cannot be told apart in symtable, so neither
/// reads a module constant there; a top-level `except ... as NAME` and
/// `match` captures (`case [A, *B]`, `case {**C}`) bind the name again.
#[test]
fn ambiguous_lambdas_except_as_and_match_captures_are_not_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "FIXED = r\"\\w+\"",
        "CAUGHT = r\"\\d+\"",
        "CAPTURED = r\"a\"",
        "STARRED = r\"b\"",
        "REST = r\"c\"",
        "try:",
        "    pass",
        "except ValueError as CAUGHT:",
        "    pass",
        "match sys.argv:",
        "    case [CAPTURED, *STARRED]:",
        "        pass",
        "    case {**REST}:",
        "        pass",
        "",
        "",
        "def uses(s: str) -> None:",
        "    f, g = (lambda FIXED: re.search(FIXED, s)), (lambda t: re.search(FIXED, t))",
        "    print(re.search(CAUGHT, s), re.search(CAPTURED, s), re.search(STARRED, s), re.search(REST, s))",
        "    print(re.search(FIXED, s), f, g)",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let lines: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                .ends_with("pattern chosen at run time (re.search)")
        })
        .map(|u| u.line)
        .collect();
    assert_eq!(lines, [21, 21, 22, 22, 22, 22], "{:?}", program.unsupported);
}

/// The module-constant check reads each file once, not once per use: a
/// pattern constant used 1000 times and a chain of 1000 constants
/// (`A0 = A1 + A1`, ...) read in a few seconds (before: 20 s and more than
/// 120 s).
#[test]
fn many_uses_and_long_constant_chains_read_quickly() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("uses", {
            let mut t = String::from("import re\n\nP = r\"\\d+\"\n\n\ndef run(s: str) -> None:\n");
            for _ in 0..1000 {
                t.push_str("    print(re.match(P, s))\n");
            }
            t
        }),
        ("chain", {
            let mut t = String::from("import re\n\nA1000 = \"x\"\n");
            for i in (0..1000).rev() {
                t.push_str(&format!("A{i} = A{} + A{}\n", i + 1, i + 1));
            }
            t.push_str("\n\ndef run(s: str) -> None:\n");
            for _ in 0..1000 {
                t.push_str("    print(re.search(A0, s))\n");
            }
            t
        }),
    ] {
        let src = dir.path().join(name);
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.py"), text).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let took = started.elapsed();
        assert!(took.as_secs() < 10, "{name}: {took:?}");
        let regex = program
            .unsupported
            .iter()
            .filter(|u| u.construct.starts_with("regular expression"))
            .count();
        // `P` is fixed; the chain is deeper than the 8 levels read, so its
        // uses stop as patterns chosen at run time.
        assert_eq!(regex, if name == "uses" { 0 } else { 1000 }, "{name}");
    }
}

/// Review of #57: following a compiled pattern's uses and a pattern
/// parameter's calls reads each name's places from an index built once per
/// module and function, not from a walk of the module per name. 2000
/// compiled constants each used once, 2000 functions each called once with
/// a literal pattern, and one parameter used 2000 times read in a few
/// seconds (before: about 98 s, 188 s and more than 120 s), and every use
/// still goes through the helper.
#[test]
fn compiled_patterns_and_pattern_parameters_read_in_seconds() {
    let n = 2000;
    let compiled = {
        let mut t = String::from("import re\n\n");
        for i in 0..n {
            t.push_str(&format!("R{i} = re.compile(r\"^\\d+{i}$\")\n"));
        }
        t.push_str("\n\ndef main(s):\n");
        for i in 0..n {
            t.push_str(&format!("    R{i}.match(s)\n"));
        }
        t
    };
    let functions = {
        let mut t = String::from("import re\n");
        for i in 0..n {
            t.push_str(&format!("\n\ndef h{i}(p, s):\n    return re.match(p, s)\n"));
        }
        t.push_str("\n\ndef main(s):\n");
        for i in 0..n {
            t.push_str(&format!("    h{i}(r\"^\\d+$\", s)\n"));
        }
        t
    };
    let uses = {
        let mut t = String::from("import re\n\n\ndef check(p, s):\n");
        for _ in 0..n {
            t.push_str("    re.search(p, s)\n");
        }
        t.push_str("\n\ndef main(s):\n    check(r\"^\\d+$\", s)\n");
        t
    };
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("compiled", compiled),
        ("functions", functions),
        ("uses", uses),
    ] {
        let src = dir.path().join(name);
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.py"), text).unwrap();
        let started = std::time::Instant::now();
        let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let took = started.elapsed();
        assert!(took.as_secs() < 15, "{name}: {took:?}");
        assert!(
            !program
                .unsupported
                .iter()
                .any(|u| u.construct.starts_with("regular expression")),
            "{name}: {:?}",
            program.unsupported
        );
        assert_eq!(program.regex_helper_calls.len(), n, "{name}");
    }
}

/// The regex stops and helper lines of a project of one `main.py`, plus
/// optional other modules.
fn regex_marks(
    name: &str,
    main: &str,
    others: &[(&str, &str)],
) -> (Vec<String>, Vec<u32>, Program) {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("main.py"), main).unwrap();
    for (file, text) in others {
        fs::write(src.join(file), text).unwrap();
    }
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let mut found: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("regular expression"))
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    found.sort();
    let stops = found.iter().map(|(l, c)| format!("{l} {c}")).collect();
    let helper = program.regex_helper_calls.iter().map(|c| c.line).collect();
    (stops, helper, program)
}

/// Issue #62: the `re` calls no unit walks are checked too: a class body
/// outside its methods, function and lambda defaults, decorators. A
/// default runs in the code around its function, so a method's default
/// reads the class's names (`P` here is the class's lookahead, not the
/// module's `^\d+`). The constructor slot whose source is the class marks
/// the class body's helper calls, not its methods'.
#[test]
fn regex_calls_in_class_bodies_defaults_and_decorators_are_checked() {
    let main = r#"import functools
import re
import sys
from dataclasses import dataclass

P = r"^\d+"


class Parser:
    LINE = re.compile(r"^(\w+)=(.*)$")
    LOOK = re.compile(r"\d(?=px)")

    def parse(self, s):
        return self.LINE.match(s), self.LOOK.search(s), self.LINE.sub("", s)


class Cfg:
    strict = re.search(r"x(?=y)$", sys.argv[0])
    loose = re.search(r"x$", sys.argv[0])
    P = r"x(?=y)"

    def m(self, s, ok=re.search(P, "abc")):
        return ok


def f(ok=re.match(r"\d+(?=1)$", sys.argv[0]) is not None):
    return ok


def g(ok=re.match(r"\d+$", sys.argv[0]) is not None, top=re.search(P, "a")):
    return ok, top


def h(s, check=lambda t, p=re.compile(r"(?<=a)b"): p.search(t)):
    return check(s)


@functools.lru_cache(maxsize=len(re.findall(r"(?=a)", sys.argv[0])))
def k(s):
    return s


@dataclass
class Row:
    name: str
    ok: bool = re.search(r"\d+$", sys.argv[0]) is not None

    def tail(self, s):
        return re.search(r"\d+$", s)


class Plain:
    def tail(self, s):
        return re.search(r"\d+$", s)


class Opts:
    ok: bool = re.search(r"\d+$", sys.argv[0]) is not None


def kw(*, strict=re.search(r"(?=a)", sys.argv[0])):
    return strict


class Odd(
    dict if re.search(r"(?<=a)", sys.argv[0]) else object,
    flag=re.search(r"(?=b)", "x"),
):
    pass


@dataclass
class Rec:
    name: str
    count: int = len("abc")

    def tail(self, s):
        return re.search(r"\d+$", s)
"#;
    let (stops, helper, program) = regex_marks("places", main, &[]);
    let why = "regular expression outside the v1 range";
    assert_eq!(
        stops,
        [
            format!("11 {why}: lookaround (re.compile)"),
            format!("18 {why}: lookaround (re.search)"),
            format!("22 {why}: pattern chosen at run time (re.search)"),
            format!("26 {why}: lookaround (re.match)"),
            format!("34 {why}: lookaround (re.compile)"),
            format!("38 {why}: lookaround (re.findall)"),
            format!("61 {why}: lookaround (re.search)"),
            format!("66 {why}: lookaround (re.search)"),
            format!("67 {why}: lookaround (re.search)"),
        ],
        "{:?}",
        program.unsupported
    );
    assert_eq!(helper, [19, 30, 46, 49, 54, 58, 78]);
    // `.sub` is not the helper's: the rules write `LINE` (issue #182).
    let carried: Vec<(u32, Option<&str>, &[u32])> = program
        .regex_patterns
        .iter()
        .map(|p| (p.line, p.class.as_deref(), p.uses.as_slice()))
        .collect();
    assert_eq!(carried, [(10, Some("Parser"), &[14][..])]);
    // `Parser` and `Cfg` have class attributes that are not literals: the
    // skeleton does not move them (a note), so they have no slots.
    let skeleton = rustport::skeleton::generate(&program, "places");
    let marked: Vec<&str> = skeleton
        .slots
        .iter()
        .filter(|s| s.regex_helper)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        marked,
        [
            "main_py::g",
            "main_py::Row::new",
            "main_py::Row::tail",
            "main_py::Plain::tail",
            "main_py::Opts::new",
            "main_py::Rec::tail"
        ]
    );
    // A constructor whose source is the class does not take its methods'
    // calls: the field initializers' `new` and the generated `__init__`
    // the model writes (a default the rules cannot write).
    let constructors: Vec<(&str, bool, bool)> = skeleton
        .slots
        .iter()
        .filter(|s| ["main_py::Plain::new", "main_py::Rec::new"].contains(&s.id.as_str()))
        .map(|s| (s.id.as_str(), s.regex_helper, s.rule_body.is_some()))
        .collect();
    assert_eq!(
        constructors,
        [
            ("main_py::Plain::new", false, true),
            ("main_py::Rec::new", false, false)
        ]
    );
}

type ProjectCase<'a> = (&'a str, String, &'a [(&'a str, &'a str)]);

/// Issue #62: a pattern compiled as a class attribute is checked by the
/// uses of every attribute of its name in the program (`self.LINE`,
/// `Parser.LINE`, `p.LINE`: whatever the receiver), and stops when one of
/// them is not `X.LINE.method(s)` or the attribute may be reached another
/// way: read in another module, stored, named as a text, reached by a
/// computed name, `vars` or `__dict__`, or read by name in the class body.
#[test]
fn class_attribute_patterns_are_followed_through_every_attribute_read() {
    let base = |body: &str, tail: &str| {
        format!(
            "import re\n\n\nclass Parser:\n    LINE = re.compile(r\"^\\d+$\")\n{body}\n    def parse(self, s):\n        return self.LINE.match(s)\n\n\n{tail}"
        )
    };
    let followed =
        "def main(s):\n    p = Parser()\n    return p.LINE.search(s), Parser.LINE.fullmatch(s)\n";
    let (stops, helper, _) = regex_marks("followed", &base("", followed), &[]);
    assert!(stops.is_empty(), "{stops:?}");
    assert_eq!(helper, [8, 13]);
    let stop = "5 regular expression outside the v1 range: $ without MULTILINE (re.compile, uses not followed)";
    let cases: [ProjectCase; 13] = [
        (
            "attrgetter by star import",
            base(
                "",
                "from operator import *\n\n\ndef get(p, n):\n    return attrgetter(n)(p)\n",
            ),
            &[],
        ),
        (
            "getattr as a value",
            base(
                "",
                "def get(p, n):\n    ga = getattr\n    return ga(p, n)\n",
            ),
            &[],
        ),
        (
            "attrgetter",
            base(
                "",
                "def get(p, n):\n    import operator\n    return operator.attrgetter(n)(p)\n",
            ),
            &[],
        ),
        (
            "getmembers",
            base(
                "",
                "def get():\n    import inspect\n    return inspect.getmembers(Parser)\n",
            ),
            &[],
        ),
        (
            "getmembers renamed",
            base("", "from inspect import getmembers as members\n"),
            &[],
        ),
        ("value", base("", "def get(p):\n    return p.LINE\n"), &[]),
        (
            "text",
            base("", "def get(p):\n    return getattr(p, \"LINE\")\n"),
            &[],
        ),
        (
            "computed",
            base("", "def get(p, n):\n    return getattr(p, n)\n"),
            &[],
        ),
        (
            "dict",
            base("", "def get(p):\n    return type(p).__dict__\n"),
            &[],
        ),
        (
            "vars",
            base("", ""),
            &[("other.py", "import sys\n\nprint(vars(sys))\n")],
        ),
        (
            "store",
            base("", "def reset():\n    Parser.LINE = re.compile(r\"x\")\n"),
            &[],
        ),
        (
            "elsewhere",
            base("", ""),
            &[(
                "other.py",
                "from main import Parser\n\nprint(Parser().LINE.pattern)\n",
            )],
        ),
        ("class body", base("    ALL = [LINE]\n", ""), &[]),
    ];
    for (name, main, others) in cases {
        let (stops, _, _) = regex_marks(name, &main, others);
        assert_eq!(stops, [stop], "{name}");
    }
}

/// Issue #62: following class attribute patterns and checking defaults
/// read each module once: 2000 compiled class attributes each used once
/// through `self.` or through the class's name, and 2000 functions each
/// with a pattern default, read in a few seconds, every use through the
/// helper.
#[test]
fn class_attribute_patterns_and_defaults_read_in_seconds() {
    let n = 2000;
    let attributes = |through: &str| {
        let mut t = String::from("import re\n\n\nclass P:\n");
        for i in 0..n {
            t.push_str(&format!("    R{i} = re.compile(r\"^\\d+{i}$\")\n"));
        }
        if through == "self" {
            t.push_str("\n    def parse(self, s):\n");
            for i in 0..n {
                t.push_str(&format!("        self.R{i}.match(s)\n"));
            }
        } else {
            t.push_str("\n\ndef main(s):\n");
            for i in 0..n {
                t.push_str(&format!("    P.R{i}.match(s)\n"));
            }
        }
        t
    };
    let defaults = {
        let mut t = String::from("import re\nimport sys\n");
        for i in 0..n {
            t.push_str(&format!(
                "\n\ndef h{i}(ok=re.match(r\"^\\d+$\", sys.argv[0])):\n    return ok\n"
            ));
        }
        t
    };
    // Review of #65: n classes with an attribute of the same name share
    // its n uses; each pattern is judged once per method, not once per use
    // (before: 53 s for n=1000, 209 s for n=2000). The same pattern
    // repeated, and repeated in class bodies, is judged once. These two
    // shapes use 2n classes: regrouping the uses for each class (no cache
    // per name) still takes about 14 s for 2000, just under the limit, and
    // four times that for 4000 (about 2.5 s with the cache).
    let same_name = |same_pattern: bool| {
        let mut t = String::from("import re\n");
        for i in 0..2 * n {
            let pattern = if same_pattern {
                String::from("^\\d+$")
            } else {
                format!("^\\d+{i}$")
            };
            t.push_str(&format!(
                "\n\nclass C{i}:\n    LINE = re.compile(r\"{pattern}\")\n"
            ));
        }
        t.push_str("\n\ndef main(s):\n");
        for i in 0..2 * n {
            t.push_str(&format!("    C{i}.LINE.match(s)\n"));
        }
        t
    };
    let bodies = {
        let mut t = String::from("import re\nimport sys\n");
        for i in 0..n {
            t.push_str(&format!(
                "\n\nclass B{i}:\n    ok = re.search(r\"\\d+$\", sys.argv[0])\n"
            ));
        }
        t
    };
    for (name, text, uses) in [
        ("self", attributes("self"), n),
        ("class name", attributes("class"), n),
        ("defaults", defaults, n),
        ("same name", same_name(false), 2 * n),
        ("same name and pattern", same_name(true), 2 * n),
        ("class bodies", bodies, n),
    ] {
        let started = std::time::Instant::now();
        let (stops, helper, _) = regex_marks(name, &text, &[]);
        let took = started.elapsed();
        assert!(took.as_secs() < 15, "{name}: {took:?}");
        assert!(stops.is_empty(), "{name}: {stops:?}");
        assert_eq!(helper.len(), uses, "{name}");
    }
}

/// The Python frontend run as `extract_py` runs it, with at most `data`
/// bytes of data (RLIMIT_DATA).
fn extract_py_within(src: &Path, data: u64) -> Program {
    let script = frontend::py_frontend_dir().join("extract.py");
    let mut spec = common::Run::new("python3")
        .args(["-I", "-B"])
        .arg(&script)
        .arg(src)
        .spec(Duration::from_secs(300));
    spec.limits = Some(Limits {
        file_size: 64 << 20,
        data,
        tasks_headroom: 2048,
        umask: None,
    });
    let out = rustport::exec::run(&spec).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Program::from_json(&String::from_utf8(out.stdout).unwrap()).unwrap()
}

/// Review of #57: a str method, `+`, an f-string or `%` on fixed texts is
/// computed only after the length of its result is bounded, and all the
/// texts one run computes are bounded together. A join of one
/// 100 000-character constant 10 000 times (30 KB of source; before: a
/// MemoryError at 768 MiB), an f-string of it 3000 times, a format with
/// 10 000 fields and a join of 3000 different such constants (300 MB if
/// all were kept) each read under 256 MiB and stop as patterns chosen at
/// run time. A small join next to them is still computed.
#[test]
fn str_methods_are_bounded_before_they_build_a_text() {
    const A: &str = "A = \"a\".ljust(99999)\n";
    let tail = "\n\ndef main(s):\n    return re.search(PATTERN, s)\n";
    let list = |k: usize, name: &str| vec![name; k].join(", ");
    let shapes = [
        (
            "join",
            format!(
                "import re\n\n{A}PATTERN = \"\".join([{}])\nSMALL = \"|\".join([\"ab\", \"cd\"])\n\n\ndef small(s):\n    return re.search(\"^(?:\" + SMALL + r\")\\d$\", s)\n{tail}",
                list(10_000, "A")
            ),
        ),
        (
            "fstring",
            format!(
                "import re\n\n{A}PATTERN = f\"{}\"\n{tail}",
                "{A}".repeat(3000)
            ),
        ),
        (
            "format",
            format!(
                "import re\n\n{A}PATTERN = \"{}\".format(A)\n{tail}",
                "{0}".repeat(10_000)
            ),
        ),
        ("constants", {
            let mut t = String::from("import re\n\n");
            for i in 0..3000 {
                t.push_str(&format!("B{i} = \"b{i}\".ljust(99999)\n"));
            }
            let names: Vec<String> = (0..3000).map(|i| format!("B{i}")).collect();
            t.push_str(&format!(
                "PATTERN = \"\".join([{}])\n{tail}",
                names.join(", ")
            ));
            t
        }),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in shapes {
        let src = dir.path().join(name);
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.py"), &text).unwrap();
        let program = extract_py_within(&src, 256 << 20);
        let stops: Vec<u32> = program
            .unsupported
            .iter()
            .filter(|u| u.construct.starts_with("regular expression"))
            .map(|u| {
                assert!(
                    u.construct
                        .ends_with("pattern chosen at run time (re.search)"),
                    "{name}: {u:?}"
                );
                u.line
            })
            .collect();
        let last = text.lines().count() as u32;
        assert_eq!(stops, [last], "{name}");
        let helper: Vec<u32> = program.regex_helper_calls.iter().map(|c| c.line).collect();
        assert_eq!(
            helper,
            if name == "join" { vec![9] } else { vec![] },
            "{name}"
        );
    }
}

/// A pattern parameter the function binds again, or that a lambda inside
/// it takes as its own parameter, is not fixed even when every call
/// passes a literal (read from the function's name index since the review
/// of #57).
#[test]
fn pattern_parameters_bound_again_are_not_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "import sys",
        "",
        "",
        "def rebound(p, s):",
        "    p = p + sys.argv[1]",
        "    return re.search(p, s)",
        "",
        "",
        "def shadowed(p, s):",
        "    check = lambda p: p",
        "    return re.search(p, s), check",
        "",
        "",
        "def main(s):",
        "    rebound(r\"^\\d+$\", s)",
        "    shadowed(r\"^\\d+$\", s)",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                == "regular expression outside the v1 range: pattern chosen at run time (re.search)"
        })
        .map(|u| u.line)
        .collect();
    assert_eq!(stops, [7, 12], "{:?}", program.unsupported);
}

/// Review of #57 (note 3): a `re.escape(...)` part may end with a newline,
/// so rule A does not hold right after it: with an alternative or a lazy
/// or variable repeat the pattern stops (`(?:{re.escape(a)}|...)$` gives
/// Python (0, 1) and the helper (0, 2) on "x\n" with a = "x", b = "x\n").
/// A pattern all of one width passes, as does a known character after the
/// part.
#[test]
fn escaped_parts_may_end_with_a_newline() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let lines = [
        "import re",
        "",
        "",
        "def check(a, b, sep, unit, name, x, s):",
        "    re.search(rf\"^(?:{re.escape(a)}|{re.escape(b)})$\", s)",
        "    re.search(r\"^a(?:\" + re.escape(sep) + r\")??$\", s)",
        "    re.search(rf\"^\\w+{re.escape(unit)}$\", s)",
        "    re.search(rf\"^({re.escape(a)})(?:{re.escape(b)}|\\n)$\", s)",
        "    re.search(rf\"^{re.escape(name)}$\", s)",
        "    re.search(re.escape(x) + \"$\", s)",
        "    re.search(rf\"^{re.escape(name)}\\.txt$\", s)",
        "    re.search(rf\"^\\d{{2}}{re.escape(name)}$\", s)",
        "    re.search(rf\"\\n??(?:a|{re.escape(a)}).*?$\", s)",
    ];
    fs::write(src.join("main.py"), lines.join("\n") + "\n").unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                == "regular expression outside the v1 range: $ without MULTILINE (re.search)"
        })
        .map(|u| u.line)
        .collect();
    // Line 13: the parser turns `(?:a|{re.escape(a)})` into a class; with
    // a = "" Python gives (0, 0) on "\n", the helper (0, 1).
    assert_eq!(stops, [5, 6, 7, 8, 13], "{:?}", program.unsupported);
    let helper: Vec<u32> = program.regex_helper_calls.iter().map(|c| c.line).collect();
    assert_eq!(helper, [9, 10, 11, 12]);
}

/// Issue #53: `from pkg import mod` imports the submodule `pkg/mod.py`
/// when `pkg/__init__.py` does not bind `mod` itself (Python looks at the
/// package's names first), like `import pkg.mod as mod`: the skeleton
/// uses the submodule's Rust module and leaves no "not found" note. A
/// name the package binds itself still comes from `__init__.py`.
#[test]
fn from_package_import_submodule_uses_the_submodule() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(src.join("pkg")).unwrap();
    fs::write(
        src.join("pkg/__init__.py"),
        "\"\"\"Helpers.\"\"\"\n\n\ndef shout(s: str) -> str:\n    return s.upper()\n",
    )
    .unwrap();
    fs::write(
        src.join("pkg/mod.py"),
        "def twice(x: int) -> int:\n    return x * 2\n\n\ndef label(x: int) -> str:\n    return \"odd\" if x % 2 else \"even\"\n",
    )
    .unwrap();
    fs::write(
        src.join("pkg/shout.py"),
        "def unused() -> int:\n    return 1\n",
    )
    .unwrap();
    fs::write(
        src.join("main.py"),
        "import sys\n\nfrom pkg import mod, shout\nfrom pkg import mod as m2\n\n\ndef main() -> None:\n    n = int(sys.argv[1])\n    print(mod.twice(n), m2.label(n), shout(\"x\"))\n\n\nif __name__ == \"__main__\":\n    main()\n",
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let main = program
        .modules
        .iter()
        .find(|m| m.file == "main.py")
        .unwrap();
    let imports: Vec<String> = main
        .imports
        .iter()
        .map(|i| {
            let names: Vec<String> = i
                .names
                .iter()
                .map(|n| format!("{}={}", n.name, n.alias))
                .collect();
            format!("{} {:?} {}", i.from, i.file, names.join(","))
        })
        .collect();
    assert_eq!(
        imports,
        [
            "sys None *=sys",
            "pkg.mod Some(\"pkg/mod.py\") *=mod",
            // `shout` is bound in pkg/__init__.py: the function, not the
            // submodule pkg/shout.py.
            "pkg Some(\"pkg/__init__.py\") shout=shout",
            "pkg.mod Some(\"pkg/mod.py\") *=m2",
        ]
    );
    let skeleton = rustport::skeleton::generate(&program, "probe");
    assert!(
        !skeleton.notes.iter().any(|n| n.contains("찾지 못했습니다")),
        "{:?}",
        skeleton.notes
    );
    let rendered = skeleton.render_alone();
    let main_rs = &rendered.files["src/main_py.rs"];
    assert!(
        main_rs.contains("use crate::pkg_mod as r#mod;\n"),
        "{main_rs}"
    );
    assert!(main_rs.contains("use crate::pkg_mod as m2;\n"), "{main_rs}");
    assert!(
        main_rs
            .lines()
            .any(|l| l.starts_with("use crate::") && l.ends_with("::{shout};")),
        "{main_rs}"
    );
}

/// Issue #31: a hint that is a project type alias (`Pair = tuple[float,
/// float]`) widens like the type it names, with a note that says so;
/// before, `(1, 2)` and `(1.5, 2.5)` kept `float` and printed `2.0`.
#[test]
fn a_type_alias_hint_widens_like_what_it_names() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "Pair = tuple[float, float]\n\n\ndef mid(a: Pair) -> Pair:\n    return a\n\n\ndef same(a: Pair) -> Pair:\n    return a\n",
    )
    .unwrap();
    let both = serde_json::json!(["tuple[int, int]", "tuple[float, float]"]);
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:mid": {"params": {"a": both}, "returns": both},
                "main.py:same": {"params": {"a": ["tuple[float, float]"]}, "returns": ["tuple[float, float]"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let nums = Type::Tuple {
        elements: vec![Type::Num, Type::Num],
    };
    let mid = function(&program, "main.py", "mid");
    assert_eq!((&mid.params[0].ty, &mid.returns), (&nums, &nums));
    let widened: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.contains("mid") && n.contains("타입 별칭 Pair를 펼친 타입으로"))
        .collect();
    assert_eq!(widened.len(), 2, "{:?}", program.notes);
    // Only floats seen: the alias stays.
    let same = function(&program, "main.py", "same");
    assert!(
        matches!(&same.params[0].ty, Type::Named { name, .. } if name == "Pair"),
        "{:?}",
        same.params[0].ty
    );
}

/// Issue #37 (Momus on PR #36): a hint that is a project alias of a
/// container with open parts (`Rows = list[Any]`, `Counts: TypeAlias =
/// dict`) is filled from the run like the container itself.
#[test]
fn an_alias_of_an_open_container_is_filled_from_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "from typing import Any, TypeAlias\n\nRows = list[Any]\nCounts: TypeAlias = dict\n\n\ndef total(rows: Rows, seen: Counts) -> Rows:\n    return rows\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:total": {
                    "params": {"rows": ["list[int]"], "seen": ["dict[str, int]"]},
                    "returns": ["list[int]"]
                }
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let total = function(&program, "main.py", "total");
    let ints = Type::Array {
        element: Box::new(Type::Int),
    };
    assert_eq!(total.params[0].ty, ints);
    assert_eq!(total.returns, ints);
    let seen = format!("{:?}", total.params[1].ty);
    assert!(
        !seen.contains("Named")
            && !seen.contains("Unknown")
            && !seen.contains("Any")
            && seen.contains("Int"),
        "{seen}"
    );
    // PR #38 review: the alias leaves the hint, so the notes say so.
    for (what, alias) in [
        ("매개변수 rows의 힌트", "Rows"),
        ("매개변수 seen의 힌트", "Counts"),
        ("반환 힌트", "Rows"),
    ] {
        let found = program
            .notes
            .iter()
            .filter(|n| {
                n.contains(what)
                    && n.contains("빠진 원소 타입을 실행 중 관찰로 채웁니다")
                    && n.ends_with(&format!("(타입 별칭 {alias}를 펼친 타입으로)"))
            })
            .count();
        assert_eq!(found, 1, "{what}: {:?}", program.notes);
    }
}

/// Issue #35 (Momus on PR #33): an alias inside a hint (`Pair | None`,
/// `list[Pair]`, `tuple[Coord, Coord]`) widens too, with the note naming
/// the aliases it expanded; an alias nothing in widens stays named.
#[test]
fn a_type_alias_inside_a_hint_widens_too() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "Pair = tuple[float, float]\nCoord = list[float]\n\n\ndef opt(a: Pair | None, b: tuple[Coord, Coord]) -> list[Pair]:\n    return [a] if a else []\n\n\ndef keep(a: list[Pair], name: str) -> Pair | None:\n    return a[0] if a else None\n",
    )
    .unwrap();
    let pairs = serde_json::json!(["tuple[int, int]", "tuple[float, float]"]);
    let coords = serde_json::json!([
        "tuple[list[int], list[int]]",
        "tuple[list[float], list[float]]"
    ]);
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:opt": {
                    "params": {"a": pairs, "b": coords},
                    "returns": ["list[tuple[int, int]]", "list[tuple[float, float]]"]
                },
                "main.py:keep": {
                    "params": {"a": ["list[tuple[float, float]]"], "name": ["str"]},
                    "returns": ["tuple[float, float]", "None"]
                }
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let nums = Type::Tuple {
        elements: vec![Type::Num, Type::Num],
    };
    let opt = function(&program, "main.py", "opt");
    assert!(
        matches!(&opt.params[0].ty, Type::Union { types } if types.contains(&nums)),
        "{:?}",
        opt.params[0].ty
    );
    let num_list = Type::Array {
        element: Box::new(Type::Num),
    };
    assert_eq!(
        opt.params[1].ty,
        Type::Tuple {
            elements: vec![num_list.clone(), num_list]
        }
    );
    assert_eq!(
        opt.returns,
        Type::Array {
            element: Box::new(nums.clone())
        }
    );
    let words = |what: &str, aliases: &str| {
        program
            .notes
            .iter()
            .filter(|n| {
                n.contains(what) && n.ends_with(&format!("(타입 별칭 {aliases}를 펼친 타입으로)"))
            })
            .count()
    };
    assert_eq!(words("매개변수 a", "Pair"), 1, "{:?}", program.notes);
    assert_eq!(words("매개변수 b", "Coord"), 1, "{:?}", program.notes);
    assert_eq!(words("반환값", "Pair"), 1, "{:?}", program.notes);
    // Only floats seen: every alias stays named, and no note.
    let keep = function(&program, "main.py", "keep");
    assert!(
        matches!(&keep.params[0].ty, Type::Array { element } if matches!(&**element, Type::Named { name, .. } if name == "Pair")),
        "{:?}",
        keep.params[0].ty
    );
    assert!(
        !program.notes.iter().any(|n| n.contains("keep")),
        "{:?}",
        program.notes
    );
}

/// The number type (`num`) replaces each `float` of a hint where the run
/// saw both ints and floats, also inside containers, tuples and optionals,
/// in fields and in the dataclass constructor that takes them.
#[test]
fn int_and_float_seen_inside_a_hint_make_the_number_type() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "from dataclasses import dataclass\n\n\n@dataclass\nclass Item:\n    name: str\n    price: float\n\n\ndef scale(xs: list[float], k: dict[str, float]) -> tuple[float, int]:\n    return (xs[0], 1)\n\n\ndef first(xs: list[float]) -> float | None:\n    return xs[0] if xs else None\n\n\ndef plain(xs: list[float]) -> float:\n    return xs[0]\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:scale": {
                    "params": {"xs": ["list[int]", "list[float]"], "k": ["dict[str, int | float]"]},
                    "returns": ["tuple[int, int]", "tuple[float, int]"]
                },
                "main.py:first": {"params": {"xs": ["list[float]"]}, "returns": ["int", "float", "None"]},
                "main.py:plain": {"params": {"xs": ["list[float]"]}, "returns": ["float"]}
            },
            "classes": {"main.py:Item": {"name": ["str"], "price": ["int", "float"]}}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let num_list = Type::Array {
        element: Box::new(Type::Num),
    };
    let scale = function(&program, "main.py", "scale");
    assert_eq!(scale.params[0].ty, num_list);
    assert_eq!(
        scale.params[1].ty,
        Type::Map {
            key: Box::new(Type::String),
            value: Box::new(Type::Num)
        }
    );
    assert_eq!(
        scale.returns,
        Type::Tuple {
            elements: vec![Type::Num, Type::Int]
        }
    );
    let first = function(&program, "main.py", "first");
    assert_eq!(
        first.returns,
        Type::Union {
            types: vec![Type::Num, Type::Null]
        }
    );
    // Only floats seen: the hint stays.
    let plain = function(&program, "main.py", "plain");
    assert_eq!(
        plain.params[0].ty,
        Type::Array {
            element: Box::new(Type::Float)
        }
    );
    assert_eq!(plain.returns, Type::Float);
    let Some(Item::Class(item)) = program.item("main.py", "Item") else {
        panic!("no Item")
    };
    assert_eq!(item.fields[1].ty, Type::Num);
    assert_eq!(item.constructor.as_ref().unwrap().params[1].ty, Type::Num);
    for what in ["scale", "first", "Item"] {
        assert!(
            program
                .notes
                .iter()
                .any(|n| n.contains(what) && n.contains("num")),
            "{what}: {:?}",
            program.notes
        );
    }
}

#[test]
fn observations_that_fit_the_hint_are_not_reported() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "import argparse\n\n\nclass Parser(argparse.ArgumentParser):\n    pass\n\n\ndef build() -> argparse.ArgumentParser:\n    return Parser()\n\n\ndef pick(x: str | None) -> str | None:\n    return x\n",
    )
    .unwrap();
    // `None` and `str` both fit `str | None`; the subclass fits the class
    // it extends.
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:build": {"params": {}, "returns": ["main.Parser"]},
                "main.py:pick": {"params": {"x": ["None", "str"]}, "returns": ["None", "str"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.notes.is_empty(), "{:?}", program.notes);
}

/// A lambda's parameters, a comprehension's targets and a nested
/// function's parameters are their own names: a `str` called like a path
/// outside is not a path inside, at the top level and in functions, and
/// the outer path is still one after them (issue #29). `open`'s `opener`
/// counts when given by position too; `os.mkdir`/`os.makedirs` with an
/// argument the runtime does not take are outside v1.
#[test]
fn inner_scopes_do_not_borrow_outer_paths() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        r#"import os
import sys
from pathlib import Path

p = Path("x")
NAMES = [p.replace("-", "_") for p in ["a-b", "c-d"]]
KEYS = sorted(["b", "a"], key=lambda p: p.replace("a", "z"))
GEN = {p: p.replace("1", "2") for p in ["1"]}
p.unlink()


def work(names: list[str]) -> None:
    q = Path("y")
    print([q.replace("-", "_") for q in names])
    print(list(map(lambda q: q.replace("-", "_"), names)))

    def inner(q: str) -> str:
        return q.replace("-", "_")

    print(inner("a-b"))
    q.unlink()
    print([p.replace("-", "_") for p in names])
    with open("o", "w", -1, None, None, None, True, None) as f:
        f.write("x")
    with open("o", "a", -1, None, None, None, True, opener_fn) as f:
        f.write("x")
    os.makedirs(*["d"], mode=0o700, exist_ok=True)
    os.mkdir("e", dir_fd=3)


def opener_fn(path: str, flags: int) -> int:
    return 0


if __name__ == "__main__":
    work(sys.argv[1:])
    print([p.replace("-", "_") for p in sys.argv])
    p.rename("z")
"#,
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter_map(|u| {
            u.construct
                .strip_prefix(rustport::ir::FILE_OPERATION_OUTSIDE_V1)
                .map(|what| (u.line, what))
        })
        .collect();
    assert_eq!(
        marked,
        [
            (9, " (Path.unlink)"),
            (21, " (Path.unlink)"),
            (25, " (open with opener)"),
            (27, " (os.makedirs)"),
            (28, " (os.mkdir)"),
            (38, " (Path.rename)"),
        ]
    );
}

/// Issue #256: the functions of `os.path`, `os.getcwd` and `time.sleep` the
/// runtime has are its own, by any name the imports give them: no mark, the
/// function to call in what the prompt says, and a `Result` where Python
/// may raise. `sleep` with a number known not to be negative raises
/// nothing.
#[test]
fn os_path_and_sleep_are_the_runtimes() {
    let dir = tempfile::tempdir().unwrap();
    let write = |text: &str| fs::write(dir.path().join("main.py"), text).unwrap();
    let read = || extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let hints = |program: &Program, name: &str| {
        let skeleton = rustport::skeleton::generate(program, "looks");
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        assert!(!slot.writes_files, "{name}");
        slot.hints.join("\n")
    };
    for (imports, exists, sleep) in [
        ("import os\nimport time", "os.path.exists", "time.sleep"),
        (
            "import os.path\nimport time as t",
            "os.path.exists",
            "t.sleep",
        ),
        (
            "import os.path as osp\nfrom time import sleep as nap",
            "osp.exists",
            "nap",
        ),
        (
            "from os import path\nfrom time import sleep",
            "path.exists",
            "sleep",
        ),
        (
            "import time\nfrom os.path import exists as there",
            "there",
            "time.sleep",
        ),
    ] {
        write(&format!(
            "{imports}\n\nSTEP = 0.5\n\n\ndef look(p: str) -> bool:\n    {sleep}(STEP)\n    {sleep}(2)\n    return {exists}(p)\n\n\ndef wait(n: float) -> None:\n    {sleep}(n)\n\n\ndef plain(path: str) -> str:\n    return path\n\n\nprint(look(plain('a')))\nwait(1)\n"
        ));
        let program = read();
        assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
        let throws = |name: &str| function(&program, "main.py", name).throws;
        assert_eq!(
            (throws("look"), throws("wait"), throws("plain")),
            (false, true, false),
            "{imports}"
        );
        let look = hints(&program, "look");
        for expect in [
            "`os.path.exists(p)` is `py::ospath::exists(&p)`.",
            "`time.sleep(s)` is `py::time::sleep(s)`;",
        ] {
            assert_eq!(look.matches(expect).count(), 1, "{imports}\n{look}");
        }
        assert!(!hints(&program, "wait").contains("ospath"), "{imports}");
        assert_eq!(hints(&program, "plain"), "", "{imports}");
    }

    // Every function, and `getsize` raises.
    write(
        "import os\n\n\ndef all(p: str) -> None:\n    a, b = os.path.split(p)\n    c, d = os.path.splitext(p)\n    print(a, b, c, d, os.path.isfile(p), os.path.isdir(p), os.path.join(a, b), os.path.dirname(p))\n    print(os.path.basename(p), os.path.normpath(p), os.path.abspath(p), os.getcwd())\n\n\ndef size(p: str) -> int:\n    return os.path.getsize(p)\n\n\ndef largest(names: list[str]) -> str:\n    names.sort(key=os.path.getsize)\n    return max(names, key=os.path.getsize)\n\n\nall('a')\nprint(size('a'), largest(['a']))\n",
    );
    let program = read();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let throws = |name: &str| function(&program, "main.py", name).throws;
    assert_eq!(
        (throws("all"), throws("size"), throws("largest")),
        (false, true, true)
    );
    let all = hints(&program, "all");
    for call in [
        "split(&p)",
        "splitext(&p)",
        "is_file(&p)",
        "is_dir(&p)",
        "join(&a, &[&b, &c])",
        "dirname(&p)",
        "basename(&p)",
        "normpath(&p)",
        "env::abspath(&p)",
        "env::getcwd()",
    ] {
        assert!(
            all.contains(&format!("`py::ospath::{call}`")),
            "{call}\n{all}"
        );
    }
    assert!(hints(&program, "largest").contains("`py::ospath::env::getsize(&p)`"));
}

/// The other uses of `os` and `time` are marked at the import with what is
/// outside, as is a use whose meaning is not certain: an argument that is
/// no text, a module as a value, a name bound twice, the place of the
/// script. A local with a module's name and a project's own `time.py` are
/// neither.
#[test]
fn other_uses_of_os_and_time_are_marked() {
    let dir = tempfile::tempdir().unwrap();
    let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
    let marks = || -> Vec<String> {
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let lines = program.unsupported.iter().map(|u| {
            let name = u
                .construct
                .strip_prefix("import of a standard module outside the v1 range ");
            format!("{} {}", u.line, name.unwrap_or(&u.construct))
        });
        lines.collect()
    };
    for (text, expected) in [
        (
            "import os\nimport time\nprint(os.environ, os.sep, os.path.exists('a'))\nprint(time.time())\n",
            &["1 (os.environ, os.sep)", "2 (time.time)"][..],
        ),
        (
            "from os import path, getpid\nfrom time import *\nprint(path.realpath('a'), getpid())\n",
            &[
                "1 (os.path.realpath)",
                "1 (os.getpid)",
                "2 star import",
                "2 (time)",
            ],
        ),
        (
            "def f():\n    import os\n    print(os.name)\nf()\n",
            &["2 (os.name)"],
        ),
        (
            "import os\nprint(os.path.exists(0), os.path.isfile(b'a'), os.path.join(None, 'a'))\n",
            &["1 (os.path.exists, os.path.isfile, os.path.join)"],
        ),
        (
            "import os\ndef f(*parts):\n    return os.path.join(*parts)\nprint(f('a'), os.path.basename(path='a'), os.getcwd(1))\n",
            &["1 (os.getcwd, os.path.basename, os.path.join)"],
        ),
        (
            "import os\nlook = os.path\nprint(look.exists('a'))\n",
            &["1 (os.path)"],
        ),
        (
            "import os\nsize = os.path.getsize\nprint(size('a'))\n",
            &["1 (os.path.getsize)"],
        ),
        (
            "import time\ntime.sleep = print\ntime.sleep(1)\n",
            &["1 (time.sleep)"],
        ),
        (
            "try:\n    import os\nexcept ImportError:\n    os = None\nprint(os.path.exists('a'))\n",
            &["2 (os)"],
        ),
        (
            "import os\nimport sys\nHERE = os.path.dirname(os.path.abspath(__file__))\nprint(os.path.join(HERE, 'a'), os.path.dirname(sys.argv[0]), os.path.basename(sys.argv[0]))\n",
            &[
                "1 (os.path.abspath of __file__, os.path.dirname of __file__, os.path.dirname of sys.argv[0])",
            ],
        ),
        (
            "import os\nprint(os.path.exists('\\udcff'))\n",
            &["2 unpaired surrogate in a string (a Rust String cannot hold it)"],
        ),
        // Controls: a parameter and a local with the module's name.
        (
            "from os import path\nimport time\ndef f(path):\n    time = path.nothing\n    return time\nprint(path.exists('a'))\n",
            &[],
        ),
    ] {
        write("main.py", text);
        assert_eq!(marks(), expected, "{text}");
    }
    write(
        "main.py",
        "from util import exists, os\nprint(os.environ, exists('a'))\n",
    );
    write("util.py", "import os\nfrom os.path import exists\n");
    assert_eq!(marks(), ["1 (os)", "2 (os.path.exists)"]);
    write("util.py", "");
    write("main.py", "import time\nprint(time.time())\n");
    write("time.py", "def time() -> int:\n    return 1\n");
    assert_eq!(marks(), Vec::<String>::new());
}

/// An import in the main guard, an `if` or a `try` of the module binds the
/// name once, as one at the top does: it was taken for a second binding, so
/// every use was marked. A real second binding there still is.
#[test]
fn an_import_in_the_main_guard_is_one_binding() {
    let dir = tempfile::tempdir().unwrap();
    let read = |text: &str| {
        fs::write(dir.path().join("main.py"), text).unwrap();
        let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
        let marks: Vec<String> = program
            .unsupported
            .iter()
            .map(|u| format!("{} {}", u.line, u.construct))
            .collect();
        let calls: Vec<String> = program
            .system_calls
            .iter()
            .map(|c| format!("{} {}", c.line, c.call))
            .collect();
        (marks, calls)
    };
    for (text, calls) in [
        (
            "if __name__ == \"__main__\":\n    import os\n    print(os.getcwd())\n",
            &["3 os.getcwd"][..],
        ),
        (
            "import os\nif __name__ == \"__main__\":\n    import os\n    print(os.path.exists('a'))\n",
            &["4 os.path.exists"],
        ),
        (
            "try:\n    from time import sleep\nexcept ImportError:\n    raise SystemExit(1)\nsleep(0)\n",
            &["5 time.sleep"],
        ),
    ] {
        let (marks, found) = read(text);
        assert_eq!(marks, Vec::<String>::new(), "{text}");
        assert_eq!(found, calls, "{text}");
    }
    let (marks, _) = read(
        "if __name__ == \"__main__\":\n    import os\n    print(os.getcwd())\n    os = None\n",
    );
    assert_eq!(
        marks,
        ["2 import of a standard module outside the v1 range (os)"]
    );
}

/// Issue #182: `os.makedirs` and `os.mkdir`, by any name the imports give
/// them, are the runtime's: each call is recorded with the most bits it
/// can give (`makedirs` makes parents with 0o777), and the skeleton tells
/// which function to call and caps the folders' bits. An argument the
/// runtime does not take (`dir_fd`, `**`) stops the conversion.
#[test]
fn os_makedirs_is_the_runtimes() {
    let dir = tempfile::tempdir().unwrap();
    let write = |text: &str| fs::write(dir.path().join("main.py"), text).unwrap();
    let text = r#"import os
import sys
from os import makedirs as mk

DIR = 0o750


def make(p: str) -> None:
    os.makedirs(p, exist_ok=True)
    os.mkdir(p, mode=0o700)


def deep(p: str, bits: int) -> None:
    mk(p, DIR, True)
    os.mkdir(p, DIR)


make(sys.argv[1])
"#;
    write(text);
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let outside = rustport::ir::FILE_OPERATION_OUTSIDE_V1;
    let marked = |program: &Program| -> Vec<String> {
        program
            .unsupported
            .iter()
            .filter(|u| u.construct.starts_with(outside))
            .map(|u| format!("{} {}", u.line, u.construct))
            .collect()
    };
    assert!(marked(&program).is_empty(), "{:?}", program.unsupported);
    let modes: Vec<(&str, u32, Option<u64>)> = program.modules[0]
        .file_modes
        .iter()
        .map(|m| (m.call.as_str(), m.line, m.bound))
        .collect();
    assert_eq!(
        modes,
        [
            ("os.makedirs", 9, Some(0o777)),
            ("os.mkdir", 10, Some(0o700)),
            ("os.makedirs", 14, Some(0o777)),
            ("os.mkdir", 15, Some(0o750)),
        ]
    );
    let skeleton = rustport::skeleton::generate(&program, "folders");
    let hints = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        assert!(slot.writes_files, "{name}");
        slot.hints.join(" ")
    };
    for name in ["make", "deep"] {
        assert!(hints(name).contains("py::folders::rt_makedirs(&p, exist_ok, mode)"));
        assert!(hints(name).contains("py::folders::rt_mkdir(&p, mode)"));
    }

    write(&(text.replace("0o700)", "0o700, dir_fd=3)") + "mk(sys.argv[1], **{})\n"));
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        marked(&program),
        [
            format!("10 {outside} (os.mkdir)"),
            format!("19 {outside} (os.makedirs)")
        ]
    );
}

/// Review of PR #216: the runtime's `rt_mkdir`, `rt_makedirs` and
/// `try_sub_with` give a `Result`, so a function that calls `os.mkdir` or
/// `os.makedirs` by any name, or hands `re.sub` a function that raises,
/// throws, and so does its caller; without that its signature has no
/// `Result` and the handler in `main` no error to take.
#[test]
fn what_makedirs_and_a_replacement_raise_reaches_the_signature() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import os
import re
import sys
from os import makedirs as make, mkdir

END = re.compile(r"\w$")


def prepare(out: str) -> None:
    os.makedirs(out, exist_ok=True)


def through(out: str) -> None:
    prepare(out)


def one(out: str) -> None:
    os.mkdir(out)


def bare(out: str) -> None:
    mkdir(out)


def renamed(out: str) -> None:
    make(out)


def narrow(out: str) -> None:
    try:
        os.makedirs(out)
    except FileExistsError:
        print("there")


def guarded(out: str) -> None:
    try:
        os.makedirs(out)
    except OSError:
        print("no")


def shout(m: re.Match[str]) -> str:
    if m.group(0) == "x":
        raise ValueError("x")
    return m.group(0).upper()


def quiet(m: re.Match[str]) -> str:
    return m.group(0).lower()


def last(text: str) -> str:
    return re.sub(r"\w$", shout, text)


def compiled(text: str) -> str:
    return END.sub(repl=shout, string=text)


def lower(text: str) -> str:
    return re.sub(r"\w$", quiet, text)


def main() -> None:
    try:
        through(sys.argv[1])
    except OSError as err:
        print(f"error: {err}")


if __name__ == "__main__":
    main()
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let skeleton = rustport::skeleton::generate(&program, "folders");
    let signature = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        slot.signature.clone().unwrap()
    };
    let raising = |name: &str, because: &str, wanted: &str| {
        let f = function(&program, "main.py", name);
        assert!(f.throws, "{name}");
        assert_eq!(f.throws_because, [because], "{name}");
        assert_eq!(signature(name), wanted, "{name}");
    };
    let folder = |name: &str| format!("pub fn {name}(out: &str) -> Result<(), Exception>");
    for (name, because) in [
        ("prepare", "os.makedirs() raises OSError (line 10)"),
        ("through", "calls prepare (line 14)"),
        ("one", "os.mkdir() raises OSError (line 18)"),
        ("bare", "mkdir() raises OSError (line 22)"),
        ("renamed", "make() raises OSError (line 26)"),
        ("narrow", "os.makedirs() raises OSError (line 31)"),
    ] {
        raising(name, because, &folder(name));
    }
    for (name, because) in [
        ("last", "calls shout (line 54)"),
        ("compiled", "calls shout (line 58)"),
    ] {
        let wanted = format!("pub fn {name}(text: &str) -> Result<String, Exception>");
        raising(name, because, &wanted);
    }
    for name in ["guarded", "lower", "main"] {
        assert!(!function(&program, "main.py", name).throws, "{name}");
    }
    assert_eq!(signature("guarded"), "pub fn guarded(out: &str)");
    assert_eq!(signature("lower"), "pub fn lower(text: &str) -> String");
}

/// Review of PR #216: a function given by name to a standard call that
/// calls it (`map(int, words)`, `sorted(words, key=rank)`) raises there as
/// a lambda or a comprehension does, so the function around it throws and
/// its signature has the `Result` a caller's `except ValueError` needs. Not
/// where nothing can come out: `defaultdict(int)`, argparse's `type=int`,
/// a function that does not raise, and a handler around the call.
#[test]
fn a_function_given_to_a_standard_call_raises_there() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"import argparse
import sys
from collections import defaultdict
from functools import cmp_to_key, reduce
from itertools import groupby, takewhile


class Row:
    def __init__(self, text: str) -> None:
        self.size = int(text)

    @staticmethod
    def read(text: str) -> int:
        return int(text)


def rank(text: str) -> int:
    if not text:
        raise ValueError("empty")
    return len(text)


def order(a: str, b: str) -> int:
    return rank(a) - rank(b)


def ints(xs: list[str]) -> list[int]:
    return list(map(int, xs))


def total(xs: list[str]) -> float:
    return sum(map(float, xs))


def ranks(xs: list[str]) -> list[int]:
    return list(map(rank, xs))


def rows(xs: list[str]) -> list[Row]:
    return list(map(Row, xs))


def sizes(xs: list[str]) -> list[int]:
    return list(map(Row.read, xs))


def ordered(xs: list[str]) -> list[str]:
    return sorted(xs, key=rank)


def in_place(xs: list[str]) -> None:
    xs.sort(key=rank)


def compared(xs: list[str]) -> list[str]:
    return sorted(xs, key=cmp_to_key(order))


def least(xs: list[str]) -> str:
    return min(xs, key=rank)


def most(xs: list[str]) -> str:
    return max(xs, key=int)


def kept(xs: list[str]) -> list[str]:
    return list(filter(rank, xs))


def folded(xs: list[str]) -> int:
    return reduce(order, xs)


def head(xs: list[str]) -> list[str]:
    return list(takewhile(rank, xs))


def grouped(xs: list[str]) -> int:
    return len(list(groupby(xs, rank)))


def guarded(xs: list[str]) -> list[int]:
    try:
        return list(map(int, xs))
    except ValueError:
        return []


def counted(xs: list[str]) -> int:
    seen: dict[str, int] = defaultdict(int)
    for x in xs:
        seen[x] += 1
    return len(seen)


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser()
    p.add_argument("n", type=int)
    return p


def by_length(xs: list[str]) -> list[str]:
    return sorted(filter(None, map(str.strip, xs)), key=len)


def main() -> None:
    try:
        print(ints(sys.argv[1:]))
    except ValueError as err:
        print(f"error: {err}")


if __name__ == "__main__":
    main()
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let because = |name: &str| {
        let f = function(&program, "main.py", name);
        assert_eq!(f.throws, !f.throws_because.is_empty(), "{name}");
        f.throws_because.join("; ")
    };
    for (name, wanted) in [
        ("ints", "int() raises ValueError (line 28)"),
        ("total", "float() raises ValueError (line 32)"),
        ("ranks", "calls rank (line 36)"),
        ("rows", "calls Row (line 40)"),
        ("sizes", "calls Row.read (line 44)"),
        ("ordered", "calls rank (line 48)"),
        ("in_place", "calls rank (line 52)"),
        ("compared", "calls order (line 56)"),
        ("least", "calls rank (line 60)"),
        ("most", "int() raises ValueError (line 64)"),
        ("kept", "calls rank (line 68)"),
        ("folded", "calls order (line 72)"),
        ("head", "calls rank (line 76)"),
        ("grouped", "calls rank (line 80)"),
        ("guarded", ""),
        ("counted", ""),
        ("parser", ""),
        ("by_length", ""),
        ("main", ""),
    ] {
        assert_eq!(because(name), wanted, "{name}");
    }
    let skeleton = rustport::skeleton::generate(&program, "given");
    let signature = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        slot.signature.clone().unwrap()
    };
    assert_eq!(
        signature("ints"),
        "pub fn ints(xs: &[String]) -> Result<Vec<i64>, Exception>"
    );
    assert_eq!(
        signature("ordered"),
        "pub fn ordered(xs: &[String]) -> Result<Vec<String>, Exception>"
    );
    assert_eq!(
        signature("guarded"),
        "pub fn guarded(xs: &[String]) -> Vec<i64>"
    );
}

/// Issue #31: a name annotated `Path` (a parameter, a local, a module
/// constant) that a comprehension, a lambda or a `for`/`with` target binds
/// again is not a path there; where nothing binds it again it still is.
/// The `with` target is a string (`nullcontext`), so its `replace` is the
/// name bound again (issue #35: `local.read()` asked nothing of `local`).
#[test]
fn annotated_paths_bound_again_are_not_paths() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        r#"import sys
from contextlib import nullcontext
from pathlib import Path

OUT: Path = Path("x")


def work(out: Path, names: list[str]) -> None:
    print([out.replace("-", "_") for out in names])
    local: Path = Path("y")
    print(list(map(lambda local: local.replace("a", "b"), names)))
    print([OUT.replace("-", "_") for OUT in names])
    for out in names:
        print(out.replace("-", "_"))
    with nullcontext(names[0]) as local:
        print(local.replace("a", "b"))
    kept: Path = Path("z")
    kept.replace("w")


if __name__ == "__main__":
    work(Path("q"), sys.argv[1:])
    OUT.replace("v")
"#,
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter_map(|u| {
            u.construct
                .strip_prefix(rustport::ir::FILE_OPERATION_OUTSIDE_V1)
                .map(|what| (u.line, what))
        })
        .collect();
    assert_eq!(
        marked,
        [(18, " (Path.replace)"), (23, " (Path.replace)")],
        "{:?}",
        program.unsupported
    );
}

/// Issue #35 (Momus on PR #33): a `for` target that is a path is one: over
/// a list of paths (`olds: list[Path]`), and over `root.iterdir()` where
/// the target is `root` itself (asked before the target is bound again).
/// A local annotated `Path` is one whatever its value says, also after a
/// loop bound the name to something else.
#[test]
fn for_targets_that_are_paths_are_paths() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        r#"from pathlib import Path


def clean(olds: list[Path], names: list[str], root: Path) -> None:
    for log in olds:
        log.unlink()
    for name in names:
        print(name.replace("a", "b"))
    for root in root.iterdir():
        root.unlink()
    for p in names:
        print(p)
    p: Path = choose()
    p.unlink()
    for q in sorted(root.iterdir()):
        q.unlink()
    for i, old in enumerate(olds):
        old.unlink()
    for j, name in enumerate(names):
        print(j, name.replace("a", "b"))
    for r in list(reversed(olds)):
        r.unlink()
    for s in sorted(names):
        print(s.replace("a", "b"))


def choose():
    return Path("a")


if __name__ == "__main__":
    clean([Path("x")], ["y"], Path("."))
    for k, f in enumerate(sorted(Path(".").glob("*.tmp"))):
        f.unlink()
"#,
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .filter_map(|u| {
            u.construct
                .strip_prefix(rustport::ir::FILE_OPERATION_OUTSIDE_V1)
                .map(|what| (u.line, what))
        })
        .collect();
    assert_eq!(
        marked,
        [
            (6, " (Path.unlink)"),
            (10, " (Path.unlink)"),
            (14, " (Path.unlink)"),
            // Issue #37: inside `sorted`/`list`/`reversed`, the item of
            // `enumerate`, in a function and at the top level.
            (16, " (Path.unlink)"),
            (18, " (Path.unlink)"),
            (22, " (Path.unlink)"),
            (34, " (Path.unlink)")
        ],
        "{:?}",
        program.unsupported
    );
}

/// Issue #161: the program of a folder with these files.
fn program_of(files: &[(&str, &str)]) -> Program {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    for (name, text) in files {
        fs::create_dir_all(src.join(name).parent().unwrap()).unwrap();
        fs::write(src.join(name), text).unwrap();
    }
    extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"))
}

fn class<'a>(program: &'a Program, file: &str, name: &str) -> &'a rustport::ir::Class {
    match program.item(file, name) {
        Some(Item::Class(c)) => c,
        other => panic!("{file}: {name} is not a class: {other:?}"),
    }
}

fn method<'a>(class: &'a rustport::ir::Class, name: &str) -> &'a Function {
    let found = class.methods.iter().find(|m| m.function.name == name);
    &found.unwrap_or_else(|| panic!("no {name}")).function
}

#[test]
fn type_variables_are_type_parameters_not_constants() {
    let program = program_of(&[
        (
            "kinds.py",
            "import typing as t\n\nK = t.TypeVar(\"K\", bound=\"Hashable\")\nLIMIT = 3\n",
        ),
        (
            "main.py",
            r#"from typing import Callable, Generic, Literal, TypeVar
from kinds import K as Key, LIMIT

T = TypeVar("T")
U = TypeVar("U", covariant=False)
N = TypeVar("N", int, float)
B = TypeVar("B", bound="Named")
TypeVarLike = dict


class Stack(Generic[T]):
    def __init__(self, first: T) -> None:
        self.first = first

    def push(self, x: T, tag: Literal["U"] = "U") -> "Stack[T]":
        return self

    def map(self, f: Callable[[T], U]) -> "Stack[U]":
        return Stack(f(self.first))


class Index(Generic[Key, N, B]):
    def put(self, key: Key, n: N) -> None:
        pass

    def name(self, b: B) -> None:
        pass


class Box[A, C: (int, str)]:
    def put(self, a: A, c: C) -> None:
        pass


def first(xs: list[T], other: "U | None" = None) -> T:
    return xs[0]


def plain(xs: list[int]) -> int:
    return xs[0]


class Shelf:
    def size(self: T, *names: int) -> int:
        return 0

    def all(self: T, *names: U, **more: Key) -> T:
        return self
"#,
        ),
    ]);
    // Neither module has a value of a type variable's name, and nothing
    // imports one.
    let names = |file: &str| -> Vec<String> {
        let module = program.module(file).unwrap();
        module.items.iter().map(|i| i.name().to_string()).collect()
    };
    assert_eq!(names("kinds.py"), ["LIMIT"]);
    assert_eq!(
        names("main.py"),
        [
            "TypeVarLike",
            "Stack",
            "Index",
            "Box",
            "first",
            "plain",
            "Shelf"
        ]
    );
    let main = program.module("main.py").unwrap();
    assert!(main.statements.is_empty(), "{:?}", main.statements);
    let kinds = main.imports.iter().find(|i| i.from == "kinds").unwrap();
    let imported: Vec<&str> = kinds.names.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(imported, ["LIMIT"]);

    let param = |name: &str| Type::TypeParam { name: name.into() };
    let stack = class(&program, "main.py", "Stack");
    assert_eq!(stack.type_params, ["T"]);
    assert_eq!(stack.fields[0].ty, param("T"));
    let push = method(stack, "push");
    assert!(push.type_params.is_empty(), "{:?}", push.type_params);
    assert_eq!(push.params[0].ty, param("T"));
    let stack_of = |name: &str| Type::Named {
        name: "Stack".into(),
        file: "main.py".into(),
        args: vec![param(name)],
    };
    assert_eq!(push.returns, stack_of("T"));
    // A variable that is not the class's belongs to the method.
    let map = method(stack, "map");
    assert_eq!(map.type_params, ["U"]);
    assert_eq!(map.returns, stack_of("U"));

    // `N` and `B` stand for values that can do more than the rules ask of
    // a type parameter: the reason a signature is the model's names them.
    let index = class(&program, "main.py", "Index");
    assert_eq!(index.type_params, ["Key", "N", "B"]);
    let put = method(index, "put");
    assert_eq!(put.params[0].ty, param("Key"));
    let other = |text: &str| Type::Other { text: text.into() };
    assert_eq!(put.params[1].ty, other("TypeVar('N', int, float)"));
    assert_eq!(
        method(index, "name").params[0].ty,
        other("TypeVar('B', bound='Named')")
    );
    let boxed = method(class(&program, "main.py", "Box"), "put");
    assert_eq!(boxed.params[0].ty, param("A"));
    assert_eq!(boxed.params[1].ty, other("C"));

    let first = function(&program, "main.py", "first");
    assert_eq!(first.type_params, ["T", "U"]);
    assert_eq!(first.returns, param("T"));
    let plain = function(&program, "main.py", "plain");
    assert!(plain.type_params.is_empty(), "{:?}", plain.type_params);
    // The hint of `self` is not part of a method's signature.
    let shelf = class(&program, "main.py", "Shelf");
    let size = method(shelf, "size");
    assert!(size.type_params.is_empty(), "{:?}", size.type_params);
    assert_eq!(method(shelf, "all").type_params, ["U", "Key", "T"]);
}

#[test]
fn a_generic_base_class_is_a_base_class() {
    let program = program_of(&[(
        "main.py",
        "from typing import Generic, TypeVar\n\nT = TypeVar(\"T\")\n\n\nclass Stack(Generic[T]):\n    pass\n\n\nclass Ints(Stack[int]):\n    pass\n\n\nclass Names(dict[str, int]):\n    pass\n",
    )]);
    assert_eq!(class(&program, "main.py", "Stack").extends, None);
    assert_eq!(
        class(&program, "main.py", "Ints").extends,
        Some(Type::Named {
            name: "Stack".into(),
            file: "main.py".into(),
            args: vec![],
        })
    );
    assert_eq!(
        class(&program, "main.py", "Names").extends,
        Some(Type::Other {
            text: "dict[str, int]".into()
        })
    );
}

/// Review of PR #172: a base class that is a call or a name of three parts
/// was dropped without a word, so `class A(app.models.Base)` was a class
/// of nothing.
#[test]
fn a_base_class_that_is_not_known_is_kept() {
    let program = program_of(&[
        ("app/__init__.py", ""),
        (
            "app/models.py",
            "class Base:\n    def hi(self) -> str:\n        return \"hi\"\n",
        ),
        (
            "main.py",
            "import app.models\n\n\ndef made(n: int):\n    return object\n\n\nclass A(app.models.Base):\n    pass\n\n\nclass B(made(1)):\n    pass\n\n\nclass C(object):\n    pass\n",
        ),
    ]);
    for (name, base) in [
        // Issue #315: a name of three parts is followed now.
        (
            "A",
            Type::Named {
                name: "Base".into(),
                file: "app/models.py".into(),
                args: vec![],
            },
        ),
        (
            "B",
            Type::Other {
                text: "made(1)".into(),
            },
        ),
    ] {
        assert_eq!(
            class(&program, "main.py", name).extends,
            Some(base),
            "{name}"
        );
    }
    assert_eq!(class(&program, "main.py", "C").extends, None);
}

/// Review of PR #172 (54 places in public code): `class P(namedtuple("P",
/// ["x", "y"]))` was a class without fields. It is a `NamedTuple` of those
/// names; one that makes its tuple itself, or whose names are not in the
/// source, keeps its base, which the rules refuse.
#[test]
fn a_class_of_a_named_tuple_call_has_its_fields() {
    let program = program_of(&[(
        "main.py",
        r#"import collections
from collections import namedtuple
from typing import NamedTuple

NAMES = ["x"]


class P(namedtuple("P", ["x", "y"], defaults=[None])):
    __slots__ = ()

    def total(self) -> int:
        return self.x


class Q(collections.namedtuple("Q", "a, b c")):
    LIMIT = 3


class R(NamedTuple("R", [("n", int), ("name", str)])):
    pass


class New(namedtuple("New", "x y")):
    def __new__(cls, x):
        return super().__new__(cls, x, 0)


class Sets(namedtuple("Sets", "x")):
    def put(self) -> None:
        self.z = 1


class Hides(namedtuple("Hides", "x")):
    def x(self) -> int:
        return 1


class Hinted(namedtuple("Hinted", "x")):
    y: int = 0


class Far(namedtuple("Far", NAMES)):
    pass


class Bad(namedtuple("Bad", "class x")):
    pass


class Renamed(namedtuple("Renamed", "x _y", rename=True)):
    pass


class Twice(namedtuple("Twice", "x"), dict):
    pass
"#,
    )]);
    let fields = |name: &str| -> Vec<(String, Type, Option<String>)> {
        let made = class(&program, "main.py", name);
        assert!(made.named_tuple && made.extends.is_none(), "{name}");
        let params = &made.constructor.as_ref().expect("a constructor").params;
        let own = made.fields.iter().filter(|f| !f.is_static);
        let fields: Vec<_> = own
            .map(|f| (f.name.clone(), f.ty.clone(), f.initializer.clone()))
            .collect();
        let taken: Vec<_> = (params.iter())
            .map(|p| (p.name.clone(), p.ty.clone(), p.default.clone()))
            .collect();
        assert_eq!(fields, taken, "{name}");
        fields
    };
    let unknown = |name: &str| (name.to_string(), Type::Unknown, None);
    let none = Some("None".to_string());
    assert_eq!(
        fields("P"),
        [unknown("x"), ("y".to_string(), Type::Unknown, none)]
    );
    assert_eq!(fields("Q"), [unknown("a"), unknown("b"), unknown("c")]);
    assert_eq!(
        fields("R"),
        [
            ("n".to_string(), Type::Int, None),
            ("name".to_string(), Type::String, None)
        ]
    );
    for name in [
        "New", "Sets", "Hides", "Hinted", "Far", "Bad", "Renamed", "Twice",
    ] {
        let made = class(&program, "main.py", name);
        assert!(!made.named_tuple, "{name}");
        assert!(
            matches!(&made.extends, Some(Type::Other { text }) if text.contains(name)),
            "{name}: {:?}",
            made.extends
        );
    }
    let marks: Vec<&str> = (program.unsupported.iter())
        .map(|u| u.construct.as_str())
        .collect();
    assert_eq!(marks, ["multiple inheritance"]);
}

/// The fields of such a class have no hints: the run says what they hold,
/// as for the attributes of other classes.
#[test]
fn the_fields_of_a_named_tuple_call_are_seen_in_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("points");
    let write = |rel: &str, text: &str| {
        let path = sample.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "sample.toml",
        "name = \"points\"\nlang = \"python\"\ndescription = \"named tuples\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"points\"\n",
    );
    write("cases/basic/case.toml", "args = []\n");
    write(
        "src/main.py",
        "from collections import namedtuple\n\n\nclass Point(namedtuple(\"Point\", \"x label size\", defaults=[0])):\n    pass\n\n\ndef show(p: Point) -> str:\n    return f\"{p.label}{p.x}{p.size}\"\n\n\nprint(show(Point(1.5, \"a\")), show(Point(2.5, \"b\", 3)))\n",
    );
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let point = class(&input.program, "main.py", "Point");
    let wanted = [
        ("x", Type::Float),
        ("label", Type::String),
        ("size", Type::Int),
    ];
    let of_fields: Vec<_> = (point.fields.iter())
        .map(|f| (f.name.as_str(), f.ty.clone()))
        .collect();
    assert_eq!(of_fields, wanted);
    let params = &point.constructor.as_ref().unwrap().params;
    let of_params: Vec<_> = (params.iter())
        .map(|p| (p.name.as_str(), p.ty.clone()))
        .collect();
    assert_eq!(of_params, wanted);
    assert!(
        !input.program.notes.iter().any(|n| n.contains("__init__")),
        "{:?}",
        input.program.notes
    );
}

/// Review of PR #172: a `TypeVar` call was left out also where it does
/// something (its argument prints), where `typing` is a file of the
/// project, and where the name is bound to a value later.
#[test]
fn a_type_variable_call_that_may_do_more_is_a_value() {
    let names = |files: &[(&str, &str)], file: &str| -> Vec<String> {
        let program = program_of(files);
        let module = program.module(file).unwrap();
        module.items.iter().map(|i| i.name().to_string()).collect()
    };
    let main = r#"from typing import Callable, TypeVar


def say(text: str) -> str:
    print(text)
    return text


A = TypeVar(say("A"))
B = TypeVar("B", bound=say("int"))
C = TypeVar("C", bound=Callable[[int], str])
D = TypeVar("D")
D = 3
"#;
    assert_eq!(
        names(&[("main.py", main)], "main.py"),
        ["say", "A", "B", "D"]
    );
    let own = [
        (
            "typing.py",
            "def TypeVar(name: str) -> str:\n    return name\n",
        ),
        (
            "main.py",
            "from typing import TypeVar\n\nT = TypeVar(\"T\")\n",
        ),
    ];
    assert_eq!(names(&own, "main.py"), ["T"]);
}

#[test]
fn an_ordered_dict_is_a_dict_that_move_to_end_changes() {
    let program = program_of(&[(
        "main.py",
        r#"import collections
import typing
from collections import OrderedDict

Index = OrderedDict[str, int]
SEEN = OrderedDict()


class Cache:
    def __init__(self) -> None:
        self.data: OrderedDict[str, int] = OrderedDict()
        self.bare = collections.OrderedDict()

    def touch(self, key: str) -> None:
        self.data.move_to_end(key)

    def get(self, key: str) -> int:
        try:
            return self.data[key]
        except KeyError:
            return 0


def touch(a: collections.OrderedDict[str, int], b: typing.OrderedDict[str, int], c: OrderedDict) -> None:
    a.move_to_end("x", last=False)
    print(b, c)
"#,
    )]);
    let map = |key: Type, value: Type| Type::Map {
        key: Box::new(key),
        value: Box::new(value),
    };
    let counts = map(Type::String, Type::Int);
    let open = map(Type::Unknown, Type::Unknown);
    match program.item("main.py", "Index") {
        Some(Item::TypeAlias(a)) => assert_eq!(a.ty, counts),
        other => panic!("{other:?}"),
    }
    match program.item("main.py", "SEEN") {
        Some(Item::Const(c)) => assert_eq!(c.ty, open),
        other => panic!("{other:?}"),
    }
    let cache = class(&program, "main.py", "Cache");
    assert_eq!(cache.fields[0].ty, counts);
    assert_eq!(cache.fields[1].ty, open);
    let changes: Vec<bool> = cache.methods.iter().map(|m| m.mutates_this).collect();
    assert_eq!(changes, [true, false]);
    let touch = function(&program, "main.py", "touch");
    let params: Vec<(&Type, bool)> = touch.params.iter().map(|p| (&p.ty, p.mutated)).collect();
    assert_eq!(params, [(&counts, true), (&counts, false), (&open, false)]);
}

/// Review of PR #172: the project's own `float`, or a parameter named
/// `int`, was read as the builtin.
#[test]
fn a_number_of_a_hidden_builtin_is_not_known() {
    let program = program_of(&[
        (
            "own.py",
            "def float(text: str) -> int:\n    return len(text)\n\n\nclass Low:\n    def __init__(self) -> None:\n        self.low = float(\"-inf\")\n        self.high = int(\"3\")\n",
        ),
        (
            "main.py",
            "def read(int) -> str:\n    return str(int(\"3\"))\n\n\ndef plain() -> str:\n    return str(int(\"3\"))\n",
        ),
    ]);
    let low = class(&program, "own.py", "Low");
    let types: Vec<_> = low
        .fields
        .iter()
        .map(|f| (f.name.as_str(), &f.ty))
        .collect();
    assert_eq!(types, [("low", &Type::Unknown), ("high", &Type::Int)]);
    assert!(function(&program, "main.py", "read").throws);
    assert!(!function(&program, "main.py", "plain").throws);
}

/// Review of PR #172: two `OrderedDict`s with their keys in another order
/// are not equal in Python and are as `IndexMap`s. The report names the
/// lines; a comparison with a plain dict does not look at the order.
#[test]
fn comparisons_of_ordered_dicts_are_noted() {
    let source = r#"import collections
from collections import OrderedDict


class Index:
    def __init__(self) -> None:
        self.held = OrderedDict()

    def same(self, other: collections.OrderedDict) -> bool:
        return self.held == other

    def plain(self, other: dict[str, int]) -> bool:
        return self.held == other


def moved(a: OrderedDict[str, int], b: OrderedDict[str, int], n: int) -> bool:
    return n == 1 or a != b


def size(a: OrderedDict[str, int]) -> bool:
    return len(a) == 0


LAST = OrderedDict()


def outer(a: OrderedDict[str, int]) -> bool:
    def inner(a: dict[str, int]) -> bool:
        return a == LAST

    return a == LAST and inner(dict(a))
"#;
    let program = program_of(&[("main.py", source)]);
    let notes: Vec<&String> = (program.notes.iter())
        .filter(|n| n.contains("OrderedDict"))
        .collect();
    assert_eq!(
        notes,
        [
            "main.py: OrderedDict끼리의 비교(줄 10, 17, 31)는 순서까지 보지만 옮긴 IndexMap의 ==는 순서를 보지 않습니다. 순서도 같아야 하면 a.iter().eq(b.iter())로 비교해야 합니다"
        ]
    );
}

/// The constants of `main.py`, by name.
fn constants(program: &Program) -> Vec<&rustport::ir::Const> {
    let items = &program.module("main.py").unwrap().items;
    items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some(c),
            _ => None,
        })
        .collect()
}

/// Issue #294: `name = input()` read twice asked twice. A first value that
/// reads or writes outside the program, takes the next value of something,
/// can raise, or reads a value that changes or is such a one itself, is
/// computed once, at its place. One that is the same at every read is not.
#[test]
fn a_first_value_that_depends_on_its_time_is_computed_at_its_place() {
    let head = r#"import argparse
import itertools
import json
import math
import re
import sys
from pathlib import Path

NAMES = ["b", "a"]
TABLE = {"a": 1}
COUNT = itertools.count()


class Cart:
    made = 0

    def __init__(self, owner):
        Cart.made += 1
        self.owner = owner


class Point:
    def __init__(self, x):
        self.x = x


def ask(text):
    return input(text).strip()


def say(x):
    print(x)
    return x


def double(x):
    out = [x]
    return out.pop() * 2


def port(text):
    if not text:
        raise ValueError("no port")
    return text


def remember(x):
    TABLE[x] = 1
    return x


def asked():
    return ASKED


ASKED = input()
TOTAL = 0
for _ in NAMES:
    TOTAL += 1
"#;
    let rows: &[(&str, bool)] = &[
        (r#"input("q").strip()"#, true),
        ("list(map(input, NAMES))", true),
        ("sys.stdin.read()", true),
        ("[line for line in sys.stdin]", true),
        (r#"open("a.txt").read()"#, true),
        (r#"Path("a.txt").read_text()"#, true),
        (r#"Path("a.txt").exists()"#, true),
        (r#"print("x")"#, true),
        (r#"sys.stdout.write("x")"#, true),
        ("argparse.ArgumentParser().parse_args()", true),
        ("next(COUNT)", true),
        ("NAMES.pop()", true),
        // Through functions: named, given and held by a value.
        (r#"ask("q")"#, true),
        ("sorted(NAMES, key=say)", true),
        (r#"(lambda: input("q"))()"#, true),
        (r#"{"a": ask}["a"]("q")"#, true),
        // What changes, or is computed at its place itself.
        (r#"remember("k")"#, true),
        (r#"TABLE["a"]"#, true),
        (r#"Cart("x")"#, true),
        ("TOTAL / 2", true),
        ("Point(ASKED)", true),
        ("asked()", true),
        // An error comes where the original's does.
        ("int(sys.argv[1])", true),
        ("json.loads(sys.argv[1])", true),
        ("port(sys.argv[0])", true),
        // The same at every read.
        ("1", false),
        ("Point(2)", false),
        ("double(2)", false),
        ("sorted(LETTERS, key=lambda n: -len(n))", false),
        (r#"{"a": ask, "b": lambda: input("q")}"#, false),
        ("next(n for n in LETTERS if n)", false),
        ("sys.argv[1:]", false),
        ("math.sqrt(2)", false),
        (r#"re.compile("a+")"#, false),
        (r#"Path("a") / "b""#, false),
        (r#"" a b ".strip().split()"#, false),
        ("range(1, 6)", false),
    ];
    let mut source = format!("{head}LETTERS = [\"x\", \"y\"]\n");
    for (i, (value, _)) in rows.iter().enumerate() {
        source.push_str(&format!("B{i} = {value}\n"));
    }
    let program = program_of(&[("main.py", &source)]);
    let consts = constants(&program);
    let found = |name: String| consts.iter().find(|c| c.name == name).unwrap().in_order;
    let got: Vec<(&str, bool)> = rows
        .iter()
        .enumerate()
        .map(|(i, (value, _))| (*value, found(format!("B{i}"))))
        .collect();
    assert_eq!(got, rows);
    // A project function named like a built-in is what it does itself.
    let own = "def input(text):\n    return text\n\n\nB = input(\"q\")\n";
    let program = program_of(&[("main.py", own)]);
    assert!(!constants(&program)[0].in_order);
}

/// Issue #294: such a value has a cell of its own, whose type the rules
/// write where it is plain: numbers and texts, and what a hint says that a
/// project function returns. Not one that later code gives another type.
#[test]
fn a_value_computed_at_its_place_has_its_plain_type() {
    let text = || Type::String;
    let list = |element| Type::Array {
        element: Box::new(element),
    };
    let head = "def pick(x: str) -> list[int]:\n    print(x)\n    return []\n\n\n";
    for (code, ty) in [
        ("B = input(\"a\").strip().lower()", text()),
        ("B = int(input())", Type::Int),
        ("B = float(input()) / 2", Type::Float),
        ("B = input().split()", list(text())),
        ("B = pick(input())", list(Type::Int)),
        ("A = int(input())\nB = A * A", Type::Int),
        ("A = float(input())\nC = 2\nB = A * C", Type::Unknown),
        ("B = int(input())\nif B > 3:\n    B = 4", Type::Int),
        ("B = int(input())\nif B > 3:\n    B = \"x\"", Type::Unknown),
        ("B = open(\"a\").read()", Type::Unknown),
    ] {
        let program = program_of(&[("main.py", &format!("{head}{code}\n"))]);
        let consts = constants(&program);
        let b = consts.iter().find(|c| c.name == "B").unwrap();
        assert_eq!((&b.ty, b.in_order), (&ty, true), "{code}");
    }
}

/// Issue #294: what a module's own code changes is changed as well: inside
/// its statements, in the main guard and by a first value. Read through a
/// function that gives the first value, `items` was empty at every read.
#[test]
fn a_modules_own_code_changes_its_values() {
    for (code, changed) in [
        ("A = []\nA.append(1)\n", true),
        ("A = []\nfor i in range(3):\n    A.append(i)\n", true),
        ("A = 0\nwhile A < 3:\n    A += 1\n", true),
        ("A = 0\nB = 1\nwhile A < 3:\n    A, B = B, A + B\n", true),
        (
            "A = {}\nif __name__ == \"__main__\":\n    A[\"x\"] = 1\n",
            true,
        ),
        ("A = [[1]]\nfor row in A:\n    row.append(2)\n", true),
        ("A = [1]\nB = A.pop()\n", true),
        ("A = Bag()\nif len(\"a\"):\n    A.put(1)\n", true),
        ("A = []\nput_in(A, 1)\n", true),
        ("A = []\nB = sorted(A)\nB.append(1)\n", false),
        ("A = 1\nprint([A for A in range(3)])\n", false),
        (
            "A = 1\n\n\ndef f(A):\n    A += 1\n    return A\n\n\nprint(f(2))\n",
            false,
        ),
        ("A = Bag()\nprint(A.items)\n", false),
    ] {
        let head = "class Bag:\n    def __init__(self) -> None:\n        self.items = []\n\n    def put(self, x: int) -> None:\n        self.items.append(x)\n\n\ndef put_in(xs: list[int], x: int) -> None:\n    xs.append(x)\n\n\n";
        let program = program_of(&[("main.py", &format!("{head}{code}"))]);
        assert_eq!(constants(&program)[0].mutated, changed, "{code}");
    }
}

/// Review of PR #308: `balance = 0` to which a loop at the top level adds
/// `float(input())` was an `i64`. An int that gets something not plain has
/// no type of its own; one with a hint, or that only gets ints, keeps it.
#[test]
fn an_int_that_gets_an_unknown_number_has_no_type_of_its_own() {
    let each = "for x in [1.5, 2.5]:\n";
    let rows: &[(String, Type)] = &[
        (
            "total = 0\nwhile total < 9:\n    amount = float(input())\n    total += amount\n".into(),
            Type::Unknown,
        ),
        (format!("total = 0\n{each}    total += x\n"), Type::Unknown),
        (format!("total = 0\n{each}    if x > total:\n        total = x\n"), Type::Unknown),
        (format!("total = 0\n{each}    total, y = x, 1\n"), Type::Unknown),
        ("total = 0\nfor total in [1.5]:\n    pass\n".into(), Type::Unknown),
        ("total = 0\nP = {\"a\": 1.5}\nfor k in P:\n    total += P[k]\n".into(), Type::Unknown),
        (
            "def price(i: int) -> float:\n    return i / 2\n\n\ntotal = 0\nfor i in range(3):\n    total += price(i)\n".into(),
            Type::Unknown,
        ),
        (format!("total = int(input())\n{each}    total += x\n"), Type::Unknown),
        // Another int of the module, as long as that is one.
        ("total = 0\nstep = 2\nwhile total < 9:\n    total += step\n".into(), Type::Int),
        (
            format!("total = 0\na = 1\nb = 2\n{each}    total += a\n    a = b\n    b = x\n"),
            Type::Unknown,
        ),
        ("total = 0\nwhile total < 9:\n    total += 1\n".into(), Type::Int),
        ("total = 0\nfor w in [\"a\"]:\n    total += len(w)\n".into(), Type::Int),
        (format!("total: int = 0\n{each}    total += int(x)\n    total += x\n"), Type::Int),
        // Only a number of another kind is lost: a float holds an int.
        (format!("total = 0.0\n{each}    total += x\n"), Type::Float),
        ("total = \"\"\nfor w in [\"a\"]:\n    total += w\n".into(), Type::String),
    ];
    for (code, ty) in rows {
        let program = program_of(&[("main.py", code)]);
        let total = constants(&program).into_iter().find(|c| c.name == "total");
        assert_eq!(
            total.map(|c| (&c.ty, c.mutated)),
            Some((ty, true)),
            "{code}"
        );
    }
    // The model writes the function of the first value, with its type.
    let program = program_of(&[("main.py", &rows[0].0)]);
    let skeleton = rustport::skeleton::generate(&program, "bank");
    let slot = skeleton
        .slots
        .iter()
        .find(|s| s.ts_name == "total")
        .unwrap();
    assert!(slot.signature.is_none() && slot.rule_body.is_none());
}

/// Second review of PR #308: a number, string or bool of the module that a
/// `with` item binds again (`with open(file) as file:`) ended the frontend
/// with an error, as the item has no line. It is read like a `for` target.
#[test]
fn a_with_item_binds_a_module_name_again() {
    let rows = [
        (
            "file = \"a\"\nwith open(file) as file:\n    print(file.read())\n",
            Type::String,
        ),
        (
            "file = 3\nwith open(\"a\") as file:\n    print(file)\n",
            Type::Unknown,
        ),
        (
            "file = True\nwith open(\"a\") as file:\n    print(file)\n",
            Type::Boolean,
        ),
        (
            "file = \"a\"\nwith (open(file) as file, open(\"b\") as other):\n    print(file, other)\n",
            Type::String,
        ),
        (
            "file = \"a\"\nwith (open(\"b\") as other, open(file) as file):\n    print(file, other)\n",
            Type::String,
        ),
        (
            "file = 3\n\n\ndef f() -> None:\n    global file\n    with open(\"a\") as file:\n        print(file)\n\n\nf()\n",
            Type::Unknown,
        ),
        (
            "file = 3\n\n\nasync def f(lock):\n    global file\n    async with lock as file:\n        print(file)\n",
            Type::Unknown,
        ),
        // The same names bound by a `for`, and by a comprehension of its own.
        (
            "file = \"a\"\nfor file in [\"b\"]:\n    print(file)\n",
            Type::String,
        ),
        (
            "file = 3\nfor file in [4]:\n    print(file)\n",
            Type::Unknown,
        ),
        (
            "file = 3\nfile += 1\nprint([file for file in \"ab\"])\n",
            Type::Int,
        ),
    ];
    for (code, ty) in rows {
        let program = program_of(&[("main.py", code)]);
        let found: Vec<(&str, &Type)> = constants(&program)
            .iter()
            .map(|c| (c.name.as_str(), &c.ty))
            .collect();
        assert_eq!(found, [("file", &ty)], "{code}");
    }
}

/// Third review of PR #308: `balance = int(input())` that gets a float has no
/// type, but `fee = balance * 2` was an `i64`. A value whose type comes from
/// what it reads has one only as long as that does.
#[test]
fn a_value_made_from_a_name_without_a_type_has_none_either() {
    let rows = [
        (
            "balance = int(input())\nwhile balance < 9:\n    balance += float(input())\nfee = balance * 2\nprint(fee)\n",
            "fee",
            Type::Unknown,
        ),
        (
            "start = int(input())\nwhile start < 9:\n    start += float(input())\nend = start\nprint(end)\n",
            "end",
            Type::Unknown,
        ),
        (
            "start = int(input())\nwhile start < 9:\n    start += float(input())\nend = start + 1\nprint(end)\n",
            "end",
            Type::Unknown,
        ),
        (
            "start = int(input())\nwhile start < 9:\n    start += float(input())\na = start\nb = a\nprint(b)\n",
            "b",
            Type::Unknown,
        ),
        (
            "def ask(n=0) -> int:\n    return int(input())\n\n\nbalance = ask()\nwhile balance < 9:\n    balance += float(input())\nfee = balance * 2\nprint(fee)\n",
            "fee",
            Type::Unknown,
        ),
        (
            "balance = int(input())\nwhile balance < 9:\n    balance += float(input())\nfee = balance * 2\ntotal = int(input())\ntotal += fee\nprint(total)\n",
            "total",
            Type::Unknown,
        ),
        (
            "start = int(input())\nwhile start < 9:\n    start += float(input())\ntwo = 2\nend = start + two\nprint(end)\n",
            "end",
            Type::Unknown,
        ),
        (
            "name = input()\nif name == \"\":\n    name = 3\nshown = name\nprint(shown)\n",
            "shown",
            Type::Unknown,
        ),
        // Still a number or a text, whatever that one is.
        (
            "balance = int(input())\nwhile balance < 9:\n    balance += float(input())\nfee = int(balance)\nprint(fee)\n",
            "fee",
            Type::Int,
        ),
        (
            "def ask(n=0) -> int:\n    return int(input())\n\n\nbalance = int(input())\nwhile balance < 9:\n    balance += float(input())\nfee = ask(balance)\nprint(fee)\n",
            "fee",
            Type::Int,
        ),
        (
            "balance = int(input())\nwhile balance < 9:\n    balance += float(input())\nfee: int = balance * 2\nprint(fee)\n",
            "fee",
            Type::Int,
        ),
        (
            "balance = int(input())\nwhile balance < 9:\n    balance += float(input())\nshown = str(balance)\nprint(shown)\n",
            "shown",
            Type::String,
        ),
        // Of an int that only gets ints.
        (
            "count = int(input())\nwhile count < 9:\n    count += 1\nlast = count\nprint(last)\n",
            "last",
            Type::Int,
        ),
        (
            "count = int(input())\nwhile count < 9:\n    count += 1\nother = int(input())\nwhile other < 9:\n    other += float(input())\nlast = count\nprint(last)\n",
            "last",
            Type::Int,
        ),
        (
            "count = int(input())\nwhile count < 9:\n    count += len(input())\na = count\nlast = a + 1\nprint(last)\n",
            "last",
            Type::Int,
        ),
        (
            "balance = float(input())\nwhile balance < 9:\n    balance += float(input())\nfee = balance * 2\nprint(fee)\n",
            "fee",
            Type::Float,
        ),
    ];
    for (code, name, ty) in rows {
        let program = program_of(&[("main.py", code)]);
        let found = constants(&program).into_iter().find(|c| c.name == name);
        assert_eq!(found.map(|c| &c.ty), Some(&ty), "{code}");
    }
}

/// Issue #315: `for ..: last = i` makes `last` a local of the Rust function
/// of the statements. A function that reads it was written without it and
/// without a word.
#[test]
fn a_name_set_inside_a_statement_and_used_by_other_code_stops() {
    let last = "for i in range(3):\n    last = i\n";
    let show = "\n\ndef show():\n    print(last)\n\n\nshow()\n";
    // The marked name and the line that sets it.
    let rows: &[(String, &[(&str, u32)])] = &[
        (format!("{last}{show}"), &[("last", 2)]),
        (format!("last: int\n{last}{show}"), &[("last", 3)]),
        ("with open(\"a\") as f:\n    last = f.read()\n\n\nclass A:\n    def show(self):\n        print(last, f)\n".into(), &[("f", 1), ("last", 2)]),
        ("if len(\"a\"):\n    def last():\n        return 1\n\n\ndef show():\n    print(last())\n".into(), &[("last", 2)]),
        (format!("last = first = 0{show}"), &[("last", 1)]),
        (format!("print(last := 3){show}"), &[("last", 1)]),
        (format!("{last}\n\ndef put():\n    global last\n    last = 5\n"), &[("last", 2)]),
        (format!("{last}\n\ndef show(n=last):\n    print(n)\n"), &[("last", 2)]),
        (format!("{last}show = lambda: last\n"), &[("last", 2)]),
        // Between the main guard and the other code.
        (
            format!("{last}if __name__ == \"__main__\":\n    print(last)\n"),
            &[("last", 2)],
        ),
        (
            "def show():\n    print(last)\n\n\nif __name__ == \"__main__\":\n    last = 1\n    show()\n".into(),
            &[("last", 6)],
        ),
        // Only the statements use it, or it is another name.
        (format!("{last}print(last)\n"), &[]),
        (
            format!("{last}if __name__ == \"__main__\":\n    for i in range(2):\n        print(i)\n"),
            &[],
        ),
        (
            format!("{last}\n\ndef show(last):\n    print(last, [i for i in range(2)])\n"),
            &[],
        ),
        (
            format!("{last}\n\ndef show():\n    last = 1\n\n    def inner():\n        return last\n    return inner()\n"),
            &[],
        ),
        // It has a place of its own: a constant, an import, a built-in.
        (format!("last = 0\n{last}{show}"), &[]),
        (
            format!("try:\n    import json as last\nexcept ImportError:\n    last = None\n{show}"),
            &[],
        ),
        (
            "try:\n    input = raw_input\nexcept NameError:\n    pass\n\n\ndef show():\n    print(input())\n".into(),
            &[],
        ),
    ];
    let marks = |files: &[(&str, &str)]| -> Vec<(String, u32)> {
        let program = program_of(files);
        let found = program.unsupported.iter();
        found.map(|u| (u.construct.clone(), u.line)).collect()
    };
    let expected = |names: &[(&str, u32)]| -> Vec<(String, u32)> {
        let mark =
            |name| format!("module name set inside a statement and used by other code ({name})");
        names
            .iter()
            .map(|(name, line)| (mark(name), *line))
            .collect()
    };
    for (code, names) in rows {
        assert_eq!(marks(&[("main.py", code)]), expected(names), "{code}");
    }
    // Another module reads it, by an import or as an attribute.
    let state = "for i in range(3):\n    last = i\n    other = i\n";
    let main =
        "import state\nfrom state import other\n\n\ndef show():\n    print(state.last, other)\n";
    assert_eq!(
        marks(&[("state.py", state), ("main.py", main)]),
        expected(&[("last", 2), ("other", 3)])
    );
}

/// Review of PR #327: a name that only hints use (`if TYPE_CHECKING: Rows =
/// list[int]`) is not needed when the program runs, so it does not stop the
/// conversion.
#[test]
fn a_name_set_inside_a_statement_and_used_only_by_hints_does_not_stop() {
    let rows = [
        (
            "from typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    Rows = list[int]\n\n\ndef f(rows: Rows) -> Rows:\n    got: Rows = rows\n    return got\n",
            false,
        ),
        (
            "import typing as t\n\nif t.TYPE_CHECKING:\n    Rows = list[int]\n\n\ndef f(rows: Rows) -> Rows:\n    got: Rows = rows\n    return got\n",
            false,
        ),
        (
            "from typing import TYPE_CHECKING, Protocol\n\nif TYPE_CHECKING:\n    class Rows(Protocol):\n        def size(self) -> int: ...\n\n\ndef f(rows: Rows) -> Rows:\n    got: Rows = rows\n    return got\n",
            false,
        ),
        (
            "from typing import TYPE_CHECKING, TypeVar\n\nif TYPE_CHECKING:\n    Rows = TypeVar(\"Rows\")\n\n\ndef f(rows: Rows) -> Rows:\n    got: Rows = rows\n    return got\n",
            false,
        ),
        (
            "from typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    Rows = list[int]\n\n\nclass A:\n    rows: Rows\n\n    def put(self, *rows: Rows, **more: Rows) -> None:\n        self.rows = rows\n",
            false,
        ),
        (
            "from typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    Rows = list[int]\n\n\nasync def f(rows: Rows) -> Rows:\n    return rows\n",
            false,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\ndef f(rows: Rows) -> Rows:\n    got: Rows = rows\n    return got\n",
            false,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\nif __name__ == \"__main__\":\n    got: Rows = []\n    print(got)\n",
            false,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\nif __name__ == \"__main__\":\n    def f(rows: Rows) -> None:\n        print(rows)\n    f([])\n",
            false,
        ),
        // Code that runs uses it.
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\ndef f(rows: Rows) -> bool:\n    return isinstance(rows, Rows)\n",
            true,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\ndef f(rows=Rows) -> None:\n    print(rows)\n",
            true,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\nclass A(Rows):\n    pass\n",
            true,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\nif __name__ == \"__main__\":\n    print(Rows)\n",
            true,
        ),
        (
            "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n\n\ndef f() -> None:\n    got: list = Rows()\n    print(got)\n",
            true,
        ),
    ];
    let stops = |files: &[(&str, &str)]| {
        let program = program_of(files);
        let mut found = program.unsupported.iter();
        found.any(|u| u.construct.starts_with(rustport::ir::NAME_INSIDE_STATEMENT))
    };
    for (code, used) in rows {
        assert_eq!(stops(&[("main.py", code)]), used, "{code}");
    }
    let state = "import sys\n\nif sys.version_info >= (3, 9):\n    Rows = list[int]\nelse:\n    Rows = list\n";
    for (code, used) in [
        (
            "import state\n\n\ndef f(rows: state.Rows) -> None:\n    print(rows)\n",
            false,
        ),
        (
            "import state\n\n\ndef f(rows) -> None:\n    print(state.Rows)\n",
            true,
        ),
    ] {
        assert_eq!(
            stops(&[("state.py", state), ("main.py", code)]),
            used,
            "{code}"
        );
    }
}

/// Issue #294: the statements before and after a value computed at its
/// place are functions of their own, so a name that a statement sets inside
/// is lost between them. The value stays one of the statements then, or the
/// conversion stops when another function reads it.
#[test]
fn a_name_set_inside_a_statement_keeps_the_statements_together() {
    let ask = "while True:\n    n = int(input())\n    if n > 0:\n        break\n";
    let f = "\n\ndef f():\n    print(who)\n\n\n";
    // The constants and the lines of the statements that are left.
    let rows: &[(String, &[&str], &[u32], bool)] = &[
        (format!("{ask}xs = [input()] * n\nprint(xs)\n"), &[], &[1, 5, 6], false),
        (format!("{ask}who = input()\nprint(n, who)\n"), &[], &[1, 5, 6], false),
        (format!("{ask}a = [n]\nb = len(a)\nprint(b)\n"), &[], &[1, 5, 6, 7], false),
        (
            "if len(\"a\"):\n    p = \"a\"\nelse:\n    p = \"b\"\nq = p + \".txt\"\nprint(q)\n".into(),
            &[],
            &[1, 5, 6],
            false,
        ),
        // Not needed any more, set again first, or its own scope's.
        (format!("{ask}print(n)\nwho = input()\nprint(who)\n"), &["who"], &[1, 5, 7], false),
        (
            "for i in range(3):\n    print(i)\nwho = [i for i in input()]\nfor i in range(3):\n    print(i, who)\n".into(),
            &["who"],
            &[1, 4],
            false,
        ),
        // Read by a function, by the main guard.
        (format!("{ask}who = input(){f}print(n)\n"), &["who"], &[1, 11], true),
        (
            format!("{ask}who = [input()] * n\nif __name__ == \"__main__\":\n    print(who)\n"),
            &["who"],
            &[1],
            true,
        ),
        (format!("{ask}print(n)\nwho = input(){f}"), &["who"], &[1, 5], false),
    ];
    for (code, names, lines, stops) in rows {
        let program = program_of(&[("main.py", code)]);
        let found: Vec<&str> = constants(&program)
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        let statements = &program.module("main.py").unwrap().statements;
        let at: Vec<u32> = statements.iter().map(|s| s.span.line).collect();
        assert_eq!(
            (found.as_slice(), at.as_slice()),
            (*names, *lines),
            "{code}"
        );
        let marks: Vec<&str> = program
            .unsupported
            .iter()
            .map(|u| u.construct.as_str())
            .collect();
        let expected: &[&str] = if *stops {
            &["module value between a name set inside a statement and its use (n)"]
        } else {
            &[]
        };
        assert_eq!(marks, expected, "{code}");
    }
}

/// Issue #292: `x += [1]` puts an item into the caller's list, as
/// `x.append(1)` does, and `x += 1` gives `x` another number. The type
/// decides: of the hint, of what the name stands for, or of the right side.
#[test]
fn an_operator_that_changes_its_value_in_place_is_a_change() {
    for (hint, body, changed) in [
        ("list[int]", "x += [1]", true),
        ("list[int]", "x *= 2", true),
        ("'list[int]'", "x += [1]", true),
        ("Items", "x += [1]", true),
        ("list[int] | None", "x += [1]", true),
        ("Optional[List[int]]", "x += [1]", true),
        ("set[int]", "x |= {1}", true),
        ("set[int]", "x &= {1}", true),
        ("set[int]", "x -= {1}", true),
        ("set[int]", "x ^= {1}", true),
        ("dict[str, int]", "x |= {'a': 1}", true),
        ("deque[int]", "x += [1]", true),
        ("bytearray", "x += b'a'", true),
        ("Counter[str]", "x += Counter('a')", true),
        ("Any", "x += [1]", true),
        ("Any", "x += 'a b'.split()", true),
        ("int", "x += 1", false),
        ("float", "x *= 2", false),
        ("str", "x += 'a'", false),
        ("bytes", "x += b'a'", false),
        ("bool", "x |= True", false),
        ("tuple[int, ...]", "x += (1,)", false),
        ("Optional[Tuple[int, ...]]", "x += (1,)", false),
        ("frozenset[int]", "x |= {1}", false),
        ("Decimal", "x += 1", false),
        ("Any", "x += 1", false),
        ("Any", "x += len('a')", false),
        // Another name for the value, or for a part of it.
        ("list[int]", "y = x\n    y += [1]", true),
        ("list[int]", "y = x[0]\n    y += 1", false),
        ("list[int]", "y = x[1:]\n    y += [1]", false),
        ("list[int]", "y = x.copy()\n    y += [1]", false),
        ("list[int]", "x = list(x)\n    x += [1]", false),
        ("list[list[int]]", "y = x[0]\n    y += [1]", true),
        ("list[list[int]]", "for y in x:\n        y += [1]", true),
        ("list[int]", "for y in x:\n        y += 1", false),
        (
            "list[int]",
            "for i, y in enumerate(x):\n        y += i",
            false,
        ),
        ("dict[str, list[int]]", "y = x['a']\n    y += [1]", true),
        (
            "dict[str, list[int]]",
            "for k, y in x.items():\n        y += [1]",
            true,
        ),
        (
            "dict[str, int]",
            "for k, y in x.items():\n        y += 1\n        k += 'a'",
            false,
        ),
        // The value of a field, and a function that changes its argument.
        ("Cart", "x.items += [1]", true),
        ("Cart", "y = x.items\n    y += [1]", true),
        ("Cart", "y = x.total\n    y += x.total", false),
        ("list[int]", "extend(x)", true),
    ] {
        let head = "from collections import Counter, deque\nfrom decimal import Decimal\nfrom typing import Any, List, Optional, Tuple\n\nItems = list[int]\n\n\nclass Cart:\n    def __init__(self) -> None:\n        self.items: list[int] = []\n        self.total = 0\n\n    def add(self) -> None:\n        items = self.items\n        items += [1]\n\n    def sum(self) -> int:\n        total = self.total\n        total += 1\n        return total\n\n\ndef extend(xs: list[int]) -> None:\n    xs += [1]\n\n\n";
        let code = format!("{head}def f(x: {hint}) -> None:\n    {body}\n");
        let program = program_of(&[("main.py", &code)]);
        let f = function(&program, "main.py", "f");
        assert_eq!(f.params[0].mutated, changed, "x: {hint}, {body}");
        assert!(program.notes.is_empty(), "{:?}", program.notes);
        let Some(Item::Class(cart)) = program.item("main.py", "Cart") else {
            panic!("no class Cart");
        };
        let mutates: Vec<bool> = cart.methods.iter().map(|m| m.mutates_this).collect();
        assert_eq!(mutates, [true, false]);
    }

    let program = program_of(&[(
        "main.py",
        "ROWS = [[0]]\nNAMES = [\"a\"]\n\n\ndef f() -> None:\n    row = ROWS[0]\n    row += [1]\n    name = NAMES[0]\n    name += \"b\"\n",
    )]);
    let mutated: Vec<bool> = constants(&program).iter().map(|c| c.mutated).collect();
    assert_eq!(mutated, [true, false]);
}

/// Issue #292: without a hint the types of the run decide, and without a
/// run a note says what is not known.
#[test]
fn the_run_says_what_an_operator_changes() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("main.py"), "def f(x, y):\n    x += y\n").unwrap();
    let changed = |seen: &[&str]| {
        let observed = frontend::Observations {
            json: serde_json::json!({
                "functions": {
                    "main.py:f": {"params": {"x": seen, "y": seen}, "returns": ["None"]}
                },
                "classes": {}
            }),
            python: None,
            python_path: None,
            cases: 1,
            missing: vec![],
        };
        let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(program.notes.is_empty(), "{:?}", program.notes);
        function(&program, "main.py", "f").params[0].mutated
    };
    assert!(changed(&["list[int]"]));
    assert!(changed(&["set[str]"]));
    assert!(!changed(&["int"]));
    assert!(!changed(&["str"]));
    assert!(!changed(&["tuple[int, int]"]));

    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!function(&program, "main.py", "f").params[0].mutated);
    assert_eq!(
        program.notes,
        ["main.py: f: x의 타입을 몰라 2줄의 대입 연산자가 부른 쪽의 값을 바꾸는지 정하지 못합니다"]
    );
}

#[test]
fn a_number_of_a_constant_raises_only_when_python_does() {
    let calls = [
        ("float(\"-inf\")", false),
        ("float(\"nan\")", false),
        ("float(\" 1_0.5\\n\")", false),
        // Too big for a float is `inf`, not an error.
        ("float(\"1e999\")", false),
        ("float()", false),
        ("float(-3)", false),
        ("int(\"12\")", false),
        ("int(\"ff\", 16)", false),
        ("int(2.5)", false),
        ("float(\"\")", true),
        ("float(\"1,5\")", true),
        ("int(\"12.5\")", true),
        ("int(\"ff\")", true),
        ("int(\"12\", base=8)", true),
        ("float(text)", true),
        ("float(\"-\" + text)", true),
    ];
    let mut source = String::new();
    for (i, (call, _)) in calls.iter().enumerate() {
        source.push_str(&format!(
            "class C{i}:\n    def __init__(self, text: str) -> None:\n        self.best: float = {call}\n\n\n"
        ));
    }
    source.push_str("LOW = float(\"-inf\")\nMASK = int(\"ff\", 16)\nBAD = float(\"x\")\n");
    // Past an `i64` the type is not known, which the report says (review
    // of PR #172); the call still does not fail.
    source.push_str("LAST = int(\"9223372036854775807\")\nPAST = int(\"9223372036854775808\")\n");
    source.push_str("LEAST = int(\"-9223372036854775808\")\nLESS = int(-3e20)\n");
    let program = program_of(&[("main.py", &source)]);
    for (i, (call, raises)) in calls.iter().enumerate() {
        let made = class(&program, "main.py", &format!("C{i}"));
        let constructor = made.constructor.as_ref().unwrap();
        assert_eq!(constructor.throws, *raises, "{call}");
    }
    for (name, ty) in [
        ("LOW", Type::Float),
        ("MASK", Type::Int),
        ("BAD", Type::Unknown),
        ("LAST", Type::Int),
        ("PAST", Type::Unknown),
        ("LEAST", Type::Int),
        ("LESS", Type::Unknown),
    ] {
        match program.item("main.py", name) {
            Some(Item::Const(c)) => assert_eq!(c.ty, ty, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

const CALLBACK_USES: &str = r#"from __future__ import annotations
from dataclasses import dataclass
from functools import reduce
from typing import Callable, Optional

Fn = Callable[[int], int]
table: dict[str, Callable[[int], int]] = {}
items: list[Callable[[int], int]] = []


def kept1(f: Callable[[int], int]) -> None: items.append(f)
def kept2(f: Callable[[int], int]) -> None: table["x"] = f
def kept3(f: Callable[[int], int]) -> dict[str, Callable[[int], int]]: return {"g": f}
def kept4(f: Callable[[int], int]) -> list[Callable[[int], int]]:
    every = [f]
    return every
def kept5(f: Callable[[int], int]) -> Callable[[int], int]:
    g = f
    return g
def kept6(f: Callable[[int], int]) -> Callable[[int], int]: return lambda n: f(n)
def kept7(f: Callable[[int], int]) -> Callable[[int], int]:
    def inner(n: int) -> int:
        return f(n) + 1
    return inner
def kept8(f: Callable[[int], int]) -> None: kept1(f)
def kept9(f: Optional[Callable[[int], int]] = None) -> Callable[[int], int]: return f or (lambda n: n)
def kept10(f: Callable[[int], int]) -> None: every(f)
def kept11(f: Callable[[int], int]) -> None: use_alias(f)
def kept12(f: Callable[[int], int]) -> None:
    run = lambda n: f(n)
    items.append(run)
def kept13(f: Callable[[int], int], on: bool) -> None:
    g = None
    if on:
        g = f
    if g:
        items.append(g)
def kept14(f: Callable[[int], int]) -> bool: return f in items
def kept15(f: Callable[[int], int]) -> None: kept1(f=f)
def kept16(f: Callable[[int], int]) -> Job: return Job(f)


def called1(f: Callable[[int], int]) -> int: return f(1)
def called2(f: Callable[[int], int] | None = None) -> int: return f(1) if f else 0
def called3(f: Callable[[int], int] | None) -> int:
    if f is None:
        return 0
    return f(1)
def called4(f: Callable[[int], int]) -> list[int]: return list(map(f, [1, 2]))
def called5(f: Callable[[int], int]) -> list[int]: return [f(n) + 1 for n in [1, 2]]
def called6(f: Callable[[int], int]) -> int: return called1(f)
def called7(f: Callable[[int], int]) -> int:
    twice = lambda n: f(f(n))
    return twice(2)
def called8(f: Callable[[int], int]) -> int:
    def walk(n: int) -> int:
        return n if n > 3 else walk(f(n))
    return walk(0)
def called9(f: Callable[[int], int]) -> int:
    g = f
    return g(2)
def called10(key: Callable[[int], int]) -> list[int]: return sorted([3, 1], key=key)
def called11(key: Callable[[int], int]) -> int: return max([3, 1], key=key)
def called12(key: Callable[[int], int]) -> list[int]:
    xs = [3, 1]
    xs.sort(key=key)
    return xs
def called13(f: Callable[[int, int], int]) -> int: return reduce(f, [1, 2, 3])
def called14(f: Callable[[int], int]) -> int: return called1(lambda n: f(n))
def called15(f: Callable[[int], int], n: int) -> int: return 0 if n == 0 else called15(f, n - 1)
def called16(f: Callable[[int], int]) -> int: return called1(f=f)


def every(*fs: Callable[[int], int]) -> None: items.extend(fs)
def use_alias(f: Fn) -> int: return f(1)


@dataclass
class Job:
    work: Callable[[int], int]


class Late:
    def __init__(self, work: Callable[[int], int]) -> None:
        self.work = work
"#;

/// A function parameter is `kept` when the function may be there after the
/// call: in a container, a field (a dataclass's too), a result, another
/// function that is, a library call that is not known to be done with it,
/// or a parameter that is kept or shares its value (`Rc`). One that is only
/// called, asked for or given to a parameter that only calls it is not
/// (issue #158).
#[test]
fn function_parameters_that_outlive_the_call_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), CALLBACK_USES).unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let mut seen = 0;
    for item in &program.modules[0].items {
        let Item::Function(f) = item else { continue };
        let kept = f.name.starts_with("kept");
        if kept || f.name.starts_with("called") {
            assert_eq!(f.params[0].kept, kept, "{}", f.name);
            seen += 1;
        }
    }
    assert_eq!(seen, 32);
    for name in ["Job", "Late"] {
        let Some(Item::Class(class)) = program.item("main.py", name) else {
            panic!("no {name}")
        };
        let constructor = class.constructor.as_ref().unwrap();
        assert!(constructor.params[0].kept, "{name}");
    }
}

/// What the functions of a type do, a call through the type does: they
/// change their arguments and raise. A table of functions gets its type
/// from their hints, also of functions of another module; one of functions
/// of different types, or without hints, stays unknown (issue #158).
#[test]
fn a_function_type_does_what_its_functions_do() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from dataclasses import dataclass
from typing import Callable
from words import clear


@dataclass
class Row:
    n: int


def up(row: Row, by: int) -> None:
    row.n += by


def stop(row: Row, by: int) -> None:
    if by > 9:
        raise ValueError("stop")


def loose(row, by):
    return None


TABLE = {"up": up, "stop": stop}
FAR = [clear]
MIXED = {"up": up, "clear": clear}
LOOSE = {"loose": loose}


def change(row: Row, f: Callable[[Row], None]) -> None: f(row)
def each(rows: list[Row], visit: Callable[[Row, int], int]) -> None:
    for i, r in enumerate(rows):
        visit(r, i)
def look(row: Row, f: Callable[[Row, str], int]) -> int: return f(row, "a")
def risky(run: Callable[[], str]) -> str: return run()
def safe(run: Callable[[], bool]) -> bool: return run()
def caught(run: Callable[[], str]) -> str:
    try:
        return run()
    except ValueError:
        return ""
def play(row: Row, name: str) -> None: TABLE[name](row, 1)
def bump(r: Row) -> None: r.n += 1
def fail() -> str: raise ValueError("no")
def fine() -> bool:
    try:
        raise ValueError("no")
    except ValueError:
        return True


def main() -> None:
    row = Row(1)
    change(row, bump)
    each([row], lambda r, i: r.n)
    look(row, lambda r, s: r.n)
    risky(fail)
    safe(fine)
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("words.py"),
        "def clear(items: list[str]) -> int:\n    items.clear()\n    return 0\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let of_type = |ty: &Type| match ty {
        Type::Function { params, throws, .. } => {
            Some((params.first().is_some_and(|p| p.mutated), *throws))
        }
        _ => None,
    };
    // (function, whether it changes its first parameter, whether it raises,
    // the same of the type of its function parameter).
    for (name, mutated, throws, expected) in [
        ("change", true, false, Some((true, false))),
        ("each", false, false, Some((false, false))),
        ("look", false, false, Some((false, false))),
        ("risky", false, true, Some((false, true))),
        ("safe", false, false, Some((false, false))),
        ("caught", false, false, Some((false, true))),
        ("play", true, true, None),
    ] {
        let f = function(&program, "main.py", name);
        assert_eq!((f.params[0].mutated, f.throws), (mutated, throws), "{name}");
        let found = f.params.iter().find_map(|p| of_type(&p.ty));
        assert_eq!(found, expected, "{name}");
    }
    let held = |name: &str| match program.item("main.py", name) {
        Some(Item::Const(c)) => match &c.ty {
            Type::Map { value, .. } => value.as_ref().clone(),
            Type::Array { element } => element.as_ref().clone(),
            other => panic!("{name}: {other:?}"),
        },
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(of_type(&held("TABLE")), Some((true, true)));
    assert_eq!(of_type(&held("FAR")), Some((true, false)));
    assert_eq!(held("MIXED"), Type::Unknown);
    assert_eq!(held("LOOSE"), Type::Unknown);
}

const KEPT_OVER_CHANGES: &str = r#"from __future__ import annotations
from dataclasses import dataclass, field
from typing import Callable


@dataclass
class Store:
    items: list[str] = field(default_factory=list)


@dataclass
class Config:
    verbose: bool = False


Command = Callable[[], str]


def changed(store: Store) -> dict[str, Command]:
    def add() -> str:  # refused
        store.items.append("x")
        return "ok"
    return {"add": add, "list": lambda: ",".join(store.items)}  # refused


def through(store: Store) -> Command:
    items = store.items
    def push() -> str:  # refused
        items.append("x")
        return ""
    return push


def bound(store: Store) -> Callable[[str], None]: return store.items.append  # refused
def lister(store: Store) -> Command: return lambda: ",".join(store.items)
def twice(store: Store) -> Command: return lister(store)
def logger(config: Config) -> Callable[[str], str]: return lambda s: s if config.verbose else ""
def prefixed(prefix: str, n: int) -> Command: return lambda: prefix + str(n)
def fill(store: Store) -> None: store.items.append("f")
def local(store: Store) -> None:
    def add(s: str) -> None:
        store.items.append(s)
    add("z")


class App:
    def __init__(self) -> None:
        self.store = Store()
        self.name = "app"
        self.commands: dict[str, Command] = {"add": self.add, "name": lambda: self.name}  # refused
        self.commands["again"] = lambda: self.add()  # refused

    def add(self) -> str:
        self.store.items.append("a")
        return ""

    def list(self) -> Command:
        return lister(self.store)  # refused


class Greeter:
    def __init__(self, prefix: str) -> None:
        self.prefix = prefix

    def maker(self) -> Callable[[str], str]:
        return lambda s: self.greet(s)

    def taken(self) -> Callable[[str], str]:
        return self.greet

    def greet(self, s: str) -> str:
        return self.prefix + s


class Holder:
    def __init__(self, store: Store) -> None:
        self.run = lister(store)

    def go(self) -> str:
        return self.run()


def after() -> str:
    store = Store()
    show = twice(store=store)  # refused
    store.items.append("a")
    return show()


def given() -> str:
    store = Store()
    h = Holder(store)  # refused
    fill(store)
    return h.go()


def looped() -> str:
    out = ""
    store = Store()
    for x in ["a", "b"]:
        store.items.append(x)
        out += lister(store)()  # refused
    return out


def typed(make: Callable[[Store], Command]) -> str:
    store = Store()
    show = make(store)  # refused
    fill(store)
    return show()


def before() -> str:
    store = Store()
    fill(store)
    return lister(store)()


def made() -> str:
    config = Config()
    config.verbose = True
    return logger(config)("x")


def fresh() -> str:
    out = ""
    for x in ["a", "b"]:
        store = Store()
        store.items.append(x)
        out += lister(store)()
    return out


shared = Store()


def main() -> None:
    show = lister(shared)  # refused
    fill(shared)
    local(shared)
    app = App()
    print(changed(Store())["add"](), through(Store())(), bound(Store())("w"), prefixed("a", 1)(), app.list()())
    print(app.commands["name"](), Greeter("a").maker()("b"), Greeter("a").taken()("c"))
    print(after(), given(), looped(), typed(lister), before(), made(), fresh(), show())


if __name__ == "__main__":
    main()
"#;

/// A kept function holds a copy of the parameters and the object it uses, a
/// method taken off its object (`self.add`) holds that object. Where those
/// change (in the function that makes it, in the class, or after the call
/// that gives them), the copy would not show it, so each is marked as
/// outside v1; where they do not, nothing is (issue #158).
/// The lines of `source` with a stored callback outside the v1 range, and
/// those it marks with `# refused`.
fn refused_lines(source: &str) -> (Vec<usize>, Vec<usize>) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), source).unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let found = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(CALLBACK_OUTSIDE_V1))
        .map(|u| u.line as usize)
        .collect();
    let expected = (1..)
        .zip(source.lines())
        .filter(|(_, line)| line.contains("# refused"))
        .map(|(n, _)| n)
        .collect();
    (found, expected)
}

#[test]
fn kept_functions_over_what_changes_are_refused() {
    let (found, expected) = refused_lines(KEPT_OVER_CHANGES);
    assert_eq!(expected.len(), 12);
    assert_eq!(found, expected);
}

/// Functions seen to stay by other ways than a field or the result alone,
/// and changes further down or in a function written further up.
const SEEN_TO_STAY: &str = r#"from __future__ import annotations
from functools import partial
from typing import Callable

Command = Callable[[], str]
shown: list[Command] = []


class Store:
    def __init__(self) -> None:
        self.items: list[str] = []
        self.name = "s"


def keep(store: Store) -> None:
    shown.append(lambda: ",".join(store.items))


class Shell:
    def __init__(self, store: Store) -> None:
        self.n = 0
        self.title = ["t"]
        self.title.append("u")
        self.runs: dict[str, list[Command]] = {}
        self.count: Callable[[int], None] = partial(self.add, 1)  # refused

    def add(self, by: int, more: int = 0) -> None:
        self.n += by + more

    def all(self) -> dict[str, Command]:
        return {"n": lambda: str(self.n)}  # refused

    def table(self) -> list[Command]:
        table = []
        table.append(lambda: str(self.n))  # refused
        return table

    def each(self, names: list[str]) -> list[Command]:
        return [lambda: str(self.n) for _ in names]  # refused

    def late(self, name: str) -> None:
        every = self.runs.setdefault(name, [])
        every.append(lambda: str(self.n))  # refused

    def own(self) -> None:
        shown.append(lambda: "".join(self.title))


def before(store: Store) -> Command:
    store.items.append("x")
    return lambda: ",".join(store.items)


def after(store: Store) -> Command:
    show = lambda: ",".join(store.items)  # refused
    store.items.append("x")
    return show


def renamed(store: Store, other: Store) -> None:
    store.name = other.name
    keep(store)  # refused
    store.items.append("y")


def earlier() -> None:
    store = Store()

    def fill() -> None:
        store.items.append("z")

    keep(store)  # refused
    fill()


def main() -> None:
    shell = Shell(Store())
    shell.count(2)
    shell.late("a")
    shell.own()
    table, rows, each = shell.all(), shell.table(), shell.each(["a"])
    shell.count(1)
    print(table["n"](), rows[0](), each[0](), shell.runs["a"][0]())
    print(before(Store())(), after(Store())())
    renamed(Store(), Store())
    earlier()
    print(";".join(f() for f in shown))


if __name__ == "__main__":
    main()
"#;

#[test]
fn functions_seen_to_stay_are_refused_where_what_they_use_changes_later() {
    let (found, expected) = refused_lines(SEEN_TO_STAY);
    assert_eq!(expected.len(), 8);
    assert_eq!(found, expected);
}

/// More ways to stay: `+=`, `yield`, `super().__init__`, a function in a function,
/// and functions over an object the program can reach by another name. No
/// matter who made the object, a function that changes its copy stops.
const MORE_WAYS_TO_STAY: &str = r#"from __future__ import annotations
from collections import deque
from functools import partial
from typing import Callable, Iterator, Optional, Protocol

Handler = Callable[[int], object]


class Store:
    def __init__(self) -> None:
        self.items: list[int] = []
        self.size = 0

    def add(self, n: int) -> None:
        self.items.append(n)
        self.size += 1


class Bus(Protocol):
    def on(self, handler: Handler) -> None: ...


class Base:
    def __init__(self, handler: Handler) -> None:
        self.handler = handler


class Hub(Base):
    def __init__(self) -> None:
        self.n = 0
        self.own: list[Handler] = []
        super().__init__(lambda n: self.add(n))  # refused

    def add(self, n: int) -> None:
        self.n += n

    def on(self, handler: Handler) -> None:
        self.own.append(handler)

    def plus(self) -> None:
        self.own += [lambda n: self.add(n)]  # refused

    def longer(self) -> None:
        self.own = self.own + [lambda n: self.add(n)]  # refused

    def queue(self) -> None:
        self.queued = deque([lambda n: self.add(n)])  # refused

    def each(self) -> Iterator[Handler]:
        yield lambda n: self.add(n)  # refused

    def pairs(self) -> Iterator[tuple[str, Handler]]:
        yield ("a", lambda n: self.add(n))  # refused

    def start(self, bus: Bus) -> None:
        bus.on(lambda n: self.add(n))  # refused

    def inner(self) -> None:
        def make() -> Handler:
            return lambda n: self.add(n)  # refused

        self.own.append(make())

    def inner_once(self) -> None:
        def make() -> Handler:
            return lambda n: self.add(n)

        make()(1)

    def again(self) -> None:
        Base.__init__(self, lambda n: self.add(n))  # refused


def show(store: Store) -> str:
    return f"{len(store.items)} items"


def put(store: Store, n: int) -> None:
    store.add(n)


shows: list[Callable[[], object]] = []
shared = Store()


class App:
    def __init__(self, store: Store) -> None:
        self.store = store
        shows.append(lambda: store.add(1))  # refused


def options(**given: Store) -> None:
    shows.append(lambda: given["store"].add(1))  # refused


def partly(store: Store) -> None:
    shows.append(partial(put, store, 1))  # refused


def rebound(store: Optional[Store] = None) -> None:
    if store is None:
        store = shared
    shows.append(lambda: store.add(1))  # refused


def held(store: Store) -> None:
    shows.append(partial(show, store))


def held_by_default(store: Store) -> None:
    shows.append(lambda s=store: show(s))


def held_by_its_name(store: Store) -> None:
    shows.append(lambda store=store: show(store))


def held_part(store: Store) -> None:
    shows.append(lambda size=store.size: size)
    shows.append(partial(str, store.size))


hub = Hub()
hub.plus()
hub.longer()
hub.queue()
hub.start(hub)
hub.inner()
hub.inner_once()
hub.again()
for handler in [*hub.own, *hub.queued, hub.handler, *hub.each(), *(f for _, f in hub.pairs())]:
    handler(1)
app = App(Store())
options(store=shared)
partly(shared)
rebound()
first = Store()
second = Store()
third = Store()
fourth = Store()
held(first)  # refused
held_by_default(second)  # refused
held_by_its_name(third)  # refused
held_part(fourth)
for store in [first, second, third, fourth]:
    store.add(2)
first.add(3)
second.add(3)
third.add(3)
fourth.add(3)
print(hub.n, [f() for f in shows], shared.items, app.store.items)
"#;

#[test]
fn a_kept_function_that_changes_its_copy_is_refused_whoever_made_the_object() {
    let (found, expected) = refused_lines(MORE_WAYS_TO_STAY);
    assert_eq!(expected.len(), 16);
    assert_eq!(found, expected);
}

/// Functions a method gives back: they stay, whatever the callers do with
/// them, where what they use changes.
const GIVEN_BACK: &str = r#"from __future__ import annotations
from typing import Callable, Iterator


class Shop:
    def __init__(self) -> None:
        self.prices: dict[str, int] = {}
        self.seen = 0
        self.title = "shop"

    def add(self, name: str, price: int) -> None:
        self.prices[name] = price

    def by_price(self) -> Callable[[str], int]:
        return lambda name: self.prices[name]  # refused

    def cheapest(self) -> list[str]:
        return sorted(self.prices, key=self.by_price())

    def columns(self) -> dict[str, Callable[[str], str]]:
        return {"name": lambda n: n.upper(), "price": lambda n: str(self.prices[n])}  # refused

    def lines(self) -> list[str]:
        columns = self.columns()
        return [" ".join(show(name) for show in columns.values()) for name in self.prices]

    def heading(self) -> Callable[[], str]:
        return lambda: self.title

    def size(self) -> Callable[[], int]:
        def count() -> int:  # refused
            return len(self.prices)

        return count

    def counting(self) -> Callable[[str], int]:
        def count(name: str) -> int:  # refused
            self.seen += 1
            return self.seen

        return count

    def count(self) -> list[int]:
        return list(map(self.counting(), self.prices))

    def eager(self) -> Callable[[str], int]:
        return lambda name: self.prices[name]  # refused

    def total(self) -> int:
        price = self.eager()
        return sum(price(name) for name in self.prices)

    def lazy(self) -> Callable[[str], int]:
        return lambda name: self.prices[name]  # refused

    def lazily(self, names: list[str]) -> Iterator[int]:
        return map(self.lazy(), names)

    def late(self) -> Callable[[str], int]:
        return lambda name: self.prices[name]  # refused

    def use(self) -> int:
        late = self.late()
        self.add("late", 9)
        return late("late")

    def held(self) -> Callable[[], int]:
        return lambda: len(self.prices)  # refused

    def twice(self) -> Callable[[], int]:
        return lambda: len(self.prices)  # refused

    def passed(self) -> Callable[[], int]:
        return self.twice()


def adder(shop: Shop) -> Callable[[str], None]:
    return lambda name: shop.add(name, 1)  # refused


shop = Shop()
held = shop.held()
passed = shop.passed()
adder(shop)("milk")
lazily = shop.lazily(["milk"])
shop.add("milk", 2)
shop.add("mint", 0)
print(list(lazily), shop.total(), shop.cheapest(), shop.lines(), shop.size()(), shop.heading()(), shop.count(), shop.use(), held(), passed())
"#;

#[test]
fn a_function_given_back_is_kept_whatever_its_caller_does() {
    let (found, expected) = refused_lines(GIVEN_BACK);
    assert_eq!(expected.len(), 10);
    assert_eq!(found, expected);
}

/// `other.text = ".."` on an object of unknown type is no proof that a class
/// with a `text` changes: the place is noted. What a function in a function
/// gives back stays where the call's result does.
const THROUGH_UNKNOWN: &str = r#"from __future__ import annotations
from typing import Callable, Optional

shown: list[Callable[[], object]] = []


class Text:
    def __init__(self, text: str) -> None:
        self.text = text
        self.note = ""

    def format(self) -> None:
        shown.append(lambda: self.text)

    def noted(self) -> None:
        shown.append(lambda: self.note)  # refused


def edit(other) -> None:
    other.text = "x"


def note(other: Text) -> None:
    other.note = "n"


class Mock:
    def __init__(self, rebuild: Callable[[], object]) -> None:
        self.rebuild = rebuild


class Model:
    def __init__(self) -> None:
        self.mock: Optional[Mock] = None
        self.name = ""


def mocks(model: Model) -> None:
    def attempt(read: Callable[[Model], object]) -> Callable[[], object]:
        def handler() -> object:  # refused
            return read(model)

        return handler

    model.mock = Mock(rebuild=attempt(lambda m: m.name))
    model.name = "late"


text = Text("t")
text.format()
text.noted()
edit(Text("a"))
note(text)
model = Model()
mocks(model)
print([f() for f in shown], model.mock.rebuild())
"#;

#[test]
fn an_assignment_through_an_unknown_type_is_noted_and_not_refused() {
    let (found, expected) = refused_lines(THROUGH_UNKNOWN);
    assert_eq!(expected.len(), 2);
    assert_eq!(found, expected);
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), THROUGH_UNKNOWN).unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let notes: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.starts_with("담아 두는 콜백은"))
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].ends_with(": main.py:13 self"), "{notes:?}");
}

/// Local variables with what a method or a function took out of an object
/// that changes. A text, a list of its own and a value no one changes any
/// more are not the object; `rows = self.rows` is the same list, and a copied
/// list still has the same objects in it.
const TAKEN_OUT: &str = r#"from __future__ import annotations
from enum import Enum
from pathlib import Path
from typing import Any, Callable, Protocol


class Color(Enum):
    RED = "red"
    BLUE = "blue"


class User:
    def __init__(self, name: str) -> None:
        self.name = name


class Tag:
    def __init__(self, text: str) -> None:
        self.text = text


class Named(Protocol):
    def label(self) -> str: ...


class Counter:
    def __init__(self) -> None:
        self.n = 0

    def label(self) -> str:
        self.n += 1
        return str(self.n)


class Shop:
    def __init__(self) -> None:
        self.name = "a"
        self.count = 0
        self.color = Color.RED
        self.home = Path("a")
        self.rows: list[str] = ["r"]
        self.grid: list[list[str]] = [["r"]]
        self.fixed: list[str] = ["f"]
        self.more: list[str] = ["m"]
        self.last: list[str] = ["l"]
        self.table: dict[str, int] = {"k": 1}
        self.loose: dict[str, Any] = {"k": [1]}
        self.users: dict[str, User] = {"u": User("u")}
        self.tags: list[Tag] = [Tag("t")]
        self.named: Named = Counter()
        self.kept: list[Callable[[], object]] = []

    def bump(self) -> None:
        self.name += "b"
        self.count += 1
        self.color = Color.BLUE
        self.home = Path("b")
        self.rows.append("s")
        self.more += ["n"]
        self.last = []
        self.grid[0].append("s")
        self.table["k"] = 9
        self.loose["k"].append(2)
        self.users["u"].name = "v"
        self.tags.append(Tag("s"))
        self.named.label()

    def own_values(self) -> None:
        name, count = self.name, self.count
        color = self.color
        home = self.home
        first = self.rows[0]
        k = self.table.get("k", 0)
        tag = self.tags[0]
        fixed = self.fixed
        last = self.last
        self.kept.append(lambda: (name, count, color.value, str(home), first, k, tag.text, len(fixed), len(last)))

    def own_lists(self) -> None:
        rows = list(self.rows)
        part = self.rows[1:]
        table = dict(self.table)
        both = self.rows.copy() or []
        last = self.grid.pop()
        tags = sorted(self.tags, key=lambda t: t.text)
        self.kept.append(lambda: (len(rows), len(part), table["k"], len(both), len(last), len(tags)))
        self.grid.append(["r"])

    def of_no_known_type(self) -> None:
        loose = self.loose.get("k")
        self.kept.append(lambda: str(loose))  # noted

    def same_list(self) -> None:
        rows = self.rows
        self.kept.append(lambda: len(rows))  # refused

    def added_to(self) -> None:
        more = self.more
        self.kept.append(lambda: len(more))  # refused

    def maybe_same_list(self) -> None:
        rows = self.rows if self.count else []
        self.kept.append(lambda: len(rows))  # refused

    def view(self) -> None:
        values = self.table.values()
        self.kept.append(lambda: sum(values))  # refused

    def inner_list(self) -> None:
        grid = list(self.grid)
        self.kept.append(lambda: len(grid[0]))  # refused

    def object_of_a_table(self) -> None:
        user = self.users["u"]
        self.kept.append(lambda: user.name)  # refused

    def object_by_get(self) -> None:
        user = self.users.get("u")
        self.kept.append(lambda: user.name if user else "")  # refused

    def objects_of_a_copy(self) -> None:
        users = list(self.users.values())
        self.kept.append(lambda: users[0].name)  # refused

    def behind_a_protocol(self) -> None:
        named = self.named
        self.kept.append(lambda: named.label())  # refused

    def itself(self) -> None:
        me = self
        self.kept.append(lambda: me.count)  # refused


kept: list[Callable[[str], str]] = []


def command(name: str, **options: Any) -> Callable[[str], str]:
    loud = options.pop("loud", False)
    return lambda x: f"{name} {x} {loud} {len(options)}"


def first_word(words: list[str]) -> Callable[[str], str]:
    first = words.pop(0)
    mine = list(words)
    return lambda x: x + first + str(len(mine))


def before(options: dict[str, str]) -> Callable[[str], str]:
    options["k"] = "v"
    shared = options
    return lambda x: x + shared["k"]


def after(options: dict[str, list[str]]) -> None:
    row = options["k"]
    kept.append(lambda x: x + str(len(row)))  # refused
    options["k"].append("late")


def after_get(options: dict[str, list[str]]) -> None:
    row = options.get("k") or []
    kept.append(lambda x: x + str(len(row)))  # refused
    options["k"].append("late")


def named_self(self: dict[str, list[str]]) -> None:
    row = self["k"]
    kept.append(lambda x: x + str(len(row)))  # refused
    self["k"].append("late")


def named_self_before(self: dict[str, list[str]]) -> None:
    self["k"].append("early")
    row = self["k"]
    kept.append(lambda x: x + str(len(row)))


shop = Shop()
for add in (shop.own_values, shop.own_lists, shop.of_no_known_type, shop.same_list, shop.added_to, shop.maybe_same_list, shop.view, shop.inner_list,
            shop.object_of_a_table, shop.object_by_get, shop.objects_of_a_copy, shop.behind_a_protocol, shop.itself):
    add()
kept.append(command("a", loud=True, size=1))
kept.append(first_word(["b", "c"]))
kept.append(before({}))
after({"k": ["a"]})
after_get({"k": ["a"]})
named_self({"k": ["a"]})
named_self_before({"k": ["a"]})
old = [f() for f in shop.kept]
shop.bump()
new = [f() for f in shop.kept]
print(new)
print([a == b for a, b in zip(old, new)])
print([f("x") for f in kept])
"#;

#[test]
fn a_kept_function_over_a_value_taken_out_of_an_object_is_refused_where_that_changes() {
    let (found, expected) = refused_lines(TAKEN_OUT);
    assert_eq!(expected.len(), 13);
    assert_eq!(found, expected);
    // What `get` gives has no type here, so it is only said.
    let line = 1 + TAKEN_OUT
        .lines()
        .position(|l| l.contains("# noted"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), TAKEN_OUT).unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let noted = format!(": main.py:{line} loose, ");
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.starts_with("담아 두는 콜백은") && n.contains(&noted)),
        "{:?}",
        program.notes
    );
}

/// Functions given back that change an item of their parameter, or give
/// back one more function: used at once by their caller, and still refused.
const CHANGES_AN_ITEM: &str = r#"from __future__ import annotations
from typing import Callable, Iterator


class Item:
    def __init__(self, id: int) -> None:
        self.id = id
        self.done = False


class Store:
    def __init__(self) -> None:
        self.items: list[Item] = []
        self.by: dict[str, list[int]] = {}


def mark_all(store: Store) -> Callable[[int], None]:
    def run(id: int) -> None:  # refused
        for t in store.items:
            t.done = True

    return run


def mark_next(store: Store) -> Callable[[int], None]:
    def run(id: int) -> None:  # refused
        t = next(t for t in store.items if t.id == id)
        t.done = True

    return run


def add(store: Store) -> Callable[[int], None]:
    def run(id: int) -> None:  # refused
        store.by.get("a", []).append(id)

    return run


def finish(item: Item) -> None:
    item.done = True


def give(store: Store) -> Callable[[int], None]:
    def run(id: int) -> None:  # refused
        finish(store.items[0])

    return run


def read(store: Store) -> Callable[[int], bool]:
    return lambda id: any(t.id == id for t in store.items)


class App:
    def __init__(self) -> None:
        self.n = 0

    def up(self) -> None:
        self.n += 1

    def mk(self) -> Callable[[str], Callable[[], str]]:
        return lambda s: lambda: f"{s}{self.n}"  # refused

    def mks(self) -> list[Callable[[], str]]:
        return [lambda: str(self.n)]  # refused

    def fmt(self) -> Callable[[str], str]:
        return lambda r: f"{self.n}:{r}"  # refused

    def lines(self, rows: list[str]) -> Iterator[str]:
        yield from map(self.fmt(), rows)


store = Store()
store.items.append(Item(1))
mark_all(store)(1)
mark_next(store)(1)
add(store)(1)
give(store)(1)
print(read(store)(1))
app = App()
f = app.mk()("n=")
app.up()
print(f(), max(app.mks(), key=lambda g: g())(), list(app.lines(["a"])))
setattr(name=lambda: 1) if app.n > 9 else None
"#;

#[test]
fn a_function_that_changes_an_item_of_its_parameter_is_refused() {
    let (found, expected) = refused_lines(CHANGES_AN_ITEM);
    assert_eq!(expected.len(), 7);
    assert_eq!(found, expected);
}

/// What a kept function uses against what changes, part by part: another
/// member of the same object may change, the one it uses may not, by
/// whatever name.
const OTHER_PARTS: &str = r#"from __future__ import annotations
from dataclasses import dataclass, field
from functools import partial
from typing import Any, Callable, Optional

kept: list[Callable[[], object]] = []


@dataclass
class Row:
    n: int = 0


@dataclass
class Tool:
    show: Callable[[], str]
    n: int = 0


@dataclass
class Config:
    rows: list[str] = field(default_factory=list)
    items: list[Row] = field(default_factory=list)
    name: str = ""
    n: int = 0

    @property
    def total(self) -> int:
        return self.n

    def show(self) -> str:
        return self.name


class Hashes:
    def __init__(self) -> None:
        self.known: dict[str, tuple[None, None] | tuple[int, bytes]] = {}

    def add(self, name: str, digest: bytes) -> None:
        self.known[name] = (len(digest), digest)

    def check(self, name: str) -> None:
        size, digest = self.known[name]
        kept.append(lambda: (size, digest))


class Door:
    def __init__(self) -> None:
        self.open = False
        self.label = "front"

    def toggle(self) -> None:
        self.open = not self.open

    def give_label(self) -> None:
        keep_label(self)

    def give_open(self) -> None:
        keep_open(self)  # refused


def show(*names: object, **options: object) -> object:
    return names, options


def keep(rows: list[str]) -> None:
    kept.append(lambda: len(rows))


def keep_name(cfg: Config) -> None:
    kept.append(lambda: cfg.name)


def keep_deep(cfg: Config) -> None:
    keep_name(cfg)


def keep_label(door: Door) -> None:
    kept.append(lambda: door.label)


def keep_open(door: Door) -> None:
    kept.append(lambda: door.open)


def options_given(show_all: bool, **options: object) -> None:
    kept.append(partial(show, **options))
    options["late"] = show_all


def names_given(names: list[str]) -> None:
    kept.append(partial(show, *names))
    names.append("late")


def rows_given(rows: list[Row]) -> None:
    kept.append(partial(show, *rows))  # refused
    rows[0].n = 5


def popped(**options: Any) -> None:
    tags = options.pop("tags", [])
    loop = options.pop("loop", None)
    last = loop
    kept.append(lambda: (tags, last))
    options.pop("unix", None)


def other_field(cfg: Config) -> None:
    kept.append(lambda: cfg.name)
    cfg.n += 1


def same_field(cfg: Config) -> None:
    kept.append(lambda: cfg.name)  # refused
    cfg.name = "late"


def by_property(cfg: Config) -> None:
    kept.append(lambda: cfg.total)  # refused
    cfg.n += 1


def by_method(cfg: Config) -> None:
    kept.append(lambda: cfg.show())  # refused
    cfg.name = "late"


def by_bound(cfg: Config) -> None:
    kept.append(cfg.show)  # refused
    cfg.name = "late"


def through_loop(cfg: Config) -> None:
    kept.append(lambda: cfg.items[0].n)  # refused
    cfg.n += 1
    for item in cfg.items:
        item.n = 5


def mark(item: Row) -> int:
    item.n = 5
    return item.n


def by_map(cfg: Config) -> None:
    kept.append(lambda: cfg.items[0].n)  # refused
    cfg.n += 1
    print(list(map(mark, cfg.items)))


def runs(show: Callable[[], str]) -> str:
    return show()


def by_function(tool: Tool) -> None:
    kept.append(lambda: runs(tool.show))  # refused
    tool.n += 1


def by_item(cfg: Config) -> None:
    first = cfg.items[0]
    kept.append(lambda: first.n)
    cfg.name = "late"


def by_loop(cfg: Config) -> None:
    for item in cfg.items:
        kept.append(lambda item=item: item.n)
    cfg.name = "late"


def rebound(cfg: Config) -> None:
    rows = cfg.rows
    kept.append(lambda: len(rows))
    cfg.rows = []


def grown(cfg: Config) -> None:
    rows = cfg.rows
    kept.append(lambda: len(rows))  # refused
    cfg.rows += ["late"]


def main() -> None:
    cfg = Config(["a"], [Row()], "n")
    keep(cfg.rows)
    cfg.n = 2
    two = Config(["a"], [Row()], "n")
    keep(two.rows)  # refused
    two.rows.append("late")
    three = Config(["a"], [Row()], "n")
    keep(three.rows)
    three.rows = []
    four = Config(["a"], [Row()], "n")
    keep_deep(four)
    four.n = 3
    five = Config(["a"], [Row()], "n")
    keep_deep(five)  # refused
    five.name = "late"
    hashes = Hashes()
    hashes.add("a", b"1")
    hashes.check("a")
    door = Door()
    door.give_label()
    door.give_open()
    door.toggle()


main()
"#;

#[test]
fn a_kept_function_is_refused_only_where_the_part_it_uses_changes() {
    let (found, expected) = refused_lines(OTHER_PARTS);
    assert_eq!(expected.len(), 12);
    assert_eq!(found, expected);
}

/// A parameter bound to a part of itself is that parameter: what the program
/// changes elsewhere (`make().size = 1`) is not a change of it.
const PART_OF_ITSELF: &str = r#"from __future__ import annotations
from typing import Callable

shown: list[Callable[[], object]] = []


class Box:
    def __init__(self) -> None:
        self.size = 0


def make() -> Box:
    return Box()


def named(path) -> None:
    make().size = 1
    path = path[1:]
    shown.append(lambda: path)
    make().size = 2


def swapped(first: list[str], second: list[str]) -> None:
    first = second
    second = first
    shown.append(lambda: first + second)


def changed(names: list[str]) -> None:
    names = names[1:]
    shown.append(lambda: ",".join(names))  # refused
    names.append("late")


def before(names: list[str]) -> None:
    names = names[1:]
    names.append("early")
    shown.append(lambda: ",".join(names))


named(["a", "b"])
swapped(["a"], ["b"])
changed(["a", "b"])
before(["a", "b"])
print([f() for f in shown])
"#;

#[test]
fn a_parameter_bound_to_a_part_of_itself_changes_where_its_name_says() {
    let (found, expected) = refused_lines(PART_OF_ITSELF);
    assert_eq!(expected.len(), 1);
    assert_eq!(found, expected);
}

/// Functions over what changes that are called and done with, and properties
/// with a setter, which are values.
const ONLY_CALLED: &str = r##"from __future__ import annotations
import heapq
import itertools
import re
import sys
from dataclasses import dataclass, field
from functools import partial
from typing import Callable

WORD = re.compile(r"[a-z]+")
Visitor = Callable[["Tree", int], None]


@dataclass
class Tree:
    value: int
    children: list[Tree] = field(default_factory=list)


class Meter:
    def __init__(self) -> None:
        self._celsius = 0.0
        self.count = 0
        self.items: list[str] = []
        self.weights: dict[str, int] = {"b": 2}

    @property
    def celsius(self) -> float:
        return self._celsius

    @celsius.setter
    def celsius(self, value: float) -> None:
        self._celsius = value

    def report(self) -> str:
        return f"{self.celsius:.1f} C"

    def shown(self) -> list[float]:
        return [self.celsius, self.celsius]

    def collect(self, root: Tree) -> None:
        def visit(node: Tree, depth: int) -> None:
            self.count += node.value
        walk(root, visit)
        walk(root, lambda node, depth: self.items.append(str(depth)))

    def total(self) -> int:
        return self.count

    def size(self) -> int:
        return len(self.items)

    def rank(self, name: str) -> int:
        return self.weights.get(name, 0)

    def masked(self, m: re.Match[str]) -> str:
        self.count += 1
        return "*" * len(m.group(0))

    def run(self, what: str) -> int:
        table = {"total": self.total, "size": self.size}
        return table[what]()

    def menu(self, what: str) -> str:
        table = {"add": lambda: self.items.append(what), "clear": lambda: self.items.clear()}
        action = table.get(what)
        if action is not None:
            action()
        for name, each in table.items():
            if name == what:
                each()
        steps = []
        steps.append(lambda: self.items.append("s"))
        for step in steps:
            step()
        return ",".join(self.items)

    def top(self, names: list[str]) -> list[str]:
        return heapq.nlargest(1, names, key=self.rank) + [k for k, _ in itertools.groupby(names, key=self.rank)][:0]

    def mask(self, text: str) -> str:
        return WORD.sub(self.masked, text) + re.sub("[0-9]", self.masked, text)


def walk(node: Tree, visit: Visitor, depth: int = 0) -> None:
    visit(node, depth)
    for child in node.children:
        walk(child, visit, depth + 1)


def prepared(rows: list[int]) -> Callable[[], int]:
    rows.append(3)
    return lambda: len(rows)


def pick(rows: list[int], what: str) -> int:
    table = {"push": lambda: rows.append(1), "drop": lambda: rows.clear()}
    table[what]()
    return len(rows)


def main() -> None:
    m = Meter()
    m.celsius = 21.5
    m.collect(Tree(1, [Tree(2)]))
    print(m.report(), m.shown(), m.run("total"), m.run("size"), m.menu("add"))
    print(m.top(["a", "b"]), m.mask("ab 12"), pick([1, 2], "push"), prepared([1])())
    print(sorted(["b", "a"], key=partial(str.upper)), file=sys.stdout)


if __name__ == "__main__":
    main()
"##;

#[test]
fn functions_that_are_only_called_stop_nothing() {
    let (found, _) = refused_lines(ONLY_CALLED);
    assert_eq!(found, Vec::<usize>::new());
}

#[test]
fn functions_in_class_bodies_and_default_values_are_of_their_type() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from typing import Callable


def add(a: int, b: int) -> int:
    return a + b


def divide(a: int, b: int) -> int:
    if b == 0:
        raise ValueError("zero")
    return a // b


def fail(why: str) -> None:
    raise ValueError(why)


def quiet(why: int) -> None:
    pass


class Calc:
    OPS: dict[str, Callable[[int, int], int]] = {"+": add, "/": divide}

    def go(self, op: str) -> int:
        return self.OPS[op](1, 0)

    def told(self, told: Callable[[str], None] = fail) -> None:
        told("a")


def run(told: Callable[[str], None] = fail) -> None:
    told("b")


def still(*, told: Callable[[int], None] = quiet) -> None:
    told(1)
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let throws = |ty: &Type| matches!(ty, Type::Function { throws: true, .. });
    let run = function(&program, "main.py", "run");
    assert!(run.throws && throws(&run.params[0].ty));
    let still = function(&program, "main.py", "still");
    assert!(!still.throws && !throws(&still.params[0].ty));
    let Some(Item::Class(calc)) = program.item("main.py", "Calc") else {
        panic!("no Calc")
    };
    for method in &calc.methods {
        assert!(method.function.throws, "{}", method.function.name);
    }
    assert_eq!(calc.methods.len(), 2);
}

#[test]
fn the_reason_of_a_stored_callback_shows_an_argument_in_part() {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        r#"shown = []
every: dict[str, list[int]] = {{}}


def keep(s: list[int]) -> None:
    shown.append(lambda: len(s))


def run() -> None:
    keep(every["{}"])
    every["b"].append(1)
"#,
        "long".repeat(20_000)
    );
    fs::write(dir.path().join("main.py"), source).unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let reasons: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .filter(|c| c.starts_with(CALLBACK_OUTSIDE_V1))
        .collect();
    let shown = format!("every['{}", "long".repeat(30));
    assert_eq!(
        reasons,
        [format!(
            "{CALLBACK_OUTSIDE_V1} (a function that stays uses {}, which changes)",
            &shown[..120]
        )]
    );
}

/// What a call changes of what it is given, or of its object, part by part:
/// what the function it calls changes there, however far down.
const CHANGED_BY_CALLS: &str = r#"from __future__ import annotations
import heapq
from dataclasses import dataclass
from typing import Callable, Optional

runs: list[Callable[[], object]] = []


@dataclass
class Row:
    name: str = ""
    n: int = 0
    after: Optional[Row] = None


class Store:
    def __init__(self, path: str) -> None:
        self.path = path
        self.items: list[str] = []
        self.rows: list[Row] = []
        self.heap: list[int] = []
        self.count = 0

    def add(self, x: str) -> None:
        self.items.append(x)

    def add_twice(self, x: str) -> None:
        self.add(x)
        self.add(x)

    def count_down(self, n: int) -> None:
        if n > 0:
            self.count += 1
            self.count_down(n - 1)

    def mark_rows(self) -> None:
        for row in self.rows:
            row.n = 1

    def reset(self) -> None:
        self.items = []


class Child(Store):
    def add(self, x: str) -> None:
        self.count += 1
        self.items.append(x)


def add(store: Store, x: str) -> None:
    store.items.append(x)


def add_on(store: Store, x: str) -> None:
    add(store, x)


def grow(store: Store) -> None:
    store.count += 1
    rows = store.items
    rows += ["a"]


def mark(row: Row) -> int:
    row.n = 1
    return row.n


def mark_all(store: Store) -> None:
    store.count += 1
    print(list(map(mark, store.rows)))


def push(store: Store) -> None:
    store.count += 1
    heapq.heappush(store.heap, 1)


def walk(row: Row) -> None:
    row.n += 1
    if row.after:
        walk(row.after)


def first(*stores: Store) -> None:
    stores[0].count = 1


ADDERS: dict[str, Callable[[Store, str], None]] = {"add": add, "on": add_on}


# Another part: by a method, a function, one that calls it, one that calls
# itself, and one from a table.
def by_method(store: Store) -> None:
    runs.append(lambda: store.path)
    store.add("milk")


def by_function(store: Store) -> None:
    runs.append(lambda: store.path)
    add(store, "milk")


def by_two(store: Store) -> None:
    runs.append(lambda: store.path)
    add_on(store, "milk")


def by_itself(store: Store) -> None:
    runs.append(lambda: store.path)
    store.count_down(2)


def by_walk(row: Row) -> None:
    runs.append(lambda: row.name)
    walk(row)


def by_table(store: Store) -> None:
    runs.append(lambda: store.path)
    ADDERS["add"](store, "milk")


# The list that was taken out stays what it is.
def by_reset(store: Store) -> None:
    items = store.items
    runs.append(lambda: len(items))
    store.reset()


# The part it uses, by the same ways.
def method_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    store.add("milk")


def function_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    add(store, "milk")


def two_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    add_on(store, "milk")


def twice_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    store.add_twice("milk")


def itself_same(store: Store) -> None:
    runs.append(lambda: store.count)  # refused
    store.count_down(2)


def table_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    ADDERS["add"](store, "milk")


def loop_same(store: Store) -> None:
    runs.append(lambda: store.rows[0].n)  # refused
    store.mark_rows()


def map_same(store: Store) -> None:
    runs.append(lambda: store.rows[0].n)  # refused
    mark_all(store)


def grow_same(store: Store) -> None:
    runs.append(lambda: len(store.items))  # refused
    grow(store)


def heap_same(store: Store) -> None:
    runs.append(lambda: len(store.heap))  # refused
    push(store)


def rest_same(store: Store) -> None:
    runs.append(lambda: store.count)  # refused
    first(store)


# A class below writes the method anew.
def below(store: Store) -> None:
    runs.append(lambda: store.count)  # refused
    store.add("milk")


class App:
    def __init__(self) -> None:
        self.store = Store("a")

    def start(self) -> None:
        runs.append(lambda: self.store.path)
        runs.append(lambda: len(self.store.items))  # refused

    def add(self) -> None:
        self.store.items.append("milk")

    def more(self) -> None:
        self.store.add("milk")


app = App()
app.start()
app.add()
app.more()
for f in (by_method, by_function, by_two, by_itself, by_table, by_reset):
    f(Child("a"))
for f in (method_same, function_same, two_same, twice_same, itself_same, table_same):
    f(Child("a"))
for f in (loop_same, map_same, grow_same, heap_same, rest_same, below):
    f(Child("a"))
by_walk(Row("r"))
print(len(runs))
"#;

#[test]
fn a_call_changes_the_parts_that_the_function_it_calls_changes() {
    let (found, expected) = refused_lines(CHANGED_BY_CALLS);
    assert_eq!(expected.len(), 13);
    assert_eq!(found, expected);
}

/// Every name of a chain added a step to the path of a change, for every
/// change: 600 names took 0.5 GB, 1,000 names 2.1 GB.
#[test]
fn a_chain_of_names_reads_within_256_mib() {
    let names: String = (1..=600)
        .map(|i| format!("a{i} = a{}.next\n", i - 1))
        .collect();
    let source = format!(
        "from __future__ import annotations\nfrom typing import Callable\n\nkept: list[Callable[[], int]] = []\n\n\nclass Link:\n    def __init__(self) -> None:\n        self.v = 0\n        self.w = 0\n        self.next: Link = self\n\n\ndef keep(a: Link) -> None:\n    kept.append(lambda: a.w)\n\n\na0 = Link()\nkeep(a0)\na0.v = 1\n{names}{}print(len(kept))\n",
        "a600.v = 1\n".repeat(600)
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), source).unwrap();
    let program = extract_py_within(dir.path(), 256 << 20);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
}

/// A method called on an element (`self.rows[0].mark()`) is that of the class
/// the hints say, one for each class of a union. Of an object of a class
/// that nothing says (`min(rows, key=..).mark()`) any part may change.
const CHANGED_BY_ELEMENTS: &str = r#"from __future__ import annotations
from typing import Callable, Optional

runs: list[Callable[[], object]] = []


class Base:
    def __init__(self) -> None:
        self.n = 0
        self.done = False

    def mark(self) -> None:
        self.done = True

    def shown(self) -> str:
        return f"{self.n}"


class Row(Base):
    pass


class Bag:
    def __init__(self) -> None:
        self.done = False

    def mark(self) -> None:
        self.done = True


class Store:
    def __init__(self) -> None:
        self.path = "a"
        self.count = 0
        self.rows: list[Row] = [Row()]
        self.table: dict[str, Row] = {"a": Row()}
        self.first = Row()
        self.last: Optional[Row] = None
        self.what: Row | Bag = Row()

    def by_item(self) -> None:
        self.count += 1
        self.rows[0].mark()

    def by_key(self, key: str) -> None:
        self.count += 1
        self.table[key].mark()

    def by_get(self, key: str) -> None:
        self.count += 1
        row = self.table.get(key)
        if row is not None:
            row.mark()

    def by_values(self) -> None:
        self.count += 1
        for row in self.table.values():
            row.mark()

    def by_items(self) -> None:
        self.count += 1
        for _, row in self.table.items():
            row.mark()

    def by_name(self) -> None:
        self.count += 1
        row = self.rows[0]
        row.mark()

    def by_order(self) -> None:
        self.count += 1
        for i, row in enumerate(reversed(sorted(self.rows[0:], key=lambda row: row.n))):
            row.mark()

    def by_either(self) -> None:
        self.count += 1
        (self.last or self.first).mark()

    def by_kind(self) -> None:
        self.count += 1
        self.what.mark()

    # Of a class that nothing says.
    def by_least(self) -> None:
        self.count += 1
        min(self.rows, key=lambda row: row.n).mark()

    def by_pairs(self) -> None:
        self.count += 1
        for row, _ in zip(self.rows, [1]):
            row.mark()

    def by_sum(self) -> None:
        self.count += 1
        for row in self.rows + [self.first]:
            row.mark()

    # Changes the count alone.
    def by_reading(self) -> None:
        self.count += 1
        print(self.rows[0].shown(), min(self.rows, key=lambda row: row.n).shown())


def item(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_item()


def key(store: Store) -> None:
    runs.append(lambda: store.table["a"].done)  # refused
    store.by_key("a")


def get(store: Store) -> None:
    runs.append(lambda: store.table["a"].done)  # refused
    store.by_get("a")


def values(store: Store) -> None:
    runs.append(lambda: store.table["a"].done)  # refused
    store.by_values()


def items(store: Store) -> None:
    runs.append(lambda: store.table["a"].done)  # refused
    store.by_items()


def name(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_name()


def order(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_order()


def either(store: Store) -> None:
    runs.append(lambda: store.first.done)  # refused
    store.by_either()


def kind(store: Store) -> None:
    runs.append(lambda: store.what.done)  # refused
    store.by_kind()


def least(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_least()


def pairs(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_pairs()


def both(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.by_sum()


def itself(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)  # refused
    store.rows[0].mark()


def method(store: Store) -> None:
    runs.append(store.first.mark)  # refused


# Another part.
def other_part(store: Store) -> None:
    runs.append(lambda: store.path)
    store.by_item()
    store.by_key("a")
    store.by_least()


def only_read(store: Store) -> None:
    runs.append(lambda: store.rows[0].done)
    store.by_reading()


class App:
    def __init__(self) -> None:
        self.store = Store()
        self.menu: dict[str, Callable[[], None]] = {}

    def run(self) -> None:
        self.menu["rows"] = lambda: print(self.store.table["a"].done)  # refused
        self.menu["path"] = lambda: print(self.store.path)
        self.store.by_key("a")
        self.menu["rows"]()


for each in (item, key, get, values, items, name, order, either, kind, least, pairs, both, itself, method, other_part, only_read):
    each(Store())
App().run()
print([run() for run in runs])
"#;

#[test]
fn a_method_of_an_element_changes_what_holds_it() {
    let (found, expected) = refused_lines(CHANGED_BY_ELEMENTS);
    assert_eq!(expected.len(), 15);
    assert_eq!(found, expected);
}

/// What a field of `self` holds changes by way of a variable that may hold
/// something else, and by a library function, next to a change that is seen.
const CHANGED_IN_FIELDS: &str = r#"from __future__ import annotations
import heapq
from typing import Callable


class Row:
    def __init__(self) -> None:
        self.n = 0


class Store:
    def __init__(self) -> None:
        self.path = "a"
        self.count = 1
        self.heap: list[int] = [2]
        self.rows: list[Row] = [Row()]


class App0:
    def __init__(self) -> None:
        self.store = Store()
        self.runs: list[Callable[[], object]] = []

    def start(self) -> None:
        self.runs.append(lambda: self.store.rows[0].n)  # refused
        self.runs.append(lambda: self.store.path)

    def change(self) -> None:
        self.store.count += 1
        last = self.store.rows[0] if self.store.count > 0 else Row()
        last.n = 5


class App1:
    def __init__(self) -> None:
        self.store = Store()
        self.runs: list[Callable[[], object]] = []

    def start(self) -> None:
        self.runs.append(lambda: self.store.rows[0].n)  # refused
        self.runs.append(lambda: self.store.path)

    def change(self) -> None:
        self.store.count += 1
        last = Row()
        if self.store.count > 0:
            last = self.store.rows[0]
        last.n = 5


class App2:
    def __init__(self) -> None:
        self.store = Store()
        self.runs: list[Callable[[], object]] = []

    def start(self) -> None:
        self.runs.append(lambda: self.store.rows[0].n)  # refused
        self.runs.append(lambda: self.store.path)

    def change(self) -> None:
        self.store.count += 1
        if last := self.store.rows[0]:
            last.n = 5


class App3:
    def __init__(self) -> None:
        self.store = Store()
        self.runs: list[Callable[[], object]] = []

    def start(self) -> None:
        self.runs.append(lambda: self.store.heap[0])  # refused
        self.runs.append(lambda: self.store.path)

    def change(self) -> None:
        self.store.count += 1
        heapq.heappush(self.store.heap, 1)


app0 = App0()
app0.start()
app0.change()
print([run() for run in app0.runs])
app1 = App1()
app1.start()
app1.change()
print([run() for run in app1.runs])
app2 = App2()
app2.start()
app2.change()
print([run() for run in app2.runs])
app3 = App3()
app3.start()
app3.change()
print([run() for run in app3.runs])
"#;

#[test]
fn a_change_by_way_of_a_variable_is_seen_in_a_field() {
    let (found, expected) = refused_lines(CHANGED_IN_FIELDS);
    assert_eq!(expected.len(), 4);
    assert_eq!(found, expected);
}

/// Variables bound to each other in a loop: what is changed through one is
/// followed to all it may be a part of, and to nothing else (`other`).
const CHANGED_IN_A_RING: &str = r#"from __future__ import annotations
from typing import Callable

runs: list[Callable[[], int]] = []


class Link:
    def __init__(self, n: int) -> None:
        self.n = n
        self.w = 0
        self.next: Link = self


def pair(a: Link, b: Link, other: Link) -> None:
    runs.append(lambda: a.next.n)  # refused
    runs.append(lambda: b.n)  # refused
    runs.append(lambda: other.n)
    a.w = 1
    b.w = 1
    other.w = 1
    x = a
    y = b
    for _ in range(3):
        x = y
        y = a.next if x.n > 0 else x
        y.n += 1


def ring(a: Link, other: Link) -> None:
    runs.append(lambda: a.next.next.n)  # refused
    runs.append(lambda: other.n)
    a.w = 1
    other.w = 1
    x = a
    y = x
    z = y
    for _ in range(3):
        x = z.next
        y = x
        z = y
    z.n = 9


def itself(a: Link, other: Link) -> None:
    runs.append(lambda: a.next.next.n)  # refused
    runs.append(lambda: other.n)
    a.w = 1
    other.w = 1
    x = a
    while x.next is not x:
        x = x.next
    x.n = 9


def made(n: int) -> Link:
    a = Link(n)
    a.next = Link(n + 1)
    a.next.next = Link(n + 2)
    return a


pair(made(1), made(4), made(7))
ring(made(1), made(4))
itself(made(1), made(4))
print([run() for run in runs])
"#;

#[test]
fn a_change_through_names_bound_to_each_other_is_followed() {
    let (found, expected) = refused_lines(CHANGED_IN_A_RING);
    assert_eq!(expected.len(), 4);
    assert_eq!(found, expected);
}

/// A method that changes its object only by a method of an element changes
/// it (issue #347): it had `&self`, which the body cannot be written with.
#[test]
fn a_method_that_changes_an_element_changes_its_object() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from __future__ import annotations


class Item:
    def __init__(self, left: int) -> None:
        self.left = left

    def sell(self, n: int) -> None:
        self.left -= n

    def count(self) -> int:
        return self.left


class Shop:
    def __init__(self) -> None:
        self.items: dict[str, Item] = {"tea": Item(3)}
        self.rows: list[Item] = [Item(1)]

    def sell(self, name: str, n: int) -> None:
        self.items[name].sell(n)

    def sell_all(self) -> None:
        for row in self.rows:
            row.sell(row.count())

    def count(self, name: str) -> int:
        return self.items[name].count()

    def sold_copy(self) -> int:
        item = Item(self.items["tea"].left)
        item.sell(1)
        return item.count()


def sell_first(rows: list[Item]) -> None:
    rows[0].sell(1)


def first(rows: list[Item]) -> int:
    return rows[0].count()


shop = Shop()
shop.sell("tea", 1)
shop.sell_all()
sell_first(shop.rows)
print(shop.count("tea"), shop.sold_copy(), first(shop.rows))
"#,
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let mut methods = Vec::new();
    let mut functions = Vec::new();
    for item in &program.modules[0].items {
        match item {
            Item::Class(c) if c.name == "Shop" => {
                methods.extend(
                    c.methods
                        .iter()
                        .map(|m| (m.function.name.as_str(), m.mutates_this)),
                );
            }
            Item::Function(f) => functions.push((f.name.as_str(), f.params[0].mutated)),
            _ => {}
        }
    }
    assert_eq!(
        methods,
        [
            ("sell", true),
            ("sell_all", true),
            ("count", false),
            ("sold_copy", false)
        ]
    );
    assert_eq!(functions, [("sell_first", true), ("first", false)]);
}

/// A chain of variables is walked once, however many of them are changed:
/// each change was followed from its own variable, in the square of their
/// number (23 seconds for the 2000 of `names`, now one). `again` binds every
/// variable twice, `ring` to two others, and `calls` asks for the class of
/// the object at each of 40 calls.
#[test]
fn chains_of_changed_names_read_in_time() {
    for (shape, n, stops) in [
        ("names", 3000, 0),
        ("again", 3000, 1),
        ("ring", 2000, 1),
        ("calls", 40, 0),
    ] {
        let mut main = String::from(
            "from __future__ import annotations\nfrom typing import Callable\n\nkept: list[Callable[[], int]] = []\n\n\nclass Link:\n    def __init__(self) -> None:\n        self.v = 0\n        self.w = 0\n        self.next: Link = self\n\n    def add(self) -> Link:\n        self.v += 1\n        return self\n\n\ndef keep(a: Link) -> None:\n    kept.append(lambda: a.w)\n\n\ndef main(a0: Link, other: Link) -> None:\n    keep(a0)\n    keep(other)\n    a0.v = 1\n    other.v = 1\n",
        );
        if shape == "ring" {
            main.extend((1..=n).map(|i| format!("    a{i} = a0\n")));
        }
        if shape == "calls" {
            main.push_str(&format!("    a0.next{}\n", ".add()".repeat(n)));
        }
        for i in 1..=n {
            let last = i - 1;
            match shape {
                "names" => main.push_str(&format!("    a{i} = a{last}.next\n    a{i}.v = 1\n")),
                "again" => main.push_str(&format!(
                    "    a{i} = a{last}.next\n    a{i} = a{last}\n    a{i}.next.v = 1\n"
                )),
                "ring" => main.push_str(&format!(
                    "    a{i} = a{}.next\n    a{i} = a{}\n    a{i}.v = 1\n",
                    i % n + 1,
                    i * 7 % n + 1
                )),
                _ => {}
            }
        }
        main.push_str("\n\nmain(Link(), Link())\nprint(len(kept))\n");
        let started = std::time::Instant::now();
        let (found, _) = refused_lines(&main);
        let took = started.elapsed();
        assert!(took.as_secs() < 30, "{shape}: {took:?}");
        assert_eq!(found.len(), stops, "{shape}: {found:?}");
    }
}

/// `rows += [..]` changes the list a kept function holds (issue #292), also
/// where the type of the list is known only from its value, computed at its
/// place among the statements (issue #294); a number is only bound anew.
const GROWN: &str = r#"from __future__ import annotations
from typing import Callable


def counter(rows: list[str]) -> Callable[[], int]:
    return lambda: len(rows)


def above(limit: int) -> Callable[[int], bool]:
    return lambda n: n > limit


def inside(rows: list[str]) -> Callable[[], int]:
    count = lambda: len(rows)  # refused
    rows += ["late"]
    return count


def grow(rows: list[str]) -> None:
    rows += ["late"]


def local() -> None:
    rows = ["a"]
    count = counter(rows)  # refused
    rows += ["late"]
    limit = 3
    over = above(limit)
    limit += 1
    print(count(), over(4), limit)


def given() -> None:
    rows = ["a"]
    count = counter(rows)  # refused
    grow(rows)
    print(count())


words = input().split()
count = counter(words)  # refused
words += ["late"]
limit = int(input())
over = above(limit)
limit += 1
print(count(), over(4), inside(["a"])(), limit)
local()
given()
"#;

#[test]
fn an_operator_that_changes_a_list_in_place_changes_what_a_kept_function_holds() {
    let (found, expected) = refused_lines(GROWN);
    assert_eq!(expected.len(), 4);
    assert_eq!(found, expected);
}

/// The type of a parameter without a hint comes from the run: only then is
/// `rows += more` known to change the list, for the type of a table too.
#[test]
fn a_list_the_run_shows_to_grow_changes_what_a_kept_function_holds() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        r#"from typing import Callable


def grow(rows, more) -> None:
    rows += more


def counter(rows: list[str]) -> Callable[[], int]:
    return lambda: len(rows)


STEPS: list[Callable[[list[str], list[str]], None]] = [grow]


def main() -> None:
    rows = ["a"]
    count = counter(rows)
    grow(rows, ["b"])
    STEPS[0](rows, ["c"])
    print(count())


main()
"#,
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {"main.py:grow": {
                "params": {"rows": ["list[str]"], "more": ["list[str]"]},
                "returns": ["None"],
            }},
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(dir.path(), Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let Some(Item::Const(steps)) = program.item("main.py", "STEPS") else {
        panic!("no STEPS")
    };
    let Type::Array { element } = &steps.ty else {
        panic!("{:?}", steps.ty)
    };
    let Type::Function { params, .. } = &**element else {
        panic!("{element:?}")
    };
    let mutated: Vec<bool> = params.iter().map(|p| p.mutated).collect();
    assert_eq!(mutated, [true, false]);
    let stops: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    let reason = format!("{CALLBACK_OUTSIDE_V1} (a function that stays uses rows, which changes)");
    assert_eq!(stops, [(17, reason.as_str())]);
}

/// A call of a function value says when a module value is computed as any
/// call of a function in a variable does (issue #294), and raises what the
/// functions of its type raise (issue #158).
#[test]
fn a_module_value_that_a_function_value_gives_is_computed_at_its_place() {
    let reads_what_changes = r#"from typing import Callable

SEEN: list[int] = []


def note(n: int) -> int:
    SEEN.append(n)
    return len(SEEN)


TABLE: dict[str, Callable[[int], int]] = {"a": note}
first = TABLE["a"](3)
print(first)
"#;
    let raises = r#"from typing import Callable


def size(text: str) -> int:
    if not text:
        raise ValueError("empty")
    return len(text)


TABLE: dict[str, Callable[[str], int]] = {"a": size}
print("start")
first = TABLE["a"]("")
print(first)
"#;
    let always_the_same = r#"from typing import Callable


def size(text: str) -> int:
    return len(text)


TABLE: dict[str, Callable[[str], int]] = {"a": size}
first = TABLE["a"]("x")
print(first)
"#;
    // The table of a function that changes a value is made at its place too:
    // the rule for such values follows every name that is read (PR #342).
    for (source, table, first) in [
        (reads_what_changes, true, true),
        (raises, false, true),
        (always_the_same, false, false),
    ] {
        let program = program_of(&[("main.py", source)]);
        let consts = constants(&program);
        let found = |name: &str| consts.iter().find(|c| c.name == name).unwrap().in_order;
        assert_eq!((found("TABLE"), found("first")), (table, first), "{source}");
    }
}

/// The hint of a parameter says whether `xs += more` changes the caller's
/// value (issue #292), also after a call through a local name of a function.
#[test]
fn a_hint_still_counts_after_a_call_of_a_function_value() {
    let program = program_of(&[(
        "main.py",
        r#"from typing import Callable, Optional


def run(xs: Optional[tuple[int, ...]], more: tuple[int, ...], f: Callable[[int], int]) -> int:
    g = f
    n = g(1)
    xs += more
    return len(xs) + n


print(run((1,), (2,), lambda n: n + 1))
"#,
    )]);
    let run = function(&program, "main.py", "run");
    assert!(!run.params[0].mutated);
}

/// Every shape took minutes, or seconds in the square or cube of its size,
/// when each name, loop or function was read again for every use.
#[test]
fn names_loops_and_callbacks_of_a_function_read_in_time() {
    const KEEP: &str = "from typing import Callable\n\nkept = []\n\n\nclass Store:\n    def __init__(self) -> None:\n        self.items: list[int] = []\n\n\ndef keep(s: Store) -> None:\n    kept.append(lambda: len(s.items))\n\n\n";
    let lines = |n: usize, line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<String>();
    let shapes = [
        (
            "replace",
            format!(
                "def slug(line: str) -> str:\n    s = line.strip()\n{}    return s\n",
                "    s = s.replace('a', '-')\n".repeat(26)
            ),
        ),
        (
            "members",
            format!(
                "def init(ctx):\n{}",
                lines(500, &|i| format!("    ctx.a{i} = ctx.make({i})\n"))
            ),
        ),
        (
            "loop",
            format!(
                "{KEEP}def run() -> None:\n    for i in range(3):\n        t = Store()\n{}{}",
                "        t.items.append(1)\n".repeat(200),
                "        keep(t)\n".repeat(200)
            ),
        ),
        (
            "parameters",
            format!(
                "from typing import Callable\n\n\ndef run({}) -> int:\n    n = 0\n{}    return n\n",
                lines(3_000, &|i| format!("f{i}: Callable[[int], int], ")),
                lines(3_000, &|i| format!("    n += f{i}(1)\n"))
            ),
        ),
        (
            "variables",
            format!(
                "from typing import Callable\n\n\ndef run(g0: Callable[[int], int]) -> int:\n{}    return g3000(1)\n",
                lines(3_000, &|i| format!("    g{} = g{i}\n", i + 1))
            ),
        ),
        (
            "tables",
            format!(
                "class A:\n    def go(self) -> None:\n        a = b = c = d = self.x\n{}",
                "        a = b.p(c, d)\n        b = a.p(c, d)\n        c = a.p(b, d)\n        d = a.p(b, c)\n        a.x.append(1)\n".repeat(40)
            ),
        ),
    ];
    for (name, source) in shapes {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.py"), source).unwrap();
        let started = std::time::Instant::now();
        extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let took = started.elapsed();
        assert!(took.as_secs() < 10, "{name}: {took:?}");
    }
}

/// `Callable[..., R]` is a function of any arguments, which has no Rust
/// type; it is no function without arguments (issue #158).
#[test]
fn a_callable_of_any_arguments_is_no_function_type() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "from typing import Callable\n\n\ndef run(f: Callable[..., int], g: Callable[[], int]) -> int:\n    return f(1, 2) + g()\n",
    )
    .unwrap();
    let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
    let run = function(&program, "main.py", "run");
    assert_eq!(
        run.params[0].ty,
        Type::Other {
            text: "Callable[..., int]".into()
        }
    );
    assert!(matches!(&run.params[1].ty, Type::Function { params, .. } if params.is_empty()));
}

/// Issue #271: what the code that the entry point reaches uses and the
/// converted program would not have, one entry for each name and line. The
/// controls next to them: what only unreached code uses, an import nothing
/// reads, names of the project's own, what the runtime has.
#[test]
fn what_reached_code_uses_and_the_program_would_not_have_is_listed() {
    type Case<'a> = (&'a [(&'a str, &'a str)], Option<&'a str>, &'a [&'a str]);
    let cases: &[Case] = &[
        // By the module's own name, whatever the program calls it; not the
        // name in a hint, not `date` in a function nothing calls.
        (
            &[(
                "main.py",
                "import random as r\nfrom datetime import date, datetime as dt\nimport click\n\n\ndef day(d: date) -> int:\n    return dt.now().year + r.randint(1, 2)\n\n\ndef never() -> date:\n    return date.today()\n\n\nif __name__ == \"__main__\":\n    print(day(None))\n",
            )],
            None,
            &[
                "Standard datetime.datetime.now main.py:7",
                "Standard random.randint main.py:7",
            ],
        ),
        // A method nothing names is not reached, one of the same name is.
        (
            &[(
                "main.py",
                "import random\n\n\nclass Dice:\n    def roll(self):\n        return random.randint(1, 6)\n\n    def cheat(self):\n        return random.choice([6])\n\n\nclass Coin:\n    def roll(self):\n        return random.random()\n\n\nprint(Dice().roll())\n",
            )],
            None,
            &["Standard random.randint main.py:6"],
        ),
        // A name computed while the program runs reaches every function.
        (
            &[(
                "main.py",
                "import random\nimport sys\n\n\nclass Dice:\n    def do_roll(self):\n        return random.randint(1, 6)\n\n\ndef never():\n    return random.random()\n\n\nprint(getattr(Dice(), \"do_\" + sys.argv[1])())\n",
            )],
            None,
            &[
                "Standard random.randint main.py:7",
                "Standard random.random main.py:11",
            ],
        ),
        // The entry file says which modules run: not `tool.py`, and not the
        // main guard of `used.py`. Without it every module counts.
        (
            &[
                ("main.py", "import used\n\nprint(used.A)\n"),
                (
                    "used.py",
                    "import random\n\nA = random.random()\nif __name__ == \"__main__\":\n    print(random.choice([1]))\n",
                ),
                (
                    "tool.py",
                    "import random\n\nif __name__ == \"__main__\":\n    print(random.random())\n",
                ),
            ],
            Some("main.py"),
            &["Standard random.random used.py:3"],
        ),
        (
            &[
                ("main.py", "import used\n\nprint(used.A)\n"),
                (
                    "used.py",
                    "import random\n\nA = random.random()\nif __name__ == \"__main__\":\n    print(random.choice([1]))\n",
                ),
                (
                    "tool.py",
                    "import random\n\nif __name__ == \"__main__\":\n    print(random.random())\n",
                ),
            ],
            None,
            &[
                "Standard random.random tool.py:4",
                "Standard random.random used.py:3",
                "Standard random.choice used.py:5",
            ],
        ),
        // A module that lies in the folder of the file and not in the
        // source folder, and relative imports of nothing.
        (
            &[
                (
                    "app/main.py",
                    "import store\nfrom . import gone\nfrom .lost import x\nfrom .store import y\n\nprint(store.y)\n",
                ),
                ("app/store.py", "y = 1\n"),
            ],
            Some("app/main.py"),
            &[
                "ProjectModule store app/main.py:1",
                "ProjectModule .gone app/main.py:2",
                "ProjectModule .lost app/main.py:3",
            ],
        ),
        // An import the type checker alone runs, and one the program does
        // without; the second is used.
        (
            &[(
                "main.py",
                "from typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    from gone import Thing\ntry:\n    import yaml\nexcept ImportError:\n    yaml = None\n\nprint(yaml)\n",
            )],
            None,
            &["Package yaml main.py:10"],
        ),
        // `eval` of the builtins, not the project's `exec` nor `re.compile`.
        (
            &[(
                "main.py",
                "from re import compile\n\n\ndef exec(x):\n    return x\n\n\nprint(eval(\"1\"), exec(\"2\"), compile(\"a\"))\n",
            )],
            None,
            &["RunTimeCode eval main.py:8"],
        ),
        // Constructs the rules leave out where the crate still compiles;
        // not an abstract class, an enum with a `str` base, a property.
        (
            &[(
                "main.py",
                "from abc import ABC, abstractmethod\nfrom enum import Enum\n\n\nclass Shape(ABC):\n    @abstractmethod\n    def area(self): ...\n\n\nclass Color(str, Enum):\n    RED = \"r\"\n\n\nclass Base:\n    @property\n    def x(self):\n        return 1\n\n\nclass Both(Base, Shape):\n    def __getattr__(self, name):\n        return name\n\n    def area(self):\n        return 1\n\n\nclass Unused(Base, Shape):\n    pass\n\n\nprint(Color.RED, Both().q)\n",
            )],
            None,
            &[
                "Construct Both.__getattr__ main.py:21",
                "Construct class Both(Base, Shape) main.py:20",
            ],
        ),
        // What `os` and `time` give the runtime, and what they do not.
        (
            &[(
                "main.py",
                "import os\nimport time\n\nprint(os.getcwd(), os.path.exists(\"a\"), os.environ[\"A\"])\ntime.sleep(0)\nprint(time.time())\n",
            )],
            None,
            &[
                "Standard os.environ main.py:4",
                "Standard time.time main.py:6",
            ],
        ),
        // The same for an import inside the main guard.
        (
            &[(
                "main.py",
                "if __name__ == \"__main__\":\n    import os\n\n    print(os.getcwd(), os.name)\n",
            )],
            None,
            &["Standard os.name main.py:4"],
        ),
        // Functions and classes of a module by its dotted name, and of one
        // that the package's own file imports; not a parameter of that name.
        (
            &[
                (
                    "main.py",
                    "import shop.cart\n\nprint(shop.cart.total(\"1\"), shop.cart.Cart().roll())\n",
                ),
                (
                    "shop/cart.py",
                    "import os\nimport random\n\n\ndef total(x):\n    return x, os.environ[\"HOME\"]\n\n\nclass Cart:\n    def roll(self):\n        return random.random()\n\n    def never(self):\n        return random.choice([1])\n\n\ndef never():\n    return random.choice([1])\n",
                ),
            ],
            Some("main.py"),
            &[
                "Standard os.environ shop/cart.py:6",
                "Standard random.random shop/cart.py:11",
            ],
        ),
        (
            &[
                (
                    "main.py",
                    "import shop\n\n\ndef name(shop):\n    return shop.cart.go()\n\n\nprint(shop.cart.total(), name)\n",
                ),
                ("shop/__init__.py", "from . import cart\n"),
                (
                    "shop/cart.py",
                    "import random\n\n\ndef total():\n    return random.random()\n\n\ndef go():\n    return random.choice([1])\n",
                ),
            ],
            Some("main.py"),
            &["Standard random.random shop/cart.py:5"],
        ),
        // A class inside a class, and a method that a base of a base may
        // call; not where every base is the project's own.
        (
            &[(
                "main.py",
                "import json\nimport random\n\n\nclass Outer:\n    class Dice:\n        def roll(self):\n            return random.random()\n\n    class Unused:\n        def roll(self):\n            return random.choice([1])\n\n\nclass Base(json.JSONEncoder):\n    pass\n\n\nclass Mine(Base):\n    def default(self, o):\n        return random.randint(1, 6)\n\n\nclass Plain(Outer):\n    def default(self, o):\n        return random.choice([1])\n\n\nprint(Outer.Dice().roll(), json.dumps(1, cls=Mine), Plain())\n",
            )],
            Some("main.py"),
            &[
                "Standard random.random main.py:8",
                "Standard random.randint main.py:21",
            ],
        ),
        // Names that come through a module of the project; not one that the
        // file defines itself, and none that `__all__` keeps back.
        (
            &[
                (
                    "main.py",
                    "from common import *\nfrom common import uuid as ids\nimport common\n\n\ndef choice(x):\n    return x\n\n\nprint(random.randint(1, 6), ids.uuid4(), common.random.random(), os.name, choice(1), A)\n",
                ),
                (
                    "common.py",
                    "import os\nimport random\nimport uuid\nfrom random import choice\n\nA = os.getcwd()\n",
                ),
            ],
            Some("main.py"),
            &[
                "Standard os.name main.py:10",
                "Standard random.randint main.py:10",
                "Standard random.random main.py:10",
                "Standard uuid.uuid4 main.py:10",
            ],
        ),
        (
            &[
                (
                    "main.py",
                    "from common import *\n\ntry:\n    print(random, _hidden)\nexcept NameError:\n    print(A)\n",
                ),
                (
                    "common.py",
                    "import random\nimport random as _hidden\n\n__all__ = [\"A\"]\nA = 1\n",
                ),
            ],
            Some("main.py"),
            &[],
        ),
        // A star of a module the rules know stays a note.
        (
            &[(
                "main.py",
                "from math import *\nfrom tkinter import *\n\nprint(sqrt(4), pi)\n",
            )],
            Some("main.py"),
            &["Standard tkinter.* main.py:2"],
        ),
        // No computed name finds a function of a file nothing imports.
        (
            &[
                (
                    "main.py",
                    "import argparse\nimport used\n\nprint(vars(argparse.ArgumentParser().parse_args([])), used.A)\n",
                ),
                (
                    "used.py",
                    "import random\n\nA = 1\n\n\ndef draw():\n    return random.random()\n",
                ),
                (
                    "tool.py",
                    "import os\n\n\ndef home():\n    return os.environ[\"HOME\"], eval(\"1\")\n",
                ),
            ],
            Some("main.py"),
            &["Standard random.random used.py:7"],
        ),
        // What only computes stays a note: the model writes it itself.
        (
            &[(
                "main.py",
                "import bisect\nimport heapq\nimport io\nimport operator\nfrom datetime import date, timedelta\nfrom heapq import heappush as put\n\nOPS = {\"+\": operator.add}\n\n\ndef push(h):\n    put(h, 1)\n    heapq.heapify(h)\n    bisect.insort(h, 2)\n\n\npush([])\nprint(heapq.nlargest(1, [1]), bisect.bisect([1], 1), io.StringIO(\"a\").read(), OPS)\nprint(date(2024, 1, 2) + timedelta(days=1), date.fromisoformat(\"2024-01-02\"))\nDays = dict[str, list[date | None]]\nprint(isinstance(1, (date, int)), type(1) is date, operator.attrgetter(\"real\")(1))\n",
            )],
            Some("main.py"),
            &[],
        ),
        // The clock and the time zone, a class that may be asked for them later,
        // what the rules cannot follow (a function that changes its argument or
        // reads an attribute by name, under another name), a base class, a name
        // that is not listed, and the module itself.
        (
            &[(
                "main.py",
                "import datetime\nimport heapq\nimport io\nimport operator\nfrom datetime import date\nfrom operator import attrgetter as get\n\nDAY = date\nPUSH = [heapq.heappush]\nMODULE = heapq\nCALL = operator.methodcaller(\"clear\")\nTODAY = [date][0].today()\n\n\nclass Log(io.StringIO):\n    pass\n\n\ndef both(pair, d):\n    heapq.heappush(*pair)\n    operator.setitem(d, 1, 2)\n\n\nboth(([], 1), {})\nprint(date.today(), datetime.date.fromtimestamp(0), datetime.datetime(2024, 1, 2))\nprint(get(\"today\")(DAY), io.BytesIO(), Log())\n",
            )],
            Some("main.py"),
            &[
                "Standard datetime.date main.py:12",
                "Standard datetime.date main.py:8",
                "Standard datetime.date.fromtimestamp main.py:25",
                "Standard datetime.date.today main.py:25",
                "Standard datetime.datetime main.py:25",
                "Standard heapq main.py:10",
                "Standard heapq.heappush main.py:20",
                "Standard heapq.heappush main.py:9",
                "Standard io.BytesIO main.py:26",
                "Standard io.StringIO main.py:15",
                "Standard operator.attrgetter main.py:26",
                "Standard operator.methodcaller main.py:11",
                "Standard operator.setitem main.py:21",
            ],
        ),
        // Through a module of the project the rules see the change too (issue
        // #315).
        (
            &[
                (
                    "main.py",
                    "from common import *\nimport common\n\nh = []\nheappush(h, 1)\nprint(heappop(h), nlargest(1, h), common.operator.add(1, 2))\n",
                ),
                (
                    "common.py",
                    "import operator\nfrom heapq import heappop, heappush, nlargest\n",
                ),
            ],
            Some("main.py"),
            &[],
        ),
        // What the runtime has of `os` and `time`, but came with a star: the file
        // has to import it itself. What the runtime lacks has its own reason.
        (
            &[
                (
                    "main.py",
                    "from common import *\nfrom os.path import *\n\nprint(os.path.exists(\"a\"), os.getcwd(), os.name, time.time())\ntime.sleep(1)\nos.makedirs(\"d\")\n",
                ),
                ("common.py", "import os\nimport time\n"),
                ("other.py", "from time import *\n\nsleep(1)\n"),
            ],
            None,
            &[
                "StarImport os.getcwd main.py:4",
                "StarImport os.makedirs main.py:6",
                "StarImport os.path.* main.py:2",
                "StarImport os.path.exists main.py:4",
                "StarImport time.* other.py:1",
                "StarImport time.sleep main.py:5",
                "Standard os.name main.py:4",
                "Standard time.time main.py:4",
            ],
        ),
    ];
    for (files, entry, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in *files {
            let path = dir.path().join("src").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let program = frontend::extract_py_from(&dir.path().join("src"), None, *entry)
            .unwrap_or_else(|e| panic!("{e:?}"));
        let mut found: Vec<String> = program
            .outside_uses
            .iter()
            .map(|u| format!("{:?} {} {}:{}", u.kind, u.name, u.file, u.line))
            .collect();
        found.sort();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(found, expected, "{files:?}");
    }
}

/// Issue #271: a `date` made of literals is made here to see whether it can
/// raise. Only by the names that are known to: the module itself, called as
/// the rules read a name that two imports bind, and the other class methods
/// ended the frontend.
#[test]
fn only_known_names_are_called_to_see_whether_a_date_is_one() {
    for text in [
        "def make():\n    from datetime import datetime\n    return datetime(1970, 1, 1)\n\n\ndef day():\n    import datetime\n    return datetime.date(2024, 1, 2)\n\n\nprint(make().year, day())\n",
        "from datetime import date\n\n\ndef make():\n    return date.fromtimestamp(100000000000000000)\n\n\nprint(date(2024, 1, 2))\n",
        "from datetime import date\n\n\ndef make():\n    return date.__getattribute__(\"x\", \"y\")\n\n\nprint(date(2024, 1, 2))\n",
    ] {
        let program = program_of(&[("main.py", text)]);
        let raises = &function(&program, "main.py", "make").raises;
        assert_eq!(*raises, Vec::<String>::new(), "{text}");
    }
}

/// Issue #271: `heapq` and `bisect` stay a note, so the rules know which of
/// their functions change the argument, and what a direct call can raise.
/// The controls: those that only read, and a parameter of the same name.
#[test]
fn standard_functions_that_change_their_argument_or_raise_are_known() {
    let text = "import bisect\nimport heapq\nimport operator\nfrom bisect import insort as put\nfrom datetime import date\n\nQUEUE: list[int] = []\nSORTED: list[int] = [1]\n\n\nclass Box:\n    def __init__(self) -> None:\n        self.items: list[int] = []\n\n    def push(self, x: int) -> None:\n        heapq.heappush(self.items, x)\n\n    def first(self, n: int) -> list[int]:\n        return heapq.nsmallest(n, self.items)\n\n\ndef push(h: list[int], x: int) -> None:\n    heapq.heappush(h, x)\n\n\ndef insert(xs: list[int], x: int) -> None:\n    put(xs, x)\n\n\ndef both(h: list[int]) -> None:\n    push(h, 1)\n\n\ndef find(xs: list[int], x: int) -> int:\n    return bisect.bisect_left(xs, x)\n\n\ndef own(put, xs: list[int]) -> None:\n    put(xs, 1)\n\n\ndef queue(x: int) -> int:\n    heapq.heappush(QUEUE, x)\n    return bisect.bisect(SORTED, x)\n\n\ndef take(h: list[int]) -> int:\n    return heapq.heappop(h)\n\n\ndef day(text: str) -> date:\n    return date.fromisoformat(text)\n\n\ndef leap() -> date:\n    return date(2024, 2, 29)\n\n\ndef no_leap() -> date:\n    return date(2023, 2, 29)\n\n\ndef divide(a: int, b: int) -> float:\n    return operator.truediv(a, b)\n\n\ndef index(xs: list[int], x: int) -> int:\n    return operator.indexOf(xs, x)\n\n\ndef add(a: int, b: int) -> int:\n    return operator.add(a, b)\n\n\ndef size(x: int) -> int:\n    if x < 0:\n        raise ValueError(x)\n    return x\n\n\ndef top(xs: list[int]) -> list[int]:\n    return heapq.nlargest(2, xs, size)\n\n\ndef low(xs: list[int]) -> list[int]:\n    return heapq.nsmallest(2, xs)\n\n\ndef place(xs: list[int], x: int) -> None:\n    put(xs, x, key=size)\n\n\nif __name__ == \"__main__\":\n    try:\n        print(take([]), divide(1, 0))\n    except (IndexError, ZeroDivisionError):\n        print(\"none\")\n";
    let program = program_of(&[("main.py", text)]);
    let f = |name: &str| function(&program, "main.py", name);
    for (name, changes) in [
        ("push", true),
        ("insert", true),
        ("both", true),
        ("take", true),
        ("place", true),
        ("find", false),
        ("top", false),
        ("own", false),
    ] {
        let given = f(name).params.iter().find(|p| p.name.len() < 3).unwrap();
        assert_eq!(given.mutated, changes, "{name}");
    }
    for (name, raises) in [
        ("take", vec!["IndexError"]),
        ("day", vec!["ValueError"]),
        ("leap", vec![]),
        ("no_leap", vec!["ValueError"]),
        ("divide", vec!["ZeroDivisionError"]),
        ("index", vec!["ValueError"]),
        ("top", vec!["ValueError"]),
        ("place", vec!["ValueError"]),
        ("low", vec![]),
        ("add", vec![]),
        ("push", vec![]),
        ("find", vec![]),
    ] {
        assert_eq!(f(name).raises, raises, "{name}");
    }
    let methods = &class(&program, "main.py", "Box").methods;
    let changes: Vec<(&str, bool)> = methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.mutates_this))
        .collect();
    assert_eq!(changes, [("push", true), ("first", false)]);
    for (name, changes) in [("QUEUE", true), ("SORTED", false)] {
        let Some(Item::Const(c)) = program.item("main.py", name) else {
            panic!("no {name}")
        };
        assert_eq!(c.mutated, changes, "{name}");
    }
}

/// Review of PR #332: a buffer or a counter made at the top of a module is
/// one object for all who read it, also inside an object, and also when the
/// class only inherits the `__init__` that makes it, is another module's, or
/// is a dataclass with a default factory. Read through a function that makes
/// a new one, the text was empty and the number 1 at every read. The
/// controls: what is the same at every read stays such a function.
#[test]
fn top_level_buffers_and_counters_are_one_object() {
    let base = r#"import io
from dataclasses import dataclass, field


class Report:
    def __init__(self) -> None:
        self.out = io.StringIO()


class Longer(Report):
    def text(self) -> str:
        return self.out.getvalue()


class Longest(Longer):
    pass


@dataclass
class Log:
    out: io.StringIO = field(default_factory=io.StringIO)


class Plain:
    def __init__(self) -> None:
        self.size = 1


class Plainer(Plain):
    pass


@dataclass
class Names:
    names: list[str] = field(default_factory=list)
"#;
    let head = r#"import base
import csv
import io
import itertools
from base import Log, Longer, Longest, Names, Plainer, Report


class Ids:
    def __init__(self) -> None:
        self.ids = itertools.count(1)

    def new(self) -> int:
        return next(self.ids)


def table(text: str) -> list[dict[str, str]]:
    return list(csv.DictReader(io.StringIO(text)))


def joined(rows: list[str]) -> str:
    buf = io.StringIO()
    csv.writer(buf).writerow(rows)
    return buf.getvalue()


"#;
    let tail = r#"

def new_id() -> int:
    return next(IDS) + MADE.new()


def take(numbers) -> int:
    return next(numbers)


print(new_id(), take(GIVEN), next(iter(LETTERS)))
"#;
    // The value, and whether it is computed once at its place or changed.
    let rows: &[(&str, &str, bool, bool)] = &[
        ("BUF", "io.StringIO()", true, false),
        ("W", "csv.writer(BUF)", true, false),
        ("REPORT", "Report()", true, false),
        ("LONGER", "Longer()", true, false),
        ("LONGEST", "Longest()", true, false),
        ("OF_MODULE", "base.Longer()", true, false),
        ("LOG", "Log()", true, false),
        ("LOGS", "[base.Log()]", true, false),
        ("IDS", "itertools.count(1)", false, true),
        ("GIVEN", "itertools.count(1)", false, true),
        ("MADE", "Ids()", false, true),
        // A function with a buffer of its own.
        ("TABLE", r#"table("a,b\n1,2\n")"#, true, false),
        ("TEXT", r#"joined(["a", "b"])"#, true, false),
        // The same at every read.
        ("PLAIN", "Plainer()", false, false),
        ("NAMES", "Names()", false, false),
        ("LETTERS", r#"["a", "b"]"#, false, false),
    ];
    let mut main = head.to_string();
    for (name, value, ..) in rows {
        main.push_str(&format!("{name} = {value}\n"));
    }
    main.push_str(tail);
    let program = program_of(&[("base.py", base), ("main.py", &main)]);
    assert!(
        program.outside_uses.is_empty(),
        "{:?}",
        program.outside_uses
    );
    let found: Vec<(&str, bool, bool)> = constants(&program)
        .iter()
        .map(|c| (c.name.as_str(), c.in_order, c.mutated))
        .collect();
    let expected: Vec<(&str, bool, bool)> = rows
        .iter()
        .map(|(name, _, in_order, mutated)| (*name, *in_order, *mutated))
        .collect();
    assert_eq!(found, expected);
}

/// Review of PR #308: `n` is set inside the loop, so it is a local of the
/// function with the loop. A value computed at its place after it would end
/// that function; when a later value reads `n`, both stay statements, or the
/// conversion stops where a function reads one of them. They were moved
/// away from `n` without a mark.
#[test]
fn a_value_that_reads_a_name_set_inside_a_loop_keeps_those_before_it() {
    let ask = "while True:\n    n = int(input())\n    if n >= 0:\n        break\n";
    // The constants, the lines of the statements, and whether it stops.
    let rows: &[(&str, &[&str], &[u32], bool)] = &[
        (
            "a = int(input())\nb = n * a\nprint(b)\n",
            &[],
            &[1, 5, 6, 7],
            false,
        ),
        (
            "a = int(input())\nb = n * a\nc = int(input())\nd = b + c\nprint(d)\n",
            &[],
            &[1, 5, 6, 7, 8, 9],
            false,
        ),
        (
            "a = int(input())\nb = int(input()) + n\nprint(a, b)\n",
            &[],
            &[1, 5, 6, 7],
            false,
        ),
        (
            "a = int(input())\nb = n * a\n\n\ndef show():\n    print(a)\n\n\nshow()\nprint(b)\n",
            &["a"],
            &[1, 6, 13, 14],
            true,
        ),
        // `n` is not needed any more after `a`.
        (
            "print(n)\na = int(input())\nb = a * 2\nprint(b)\n",
            &["a", "b"],
            &[1, 5, 8],
            false,
        ),
    ];
    for (code, names, lines, stops) in rows {
        let program = program_of(&[("main.py", &format!("{ask}{code}"))]);
        let found: Vec<&str> = constants(&program)
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        let statements = &program.module("main.py").unwrap().statements;
        let at: Vec<u32> = statements.iter().map(|s| s.span.line).collect();
        assert_eq!(
            (found.as_slice(), at.as_slice()),
            (*names, *lines),
            "{code}"
        );
        let marks: Vec<&str> = program
            .unsupported
            .iter()
            .map(|u| u.construct.as_str())
            .collect();
        let expected: &[&str] = if *stops {
            &["module value between a name set inside a statement and its use (n)"]
        } else {
            &[]
        };
        assert_eq!(marks, expected, "{code}");
    }
}

/// Review of PR #332: what functions print goes to the stream that the
/// program put in `sys.stdout`, and the runtime's `print` goes to the real
/// one, so the conversion stops. The controls: another object of that name,
/// a stream that is only read or handed on, and code that does not run.
#[test]
fn putting_another_stream_in_sys_stops() {
    let text = r#"import csv
import sys
import sys as system


class Box:
    stdout = 0


def quiet(path):
    with open(path) as sys.stdin:
        pass
    sys.stdout = open(path)
    system.stderr = system.stdout
    setattr(sys, "stdout", sys.__stdout__)


def local():
    import sys as s
    s.stdout, kept = s.stderr, s.stdout
    return kept


def own(sys):
    sys.stdout = 1
    Box.stdout = 2


def never():
    sys.stdout = None


csv.writer(sys.stdout).writerow(["a"])
print("b", file=sys.stderr)
quiet("a")
local()
own(Box())
"#;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.py"), text).unwrap();
    let program = frontend::extract_py_from(dir.path(), None, Some("main.py"))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<String> = program
        .outside_uses
        .iter()
        .map(|u| format!("{:?} {} {}:{}", u.kind, u.name, u.file, u.line))
        .collect();
    assert_eq!(
        found,
        [
            "Construct sys.stdin = .. main.py:11",
            "Construct sys.stdout = .. main.py:13",
            "Construct sys.stderr = .. main.py:14",
            "Construct sys.stdout = .. main.py:15",
            "Construct sys.stdout = .. main.py:20",
        ]
    );
}

/// Review of PR #342: making `DOG` takes a number of `IDS`, which is one
/// object for the whole program, so `DOG` must be made once. Made at every
/// read, it had the number 1, then 2. Where no call names the function that
/// takes the number, names are followed. The controls: a number is only
/// taken in a method that nothing calls, or by another function of the name.
#[test]
fn an_object_whose_making_uses_a_state_is_made_once() {
    let head = "import io\nimport itertools\nimport re\nfrom dataclasses import dataclass, field\n\nIDS = itertools.count(1)\n\n\ndef new_id():\n    return next(IDS)\n\n\n";
    let animal = "class Animal:\n    def __init__(self):\n        self.id = next(IDS)\n\n\n";
    let rows: &[(&str, String, &str, bool)] = &[
        (
            "super().__init__()",
            format!("{animal}class Dog(Animal):\n    def __init__(self, name):\n        super().__init__()\n        self.name = name\n"),
            "Dog('a')",
            true,
        ),
        (
            "a factory of the base",
            "@dataclass\nclass Animal:\n    id: int = field(default_factory=new_id)\n\n\n@dataclass\nclass Dog(Animal):\n    name: str = 'a'\n".into(),
            "Dog()",
            true,
        ),
        (
            "__post_init__ of the base",
            "@dataclass\nclass Animal:\n    size: int = 1\n\n    def __post_init__(self):\n        self.id = next(IDS)\n\n\n@dataclass\nclass Dog(Animal):\n    name: str = 'a'\n".into(),
            "Dog()",
            true,
        ),
        (
            "cls()",
            "class Dog:\n    def __init__(self):\n        self.id = next(IDS)\n\n    @classmethod\n    def make(cls):\n        return cls()\n".into(),
            "Dog.make()",
            true,
        ),
        (
            "cls() of the base",
            "class Animal:\n    @classmethod\n    def make(cls):\n        return cls()\n\n\nclass Dog(Animal):\n    def __init__(self):\n        self.id = next(IDS)\n".into(),
            "Dog.make()",
            true,
        ),
        (
            "an inherited method",
            "class Animal:\n    def setup(self):\n        self.id = next(IDS)\n\n\nclass Dog(Animal):\n    def __init__(self):\n        self.setup()\n".into(),
            "Dog()",
            true,
        ),
        (
            "a method of the subclass",
            "class Animal:\n    def __init__(self):\n        self.setup()\n\n    def setup(self):\n        self.id = 0\n\n\nclass Dog(Animal):\n    def setup(self):\n        self.id = next(IDS)\n".into(),
            "Dog()",
            true,
        ),
        (
            "a property",
            "class Dog:\n    @property\n    def id(self):\n        return next(IDS)\n".into(),
            "Dog().id",
            true,
        ),
        (
            "a buffer of the base",
            "class Animal:\n    def __init__(self):\n        self.out = io.StringIO()\n\n\nclass Dog(Animal):\n    def __init__(self):\n        super().__init__()\n".into(),
            "Dog()",
            true,
        ),
        (
            "super().take()",
            "class Animal:\n    def take(self):\n        return next(IDS)\n\n\nclass Dog(Animal):\n    def take(self):\n        return super().take()\n\n\ndef made():\n    dog = Dog()\n    return [dog.take()]\n".into(),
            "made()",
            true,
        ),
        (
            "control: another function of the name",
            "def compile(text):\n    return next(IDS)\n\n\nclass Dog:\n    def compile(self):\n        return next(IDS)\n".into(),
            "re.compile('a')",
            false,
        ),
        (
            "control: super().__init__()",
            "class Animal:\n    def __init__(self):\n        self.size = 1\n\n    def number(self):\n        return next(IDS)\n\n\nclass Dog(Animal):\n    def __init__(self):\n        super().__init__()\n".into(),
            "Dog()",
            false,
        ),
        (
            "control: cls()",
            "class Dog:\n    @classmethod\n    def make(cls):\n        return cls()\n\n    def number(self):\n        return next(IDS)\n".into(),
            "Dog.make()",
            false,
        ),
        (
            "control: a dataclass",
            "@dataclass\nclass Animal:\n    size: int = 1\n\n\n@dataclass\nclass Dog(Animal):\n    names: list = field(default_factory=list)\n\n    def __post_init__(self):\n        self.size += 1\n\n    def number(self):\n        return next(IDS)\n".into(),
            "Dog()",
            false,
        ),
    ];
    for (what, classes, value, once) in rows {
        let code = format!(
            "{head}{classes}\n\nDOG = {value}\n\n\ndef show():\n    print(DOG)\n\n\nshow()\nshow()\n"
        );
        let program = program_of(&[("main.py", &code)]);
        let found: Vec<(&str, bool, bool)> = constants(&program)
            .iter()
            .map(|c| (c.name.as_str(), c.in_order, c.mutated))
            .collect();
        assert_eq!(
            found,
            [("IDS", false, true), ("DOG", *once, false)],
            "{what}"
        );
    }
}

/// Review of PR #342: an alias that takes the name of a dataclass ended the
/// frontend, which looked for the fields in the assignment. It gives the
/// program with the alias alone, and a mark at the alias that names what
/// stops the conversion: two items of one name (issue #315). Before, the
/// check of the program refused it, with the name and no line.
#[test]
fn an_alias_with_the_name_of_a_dataclass_is_marked_with_the_name() {
    for alias in [
        "A = Optional[A]",
        "A = A | None",
        "A = dict[str, int]",
        "A: TypeAlias = Optional[A]",
    ] {
        let code = format!(
            "from dataclasses import dataclass, field\nfrom typing import Optional, TypeAlias\n\n\n@dataclass\nclass A:\n    names: list = field(default_factory=list)\n\n\n{alias}\n"
        );
        let program = program_of(&[("main.py", &code)]);
        let marks: Vec<(&str, u32, &str)> = (program.unsupported.iter())
            .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
            .collect();
        assert_eq!(
            marks,
            [("main.py", 10, "module name defined twice (A)")],
            "{alias}"
        );
        let items = &program.modules[0].items;
        assert!(
            matches!(items.as_slice(), [Item::TypeAlias(a)] if a.name == "A"),
            "{alias}: {items:?}"
        );
    }
}

/// The same with the counter in another file, whatever way its class or
/// function comes to `main.py`.
#[test]
fn a_state_of_another_file_is_followed_through_imports() {
    let animal = "import itertools\n\nIDS = itertools.count(1)\n\n\ndef take():\n    return next(IDS)\n\n\nclass Animal:\n    def __init__(self):\n        self.id = take()\n";
    for (package, main) in [
        (
            "from .animal import take as fresh\n",
            "from zoo import fresh\n\n\nclass Dog:\n    def __init__(self):\n        self.id = fresh()\n\n    @classmethod\n    def make(cls):\n        return cls()\n\n\nDOG = Dog.make()\nprint(DOG)\n",
        ),
        (
            "",
            "import zoo.animal\n\n\nclass Dog(zoo.animal.Animal):\n    def __init__(self):\n        super().__init__()\n\n\nDOG = Dog()\nprint(DOG)\n",
        ),
        (
            "",
            "class Dog:\n    def __init__(self):\n        from zoo.animal import take as fresh\n        self.id = fresh()\n\n    @classmethod\n    def make(cls):\n        return cls()\n\n\nDOG = Dog.make()\nprint(DOG)\n",
        ),
    ] {
        let program = program_of(&[
            ("main.py", main),
            ("zoo/__init__.py", package),
            ("zoo/animal.py", animal),
        ]);
        let found: Vec<(&str, bool)> = constants(&program)
            .iter()
            .map(|c| (c.name.as_str(), c.in_order))
            .collect();
        assert_eq!(found, [("DOG", true)], "{main}");
    }
}

/// Review of PR #342: `Task.next_id += 1` is a state as `next(IDS)` is, so
/// what `cls()`, a property or an inherited method makes with it is made
/// once. The controls read a class attribute that nothing changes, or have
/// the counter in a method that nothing calls.
#[test]
fn a_number_counted_by_a_class_attribute_is_taken_once() {
    let task = "class Task:\n    next_id = 1\n    kind = 'task'\n\n    def __init__(self):\n        self.id = Task.next_id\n        Task.next_id += 1\n\n    @classmethod\n    def make(cls):\n        return cls()\n";
    let property = "class Task:\n    count = 0\n\n    @property\n    def id(self):\n        Task.count += 1\n        return Task.count\n";
    let base = "class Base:\n    count = 0\n\n    def take(self):\n        Base.count += 1\n        return Base.count\n\n\nclass Task(Base):\n    def __init__(self):\n        self.id = self.take()\n";
    let quiet = "class Task:\n    next_id = 1\n    kind = 'task'\n\n    def __init__(self):\n        self.name = Task.kind\n\n    @classmethod\n    def make(cls):\n        return cls()\n\n    @property\n    def label(self):\n        return Task.kind\n\n    def number(self):\n        Task.next_id += 1\n        return Task.next_id\n";
    let rows = [
        (task, "Task.make()", true),
        (property, "Task().id", true),
        (task, "[Task.make().id]", true),
        (base, "Task()", true),
        (quiet, "Task.make()", false),
        (quiet, "Task().label", false),
        (quiet, "[Task.make().name]", false),
    ];
    for (classes, value, once) in rows {
        let code = format!("{classes}\n\nMADE = {value}\n\n\ndef show():\n    print(MADE)\n");
        let program = program_of(&[("main.py", &code)]);
        let found: Vec<(&str, bool)> = constants(&program)
            .iter()
            .map(|c| (c.name.as_str(), c.in_order))
            .collect();
        assert_eq!(found, [("MADE", once)], "{code}");
    }
}

/// The same for the names that `from zoo import *` brings, also through the
/// `__init__.py` of a package.
#[test]
fn a_state_is_followed_through_star_imports() {
    let zoo = "import itertools\n\nIDS = itertools.count(1)\nSEEN = [0]\nLIMIT = 3\n\n\ndef take():\n    return next(IDS)\n\n\ndef add():\n    SEEN.append(1)\n\n\ndef top():\n    return LIMIT\n\n\nclass Dog:\n    next_id = 1\n\n    @classmethod\n    def make(cls):\n        Dog.next_id += 1\n        return cls()\n\n\nclass Cat:\n    @classmethod\n    def new(cls):\n        return cls()\n";
    for (package, import, value, once) in [
        ("", "from zoo.animal import *", "take()", true),
        ("", "from zoo.animal import *", "Dog.make()", true),
        ("", "from zoo.animal import *", "len(SEEN)", true),
        (
            "from .animal import *\n",
            "from zoo import take",
            "take()",
            true,
        ),
        (
            "from .animal import *\n",
            "from zoo import *",
            "take()",
            true,
        ),
        ("from .animal import *\n", "import zoo", "zoo.take()", true),
        ("", "from zoo.animal import *", "top()", false),
        ("", "from zoo.animal import *", "Cat.new()", false),
        (
            "from .animal import *\n",
            "from zoo import *",
            "top()",
            false,
        ),
        // Two files that take each other's names.
        (
            "from .animal import *\nfrom .loop import *\n",
            "from zoo import *",
            "take()",
            true,
        ),
    ] {
        let main = format!("{import}\n\nMADE = {value}\nprint(MADE)\n");
        let program = program_of(&[
            ("main.py", &main),
            ("zoo/__init__.py", package),
            ("zoo/animal.py", zoo),
            ("zoo/loop.py", "from zoo import *\n"),
        ]);
        let found: Vec<(&str, bool)> = constants(&program)
            .iter()
            .map(|c| (c.name.as_str(), c.in_order))
            .collect();
        assert_eq!(found, [("MADE", once)], "{package}{main}");
        // The list itself is the same whenever it is made.
        let animal = &program.module("zoo/animal.py").unwrap().items;
        let timed = |item: &Item| matches!(item, Item::Const(c) if c.in_order);
        assert!(!animal.iter().any(timed), "{package}{main}");
    }
}

/// Review of PR #342: `n` of the `for` may still be what `print(n)` reads
/// when the statement in between sets `n` only on some way, so all of them
/// must be one Rust function, with `a` in it. The controls set `n` on every
/// way: `a` can stay a value of the module.
#[test]
fn a_name_that_is_perhaps_set_again_keeps_the_values_since_its_first_place() {
    let rows = [
        ("if a > 2:\n    n = 5\n", true),
        ("if a > 2:\n    n = 5\nelif a > 1:\n    n = 4\n", true),
        ("for n in range(a):\n    print(a)\n", true),
        ("while a > 2:\n    n = 5\n    break\n", true),
        (
            "while True:\n    if a > 2:\n        break\n    n = 5\n    break\n",
            true,
        ),
        (
            "while True:\n    for i in range(2):\n        print(i)\n    else:\n        break\n    n = 5\n    break\n",
            true,
        ),
        (
            "try:\n    n = int(input())\nexcept ValueError:\n    print(a)\n",
            true,
        ),
        (
            "match a:\n    case 1:\n        n = 5\n    case _:\n        print(a)\n",
            true,
        ),
        ("if a > 2:\n    n = 5\nelse:\n    n = 6\n", false),
        (
            "while True:\n    n = int(input())\n    if n > a:\n        break\n",
            false,
        ),
        (
            "while True:\n    try:\n        n = int(input())\n        break\n    except ValueError:\n        print(a)\n",
            false,
        ),
        (
            "try:\n    n = int(input())\nexcept ValueError:\n    sys.exit(1)\n",
            false,
        ),
        ("try:\n    print(a)\nfinally:\n    n = 5\n", false),
    ];
    for (again, perhaps) in rows {
        let code = format!(
            "import sys\n\nfor n in range(3):\n    print(n)\na = int(input())\n{again}print(n)\n"
        );
        let program = program_of(&[("main.py", &code)]);
        let names: Vec<&str> = constants(&program)
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        let statements = &program.module("main.py").unwrap().statements;
        let at: Vec<u32> = statements.iter().take(3).map(|s| s.span.line).collect();
        let last = 6 + again.lines().count() as u32;
        let expected = if perhaps {
            (vec![], vec![3, 5, 6])
        } else {
            (vec!["a"], vec![3, 6, last])
        };
        assert_eq!((names, at), expected, "{again}");
        assert!(program.unsupported.is_empty(), "{again}");
    }

    // The function reads `member`, which cannot stay a value of the module.
    let code = "age = int(input())\nif age < 13:\n    price = 5\nelse:\n    price = 10\nmember = input()\n\n\ndef show():\n    print(member)\n\n\nshow()\nif member == 'y':\n    price = 3\nprint(price)\n";
    let program = program_of(&[("main.py", code)]);
    let marks: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    assert_eq!(
        marks,
        ["module value between a name set inside a statement and its use (price)"]
    );
}

/// `zoo/animal.py` of the tests of issue #315: a class, an error class, a
/// list, and functions that raise, ask and change what they are given.
const ANIMAL: &str = r#"class Animal:
    def __init__(self, name: str) -> None:
        self.name = name
        self.age = 0

    def grow(self) -> None:
        self.age += 1


class ZooError(Exception):
    pass


LOG: list[str] = []


def parse(text: str) -> int:
    if not text:
        raise ZooError("empty")
    return int(text)


def ask() -> str:
    return input()


def push(xs: list[str]) -> None:
    xs.append("a")
"#;

/// A program that uses all of [`ANIMAL`], with `@name#` for each name.
const ZOO_USES: &str = r#"

class Dog(@Animal#):
    def birthday(self) -> None:
        self.grow()


class Missing(@ZooError#):
    pass


b = @ask#()


def total(text: str) -> int:
    return @parse#(text) + 1


def safe(text: str) -> int:
    try:
        return @parse#(text)
    except @ZooError#:
        return 0


def note(who: @Animal#) -> None:
    who.grow()
    @LOG#.append(who.name)


def fill(names: list[str]) -> None:
    @push#(names)


def made(name: str) -> int:
    who = @Animal#(name)
    who.grow()
    return who.age


print(b, b, total("3"), @LOG#)
"#;

/// What the frontend says about the names of `main.py`, a line each.
fn facts_of_main(program: &Program) -> Vec<String> {
    let named = |ty: &Type| match ty {
        Type::Named { name, file, .. } => format!("{name} of {file}"),
        other => format!("{other:?}"),
    };
    let signature = |f: &Function| {
        let params: Vec<String> = (f.params.iter())
            .map(|p| format!("{}{}", if p.mutated { "mut " } else { "" }, p.name))
            .collect();
        format!("{}({}) raises {:?}", f.name, params.join(", "), f.raises)
    };
    let mut lines = Vec::new();
    for item in &program.module("main.py").unwrap().items {
        match item {
            Item::Class(c) => {
                let base = c.extends.as_ref().map(named).unwrap_or_default();
                lines.push(format!("{}: {base} {:?}", c.name, c.error_chain));
                for m in &c.methods {
                    let this = if m.mutates_this { "&mut self" } else { "&self" };
                    lines.push(format!("{this} {}", signature(&m.function)));
                }
            }
            Item::Function(f) => lines.push(signature(f)),
            Item::Const(c) => lines.push(format!("{} {:?} in order: {}", c.name, c.ty, c.in_order)),
            other => panic!("{other:?}"),
        }
    }
    lines
}

/// Issue #315: a name that `pkg/__init__.py` takes from another file and
/// hands on was looked for in `pkg/__init__.py` only. Nothing said so: the
/// class had no base of the program, the caller of a function that raises
/// had no `Result`, a value that asks was asked for at every read. However
/// the name comes, it is the one where it is defined.
#[test]
fn a_name_handed_on_by_another_module_is_the_defined_one() {
    let by_name = "from .animal import Animal, ZooError, LOG, parse, ask, push\n";
    let taken = "from zoo import Animal, ZooError, LOG, parse, ask, push\n";
    let renamed = "from .animal import Animal as Animal2, ZooError as ZooError2, LOG as LOG2\nfrom .animal import parse as parse2, ask as ask2, push as push2\n";
    let expected = [
        "Dog: Animal of zoo/animal.py []",
        "&mut self birthday() raises []",
        "Missing: ZooError of zoo/animal.py [\"Missing\", \"ZooError\", \"Exception\"]",
        "b String in order: true",
        "total(text) raises [\"ValueError\", \"ZooError\"]",
        "safe(text) raises [\"ValueError\"]",
        "note(mut who) raises []",
        "fill(mut names) raises []",
        "made(name) raises []",
    ];
    for (init, import, before, after) in [
        (
            "",
            "from zoo.animal import Animal, ZooError, LOG, parse, ask, push\n",
            "",
            "",
        ),
        (by_name, taken, "", ""),
        ("from .animal import *\n", taken, "", ""),
        (by_name, "from zoo import *\n", "", ""),
        ("from .animal import *\n", "from zoo import *\n", "", ""),
        (by_name, "import zoo\n", "zoo.", ""),
        ("", "import zoo.animal\n", "zoo.animal.", ""),
        ("", "import zoo.animal as pets\n", "pets.", ""),
        (
            "from . import animal\n",
            "from zoo import animal\n",
            "animal.",
            "",
        ),
        (
            "from . import animal\n",
            "import zoo as park\n",
            "park.animal.",
            "",
        ),
        (
            renamed,
            "from zoo import Animal2, ZooError2, LOG2, parse2, ask2, push2\n",
            "",
            "2",
        ),
    ] {
        let uses = ZOO_USES.replace('@', before).replace('#', after);
        let program = program_of(&[
            ("zoo/__init__.py", init),
            ("zoo/animal.py", ANIMAL),
            ("main.py", &format!("{import}{uses}")),
        ]);
        assert_eq!(facts_of_main(&program), expected, "{init}{import}");
        // `note` changes the list, so it is no constant.
        match program.item("zoo/animal.py", "LOG") {
            Some(Item::Const(log)) => assert!(log.mutated, "{init}{import}"),
            other => panic!("{other:?}"),
        }
    }
}

/// What the modules of a program import from each other: the file, and
/// each name with the one it has there.
fn project_imports(program: &Program, file: &str) -> Vec<String> {
    let imports = &program.module(file).unwrap().imports;
    let line = |i: &rustport::ir::Import| {
        let names = i.names.iter().map(|n| format!(" {}={}", n.name, n.alias));
        Some(format!(
            "{}:{}",
            i.file.as_ref()?,
            names.collect::<String>()
        ))
    };
    imports.iter().filter_map(line).collect()
}

/// Issue #315: the skeleton writes a `use` per name and module, so a name
/// that comes through others is listed under the file that defines it, and
/// one that two imports bind only once: Rust refuses the second.
#[test]
fn imports_name_the_file_that_defines_and_each_name_once() {
    let zoo = |init: &str, main: &str| {
        let program = program_of(&[
            ("zoo/__init__.py", init),
            ("zoo/one.py", "from .animal import *\n"),
            ("zoo/animal.py", ANIMAL),
            ("main.py", main),
        ]);
        assert!(
            (program.unsupported.iter()).all(|u| u.construct == "star import"),
            "{:?}",
            program.unsupported
        );
        project_imports(&program, "main.py")
    };
    // Two steps, the second a star.
    assert_eq!(
        zoo(
            "from .one import parse as read\n",
            "from zoo import read\n\nprint(read(\"1\"))\n"
        ),
        ["zoo/__init__.py:", "zoo/animal.py: parse=read"]
    );
    // The same name from the package and from its file.
    assert_eq!(
        zoo(
            "from .animal import ask, parse\n",
            "from zoo import ask, parse\nfrom zoo.animal import parse, parse as read\n\nprint(parse(ask()), read(\"1\"))\n"
        ),
        [
            "zoo/__init__.py:",
            "zoo/animal.py: ask=ask",
            "zoo/animal.py: parse=parse parse=read"
        ]
    );
    // Of a star, what the file uses.
    assert_eq!(
        zoo(
            "from .one import *\n",
            "from zoo import *\n\nprint(parse(ask()))\n"
        ),
        ["zoo/__init__.py:", "zoo/animal.py: ask=ask parse=parse"]
    );
    // A name the package defines itself stays its own.
    assert_eq!(
        zoo(
            "from .animal import ask\n\n\ndef parse(text: str) -> int:\n    return 1\n",
            "from zoo import ask, parse\n\nprint(parse(ask()))\n"
        ),
        ["zoo/__init__.py: parse=parse", "zoo/animal.py: ask=ask"]
    );
}

/// Issue #315: two modules that take a name from each other define it
/// nowhere. The frontend ends, and the name that is defined is found.
#[test]
fn names_handed_on_in_a_circle_end() {
    let program = program_of(&[
        ("a.py", "from b import x\nfrom b import y\n"),
        (
            "b.py",
            "from a import x\nfrom a import *\n\n\ndef y() -> str:\n    return input()\n",
        ),
        ("main.py", "from a import x, y\n\nv = y()\nprint(v, v, x)\n"),
    ]);
    assert_eq!(facts_of_main(&program), ["v String in order: true"]);
}

/// Issue #315: a class attribute that is changed through a name another
/// module hands on is state, as with the class's own name.
#[test]
fn class_state_is_found_through_a_name_handed_on() {
    let dog = "class Dog:\n    made = 0\n";
    for (init, import, class_name) in [
        ("", "from zoo.dog import Dog\n", "Dog"),
        ("from .dog import Dog\n", "from zoo import Dog\n", "Dog"),
        ("from .dog import *\n", "from zoo import *\n", "Dog"),
        (
            "from .dog import Dog as Hound\n",
            "from zoo import Hound\n",
            "Hound",
        ),
    ] {
        let main = format!(
            "{import}\n\ndef go() -> int:\n    {class_name}.made += 1\n    return {class_name}.made\n\n\nprint(go(), go())\n"
        );
        let program = program_of(&[
            ("zoo/__init__.py", init),
            ("zoo/dog.py", dog),
            ("main.py", &main),
        ]);
        let made = &class(&program, "zoo/dog.py", "Dog").fields[0];
        assert_eq!(
            (made.name.as_str(), made.is_static, made.mutated),
            ("made", true, true),
            "{init}{import}"
        );
        assert!(
            (program.unsupported.iter()).all(|u| u.construct == "star import"),
            "{:?}",
            program.unsupported
        );
    }
}

/// Issue #205: a type variable that comes through another module was a name
/// without a meaning, so the class had no type parameter.
#[test]
fn a_type_variable_handed_on_is_a_type_parameter() {
    let program = program_of(&[
        ("pkg/__init__.py", "from .kinds import T\n"),
        (
            "pkg/kinds.py",
            "from typing import TypeVar\n\nT = TypeVar(\"T\")\n",
        ),
        (
            "main.py",
            "from typing import Generic\n\nfrom pkg import T\n\n\nclass Stack(Generic[T]):\n    def __init__(self, first: T) -> None:\n        self.first = first\n\n    def top(self) -> T:\n        return self.first\n\n\nprint(Stack(1).top())\n",
        ),
    ]);
    let stack = class(&program, "main.py", "Stack");
    let t = Type::TypeParam { name: "T".into() };
    assert_eq!(stack.type_params, ["T"]);
    assert_eq!(
        (&stack.fields[0].ty, &method(stack, "top").returns),
        (&t, &t)
    );
}

/// Issue #315: a base class whose name is a value of another file was
/// written as a class of that file, which declares none. It is a base the
/// rules do not know, as `class B(made(1))` is.
#[test]
fn a_base_class_that_is_a_value_is_not_a_declared_one() {
    let base = "def made():\n    class A:\n        pass\n    return A\n\n\nBase = made()\n";
    let program = program_of(&[
        ("base.py", base),
        (
            "main.py",
            "from base import Base\n\n\nclass Dog(Base):\n    pass\n",
        ),
    ]);
    assert_eq!(
        class(&program, "main.py", "Dog").extends,
        Some(Type::Other {
            text: "Base".into()
        })
    );
}

/// Issue #315: a module value whose first value asks is asked for once, at
/// its place. The question was not found in a method of the base class, in
/// what `cls()` and `type(self)()` make, and in the method a derived class
/// has in place of the base's. A number a class gives out was.
#[test]
fn a_value_that_asks_through_a_class_keeps_its_place() {
    let asks = "class Base:\n    def ask(self) -> str:\n        return input()\n\n    def still(self) -> str:\n        return \"\"\n\n\n";
    let kit = "class Kit:\n    def __init__(self) -> None:\n        self.n = input()\n\n    @classmethod\n    def make(cls) -> \"Kit\":\n        return cls()\n\n    def again(self) -> \"Kit\":\n        return type(self)()\n\n    def twin(self) -> \"Kit\":\n        return self.__class__()\n\n    def me(self) -> \"Kit\":\n        return self\n\n\n";
    let ids = "import itertools\n\n\nclass Dog:\n    ids = itertools.count(1)\n\n    def __init__(self) -> None:\n        self.n = next(self.ids)\n\n\nclass Pup(Dog):\n    pass\n\n\n";
    let over = "class Base:\n    def __init__(self) -> None:\n        self.n = self.first()\n\n    def first(self) -> str:\n        return \"\"\n\n\nclass Card(Base):\n    def first(self) -> str:\n        return input()\n\n\n";
    for (text, expected) in [
        (
            format!(
                "{asks}class Card(Base):\n    def __init__(self) -> None:\n        self.n = self.ask()\n\n\nclass Plain(Base):\n    def __init__(self) -> None:\n        self.n = self.still()\n\n\nA = Card()\nB = Plain()\nprint(A.n, A.n, B.n)\n"
            ),
            vec![("A", true), ("B", false)],
        ),
        (
            format!(
                "{kit}A = Kit.make()\nB = A.again()\nC = A.twin()\nprint(A.n, A.n, B.n, C.n)\n"
            ),
            vec![("A", true), ("B", true), ("C", true)],
        ),
        (
            format!("{ids}A = Dog()\nB = Pup()\nprint(B.n, A.n, A.n)\n"),
            vec![("A", true), ("B", true)],
        ),
        (
            format!("{over}A = Card()\nprint(A.n, A.n)\n"),
            vec![("A", true)],
        ),
    ] {
        let program = program_of(&[("main.py", &text)]);
        let found: Vec<(&str, bool)> = (constants(&program).iter())
            .map(|c| (c.name.as_str(), c.in_order))
            .collect();
        assert_eq!(found, expected, "{text}");
        assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    }
}

/// Issue #315: the names of a module are followed once each. A chain of
/// modules each of which hands on the name of the next, and a program whose
/// names go around in a circle, cost their number; a chain of 1,000 ended
/// the frontend before (Python's recursion limit).
#[test]
fn long_chains_of_handed_on_names_read_in_time() {
    let chain = |n: usize| -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = (0..n)
            .map(|i| (format!("m{i}.py"), format!("from m{} import ask\n", i + 1)))
            .collect();
        files.push((
            format!("m{n}.py"),
            "def ask() -> str:\n    return input()\n".into(),
        ));
        files.push((
            "main.py".into(),
            "from m0 import ask\n\nv = ask()\nprint(v, v)\n".into(),
        ));
        files
    };
    let circle = |n: usize| -> Vec<(String, String)> {
        let side = |other: &str, at: usize| -> String {
            (0..n)
                .map(|i| format!("from {other} import n{} as n{i}\n", (i + at) % n))
                .collect()
        };
        vec![
            ("a.py".into(), side("b", 0)),
            ("b.py".into(), side("a", 1)),
            (
                "main.py".into(),
                "from a import n0\n\nv = input()\nprint(v, v, n0)\n".into(),
            ),
        ]
    };
    type Files<'a> = &'a dyn Fn(usize) -> Vec<(String, String)>;
    for (what, n, files) in [
        ("chain", 600usize, &chain as Files),
        ("circle", 1000, &circle),
    ] {
        let mut took = Vec::new();
        for n in [n, 4 * n] {
            let files = files(n);
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(f, t)| (f.as_str(), t.as_str()))
                .collect();
            let dir = tempfile::tempdir().unwrap();
            for (name, text) in files {
                fs::write(dir.path().join(name), text).unwrap();
            }
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = std::time::Instant::now();
                let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
                fastest = fastest.min(started.elapsed().as_secs_f64());
                assert_eq!(
                    facts_of_main(&program),
                    ["v String in order: true"],
                    "{what} {n}"
                );
            }
            took.push(fastest);
        }
        // Four times the names: twice as long as their number would take, and
        // a second for the start of the frontend.
        assert!(
            took[1] < 8.0 * took[0] + 1.0,
            "{what}: {:.2}s, then {:.2}s",
            took[0],
            took[1]
        );
    }
}

/// Issue #315: of two functions, classes or values of one name the later
/// one was dropped or both were written, and the reader refused the whole
/// program with a message about the frontend. The last stays, with a mark
/// that stops the conversion.
#[test]
fn a_name_a_module_defines_twice_is_marked() {
    let twice = |text: &str| {
        let program = program_of(&[("main.py", text)]);
        let marks: Vec<(u32, String)> = (program.unsupported.iter())
            .map(|u| (u.line, u.construct.clone()))
            .collect();
        (marks, facts_of_main(&program))
    };
    let mark = |line: u32, name: &str| {
        let construct = format!("{} ({name})", rustport::ir::NAME_DEFINED_TWICE);
        (line, construct)
    };
    assert_eq!(
        twice(
            "def size(x: int) -> int:\n    return x\n\n\ndef size(x: int, y: int) -> int:\n    return x + y\n\n\nclass B:\n    pass\n\n\nclass B:\n    def go(self) -> int:\n        return size(1, 2)\n\n\nprint(B().go())\n"
        ),
        (
            vec![mark(5, "size"), mark(13, "B")],
            vec![
                "size(x, y) raises []".to_string(),
                "B:  []".to_string(),
                "&self go() raises []".to_string(),
            ]
        )
    );
    // `@overload` only says types; the function is the one with the body.
    let (marks, facts) = twice(
        "from typing import overload\n\n\n@overload\ndef pick(x: int) -> int: ...\n@overload\ndef pick(x: str) -> str: ...\ndef pick(x):\n    return x\n\n\nprint(pick(1))\n",
    );
    let overloads: Vec<&str> = marks.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(overloads, ["decorator overload"; 2]);
    assert_eq!(facts, ["pick(x) raises []"]);
    // One name each, a method of the same name and a name of a function.
    assert_eq!(
        twice(
            "class B:\n    def size(self) -> int:\n        return 1\n\n\ndef size(x: int) -> int:\n    B = x\n    return B\n\n\nprint(B().size(), size(1))\n"
        )
        .0,
        []
    );
}

/// Issue #347: `self._items = {}` says nothing of what it holds, so
/// `self._items[name].finish()` took `&self`, and the object was changed in
/// a copy. A method that the program defines and that changes its object
/// changes the one it is called on, whose class is not known, too; so does
/// one called on what a method or `min` gives. A method that changes
/// nothing, or that only the standard library has, does not.
#[test]
fn a_method_that_changes_an_object_of_an_unknown_class_changes_its_owner() {
    let program = program_of(&[(
        "main.py",
        r#"class Item:
    def __init__(self) -> None:
        self.n = 0
        self.tags = []

    def finish(self) -> None:
        self.n += 1

    def label(self) -> str:
        return str(self.n)


class Store:
    def __init__(self) -> None:
        self._items = {}
        self.rows: list[Item] = []

    def find(self, name: str) -> Item:
        return self._items[name]

    def by_key(self, name: str) -> None:
        self._items[name].finish()

    def by_get(self, name: str) -> None:
        self._items.get(name).finish()

    def each(self) -> None:
        for item in self._items.values():
            item.finish()

    def found(self, name: str) -> None:
        self.find(name).finish()

    def found_first(self, name: str) -> None:
        item = self.find(name)
        item.finish()

    def tagged(self, name: str) -> None:
        self.find(name).tags.append("a")

    def least(self) -> None:
        min(self.rows, key=lambda r: r.n).finish()

    def first(self) -> None:
        next(r for r in self.rows if r.n).finish()

    def shown(self, name: str) -> str:
        return self._items[name].label() + self.find(name).label()

    def text(self, name: str) -> str:
        return self._items[name].strip().upper()

    def fresh(self) -> int:
        item = Item()
        item.finish()
        return item.n


def outside(store: Store) -> None:
    store.find("a").finish()


def given(item) -> None:
    item.finish()


def named(store: Store) -> str:
    return store.find("a").label()


s = Store()
print(s.fresh())
"#,
    )]);
    let store = class(&program, "main.py", "Store");
    let changing: Vec<&str> = (store.methods.iter())
        .filter(|m| m.mutates_this)
        .map(|m| m.function.name.as_str())
        .collect();
    assert_eq!(
        changing,
        [
            "by_key",
            "by_get",
            "each",
            "found",
            "found_first",
            "tagged",
            "least",
            "first"
        ]
    );
    for (name, mutated) in [("outside", true), ("given", true), ("named", false)] {
        let f = function(&program, "main.py", name);
        assert_eq!(f.params[0].mutated, mutated, "{name}");
    }
}

/// Issue #347: the rule goes by the name of the method, so it holds only
/// where the class is not known. An object of a known class whose method of
/// that name changes nothing is not changed.
#[test]
fn a_known_class_is_asked_for_its_own_method() {
    let program = program_of(&[(
        "main.py",
        "class Pen:\n    def __init__(self) -> None:\n        self.ink = 9\n\n    def draw(self) -> int:\n        self.ink -= 1\n        return self.ink\n\n\nclass Stamp:\n    def draw(self) -> int:\n        return 1\n\n\nclass Case:\n    def __init__(self) -> None:\n        self.pens: list[Pen] = []\n        self.stamps: list[Stamp] = []\n        self.loose = []\n\n    def pen(self) -> int:\n        return self.pens[0].draw()\n\n    def stamp(self) -> int:\n        return self.stamps[0].draw()\n\n    def any(self) -> int:\n        return self.loose[0].draw()\n\n\nprint(Case())\n",
    )]);
    let case = class(&program, "main.py", "Case");
    let changes: Vec<(&str, bool)> = (case.methods.iter())
        .map(|m| (m.function.name.as_str(), m.mutates_this))
        .collect();
    assert_eq!(changes, [("pen", true), ("stamp", false), ("any", true)]);
}

/// The `outside_uses` of a program, a line each.
fn uses_of(files: &[(&str, &str)], entry: Option<&str>) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::write(dir.path().join(name), text).unwrap();
    }
    let program =
        frontend::extract_py_from(dir.path(), None, entry).unwrap_or_else(|e| panic!("{e:?}"));
    let line =
        |u: &rustport::ir::OutsideUse| format!("{:?} {} {}:{}", u.kind, u.name, u.file, u.line);
    program.outside_uses.iter().map(line).collect()
}

/// Issue #229: a program that gives a name of a standard module or a
/// built-in function another value reads its own value from there on, and
/// the runtime has the standard one. It stops where the value is given.
/// Where Python looks for modules has no meaning in Rust, and a name of the
/// program's own is no standard module.
#[test]
fn a_standard_name_given_another_value_stops() {
    let own = "def own(*args: object) -> str:\n    return \"\"\n\n\n";
    for (import, statement, expected) in [
        ("import json", "json.dumps = own", Some("json.dumps = ..")),
        ("import json as j", "j.dumps = own", Some("json.dumps = ..")),
        (
            "import json",
            "setattr(json, \"dumps\", own)",
            Some("json.dumps = .."),
        ),
        ("import json", "del json.dumps", Some("del json.dumps")),
        (
            "import json",
            "delattr(json, \"dumps\")",
            Some("del json.dumps"),
        ),
        (
            "import string",
            "string.digits += \"a\"",
            Some("string.digits = .."),
        ),
        ("import sys", "sys.argv = [\"a\"]", Some("sys.argv = ..")),
        ("import sys", "sys.path = [\"a\"]", None),
        ("import sys", "sys.dont_write_bytecode = True", None),
        ("import shapes", "shapes.SIDE = 5", None),
        (
            "import builtins",
            "builtins.print = own",
            Some("builtins.print = .."),
        ),
        (
            "import json",
            "def put(json: object) -> None:\n    json.dumps = own",
            None,
        ),
    ] {
        let main = format!("{import}\n\n\n{own}{statement}\nprint(1)\n");
        let files = [("main.py", main.as_str()), ("shapes.py", "SIDE = 1\n")];
        let found = uses_of(&files, Some("main.py"));
        let expected: Vec<String> = (expected.iter())
            .map(|name| format!("Construct {name} main.py:8"))
            .collect();
        assert_eq!(found, expected, "{import}\n{statement}");
    }
}

/// Issue #237: a function handed over as `partial(rank)` is called where
/// `rank` would be, so its caller raises what it raises. One that raises
/// and makes the values of a `defaultdict` raises at a read of the table,
/// which the runtime's cannot: the conversion stops there.
#[test]
fn a_function_handed_over_in_a_wrapper_raises() {
    let start = "from collections import defaultdict\nfrom functools import partial\n\n\ndef rank(text: str) -> int:\n    if not text:\n        raise KeyError(text)\n    return 1\n\n\ndef size(text: str) -> int:\n    return len(text)\n\n\ndef make() -> int:\n    raise KeyError(\"none\")\n\n\ndef zero() -> int:\n    return 0\n\n\n";
    let program = program_of(&[(
        "main.py",
        &format!(
            "{start}def ranks(xs: list[str]) -> list[int]:\n    return list(map(partial(rank), xs))\n\n\ndef ordered(xs: list[str]) -> list[str]:\n    return sorted(xs, key=partial(rank))\n\n\ndef sizes(xs: list[str]) -> list[int]:\n    return list(map(partial(size), xs))\n\n\nprint(ranks([]), ordered([]), sizes([]))\n"
        ),
    )]);
    for (name, raises) in [
        ("ranks", &["KeyError"][..]),
        ("ordered", &["KeyError"]),
        ("sizes", &[]),
    ] {
        assert_eq!(function(&program, "main.py", name).raises, raises, "{name}");
    }
    let stops = |maker: &str| {
        let text = format!(
            "{start}def table() -> dict[str, int]:\n    return defaultdict({maker})\n\n\nprint(table()[\"a\"])\n"
        );
        uses_of(&[("main.py", &text)], None)
    };
    assert_eq!(stops("make"), ["Construct defaultdict(make) main.py:24"]);
    for maker in ["zero", "int", "lambda: 0"] {
        assert_eq!(stops(maker), [] as [&str; 0], "{maker}");
    }
}

/// Issue #205: `NamedTuple(made(), ..)` calls `made`, and `namedtuple` may
/// be a function of the program: both were read as the standard one. The
/// first parameter of a method is its `self` also before a `/`. A default
/// `None` that no run took left the field without it.
#[test]
fn a_named_tuple_call_that_is_another_one_keeps_its_base() {
    let program = program_of(&[(
        "main.py",
        r#"from collections import namedtuple
from typing import NamedTuple


def made() -> str:
    print("made")
    return "A"


class A(NamedTuple(made(), [("x", int)])):
    pass


class B(NamedTuple("B", [("x", int)])):
    def put(self, /, n: int) -> int:
        return self.x + n


class C(NamedTuple("C", [("x", int)])):
    def put(self, /, n: int) -> None:
        self.kept = n


print(A(1), B(1).put(2), C(1))
"#,
    )]);
    let fields = |name: &str| -> Vec<&str> {
        let fields = &class(&program, "main.py", name).fields;
        fields.iter().map(|f| f.name.as_str()).collect()
    };
    assert_eq!(fields("A"), [] as [&str; 0]);
    assert_eq!(fields("B"), ["x"]);
    assert!(!class(&program, "main.py", "C").named_tuple);
    let own = "from collections import namedtuple\n\n\ndef namedtuple(name: str, fields: str) -> type:\n    return object\n\n\nclass P(namedtuple(\"P\", \"x y\")):\n    pass\n\n\nprint(P())\n";
    let program = program_of(&[("main.py", own)]);
    let p = class(&program, "main.py", "P");
    assert!(!p.named_tuple && p.fields.is_empty(), "{p:?}");
}

/// Issue #205: see above.
#[test]
fn a_default_none_that_no_run_took_stays_in_the_field() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.py"),
        "from collections import namedtuple\n\n\nclass P(namedtuple(\"P\", [\"x\", \"y\", \"z\"], defaults=(None, 0))):\n    pass\n\n\nprint(P(1, 2))\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {},
            "classes": {"main.py:P": {"x": ["int"], "y": ["int"], "z": ["int"]}}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(dir.path(), Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let fields: Vec<&Type> = (class(&program, "main.py", "P").fields.iter())
        .map(|f| &f.ty)
        .collect();
    let or_null = Type::Union {
        types: vec![Type::Int, Type::Null],
    };
    assert_eq!(fields, [&Type::Int, &or_null, &Type::Int]);
}

/// What each function of `main.py` changes and raises, and what the program
/// says of it in a comment on its `def` line: `def put(self, xs):  # &mut
/// self, mut xs, KeyError`. Every one but `__init__` has the comment.
fn effects(source: &str) -> (Vec<String>, Vec<String>) {
    let program = program_of(&[("main.py", source)]);
    let line = |mutates_this: bool, f: &Function| {
        let mut said: Vec<String> = Vec::new();
        said.extend(mutates_this.then(|| "&mut self".to_string()));
        said.extend(
            (f.params.iter())
                .filter(|p| p.mutated)
                .map(|p| format!("mut {}", p.name)),
        );
        said.extend(f.raises.iter().cloned());
        format!("{}: {}", f.name, said.join(", "))
    };
    let mut found = Vec::new();
    for item in &program.module("main.py").unwrap().items {
        match item {
            Item::Class(c) => {
                found.extend((c.methods.iter()).map(|m| line(m.mutates_this, &m.function)));
            }
            Item::Function(f) => found.push(line(false, f)),
            _ => {}
        }
    }
    let expected = (source.lines())
        .filter_map(|l| {
            let (head, said) = l.trim_start().strip_prefix("def ")?.split_once("  #")?;
            Some(format!("{}: {}", head.split('(').next()?, said.trim()))
        })
        .collect();
    (found, expected)
}

/// Issue #368: what a method raises was counted for a call on `self` or on a
/// name, not on an element or on what a method gives back: its caller had no
/// `Result`, and nothing said so.
const ELEMENTS_THAT_RAISE: &str = r#"class Dog:
    def __init__(self, n: int) -> None:
        self.n = n

    def sell(self, k: int) -> None:  # &mut self, ValueError
        if k > self.n:
            raise ValueError("sold out")
        self.n -= k

    def label(self) -> str:  #
        return str(self.n)


class Cat:
    def __init__(self) -> None:
        self.sold = False

    def sell(self, k: int) -> None:  # &mut self, KeyError
        if self.sold:
            raise KeyError("sold")
        self.sold = True


class Shop:
    def __init__(self) -> None:
        self.rows: list[Dog] = []
        self.by: dict[str, Dog] = {}
        self.both: list[Dog | Cat] = []
        self.plain = []
        self.named = {}

    def find(self, i: int) -> Dog:  #
        return self.rows[i]

    def look(self, i: int):  #
        return self.rows[i]

    def by_index(self) -> None:  # &mut self, ValueError
        self.rows[0].sell(1)

    def by_key(self) -> None:  # &mut self, ValueError
        self.by["a"].sell(1)

    def by_get(self) -> None:  # &mut self, ValueError
        self.by.get("a").sell(1)

    def found(self) -> None:  # &mut self, ValueError
        self.find(0).sell(1)

    def looked(self) -> None:  # &mut self, KeyError, ValueError
        self.look(0).sell(1)

    def unknown(self) -> None:  # &mut self, KeyError, ValueError
        self.plain[0].sell(1)

    def unknown_key(self) -> None:  # &mut self, KeyError, ValueError
        self.named["a"].sell(1)

    def either(self) -> None:  # &mut self, KeyError, ValueError
        self.both[0].sell(1)

    def least(self) -> None:  # &mut self, KeyError, ValueError
        min(self.rows, key=str).sell(1)

    def or_new(self) -> None:  # &mut self, ValueError
        (self.rows[0] or Dog(1)).sell(1)

    def new(self) -> None:  # ValueError
        Dog(1).sell(1)

    def caught(self) -> None:  # &mut self
        try:
            self.rows[0].sell(1)
        except ValueError:
            print("none left")

    def labels(self) -> str:  #
        return self.rows[0].label() + self.find(0).label()


class Late(Shop):
    def twice(self) -> None:  # &mut self, ValueError
        super().by_index()
        super().by_index()


print(Late().labels())
"#;

#[test]
fn a_method_of_an_element_raises_in_its_caller() {
    let (found, expected) = effects(ELEMENTS_THAT_RAISE);
    assert_eq!(expected.len(), 19);
    assert_eq!(found, expected);
}

/// Issue #369: a container changed by the name of its type, and a list that
/// is a new one after one branch only. A list is the caller's own again only
/// where every way to the change made a new one.
const CONTAINERS_CHANGED: &str = r#"from collections import deque


class Stack:
    def __init__(self) -> None:
        self.items: list[int] = []
        self.keys: dict[str, list[int]] = {}

    def push(self, x: int) -> None:  # &mut self
        list.append(self.items, x)

    def put(self, key: str, x: int) -> None:  # &mut self
        dict.setdefault(self.keys, key, []).append(x)

    def filed(self, more: bool) -> list[int]:  # &mut self
        items = self.items
        if more:
            items = list(items)
        items.append(1)
        return items


def by_type(xs: list[int]) -> None:  # mut xs
    list.append(xs, 1)


def by_key(table: dict[str, int]) -> None:  # mut table
    dict.__setitem__(table, "a", 1)


def by_deque(xs) -> None:  # mut xs
    deque.append(xs, 1)


def by_class(s: Stack) -> None:  # mut s
    Stack.push(s, 1)


def taken_out(xs: list[int]) -> None:  # mut xs, ValueError
    list.remove(xs, 1)


def read(xs: list[int]) -> int:  # ValueError
    return list.index(xs, 1)


def own_name(list, xs) -> None:  # mut list
    list.append(xs)


def one_branch(files: list[str], n: int) -> None:  # mut files
    if n:
        files = list(files)
    files.append("a")


def every_branch(files: list[str], n: int) -> None:  #
    if n:
        files = list(files)
    else:
        files = files[:]
    files.append("a")


def branch_that_ends(files: list[str], n: int) -> None:  # mut files
    if n:
        files = list(files)
        files.append("b")
        return
    files.append("a")


def after_an_end(files: list[str], n: int) -> None:  #
    if not n:
        return
    files = list(files)
    files.append("a")


def one_case(files: list[str], n: int) -> None:  # mut files
    match n:
        case 1:
            files = list(files)
        case 2:
            print(n)
    files.append("a")


def in_a_loop(files: list[str], more: list[str]) -> None:  # mut files
    for each in more:
        files = files + [each]
    files.append("a")


def in_a_try(files: list[str], n: int) -> None:  # mut files
    try:
        n = int("a")
        files = list(files)
    except ValueError:
        n = 0
    files.append("a")


def picked(a: list[int], b: list[int], n: int) -> None:  # mut a, mut b
    xs = a if n else b
    xs.append(1)


print(Stack())
"#;

#[test]
fn a_container_changed_by_its_type_or_after_one_branch_is_changed() {
    let (found, expected) = effects(CONTAINERS_CHANGED);
    assert_eq!(expected.len(), 18);
    assert_eq!(found, expected);
}

/// A chain of `elif` and a sum are as long as the program makes them: 600 of
/// each are read, and every arm counts. An arm that ends in a `return` or a
/// `raise` leaves nothing, also one inside an `elif`; a test that may not
/// run leaves what was there before.
#[test]
fn a_long_chain_of_branches_is_read() {
    let arms = |first: &str| -> String {
        let more: String = (0..600)
            .map(|i| format!("    elif k == {i}:\n        out = list(rows)\n"))
            .collect();
        format!(
            "def go(rows, k):\n    if k < 0:\n        {first}\n{more}    else:\n        raise KeyError(k)\n    out.append(1)\n"
        )
    };
    let sum = format!(
        "def go(rows, more, k):\n    (more{} + rows)[0].append(1)\n",
        " + [[]]".repeat(600)
    );
    let one_of: String = (0..600)
        .map(|i| format!("list(rows) if k == {i} else "))
        .collect();
    for (code, expected) in [
        (arms("out = rows"), "go(mut rows, k)"),
        (arms("out = []"), "go(rows, k)"),
        (sum, "go(mut rows, mut more, k)"),
        (
            format!("def go(rows, k):\n    out = {one_of}rows\n    out.append(1)\n"),
            "go(mut rows, k)",
        ),
        (
            "def go(rows, k):\n    if k < 0:\n        rows = list(rows)\n    elif k == 0:\n        return\n    elif k == 1:\n        raise KeyError(k)\n    else:\n        return\n    rows.append(1)\n".to_string(),
            "go(rows, k)",
        ),
        (
            "def go(rows, k):\n    if k < 0:\n        print(k)\n    elif (rows := list(rows)) == [k]:\n        print(k)\n    rows.append(1)\n".to_string(),
            "go(mut rows, k)",
        ),
    ] {
        let program = program_of(&[("main.py", &code)]);
        let facts = facts_of_main(&program);
        let (signature, _) = facts[0].split_once(" raises").unwrap();
        assert_eq!(signature, expected, "{}", &code[..60]);
    }
}

/// Issue #369: what a function gives back may be a part of what it is given.
/// A change of that is a change of the argument; one of a value the function
/// made is not.
const PARTS_GIVEN_BACK: &str = r#"class Row:
    def __init__(self, n: int) -> None:
        self.n = n

    def finish(self) -> None:  # &mut self
        self.n += 1

    def to_dict(self):  #
        return {"n": self.n}


TASKS = [{"id": 1, "done": False}]
OTHER = [{"id": 1, "done": False}]


def find(tasks, i):  #
    for task in tasks:
        if task["id"] == i:
            return task
    return None


def pick(rows: list[Row], i: int) -> Row:  #
    return rows[i]


def copied(rows):  #
    return list(rows)


def handed(rows: list[Row]) -> Row:  #
    return pick(rows, 0)


def fill(rows: list[int], n: int = 0) -> None:  # mut rows
    rows.append(n)


def done(tasks, i) -> None:  # mut tasks
    find(tasks, i)["done"] = True


def done_later(tasks, i) -> None:  # mut tasks
    task = find(tasks, i)
    if task:
        task["done"] = True


def done_first() -> None:  #
    find(TASKS, 1)["done"] = True


def seen_first() -> bool:  #
    return find(OTHER, 1)["done"]


def finish_first(rows: list[Row]) -> None:  # mut rows
    pick(rows, 0).finish()


def finish_handed(rows: list[Row]) -> None:  # mut rows
    handed(rows).finish()


def add_to_a_copy(rows) -> None:  #
    copied(rows).append(1)


def finish_in_a_copy(rows: list[Row]) -> None:  # mut rows
    copied(rows)[0].finish()


def total(row: Row):  #
    found = row.to_dict()
    found["total"] = 2
    return found


def by_keyword(xs: list[int], ys: list[int]) -> None:  # mut ys
    fill(n=len(xs), rows=ys)


def named_there(rows: list[Row]) -> None:  # mut rows
    if row := rows[0]:
        row.finish()


def in_pairs(a: list[int], b: list[int]) -> None:  # mut b
    x, y = a[0], b
    y.append(x)


def a_slice(rows: list[Row]) -> None:  #
    part = rows[:]
    part.append(Row(1))


class Shop:
    def __init__(self) -> None:
        self.rows: list[Row] = []

    def finish(self) -> None:  # &mut self
        pick(self.rows, 0).finish()

    def totals(self):  #
        found = [row.to_dict() for row in self.rows]
        found.append({})
        return found


print(TASKS, OTHER, Shop())
"#;

#[test]
fn a_change_of_what_a_function_gives_back_changes_the_argument() {
    let (found, expected) = effects(PARTS_GIVEN_BACK);
    assert_eq!(expected.len(), 22);
    assert_eq!(found, expected);
    let program = program_of(&[("main.py", PARTS_GIVEN_BACK)]);
    let changed: Vec<(&str, bool)> = (constants(&program).iter())
        .map(|c| (c.name.as_str(), c.mutated))
        .collect();
    assert_eq!(changed, [("TASKS", true), ("OTHER", false)]);
}

/// Issue #315: `s = sys` gives the module another name, and `s.stdout = ..`
/// changes the same `sys.stdout`. A variable of another function, a
/// parameter and an object of the program with that name are not the module.
#[test]
fn a_standard_name_changed_through_a_variable_stops() {
    let start = "import io\nimport json\nimport sys\n\n\nclass Own:\n    stdout = 0\n\n\n";
    for (code, expected) in [
        (
            "s = sys\ns.stdout = io.StringIO()",
            Some("sys.stdout = .. main.py:11"),
        ),
        (
            "s = sys\nt = s\nt.stdout = io.StringIO()",
            Some("sys.stdout = .. main.py:12"),
        ),
        (
            "s = sys\nsetattr(s, \"stdout\", io.StringIO())",
            Some("sys.stdout = .. main.py:11"),
        ),
        ("j = json\ndel j.dumps", Some("del json.dumps main.py:11")),
        (
            "s, j = sys, json\nj.dumps = str",
            Some("json.dumps = .. main.py:11"),
        ),
        (
            "out = sys.stdout\nout.write = print",
            Some("sys.stdout.write = .. main.py:11"),
        ),
        (
            "s = sys\n\n\ndef quiet() -> None:\n    s.stdout = io.StringIO()\n\n\nquiet()",
            Some("sys.stdout = .. main.py:14"),
        ),
        (
            "def quiet() -> None:\n    s = sys\n    s.stdout = io.StringIO()\n\n\nquiet()",
            Some("sys.stdout = .. main.py:12"),
        ),
        ("s = sys\nprint(s.argv)", None),
        ("s = sys\ns.path = [\"a\"]", None),
        ("s = Own()\ns.stdout = 1", None),
        (
            "s = sys\n\n\ndef own(s: Own) -> None:\n    s.stdout = 1\n\n\nown(Own())",
            None,
        ),
        (
            "def name() -> str:\n    s = sys\n    return s.argv[0]\n\n\ndef own() -> None:\n    s = Own()\n    s.stdout = 1\n\n\nown()\nprint(name())",
            None,
        ),
    ] {
        let found = uses_of(&[("main.py", &format!("{start}{code}\nprint(1)\n"))], None);
        let expected: Vec<String> = expected.iter().map(|e| format!("Construct {e}")).collect();
        assert_eq!(found, expected, "{code}");
    }
}

/// Issue #372: a chain of 900 names is read as one of three is, and so is a
/// store to its end, by another name of the module and through a module of
/// the project too. From about 500 names on it was a `RecursionError`.
#[test]
fn a_long_attribute_chain_is_read() {
    let util = ("util.py", "import os\n");
    for (start, root, end, line) in [
        ("import os\nx = ", "os", "", 1),
        (
            "import os\n\n\ndef f():\n    return ",
            "os",
            "()\n\n\nf()",
            1,
        ),
        ("import os\n", "os", " = 1", 1),
        ("import os\no = os\n", "o", " = 1", 1),
        ("import util\n", "util.os", " = 1", 0),
    ] {
        let read = |depth: usize| -> (Vec<String>, Vec<(u32, OutsideKind, String)>) {
            let names: String = (0..depth).map(|i| format!(".a{}", i % 7)).collect();
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(util.0), util.1).unwrap();
            fs::write(
                dir.path().join("main.py"),
                format!("{start}{root}{names}{end}\n"),
            )
            .unwrap();
            let program = extract_py(dir.path(), None).unwrap_or_else(|e| panic!("{e:?}"));
            let marks = program.unsupported.iter().filter(|u| u.file == "main.py");
            (
                marks
                    .map(|u| format!("{} {}", u.line, u.construct))
                    .collect(),
                (program.outside_uses.iter())
                    .map(|u| (u.line, u.kind, u.name.chars().take(11).collect()))
                    .collect(),
            )
        };
        let (marks, uses) = read(900);
        assert_eq!((&marks, &uses), (&read(3).0, &read(3).1), "{start}{root}");
        assert_eq!(marks.len(), line, "{start}{root}: {marks:?}");
        let stores = uses
            .iter()
            .filter(|(_, kind, name)| *kind == OutsideKind::Construct && name == "os.a0.a1.a2");
        assert_eq!(stores.count(), usize::from(end == " = 1"), "{uses:?}");
    }
}

/// Issue #372: 1600 modules that each star-import the next, in a circle, are
/// read in 256 MiB (before: 723), and a name of the last one is found where
/// it is defined.
#[test]
fn star_imports_in_a_long_circle_stay_small() {
    let n = 1600;
    let dir = tempfile::tempdir().unwrap();
    for i in 0..n {
        let next = (i + 1) % n;
        let text = format!(
            "from m{next} import *\n\n\ndef take{i}(xs):\n    take{next}(xs)\n    lost{i}(xs)\n"
        );
        fs::write(dir.path().join(format!("m{i}.py")), text).unwrap();
    }
    fs::write(
        dir.path().join(format!("m{}.py", n - 1)),
        "from m0 import *\n\n\ndef last(xs):\n    xs.append(1)\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.py"),
        "from m0 import *\n\n\ndef go(xs):\n    last(xs)\n\n\ngo([])\n",
    )
    .unwrap();
    let program = extract_py_within(dir.path(), 256 << 20);
    assert_eq!(facts_of_main(&program), ["go(mut xs) raises []"]);
}

/// Issue #372: a file star-imported again brings nothing new, only its place
/// in the order: the last import of a name counts. Each import used to copy
/// every name of the file.
#[test]
fn a_file_star_imported_again_is_read_once() {
    let one = "def take(xs):\n    xs.append(1)\n";
    let two = "def take(xs):\n    return len(xs)\n";
    for (imports, expected) in [
        ("from one import *\nfrom two import *\n", "go(xs) raises []"),
        (
            "from one import *\nfrom two import *\nfrom one import *\n",
            "go(mut xs) raises []",
        ),
        (
            "from two import *\nfrom one import *\nfrom two import *\n",
            "go(xs) raises []",
        ),
    ] {
        let main = format!("{imports}\n\ndef go(xs):\n    take(xs)\n\n\ngo([])\n");
        let program = program_of(&[("one.py", one), ("two.py", two), ("main.py", &main)]);
        assert_eq!(facts_of_main(&program), [expected], "{imports}");
    }
    let mut took = Vec::new();
    for n in [2000, 8000] {
        let names: Vec<String> = (0..n).map(|i| format!("g{i}")).collect();
        let mut big = "def last(xs):\n    xs.append(1)\n\n\nif True:\n".to_string();
        for line in names.chunks(100) {
            big.push_str(&format!("    {} = 0\n", line.join(" = ")));
        }
        let main = format!(
            "{}\n\ndef go(xs):\n    last(xs)\n\n\ngo([])\n",
            "from big import *\n".repeat(n)
        );
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let program = program_of(&[("big.py", &big), ("main.py", &main)]);
            fastest = fastest.min(started.elapsed().as_secs_f64());
            assert_eq!(facts_of_main(&program), ["go(mut xs) raises []"]);
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 8.0 * took[0] + 1.0,
        "{:.2}s, then {:.2}s",
        took[0],
        took[1]
    );
}

/// Issue #372: a name of 5000 letters stands in a mark by its first 120.
#[test]
fn a_long_name_in_a_mark_is_cut() {
    let (long, cut) = ("n".repeat(5000), "n".repeat(120));
    for (source, expected) in [
        (
            format!("def {long}():\n    return 1\n\n\ndef {long}():\n    return 2\n"),
            format!("5 module name defined twice ({cut}...)"),
        ),
        (
            format!("import a as {long}\nimport b as {long}\n"),
            format!("2 two module imports bind the name {cut}..."),
        ),
        (
            format!("import {long}\n"),
            format!("1 import from a package ({cut}...)"),
        ),
        (
            "def twice():\n    return 1\n\n\ndef twice():\n    return 2\n".to_string(),
            "5 module name defined twice (twice)".to_string(),
        ),
    ] {
        let program = program_of(&[
            ("a.py", "x = 1\n"),
            ("b.py", "x = 2\n"),
            ("main.py", &source),
        ]);
        let marks: Vec<String> = (program.unsupported.iter())
            .map(|u| format!("{} {}", u.line, u.construct))
            .collect();
        assert_eq!(marks, [expected]);
    }
}

/// Review of PR #370: a class whose `__init__` can raise, its own or the
/// one it inherits, and `partial(make)` stop as `defaultdict(make)` does.
#[test]
fn a_defaultdict_of_a_class_or_a_partial_that_raises_stops() {
    let start = "import functools\nfrom collections import defaultdict\n\n\nclass Row:\n    def __init__(self, n: int = 0) -> None:\n        if n < 1:\n            raise ValueError(\"n\")\n        self.n = n\n\n\nclass Sub(Row):\n    pass\n\n\nclass Plain:\n    def __init__(self) -> None:\n        self.n = 0\n\n\ndef make(n: int) -> int:\n    if n < 1:\n        raise ValueError(\"n\")\n    return n\n\n\ndef zero(n: int) -> int:\n    return 0\n\n\n";
    for (maker, name) in [
        ("Row", Some("Row")),
        ("Sub", Some("Sub")),
        ("functools.partial(make, 0)", Some("make")),
        (
            "functools.partial(functools.partial(make), 0)",
            Some("make"),
        ),
        ("functools.partial(Row, 1)", Some("Row")),
        ("Plain", None),
        ("functools.partial(zero, 0)", None),
        ("list", None),
    ] {
        let text = format!("{start}TABLE = defaultdict({maker})\nprint(TABLE[\"a\"])\n");
        let expected: Vec<String> = (name.iter())
            .map(|name| format!("Construct defaultdict({name}) main.py:31"))
            .collect();
        assert_eq!(uses_of(&[("main.py", &text)], None), expected, "{maker}");
    }
}

/// Review of PR #370: a function of a standard module that changes what it
/// is given is one through a module of the project too. The frontend ended
/// with an `AttributeError` at `util.heapq.heappush(h, x)`.
#[test]
fn a_standard_function_through_a_module_changes_its_argument() {
    for (util, import, call, expected) in [
        (
            "import heapq\n",
            "import util",
            "util.heapq.heappush(h, x)",
            "push(mut h, x)",
        ),
        (
            "import bisect\n",
            "import util as u",
            "u.bisect.insort(h, x)",
            "push(mut h, x)",
        ),
        (
            "from heapq import heappush\n",
            "import util",
            "util.heappush(h, x)",
            "push(mut h, x)",
        ),
        (
            "import heapq\n",
            "import util",
            "util.heapq.nlargest(x, h)",
            "push(h, x)",
        ),
        (
            "import heapq\n",
            "import util",
            "util = x\n    util.heapq.heappush(h, x)",
            "push(h, x)",
        ),
    ] {
        let main = format!("{import}\n\n\ndef push(h, x):\n    {call}\n\n\npush([], 1)\n");
        let program = program_of(&[("util.py", util), ("main.py", &main)]);
        let facts = facts_of_main(&program);
        let (signature, _) = facts[0].split_once(" raises").unwrap();
        assert_eq!(signature, expected, "{call}");
        assert_eq!(program.outside_uses.len(), 0, "{call}");
    }
}

/// Issue #368: what is called on an object of a type may be the method that
/// a class below it has in its place. `super()` of a class outside the
/// project says nothing about what its method gives back.
const CLASSES_BELOW: &str = r#"from outside import Router


class Pet:
    def sell(self, n: int) -> int:  #
        return n


class Dog(Pet):
    def __init__(self) -> None:
        self.n = 0

    def sell(self, n: int) -> int:  # &mut self, ValueError
        if n > 1:
            raise ValueError("no")
        self.n = n
        return n


class Shop:
    def __init__(self) -> None:
        self.rows: list[Pet] = [Dog()]

    def pets(self) -> list[Pet]:  #
        return self.rows

    def by_index(self) -> int:  # &mut self, ValueError
        return self.rows[0].sell(1)

    def in_a_loop(self) -> None:  # &mut self, ValueError
        for row in self.rows:
            row.sell(1)

    def given_back(self) -> None:  # &mut self, ValueError
        for row in self.pets():
            row.sell(1)

    def caught(self) -> None:  # &mut self
        try:
            self.rows[0].sell(1)
        except ValueError:
            pass


class App(Router):
    def process(self, rule):  # mut rule
        rule = super().process(rule)
        rule.target = 1
        return rule


def one(p: Pet) -> int:  # mut p, ValueError
    return p.sell(1)


def lone(s: Shop) -> int:  #
    return len(s.rows)


print(one(Dog()), lone(Shop()), App())
"#;

#[test]
fn a_method_of_a_class_below_is_one_that_a_call_may_run() {
    let (found, expected) = effects(CLASSES_BELOW);
    assert_eq!(expected.len(), 10);
    assert_eq!(found, expected);
}

/// Review of PR #381: what a function gives back may hold what it was given:
/// in a container it filled, in an object, in what a call that nobody knows
/// gives, or in what a class below gives in its place. A change of that is a
/// change of the argument; one of the new container, or of a value made for
/// it, is not.
const HELD_AND_GIVEN_BACK: &str = r#"from collections.abc import Callable


class Task:
    def __init__(self, name: str) -> None:
        self.name = name
        self.done = False
        self.tags: list[str] = []

    def finish(self) -> None:  # &mut self
        self.done = True

    def to_dict(self):  #
        return {"name": self.name, "done": self.done}

    def shared(self):  #
        return {"name": self.name, "tags": self.tags}


class View:
    def __init__(self, rows) -> None:
        self.rows = rows


def same(task):  #
    return task


class Board:
    def __init__(self) -> None:
        self.tasks: list[Task] = []
        self.groups: list[list[Task]] = []

    def active(self):  #
        out = []
        for t in self.tasks:
            if not t.done:
                out.append(t)
        return out

    def everything(self):  #
        out = []
        out.extend(self.tasks)
        return out

    def by_name(self):  #
        out = {}
        for t in self.tasks:
            out[t.name] = t
        return out

    def summed(self):  #
        out = []
        out += self.tasks
        return out

    def grouped(self):  #
        out: dict[bool, list[Task]] = {}
        for t in self.tasks:
            out.setdefault(t.done, []).append(t)
        return out

    def visited(self):  #
        out = []

        def visit(t):
            out.append(t)

        for t in self.tasks:
            visit(t)
        return out

    def each(self, use) -> None:  #
        for t in self.tasks:
            use(t)

    def by_lambda(self):  #
        out = []
        self.each(lambda t: out.append(t))
        return out

    def by_method(self):  #
        out = []
        self.each(out.append)
        return out

    def picked(self):  #
        def pick(i):
            return self.tasks[i]

        return pick(0)

    def matched(self):  #
        match self.tasks:
            case [first, *_]:
                return first
        return Task("a")

    def nested(self):  #
        row = []
        out = [row]
        for t in self.tasks:
            row.append(t)
        return out

    def view(self):  #
        return View(self.tasks)

    def flat(self):  #
        return sum(self.groups, [])

    def mapped(self):  #
        return list(map(same, self.tasks))

    def wrapped(self):  #
        return [same(t) for t in self.tasks]

    def dicts(self):  #
        out = []
        for t in self.tasks:
            out.append(t.to_dict())
        return out

    def rows(self):  #
        out = []
        for t in self.tasks:
            out.append({"name": t.name, "tags": t.tags})
        return out

    def finish_active(self) -> None:  # &mut self
        for t in self.active():
            t.finish()

    def finish_everything(self) -> None:  # &mut self
        for t in self.everything():
            t.finish()

    def finish_named(self, name: str) -> None:  # &mut self
        self.by_name()[name].done = True

    def finish_summed(self) -> None:  # &mut self
        self.summed()[0].finish()

    def finish_grouped(self) -> None:  # &mut self
        for group in self.grouped().values():
            group[0].finish()

    def finish_visited(self) -> None:  # &mut self
        self.visited()[0].finish()

    def finish_by_lambda(self) -> None:  # &mut self
        self.by_lambda()[0].finish()

    def finish_by_method(self) -> None:  # &mut self
        self.by_method()[0].finish()

    def finish_picked(self) -> None:  # &mut self
        self.picked().finish()

    def finish_matched(self) -> None:  # &mut self
        self.matched().finish()

    def finish_nested(self) -> None:  # &mut self
        self.nested()[0][0].finish()

    def finish_viewed(self) -> None:  # &mut self
        self.view().rows.append(Task("a"))

    def finish_flat(self) -> None:  # &mut self
        self.flat()[0].finish()

    def finish_mapped(self) -> None:  # &mut self
        self.mapped()[0].finish()

    def finish_wrapped(self) -> None:  # &mut self
        self.wrapped()[0].finish()

    def tag_a_row(self) -> None:  # &mut self
        self.rows()[0]["tags"].append("a")

    def add_to_active(self):  #
        found = self.active()
        found.append(Task("a"))
        found.sort(key=lambda t: t.name)
        return found

    def add_to_grouped(self):  #
        found = self.grouped()
        found[True] = []
        found[False].append(Task("a"))
        return found

    def another_view(self):  #
        found = self.view()
        found.rows = []
        return found

    def count_dicts(self):  #
        found = self.dicts()
        for i, row in enumerate(found):
            row["n"] = i
        found[0]["n"] = 2
        return found

    def count_rows(self):  #
        found = self.rows()
        for row in found:
            row["n"] = 1
        return found

    def count_shared(self):  #
        found = self.tasks[0].shared()
        found["n"] = 2
        return found


def finish_all(board: Board) -> None:  # mut board
    for t in board.active():
        t.finish()


def chosen(tasks: list[Task], names: list[str]):  #
    out = []
    for t in tasks:
        if t.name in names:
            out.append(t)
    return out


def finish_chosen(tasks: list[Task], names: list[str]) -> None:  # mut tasks
    chosen(tasks, names)[0].finish()


def applied(use: Callable[[list[Task]], list[Task]], tasks: list[Task]):  #
    return use(tasks)


def finish_applied(tasks: list[Task]) -> None:  # mut tasks
    applied(same, tasks)[0].finish()


class Base:
    def __init__(self, rows: list[Task]) -> None:
        self.rows = rows

    def pick(self):  # NotImplementedError
        raise NotImplementedError

    def report(self):  # NotImplementedError
        raise NotImplementedError

    def close(self) -> None:  # &mut self, NotImplementedError
        self.pick().done = True

    def count(self):  # NotImplementedError
        found = self.report()
        found["n"] = 2
        return found


class First(Base):
    def pick(self):  #
        return self.rows[0]

    def report(self):  #
        return {"n": len(self.rows)}


class Lookup:
    def lookup(self, instance):  # NotImplementedError
        raise NotImplementedError

    def store(self, instance, value) -> None:  # mut instance, NotImplementedError
        self.lookup(instance)["value"] = value


class Headers(Lookup):
    def lookup(self, obj):  #
        return obj.headers


def close(base: Base) -> None:  # mut base, NotImplementedError
    base.pick().done = True


print(Board(), First([]), Headers())
"#;

#[test]
fn a_change_of_what_is_held_in_what_a_function_gives_back_changes_the_argument() {
    let (found, expected) = effects(HELD_AND_GIVEN_BACK);
    assert_eq!(expected.len(), 59);
    assert_eq!(found, expected);
    let (found, expected) = effects(NAMED_LIST);
    assert_eq!(expected.len(), 3);
    assert_eq!(found, expected);
}

/// Review of PR #381: the shape of docutils, where a local is named `list`.
const NAMED_LIST: &str = r#"class Node:
    def __init__(self) -> None:
        self.parent = None
        self.nodes = []

    def walk(self, use) -> None:  #
        for node in self.nodes:
            node.walk(use)
            use(node)

    def everything(self):  #
        list = []
        self.walk(lambda node: list.append(node))
        return list

    def clear(self) -> None:  # &mut self, KeyError, ValueError
        for node in self.everything():
            node.parent.nodes.remove(node)


print(Node())
"#;

/// Review of PR #381: an `except` and a `finally` come after any part of the
/// `try`, also after one that ends in a `return` or a `raise`. What follows
/// the `try` does not.
const BOUND_IN_A_TRY: &str = r#"def in_finally(rows: list[int]) -> None:  # mut rows
    out = list(rows)
    try:
        out = rows
        return
    finally:
        out.append(1)


def in_except(rows: list[int], bad: bool) -> None:  # mut rows
    out = list(rows)
    try:
        if bad:
            out = rows
            raise ValueError("bad")
    except ValueError:
        out.append(1)


def before_it_is_copied(rows: list[int]) -> None:  # mut rows
    out: list[int] = []
    try:
        out = rows
        print(len(out))
        out = list(rows)
    except ValueError:
        out.append(1)


def in_a_handler(rows: list[int]) -> None:  # mut rows
    out = list(rows)
    try:
        print(int("a"))
    except ValueError:
        out = rows
        return
    finally:
        out.append(1)


def in_a_try_inside(rows: list[int], bad: bool) -> None:  # mut rows
    out = list(rows)
    try:
        try:
            if bad:
                out = rows
                return
        finally:
            print(len(out))
    finally:
        out.append(1)


def after_it(rows: list[int], bad: bool) -> None:  #
    out = list(rows)
    try:
        if bad:
            out = rows
            return
    finally:
        print(len(out))
    out.append(1)


def bound_in_finally(rows: list[int], bad: bool) -> None:  #
    out = rows
    try:
        if bad:
            return
    finally:
        out = list(rows)
    out.append(1)


def always_a_copy(rows: list[int], bad: bool) -> None:  #
    out = list(rows)
    try:
        if bad:
            out = sorted(rows)
            raise ValueError("bad")
    except ValueError:
        out.append(1)
    finally:
        out.append(2)


print(in_finally([]))
"#;

#[test]
fn what_a_part_of_a_try_binds_reaches_its_except_and_finally() {
    let (found, expected) = effects(BOUND_IN_A_TRY);
    assert_eq!(expected.len(), 8);
    assert_eq!(found, expected);
}

/// Review of PR #381: a method kept in a field holds a copy of the object it
/// was taken off, so what changes that object later stops. That is also so
/// where a function gave the object back; one made for it is not in `env`.
const KEPT_OFF_WHAT_A_CALL_GAVE: &str = r#"from typing import Callable


class Ext:
    def __init__(self, name: str) -> None:
        self.name = name
        self.count = 0

    def parse(self, x: int) -> int:
        return self.count + x


class Env:
    def __init__(self) -> None:
        self.exts: list[Ext] = [Ext("a")]

    def every(self) -> list[Ext]:
        return self.exts

    def gathered(self) -> list[Ext]:
        out = []
        for e in self.exts:
            out.append(e)
        return out

    def made(self) -> list[Ext]:
        return [Ext("b")]

    def run(self) -> int:
        p = Parser(self)
        for e in self.exts:
            e.count += 1
        return p.table["a"](1)


class Parser:
    def __init__(self, env: Env) -> None:
        self.table: dict[str, Callable[[int], int]] = {}
        KEPT


print(Env().run())
"#;

#[test]
fn a_method_kept_off_what_a_function_gives_back_stops() {
    let each = |from: &str| format!("for e in {from}:\n            self.table[e.name] = e.parse");
    let reason = format!("{CALLBACK_OUTSIDE_V1} (a function that stays uses self, which changes)");
    for (kept, stops) in [
        (each("env.exts"), true),
        (each("env.every()"), true),
        (each("env.gathered()"), true),
        (
            r#"self.table["a"] = env.every()[0].parse"#.to_string(),
            true,
        ),
        (each("env.made()"), false),
        (
            r#"self.table["b"] = env.made()[0].parse"#.to_string(),
            false,
        ),
    ] {
        let source = KEPT_OFF_WHAT_A_CALL_GAVE.replace("KEPT", &kept);
        let program = program_of(&[("main.py", &source)]);
        let reasons: Vec<&str> = (program.unsupported.iter())
            .map(|u| u.construct.as_str())
            .filter(|c| c.starts_with(CALLBACK_OUTSIDE_V1))
            .collect();
        let expected: &[&str] = if stops { &[&reason] } else { &[] };
        assert_eq!(reasons, expected, "{kept}");
    }
}

/// Second review of PR #381: a table that a function made anew is no part of
/// what it was given, so a callback that holds it does not stop. One that
/// holds the rows themselves, in a new list or object, still does.
const KEPT_WITH_WHAT_A_CALL_MADE: &str = r#"from typing import Callable


class Row:
    def __init__(self, name: str, n: int) -> None:
        self.name = name
        self.n = n
        self.tags: list[int] = []

    def read(self, x: int) -> int:
        return self.n + x


class Mark:
    def __init__(self, name: str) -> None:
        self.name = name

    def read(self, x: int) -> int:
        return len(self.name) + x


class View:
    def __init__(self, rows: list[Row]) -> None:
        self.rows = rows

    def read(self, x: int) -> int:
        return self.rows[0].n + x


def index(rows: list[Row]) -> dict[str, int]:
    return {r.name: r.n for r in rows}


def pairs(rows: list[Row]) -> list[tuple[str, int]]:
    return [(r.name, r.n) for r in rows]


def tags(rows: list[Row]) -> dict[str, list[int]]:
    return {r.name: r.tags for r in rows}


def by_name(rows: list[Row]) -> dict[str, Row]:
    return {r.name: r for r in rows}


def mark_of(rows: list[Row]) -> Mark:
    return Mark(rows[0].name)


def view_of(rows: list[Row]) -> View:
    return View(rows)


def reader(rows: list[Row]) -> Callable[[int], int]:
    names = index(rows)
    return lambda x: names["a"] + x


class Table:
    def __init__(self) -> None:
        self.rows: list[Row] = [Row("a", 1)]
        self.keys: dict[str, Callable[[int], int]] = {}

    def setup(self) -> None:
        made = MADE
        self.keys["a"] = KEPT

    def bump(self) -> None:
        for r in self.rows:
            r.n += 1
            r.tags.append(1)
        self.rows.append(Row("b", 2))


t = Table()
t.setup()
t.bump()
print(t.keys["a"](1))
"#;

const BINDS_ITSELF: &str = r#"self.rows[0]

        def read(x: int) -> int:
            made = Mark("b")
            return made.read(x)
"#;

#[test]
fn a_callback_stops_only_for_what_a_call_did_not_make_anew() {
    for (made, kept, stops) in [
        ("index(self.rows)", r#"lambda x: made["a"] + x"#, false),
        ("pairs(self.rows)", "lambda x: made[0][1] + x", false),
        ("mark_of(self.rows)", "made.read", false),
        ("0", "mark_of(self.rows).read", false),
        ("0", "reader(self.rows)", false),
        // A name that the function binds itself is not the one around it, and
        // the parameter of a lambda beside it is not its own.
        (BINDS_ITSELF, "read", false),
        ("tags(self.rows)", r#"lambda x: len(made["a"]) + x"#, true),
        ("by_name(self.rows)", r#"lambda x: made["a"].n + x"#, true),
        ("view_of(self.rows)", "made.read", true),
        ("0", "view_of(self.rows).read", true),
        ("0", r#"by_name(self.rows)["a"].read"#, true),
        (
            "self.rows[0]",
            "(lambda x: made.n + x, lambda made: made)[0]",
            true,
        ),
    ] {
        let source = (KEPT_WITH_WHAT_A_CALL_MADE.replace("MADE", made)).replace("KEPT", kept);
        let program = program_of(&[("main.py", &source)]);
        let found = (program.unsupported.iter())
            .filter(|u| u.construct.starts_with(CALLBACK_OUTSIDE_V1))
            .count();
        assert_eq!(found, usize::from(stops), "{made}, {kept}");
    }
}

/// Second review of PR #381: what a comprehension gathers is as deep in what
/// it reads as its `for` says, `c` of `for k, c in d.items()` in the pairs
/// and of `for row in rows for c in row` in each row.
const GATHERED_BY_A_COMPREHENSION: &str = r#"class Cell:
    def __init__(self) -> None:
        self.on = False

    def turn(self) -> None:  # &mut self
        self.on = True


class Board:
    def __init__(self) -> None:
        self.rows: list[list[Cell]] = [[Cell()]]
        self.cells: list[Cell] = [Cell()]
        self.named: dict[str, Cell] = {"a": Cell()}

    def of_items(self) -> dict[str, Cell]:  #
        return {k: c for k, c in self.named.items() if not c.on}

    def of_enumerate(self) -> list[Cell]:  #
        return [c for i, c in enumerate(self.cells) if i]

    def of_zip(self, flags: list[bool]) -> list[Cell]:  #
        return [c for c, flag in zip(self.cells, flags) if flag]

    def of_rows(self) -> list[Cell]:  #
        return [c for row in self.rows for c in row]

    def of_numbered_rows(self) -> list[Cell]:  #
        return [c for i, row in enumerate(self.rows) if i for c in row]

    def of_fresh(self) -> list[Cell]:  #
        return [c for row in [[Cell()], [Cell()]] for c in row]

    def of_names(self) -> list[str]:  #
        return [k for k, c in self.named.items()]

    def turn_items(self) -> None:  # &mut self
        for c in self.of_items().values():
            c.turn()

    def turn_enumerate(self) -> None:  # &mut self
        for c in self.of_enumerate():
            c.turn()

    def turn_zip(self) -> None:  # &mut self
        for c in self.of_zip([True]):
            c.turn()

    def turn_rows(self) -> None:  # &mut self
        for c in self.of_rows():
            c.turn()

    def turn_numbered_rows(self) -> None:  # &mut self
        self.of_numbered_rows()[0].on = True

    def turn_first(self) -> None:  # &mut self
        max((c for k, c in self.named.items()), key=lambda c: c.on).turn()

    def turn_fresh(self) -> None:  #
        for c in self.of_fresh():
            c.turn()

    def more_items(self) -> None:  #
        found = self.of_items()
        found["b"] = Cell()

    def more_rows(self) -> None:  #
        found = self.of_rows()
        found.append(Cell())


def turn_here(named: dict[str, Cell]) -> None:  # mut named
    todo = [c for k, c in named.items() if not c.on]
    for c in todo:
        c.turn()


def turn_rows_here(rows: list[list[Cell]]) -> None:  # mut rows
    for c in [c for row in rows for c in row]:
        c.turn()


def shadowed(c: Cell, rows: list[list[Cell]]) -> list[Cell]:  #
    return [c for c in [Cell(), Cell()]]


def turn_shadowed(c: Cell) -> None:  #
    shadowed(c, [])[0].turn()


def more_here(named: dict[str, Cell]) -> int:  #
    todo = [c for k, c in named.items() if not c.on]
    todo.append(Cell())
    return len(todo)


turn_here({})
"#;

#[test]
fn a_change_of_what_a_comprehension_gathers_changes_what_it_reads() {
    let (found, expected) = effects(GATHERED_BY_A_COMPREHENSION);
    assert_eq!(expected.len(), 22);
    assert_eq!(found, expected);
}
