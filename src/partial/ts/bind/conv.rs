//! The fixed part of the bind crate for TypeScript (docs/partial.md),
//! written by rustport and compared byte for byte before every build. Each
//! wrapper the rules generate (`lib.rs`) reads its arguments with these
//! functions, calls the core and answers `[status, value]`:
//!
//! - `[0, value]`: the core's value;
//! - `[1, [name, message]]`: the core's exception (`Exception::name()` and
//!   `message()`, as `err.name` and `err.message` read);
//! - `[2, reason]`: a value that did not cross: `"type"` (another type, a
//!   subclass, a proxy, an array with holes, an object with an accessor,
//!   a hidden or a symbol property, or other properties than the declared
//!   ones, a getter that threw), `"surrogate"` (a string with a lone UTF-16
//!   surrogate, which a Rust `String` cannot hold) or `"bind"` (this
//!   binding failed: rustport's own failure);
//! - `[3, message]`: any other panic of the core.
//!
//! Every intrinsic it uses (`Object.prototype`, `Array.prototype`,
//! `Map.prototype`, `Map`, `Map.prototype.forEach`, `set` and the `size`
//! getter, `Object.getOwnPropertyDescriptor`, `util.types.isProxy`) comes
//! once from the linking code's `init`, which takes them when it loads: no
//! global is looked up after that. They are kept per Node environment
//! (N-API instance data), so a worker thread gets its own.
//!
//! The only `unsafe` of a partial conversion is here and in the generated
//! `lib.rs`: raw N-API calls on handles Node gives the callback.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::sync::Once;

pub use napi::sys;

pub type Env = sys::napi_env;
pub type Info = sys::napi_callback_info;
pub type Raw = sys::napi_value;
pub type Callback = unsafe extern "C" fn(Env, Info) -> Raw;

/// Why a value did not cross (`[2, reason]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Type,
    Surrogate,
    Bind,
}

impl Why {
    fn reason(self) -> &'static str {
        match self {
            Why::Type => "type",
            Why::Surrogate => "surrogate",
            Why::Bind => "bind",
        }
    }
}

/// A wrapper's answer before it becomes `[status, value]`.
pub enum Answer {
    Value(Raw),
    Raised(String, String),
    Back(Why),
}

struct Intrinsics {
    object_prototype: sys::napi_ref,
    array_prototype: sys::napi_ref,
    map_prototype: sys::napi_ref,
    map: sys::napi_ref,
    map_for_each: sys::napi_ref,
    map_set: sys::napi_ref,
    map_size: sys::napi_ref,
    own_property: sys::napi_ref,
    is_proxy: sys::napi_ref,
    each_entry: sys::napi_ref,
}

thread_local! {
    static PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

static QUIET: Once = Once::new();

/// The panic hook keeps the message instead of printing it: a printed
/// panic would change every case's stderr.
fn quiet_panics() {
    QUIET.call_once(|| {
        panic::set_hook(Box::new(|info| {
            let message = info
                .payload_as_str()
                .map(str::to_string)
                .unwrap_or_else(|| "panic".to_string());
            PANIC.with(|p| *p.borrow_mut() = Some(message));
        }));
    });
}

fn ok(status: sys::napi_status) -> Result<(), Why> {
    if status == sys::Status::napi_ok {
        Ok(())
    } else {
        Err(Why::Bind)
    }
}

/// A call that may run the program's code (a getter, a callback): an
/// exception it left means the value was not what it claimed and did not
/// cross; any other failure is the binding's.
unsafe fn checked(env: Env, status: sys::napi_status) -> Result<(), Why> {
    if status == sys::Status::napi_ok {
        return Ok(());
    }
    if cleared(env) {
        Err(Why::Type)
    } else {
        Err(Why::Bind)
    }
}

/// Clears a pending exception; true when there was one.
unsafe fn cleared(env: Env) -> bool {
    let mut pending = false;
    sys::napi_is_exception_pending(env, &mut pending);
    if pending {
        let mut error = ptr::null_mut();
        sys::napi_get_and_clear_last_exception(env, &mut error);
    }
    pending
}

unsafe fn intrinsics(env: Env) -> Result<&'static Intrinsics, Why> {
    let mut data: *mut c_void = ptr::null_mut();
    ok(sys::napi_get_instance_data(env, &mut data))?;
    if data.is_null() {
        return Err(Why::Bind);
    }
    Ok(&*(data as *const Intrinsics))
}

