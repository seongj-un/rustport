//! What the skeleton's rules hold in memory while they read a type
//! (review of PR #122). The allocator of this test binary counts the
//! bytes the calling thread holds, so the numbers are the same on every
//! machine and nothing here is timed.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use rustport::ir::Program;
use rustport::skeleton;

thread_local! {
    /// The bytes this thread holds: allocated here and not freed here.
    static HELD: Cell<isize> = const { Cell::new(0) };
    /// The most it held since [`most_held`] last began.
    static MOST: Cell<isize> = const { Cell::new(0) };
}

/// `bytes` more (or fewer) are held by this thread. A thread that is
/// ending has no counters any more and is not counted.
fn count(bytes: isize) {
    let _ = HELD.try_with(|held| {
        held.set(held.get() + bytes);
        let _ = MOST.try_with(|most| most.set(most.get().max(held.get())));
    });
}

/// The system's allocator, counting.
struct Counting;

// SAFETY: every call goes to `System` as it came. The counters are
// thread-local cells with a constant start and no destructor: reading
// and writing them neither allocates nor frees.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller's promise, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller's promise, passed on.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: the caller's promise, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size as isize - layout.size() as isize);
        // SAFETY: the caller's promise, passed on.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most bytes this thread held at one time during `work`, above what
/// it held when `work` began.
fn most_held(work: impl FnOnce()) -> usize {
    HELD.with(|held| held.set(0));
    MOST.with(|most| most.set(0));
    work();
    MOST.with(|most| most.get()).unsigned_abs()
}

/// A Python module of one dataclass whose field is a tuple of `width`
/// ints inside `depth` lists (`list[list[tuple[int, int]]]` is depth 2
/// and width 2). Read on a thread of its own with a large stack: the
/// reader of the intermediate representation goes down the stack a level
/// per level of a type.
fn nested(depth: usize, width: usize) -> Program {
    let mut ty = serde_json::json!({
        "kind": "tuple",
        "elements": vec![serde_json::json!({"kind": "int"}); width]
    });
    for _ in 0..depth {
        ty = serde_json::json!({"kind": "array", "element": ty});
    }
    let program = serde_json::json!({
        "schema_version": 2, "lang": "python", "frontend": "python",
        "modules": [{"file": "a.py", "imports": [], "statements": [], "items": [{
            "item": "class", "name": "Deep", "exported": true, "type_params": [],
            "extends": null, "error_chain": [],
            "fields": [{"name": "v", "ty": ty, "optional": false, "readonly": false,
                "is_static": false, "private": false, "initializer": null}],
            "constructor": null, "methods": [],
            "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "..."}
        }]}],
        "unsupported": []
    })
    .to_string();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || Program::from_json(&program).expect("a program"))
        .expect("a thread")
        .join()
        .expect("the program was read")
}

/// Review of PR #122 (security): a step of the rules' work list waits for
/// the type inside the one it reads, and what it waits for was a copy of
/// that type, held until the type inside was found. A type nested a
/// hundred deep was held a hundred times over, each copy with all that is
/// inside its level: `suggest` on a dataclass field of 120000 ints inside
/// 100 lists took 987 MiB where the rules before issue #91 took 214 MiB.
/// The steps borrow the type now (212 MiB).
///
/// Counted, not timed: the rules hold less than twice as many bytes for a
/// tuple of 4000 ints inside 100 lists as for the same tuple inside one
/// list. Measured: 576535 bytes and 565111; while the steps held copies,
/// 33488257 and 1169173.
#[test]
fn a_type_inside_a_type_is_read_where_it_is() {
    let (depth, width) = (100, 4000);
    let held = |program: &Program| {
        let mut declared = false;
        let most = most_held(|| {
            let s = skeleton::generate(program, "demo");
            declared = s.modules[0].header.contains("pub struct Deep");
        });
        (most, declared)
    };
    let (deep, deep_declared) = held(&nested(depth, width));
    let (flat, flat_declared) = held(&nested(1, width));
    let sizes = format!(
        "a tuple of {width} ints: {deep} bytes held inside {depth} lists, {flat} inside one"
    );
    eprintln!("{sizes}");
    assert!(deep < 2 * flat, "{sizes}");
    assert!(deep_declared && flat_declared, "{sizes}");
}

