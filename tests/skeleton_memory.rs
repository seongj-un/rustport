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