unsafe fn deref(env: Env, r: sys::napi_ref) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_get_reference_value(env, r, &mut v))?;
    Ok(v)
}

unsafe extern "C" fn drop_intrinsics(_env: Env, data: *mut c_void, _hint: *mut c_void) {
    drop(Box::from_raw(data as *mut Intrinsics));
}

/// A property of an object rustport made (the intrinsics table, a
/// property descriptor): no program code runs.
unsafe fn property(env: Env, object: Raw, name: &str) -> Result<Raw, Why> {
    let key = make_string(env, name)?;
    let mut v = ptr::null_mut();
    ok(sys::napi_get_property(env, object, key, &mut v))?;
    Ok(v)
}

/// `init(table)`: the linking code's intrinsics, once per environment.
unsafe extern "C" fn init(env: Env, info: Info) -> Raw {
    let run = || -> Result<(), Why> {
        let (args, argc) = arguments::<1>(env, info)?;
        if argc != 1 {
            return Err(Why::Bind);
        }
        let table = args[0];
        let keep = |name: &str| -> Result<sys::napi_ref, Why> {
            let v = property(env, table, name)?;
            if type_of(env, v)? == sys::ValueType::napi_undefined {
                return Err(Why::Bind);
            }
            let mut r = ptr::null_mut();
            ok(sys::napi_create_reference(env, v, 1, &mut r))?;
            Ok(r)
        };
        let data = Box::new(Intrinsics {
            object_prototype: keep("ObjectPrototype")?,
            array_prototype: keep("ArrayPrototype")?,
            map_prototype: keep("MapPrototype")?,
            map: keep("Map")?,
            map_for_each: keep("MapForEach")?,
            map_set: keep("MapSet")?,
            map_size: keep("MapSize")?,
            own_property: keep("ObjectGetOwnPropertyDescriptor")?,
            is_proxy: keep("IsProxy")?,
            each_entry: {
                let mut f = ptr::null_mut();
                ok(sys::napi_create_function(
                    env,
                    c"rustportEntry".as_ptr(),
                    usize::MAX as isize,
                    Some(each_entry),
                    ptr::null_mut(),
                    &mut f,
                ))?;
                let mut r = ptr::null_mut();
                ok(sys::napi_create_reference(env, f, 1, &mut r))?;
                r
            },
        });
        ok(sys::napi_set_instance_data(
            env,
            Box::into_raw(data) as *mut c_void,
            Some(drop_intrinsics),
            ptr::null_mut(),
        ))
    };
    if run().is_err() {
        cleared(env);
        let message = c"rustport: the extension could not take its intrinsics";
        sys::napi_throw_error(env, ptr::null(), message.as_ptr());
    }
    ptr::null_mut()
}

unsafe fn arguments<const N: usize>(env: Env, info: Info) -> Result<([Raw; N], usize), Why> {
    let mut argv = [ptr::null_mut(); N];
    let mut argc = N;
    ok(sys::napi_get_cb_info(
        env,
        info,
        &mut argc,
        argv.as_mut_ptr(),
        ptr::null_mut(),
        ptr::null_mut(),
    ))?;
    Ok((argv, argc))
}