/// A TypeScript module of two interfaces on a circle: one with a name of
/// `name_len` letters and `fields` fields `f<i>: B | null`, and `B { x:
/// <the long one> | null }`. Every one of those fields gets a `Box`.
fn circle_with_a_long_name(name_len: usize, fields: usize) -> Program {
    let name = format!("N{}", "a".repeat(name_len - 1));
    let snippet = |line: usize| serde_json::json!({"span": {"line": line, "column": 1, "end_line": line}, "source": "..."});
    let or_null = |name: &str| {
        serde_json::json!({"kind": "union", "types": [
            {"kind": "named", "name": name, "file": "a.ts", "args": []}, {"kind": "null"}]})
    };
    let field = |name: String, ty: serde_json::Value| serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false});
    let wide: Vec<serde_json::Value> = (0..fields)
        .map(|i| field(format!("f{i}"), or_null("B")))
        .collect();
    let program = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "typescript",
        "modules": [{"file": "a.ts", "imports": [], "statements": [], "items": [
            {"item": "interface", "name": name, "exported": true, "type_params": [],
                "fields": wide, "snippet": snippet(1)},
            {"item": "interface", "name": "B", "exported": true, "type_params": [],
                "fields": [field("x".to_string(), or_null(&name))], "snippet": snippet(2)},
        ]}],
        "unsupported": []
    })
    .to_string();
    Program::from_json(&program).expect("a program")
}

/// A TypeScript module of `interface P<T> { v: T }` and `interface G<T>
/// { w: P<P<..[T, T, ..]..>> }`: `count` times `T` inside `levels` times `P`.
fn a_parameter_many_times(count: usize, levels: usize) -> Program {
    let param = serde_json::json!({"kind": "type_param", "name": "T"});
    let mut ty = serde_json::json!({"kind": "tuple", "elements": vec![param.clone(); count]});
    for _ in 0..levels {
        ty = serde_json::json!({"kind": "named", "name": "P", "file": "a.ts", "args": [ty]});
    }
    let item = |name: &str, line: usize, field: &str, ty: serde_json::Value| {
        serde_json::json!({"item": "interface", "name": name, "exported": true, "type_params": ["T"],
            "fields": [{"name": field, "ty": ty, "optional": false, "readonly": false}],
            "snippet": {"span": {"line": line, "column": 1, "end_line": line}, "source": "..."}})
    };
    let program = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "typescript",
        "modules": [{"file": "a.ts", "imports": [], "statements": [],
            "items": [item("P", 1, "v", param.clone()), item("G", 2, "w", ty)]}],
        "unsupported": []
    });
    Program::from_json(&program.to_string()).expect("a program")
}

/// Issue #200: the rules held, for every `T` in the arguments of a type,
/// the parameters it is handed to on the way: 4000 of them inside 24 types
/// (as deep as the frontend reads) were 4000 copies of 24 steps, twice. A
/// parameter on one way is one now, however often it is there.
///
/// What is left to grow with the depth is the text of the type, once per
/// level, so 24 levels may take what one takes and 1 MB more.
#[test]
fn a_type_parameter_is_held_once_per_way() {
    let held = |levels: usize| {
        let program = a_parameter_many_times(4000, levels);
        let mut declared = false;
        let most = most_held(|| {
            let s = skeleton::generate(&program, "demo");
            declared = s.notes.is_empty() && s.modules[0].header.contains("pub struct G<T> {");
        });
        assert!(declared);
        most
    };
    let (one, deep) = (held(1), held(24));
    let sizes = format!("4000 times T: {one} bytes held inside one type, {deep} inside 24");
    eprintln!("{sizes}");
    assert!(deep < one + (1 << 20), "{sizes}");
}