/// One wrapper: `N` arguments (the stub always passes every parameter),
/// `body` reading them, calling the core and making the answer. A panic
/// in it becomes `[3, message]`.
pub unsafe fn call<const N: usize>(
    env: Env,
    info: Info,
    body: impl FnOnce(Env, &[Raw; N]) -> Answer,
) -> Raw {
    quiet_panics();
    let answer = match arguments::<N>(env, info) {
        Ok((args, argc)) if argc == N => {
            match panic::catch_unwind(AssertUnwindSafe(|| body(env, &args))) {
                Ok(answer) => answer,
                Err(_) => {
                    cleared(env);
                    let message = PANIC
                        .with(|p| p.borrow_mut().take())
                        .unwrap_or_else(|| "panic".to_string());
                    return match make_string(env, &message) {
                        Ok(text) => status(env, 3.0, text),
                        Err(why) => back(env, why),
                    };
                }
            }
        }
        Ok(_) => Answer::Back(Why::Bind),
        Err(why) => Answer::Back(why),
    };
    cleared(env);
    match answer {
        Answer::Value(v) => status(env, 0.0, v),
        Answer::Raised(name, message) => {
            let pair = (|| -> Result<Raw, Why> {
                let arr = new_array(env, 2)?;
                set_index(env, arr, 0, make_string(env, &name)?)?;
                set_index(env, arr, 1, make_string(env, &message)?)?;
                Ok(arr)
            })();
            match pair {
                Ok(pair) => status(env, 1.0, pair),
                Err(why) => back(env, why),
            }
        }
        Answer::Back(why) => back(env, why),
    }
}

unsafe fn back(env: Env, why: Why) -> Raw {
    match make_string(env, why.reason()) {
        Ok(text) => status(env, 2.0, text),
        Err(_) => ptr::null_mut(),
    }
}

unsafe fn status(env: Env, code: f64, value: Raw) -> Raw {
    let made = (|| -> Result<Raw, Why> {
        let arr = new_array(env, 2)?;
        set_index(env, arr, 0, make_number(env, code)?)?;
        set_index(env, arr, 1, value)?;
        Ok(arr)
    })();
    made.unwrap_or(ptr::null_mut())
}

/// The core's answer made into the wrapper's: its value (made by `make`;
/// a failure there is the binding's) or its exception's name and message.
pub unsafe fn answer<T>(
    env: Env,
    result: Result<T, (String, String)>,
    make: impl FnOnce(Env, &T) -> Result<Raw, Why>,
) -> Answer {
    match result {
        Ok(v) => match make(env, &v) {
            Ok(raw) => Answer::Value(raw),
            Err(_) => Answer::Back(Why::Bind),
        },
        Err((name, message)) => Answer::Raised(name, message),
    }
}

// ---------------------------------------------------------------- reading

unsafe fn type_of(env: Env, v: Raw) -> Result<sys::napi_valuetype, Why> {
    let mut t = 0;
    ok(sys::napi_typeof(env, v, &mut t))?;
    Ok(t)
}

pub unsafe fn is_null(env: Env, v: Raw) -> Result<bool, Why> {
    Ok(type_of(env, v)? == sys::ValueType::napi_null)
}

pub unsafe fn is_undefined(env: Env, v: Raw) -> Result<bool, Why> {
    Ok(type_of(env, v)? == sys::ValueType::napi_undefined)
}

/// A `number`, bit for bit (`-0`, `NaN`, integers past 2^53 included).
pub unsafe fn read_number(env: Env, v: Raw) -> Result<f64, Why> {
    if type_of(env, v)? != sys::ValueType::napi_number {
        return Err(Why::Type);
    }
    let mut x = 0.0;
    ok(sys::napi_get_value_double(env, v, &mut x))?;
    Ok(x)
}

pub unsafe fn read_bool(env: Env, v: Raw) -> Result<bool, Why> {
    if type_of(env, v)? != sys::ValueType::napi_boolean {
        return Err(Why::Type);
    }
    let mut b = false;
    ok(sys::napi_get_value_bool(env, v, &mut b))?;
    Ok(b)
}

/// A `string`, read as UTF-16; a lone surrogate does not cross.
pub unsafe fn read_string(env: Env, v: Raw) -> Result<String, Why> {
    if type_of(env, v)? != sys::ValueType::napi_string {
        return Err(Why::Type);
    }
    let mut len = 0usize;
    ok(sys::napi_get_value_string_utf16(
        env,
        v,
        ptr::null_mut(),
        0,
        &mut len,
    ))?;
    let mut units = vec![0u16; len + 1];
    let mut got = 0usize;
    ok(sys::napi_get_value_string_utf16(
        env,
        v,
        units.as_mut_ptr(),
        len + 1,
        &mut got,
    ))?;
    String::from_utf16(&units[..got]).map_err(|_| Why::Surrogate)
}

unsafe fn same(env: Env, a: Raw, b: Raw) -> Result<bool, Why> {
    let mut yes = false;
    ok(sys::napi_strict_equals(env, a, b, &mut yes))?;
    Ok(yes)
}

unsafe fn call_intrinsic(env: Env, f: sys::napi_ref, this: Raw, args: &[Raw]) -> Result<Raw, Why> {
    let mut out = ptr::null_mut();
    let status = sys::napi_call_function(
        env,
        this,
        deref(env, f)?,
        args.len(),
        args.as_ptr(),
        &mut out,
    );
    checked(env, status)?;
    Ok(out)
}

/// An object (not a proxy: reading one runs its traps) whose prototype is
/// `expected` (`None`: `Object.prototype` or `null`).
unsafe fn plain_object(env: Env, v: Raw, expected: Option<sys::napi_ref>) -> Result<(), Why> {
    if type_of(env, v)? != sys::ValueType::napi_object {
        return Err(Why::Type);
    }
    let found = intrinsics(env)?;
    let undefined = make_undefined(env)?;
    let proxy = call_intrinsic(env, found.is_proxy, undefined, &[v])?;
    if read_bool(env, proxy)? {
        return Err(Why::Type);
    }
    let mut proto = ptr::null_mut();
    ok(sys::napi_get_prototype(env, v, &mut proto))?;
    let fits = match expected {
        Some(r) => same(env, proto, deref(env, r)?)?,
        None => {
            type_of(env, proto)? == sys::ValueType::napi_null
                || same(env, proto, deref(env, found.object_prototype)?)?
        }
    };
    if fits {
        Ok(())
    } else {
        Err(Why::Type)
    }
}

/// Items an array conversion reserves before reading them.
const MAX_RESERVED: usize = 4096;

/// The items of an array whose prototype is `Array.prototype`, every
/// index present (`i in xs`: a hole does not cross). An index is read as
/// the original's `xs[i]` reads it (through a getter, once); a getter that
/// throws does not cross.
pub unsafe fn array_items(env: Env, v: Raw) -> Result<Vec<Raw>, Why> {
    let mut is_array = false;
    ok(sys::napi_is_array(env, v, &mut is_array))?;
    if !is_array {
        return Err(Why::Type);
    }
    plain_object(env, v, Some(intrinsics(env)?.array_prototype))?;
    let mut len = 0u32;
    ok(sys::napi_get_array_length(env, v, &mut len))?;
    // At most MAX_RESERVED items reserved up front: a holey array
    // (`xs.length = 2 ** 32 - 1`) has a length but no items, and reserving
    // its length (34 GB) aborts the process, which nothing catches.
    let mut items = Vec::with_capacity((len as usize).min(MAX_RESERVED));
    for i in 0..len {
        let mut has = false;
        checked(env, sys::napi_has_element(env, v, i, &mut has))?;
        if !has {
            return Err(Why::Type);
        }
        let mut item = ptr::null_mut();
        checked(env, sys::napi_get_element(env, v, i, &mut item))?;
        items.push(item);
    }
    Ok(items)
}