/// A TypeScript module of `interface E<i> { <field>: E<i+1> & Big }`,
/// `levels` of them, and `interface Big { k: "v0" | "v1" | .. }` of `values`.
fn a_chain_of_literals(levels: usize, field: &str, values: usize) -> Program {
    let named =
        |name: &str| serde_json::json!({"kind": "named", "name": name, "file": "a.ts", "args": []});
    let item = |name: &str, line: usize, field: &str, ty: serde_json::Value| {
        serde_json::json!({"item": "interface", "name": name, "exported": true, "type_params": [],
            "fields": [{"name": field, "ty": ty, "optional": false, "readonly": false}],
            "snippet": {"span": {"line": line, "column": 1, "end_line": line}, "source": "..."}})
    };
    let values: Vec<_> = (0..values)
        .map(|i| serde_json::json!({"kind": "literal", "value": format!("v{i}")}))
        .collect();
    let values = serde_json::json!({"kind": "union", "types": values});
    let mut items = vec![item("Big", 1, "k", values)];
    for i in 0..levels {
        let next = [named(&format!("E{}", i + 1)), named("Big")];
        let ty = serde_json::json!({"kind": "intersection", "types": next});
        items.push(item(&format!("E{i}"), i + 2, field, ty));
    }
    let last = serde_json::json!({"kind": "number"});
    items.push(item(&format!("E{levels}"), levels + 2, "v", last));
    let program = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "typescript",
        "modules": [{"file": "a.ts", "imports": [], "statements": [], "items": items}],
        "unsupported": []
    });
    Program::from_json(&program.to_string()).expect("a program")
}

/// Review of PR #399: the rules hold what every unnamed type is made of, and
/// only its code was counted. A field of 2000 string literals is one line of
/// code and 80 KB of that, at each of 5050 places here; and in a chain of
/// 1700 interfaces the names of the places, one field longer per level, were
/// 87 MB by the end of the first one. Both stop with the reason.
#[test]
fn what_unnamed_types_are_made_of_is_held_up_to_a_limit() {
    for (levels, field, values) in [(100, "f", 2000), (1700, "f".repeat(60).as_str(), 2)] {
        let program = a_chain_of_literals(levels, field, values);
        let mut refused = Vec::new();
        let most = most_held(|| refused = skeleton::generate(&program, "demo").notes);
        eprintln!("{levels} levels: {most} bytes held");
        let reason = "이름 없는 타입이 너무 많습니다(구성과 자리 이름의 메모리로 64MiB까지)";
        assert!(
            refused.iter().any(|note| note.contains(reason)),
            "{levels} levels: {:?}",
            refused.first()
        );
        assert!(most < 160 << 20, "{levels} levels: {most} bytes held");
    }
}

/// Issue #200: the note on a circle of types shows six of the fields that
/// got a `Box`, and the rules made the shown name of every one, the name of
/// its type and the field's, three times over: a type with a long name and
/// many fields on a circle (a source of 131 KB) took 574 MiB. Only the six
/// names shown are made now.
///
/// Counted, not timed. With 400 fields, a name of 20000 letters adds less
/// than 2 MB to what a name of 20 letters takes (measured: the bytes in the
/// message); every field's name with the type's in front was 8 MB a copy.
#[test]
fn the_fields_of_a_circle_are_named_only_where_the_note_shows_them() {
    let (long, short, fields) = (20_000, 20, 400);
    let held = |name_len: usize| {
        let program = circle_with_a_long_name(name_len, fields);
        let mut note = String::new();
        let most = most_held(|| {
            let s = skeleton::generate(&program, "demo");
            note = s
                .notes
                .iter()
                .find(|n| n.contains("Box"))
                .cloned()
                .unwrap_or_default();
        });
        (most, note)
    };
    let (with_long, long_note) = held(long);
    let (with_short, short_note) = held(short);
    let sizes = format!(
        "{fields} fields with a Box: {with_long} bytes held with a name of {long} letters, {with_short} with one of {short}"
    );
    eprintln!("{sizes}");
    assert!(with_long < with_short + (2 << 20), "{sizes}");
    // The note is the same but for the name: the one field of `B`, six of
    // the others and how many more there are.
    let name = |len: usize| format!("N{}", "a".repeat(len - 1));
    let expect = |name: &str| {
        let shown: Vec<String> = (0..5).map(|i| format!("{name}.f{i}")).collect();
        format!(
            "a.ts: B: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: B.x, {} 외 {}개",
            shown.join(", "),
            fields - 5
        )
    };
    assert_eq!(short_note, expect(&name(short)));
    assert_eq!(long_note.len(), expect(&name(long)).len());
    assert!(
        long_note == expect(&name(long)),
        "the note of the long name differs"
    );
}