/// The declared properties of a plain object (prototype `Object.prototype`
/// or `null`, not an array, not a proxy), in `names` order, `None` where
/// absent. Every own property must be a declared name holding a value
/// (no getter), enumerable; a missing required one does not cross either.
pub unsafe fn object_fields(
    env: Env,
    v: Raw,
    names: &[&str],
    required: &[bool],
) -> Result<Vec<Option<Raw>>, Why> {
    let mut is_array = false;
    ok(sys::napi_is_array(env, v, &mut is_array))?;
    if is_array {
        return Err(Why::Type);
    }
    plain_object(env, v, None)?;
    let found = intrinsics(env)?;
    let mut keys = ptr::null_mut();
    ok(sys::napi_get_all_property_names(
        env,
        v,
        sys::KeyCollectionMode::own_only,
        sys::KeyFilter::all_properties,
        sys::KeyConversion::numbers_to_strings,
        &mut keys,
    ))?;
    let mut count = 0u32;
    ok(sys::napi_get_array_length(env, keys, &mut count))?;
    let mut out: Vec<Option<Raw>> = vec![None; names.len()];
    let undefined = make_undefined(env)?;
    // Properties usually come in the declared order; a map of the names
    // only when one does not (one lookup per property either way).
    let mut index: Option<HashMap<&str, usize>> = None;
    for i in 0..count {
        let mut key = ptr::null_mut();
        ok(sys::napi_get_element(env, keys, i, &mut key))?;
        if type_of(env, key)? != sys::ValueType::napi_string {
            return Err(Why::Type);
        }
        let name = read_string(env, key).map_err(|_| Why::Type)?;
        let at = match names.get(i as usize) {
            Some(n) if *n == name => Some(i as usize),
            _ => index
                .get_or_insert_with(|| names.iter().enumerate().map(|(k, n)| (*n, k)).collect())
                .get(name.as_str())
                .copied(),
        };
        let Some(at) = at else {
            return Err(Why::Type);
        };
        let descriptor = call_intrinsic(env, found.own_property, undefined, &[v, key])?;
        let mut has_value = false;
        let value_key = make_string(env, "value")?;
        ok(sys::napi_has_own_property(
            env,
            descriptor,
            value_key,
            &mut has_value,
        ))?;
        if !has_value || !read_bool(env, property(env, descriptor, "enumerable")?)? {
            return Err(Why::Type);
        }
        out[at] = Some(property(env, descriptor, "value")?);
    }
    for (at, slot) in out.iter().enumerate() {
        if slot.is_none() && required[at] {
            return Err(Why::Type);
        }
    }
    Ok(out)
}

type Each<'a> = &'a mut dyn FnMut(Env, Raw, Raw) -> Result<(), Why>;

struct EachState<'a> {
    each: Each<'a>,
    failed: Option<Why>,
}

thread_local! {
    /// The `EachState` of the `forEach` running on this thread (a value
    /// of a map may be a map: the outer one is put back after).
    static EACH: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
}

/// `forEach`'s callback, made once per environment (`init`).
unsafe extern "C" fn each_entry(env: Env, info: Info) -> Raw {
    let mut argv = [ptr::null_mut(); 2];
    let mut argc = 2usize;
    let data = EACH.with(Cell::get);
    if sys::napi_get_cb_info(
        env,
        info,
        &mut argc,
        argv.as_mut_ptr(),
        ptr::null_mut(),
        ptr::null_mut(),
    ) != sys::Status::napi_ok
        || data.is_null()
    {
        return ptr::null_mut();
    }
    let state = &mut *(data as *mut EachState);
    if state.failed.is_none() {
        if let Err(why) = (state.each)(env, argv[1], argv[0]) {
            state.failed = Some(why);
        }
    }
    ptr::null_mut()
}

/// Every `(key, value)` of a `Map` (prototype `Map.prototype`, not a
/// proxy), in insertion order, through the `forEach` the linking code
/// took; `each` reads them while the callback's handles live.
pub unsafe fn map_entries(env: Env, v: Raw, each: Each) -> Result<(), Why> {
    let found = intrinsics(env)?;
    plain_object(env, v, Some(found.map_prototype))?;
    // The `size` getter throws for anything but a real Map.
    call_intrinsic(env, found.map_size, v, &[])?;
    let callback = deref(env, found.each_entry)?;
    let mut state = EachState { each, failed: None };
    let outer = EACH.with(|c| c.replace(&mut state as *mut EachState as *mut c_void));
    let walked = call_intrinsic(env, found.map_for_each, v, &[callback]);
    EACH.with(|c| c.set(outer));
    walked?;
    match state.failed {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- making

pub unsafe fn make_number(env: Env, x: f64) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_create_double(env, x, &mut v))?;
    Ok(v)
}

pub unsafe fn make_bool(env: Env, b: bool) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_get_boolean(env, b, &mut v))?;
    Ok(v)
}

pub unsafe fn make_string(env: Env, s: &str) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_create_string_utf8(
        env,
        s.as_ptr().cast(),
        s.len() as isize,
        &mut v,
    ))?;
    Ok(v)
}

pub unsafe fn make_null(env: Env) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_get_null(env, &mut v))?;
    Ok(v)
}

pub unsafe fn make_undefined(env: Env) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_get_undefined(env, &mut v))?;
    Ok(v)
}

pub unsafe fn new_array(env: Env, len: usize) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_create_array_with_length(env, len, &mut v))?;
    Ok(v)
}

pub unsafe fn set_index(env: Env, array: Raw, i: usize, item: Raw) -> Result<(), Why> {
    let i = u32::try_from(i).map_err(|_| Why::Bind)?;
    ok(sys::napi_set_element(env, array, i, item))
}

/// A plain object (`Object.prototype`); properties go in the declared
/// order.
pub unsafe fn new_object(env: Env) -> Result<Raw, Why> {
    let mut v = ptr::null_mut();
    ok(sys::napi_create_object(env, &mut v))?;
    Ok(v)
}

pub unsafe fn set_named(env: Env, object: Raw, name: &str, value: Raw) -> Result<(), Why> {
    let key = make_string(env, name)?;
    ok(sys::napi_set_property(env, object, key, value))
}

/// `new Map()` through the constructor the linking code took.
pub unsafe fn new_map(env: Env) -> Result<Raw, Why> {
    let found = intrinsics(env)?;
    let mut v = ptr::null_mut();
    ok(sys::napi_new_instance(
        env,
        deref(env, found.map)?,
        0,
        ptr::null(),
        &mut v,
    ))?;
    Ok(v)
}

pub unsafe fn map_set(env: Env, map: Raw, key: Raw, value: Raw) -> Result<(), Why> {
    let found = intrinsics(env)?;
    call_intrinsic(env, found.map_set, map, &[key, value]).map(|_| ())
}

/// `rustportEcho(x)`: a number back as `[0, x]`, through the same path a
/// wrapper takes. The function comparison times it as one crossing.
unsafe extern "C" fn echo(env: Env, info: Info) -> Raw {
    call::<1>(env, info, |env, args| match read_number(env, args[0]) {
        Ok(x) => answer(env, Ok::<f64, (String, String)>(x), |env, x| {
            make_number(env, *x)
        }),
        Err(why) => Answer::Back(why),
    })
}

/// Registers `init`, `rustportEcho` and each wrapper on `exports`.
pub unsafe fn export(env: Env, exports: Raw, table: &[(&CStr, Callback)]) -> Result<(), Why> {
    let fixed = [
        (c"init", init as Callback),
        (c"rustportEcho", echo as Callback),
    ];
    let all = fixed.into_iter().chain(table.iter().copied());
    for (name, callback) in all {
        let mut f = ptr::null_mut();
        ok(sys::napi_create_function(
            env,
            name.as_ptr(),
            usize::MAX as isize,
            Some(callback),
            ptr::null_mut(),
            &mut f,
        ))?;
        ok(sys::napi_set_named_property(env, exports, name.as_ptr(), f))?;
    }
    Ok(())
}
