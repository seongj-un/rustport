//! Where the runtime has what a program uses of the JDK.
//!
//! What the runtime has is read from its own source ([`super::super::RUNTIME_JVM`]):
//! [`TABLE`] only says under which name to look. A member whose function is
//! not there yet stops the conversion, and passes as soon as the runtime
//! gets it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, OnceLock};

use super::super::RUNTIME_JVM;
use super::super::names;
use crate::ir::Type;

/// The JDK types the rules know, as text.
///
/// `= <type> | <Rust type> | <files>` starts a type. `$0` and `$1` are its
/// type arguments; a Rust type of `-` is one no value has a type for; one in
/// lower case is a module. The files are those of `src/jvm/` that define its
/// members (`mod` is `src/jvm.rs`).
///
/// The lines after it name the members whose Rust name is not the snake_case
/// of the Java one, separated by `;`: `remove(int) remove_at`. A name may
/// carry the file it is in (`string_of@mod`), and `-` is a member that needs
/// no function (`intValue()` is a cast). `new` stands for every constructor
/// that is not listed, and `*` for every other member.
const TABLE: &str = "
= java.lang.Object | V | object
new() -; toString() to_jstring; getClass() class_name
= array | Array<$0> | array
clone() clone_array
= java.lang.Enum | - | enums
toString() text
= java.lang.Comparable | - | object
= java.lang.Iterable | - | iterator
= java.lang.Runnable | Func0<()> | function
* -
= java.lang.AutoCloseable | - |
* -
= java.lang.CharSequence | - | string
= java.lang.String | JString | string
new() -; new(String) -; new(char[]) from_char_array; new(char[],int,int) from_char_array_range
substring(int) substring_from; indexOf(int,int) index_of_from; indexOf(String,int) index_of_from
lastIndexOf(int,int) last_index_of_from; lastIndexOf(String,int) last_index_of_from
startsWith(String,int) starts_with_at; toString() -; split(String,int) split_limit
format(String,Object[]) format@format; format(Locale,String,Object[]) format@format; formatted(Object[]) format@format
valueOf(char[]) from_char_array; copyValueOf(char[]) from_char_array; valueOf(Object) string_of@mod
valueOf(char) string_of@mod; valueOf(int) string_of@mod; valueOf(long) string_of@mod; valueOf(double) string_of@mod
valueOf(float) string_of@mod; valueOf(boolean) string_of@mod
= java.lang.StringBuilder | StringBuilder | string_builder
new(int) new; new(String) from_text; new(CharSequence) from_text
append(CharSequence,int,int) append_range; append(char[]) append_chars; substring(int) substring_from
indexOf(String,int) index_of_from; toString() to_jstring
= java.lang.Number | - |
toString() string_of@mod; hashCode() hash_code@object; equals(Object) equals@object; * -
= java.lang.Integer | integer | integer
SIZE -; BYTES -; parseInt(String,int) parse_int_radix; valueOf(int) -; valueOf(String) parse_int
valueOf(String,int) parse_int_radix; toString(int,int) to_string_radix; compareTo(Integer) compare; hashCode(int) -
max(int,int) max@math; min(int,int) min@math; sum(int,int) -
= java.lang.Long | long | long
SIZE -; BYTES -; parseLong(String,int) parse_long_radix; valueOf(long) -; valueOf(String) parse_long
toString(long,int) to_string_radix; compareTo(Long) compare; hashCode(long) of_long@hash
max(long,long) max@math; min(long,long) min@math; sum(long,long) -
= java.lang.Short | short | short
valueOf(short) -; compareTo(Short) compare
= java.lang.Byte | byte | byte
valueOf(byte) -; compareTo(Byte) compare
= java.lang.Double | double | double
NaN NAN; valueOf(double) -; valueOf(String) parse_double; compareTo(Double) compare; hashCode(double) of_double@hash
isNaN() is_nan; isNaN(double) is_nan
max(double,double) max@math; min(double,double) min@math; sum(double,double) -
= java.lang.Float | float | float
NaN NAN; valueOf(float) -; valueOf(String) parse_float; compareTo(Float) compare
isNaN() is_nan; isNaN(float) is_nan
max(float,float) max@math; min(float,float) min@math; sum(float,float) -
= java.lang.Boolean | - | object
TRUE -; FALSE -; parseBoolean(String) equals_ignore_case@string; valueOf(boolean) -; valueOf(String) equals_ignore_case@string
toString() string_of@mod; toString(boolean) string_of@mod; booleanValue() -; compare(boolean,boolean) compare_to
hashCode(boolean) of_bool@hash
= java.lang.Character | character | character
valueOf(char) -; toString() string_of@mod; charValue() -; compareTo(Character) compare; hashCode() -; hashCode(char) -
equals(Object) equals@object
= java.lang.Math | math | math
round(float) round_float
= java.lang.System | system | system
out -; err -; in input
= java.io.PrintStream | PrintStream | system
println() out_println; print(char[]) out_print_chars; println(char[]) out_println_chars
print(boolean) out_print; print(char) out_print; print(int) out_print; print(long) out_print; print(float) out_print
print(double) out_print; print(String) out_print; print(Object) out_print
println(boolean) out_println; println(char) out_println; println(int) out_println; println(long) out_println
println(float) out_println; println(double) out_println; println(String) out_println; println(Object) out_println
printf(String,Object[]) out_printf; format(String,Object[]) out_printf; printf(Locale,String,Object[]) out_printf
format(Locale,String,Object[]) out_printf; flush() -; write(int) write@print_stream; close() close@print_stream
append(CharSequence) append@print_stream; append(char) append@print_stream; * out_*
= java.io.InputStream | InputStream | input_stream
read(byte[]) read_into
= java.io.Reader | Reader | reader
read(char[]) read_into
= java.io.InputStreamReader | Reader | input_stream_reader
new(InputStream,Charset) new
= java.io.StringReader | Reader | string_reader
= java.io.BufferedReader | BufferedReader | buffered_reader
new(Reader,int) with_size
= java.util.Scanner | Scanner | scanner
new(InputStream,Charset) new; new(String) from_text; new(File) from_file; new(Path) from_file
= java.nio.charset.StandardCharsets | - |
UTF_8 -
= java.util.Locale | - |
* -
= java.lang.Throwable | Throwable | throwable
new() without_message; new(String) new; new(String,Throwable) with_cause; new(Throwable) from_cause; new(Object) new
new(IOException) from_cause; new(String,IOException) with_cause; new(int) for_index
new(String,String,String) for_files; getLocalizedMessage() get_message; toString() to_jstring
= java.util.Collection | Collection<$0> | collection
toArray(Object[]) to_array; toArray(IntFunction) to_array
= java.util.List | List<$0> | list collection
add(int,Object) add_at; addAll(int,Collection) add_all_at; remove(int) remove_at
= java.util.ArrayList | List<$0> | array_list
new(int) with_capacity; new(Collection) from
= java.util.LinkedList | LinkedList<$0> | linked_list deque queue list collection
new(Collection) from; add(int,Object) add_at; remove() remove_head
= java.util.Vector | List<$0> | list
= java.util.Stack | Stack<$0> | stack list
= java.util.Queue | Queue<$0> | queue collection
remove() remove_head
= java.util.Deque | Deque<$0> | deque queue collection
remove() remove_head
= java.util.ArrayDeque | Deque<$0> | array_deque deque queue collection
new(int) with_capacity; new(Collection) from
= java.util.PriorityQueue | Queue<$0> | priority_queue queue collection
new(int) with_capacity; new(Comparator) with_comparator; new(int,Comparator) with_capacity_and_comparator; new(Collection) from
= java.util.Set | Set<$0> | set collection
= java.util.HashSet | Set<$0> | hash_set
new(int) with_capacity; new(int,float) with_load_factor; new(Collection) from
= java.util.LinkedHashSet | Set<$0> | hash_set
new(int) with_capacity; new(Collection) from
= java.util.SortedSet | TreeSet<$0> | tree_set
= java.util.NavigableSet | TreeSet<$0> | tree_set
headSet(Object,boolean) head_set_to; tailSet(Object,boolean) tail_set_from
subSet(Object,boolean,Object,boolean) sub_set_between
= java.util.TreeSet | TreeSet<$0> | tree_set collection
new(Comparator) with_comparator; new(Collection) from
= java.util.EnumSet | Set<$0> | enum_map
= java.util.Map | Map<$0, $1> | map
= java.util.HashMap | Map<$0, $1> | hash_map
new(int) with_capacity; new(int,float) with_load_factor; new(Map) from
= java.util.LinkedHashMap | Map<$0, $1> | hash_map
new(int) with_capacity; new(int,float) with_load_factor; new(int,float,boolean) with_access_order; new(Map) from
= java.util.SortedMap | TreeMap<$0, $1> | tree_map
= java.util.NavigableMap | TreeMap<$0, $1> | tree_map
headMap(Object,boolean) head_map_to; tailMap(Object,boolean) tail_map_from
subMap(Object,boolean,Object,boolean) sub_map_between
= java.util.TreeMap | TreeMap<$0, $1> | tree_map map
new(Comparator) with_comparator; new(Map) from
= java.util.EnumMap | Map<$0, $1> | enum_map
new(Class) new; new(Map) from
= java.util.Map.Entry | Entry<$0, $1> | entry
comparingByKey(Comparator) comparing_by_key_with; comparingByValue(Comparator) comparing_by_value_with
= java.util.AbstractMap.SimpleEntry | Entry<$0, $1> | entry
= java.util.Iterator | Iterator<$0> | iterator
= java.util.Comparator | Comparator<$0> | comparator
thenComparing(Function) then_comparing_key; thenComparing(Function,Comparator) then_comparing_key_with
comparing(Function,Comparator) comparing_with
= java.util.Collections | collections | collections
sort(List,Comparator) sort_with; binarySearch(List,Object,Comparator) binary_search_with
max(Collection,Comparator) max_with; min(Collection,Comparator) min_with
reverseOrder() reverse_order@comparator; reverseOrder(Comparator) reversed@comparator
= java.util.Arrays | arrays | arrays
sort(int[],int,int) sort_range; sort(Object[],int,int) sort_range; sort(Object[],Comparator) sort_with
fill(int[],int,int,int) fill_range; fill(char[],int,int,char) fill_range
stream(int[]) int_stream; stream(long[]) long_stream; stream(double[]) double_stream
stream(int[],int,int) int_stream_range; stream(Object[],int,int) stream_range
= java.util.Objects | objects | objects
hash(Object[]) of_values@hash; toString(Object,String) to_string_or; requireNonNull(Object,String) require_non_null_message
= java.util.Optional | Optional<$0> | optional
orElseThrow(Supplier) or_else_throw_with
= java.util.Random | Random | random
nextInt(int) next_int_below; nextInt(int,int) next_int_in
= java.util.function.Function | Func1<$0, $1> | function
* -
= java.util.function.BiFunction | Func2<$0, $1, $2> | function
* -
= java.util.function.UnaryOperator | Func1<$0, $0> | function
* -
= java.util.function.BinaryOperator | Func2<$0, $0, $0> | function
* -
= java.util.function.Supplier | Func0<$0> | function
* -
= java.util.function.Consumer | Func1<$0, ()> | function
* -
= java.util.function.BiConsumer | Func2<$0, $1, ()> | function
* -
= java.util.function.Predicate | Func1<$0, bool> | function
* -
= java.util.function.BiPredicate | Func2<$0, $1, bool> | function
* -
= java.util.function.IntFunction | Func1<i32, $0> | function
* -
= java.util.function.LongFunction | Func1<i64, $0> | function
* -
= java.util.function.DoubleFunction | Func1<f64, $0> | function
* -
= java.util.function.ToIntFunction | Func1<$0, i32> | function
* -
= java.util.function.ToLongFunction | Func1<$0, i64> | function
* -
= java.util.function.ToDoubleFunction | Func1<$0, f64> | function
* -
= java.util.function.ToIntBiFunction | Func2<$0, $1, i32> | function
* -
= java.util.function.ToLongBiFunction | Func2<$0, $1, i64> | function
* -
= java.util.function.ToDoubleBiFunction | Func2<$0, $1, f64> | function
* -
= java.util.function.IntUnaryOperator | Func1<i32, i32> | function
* -
= java.util.function.LongUnaryOperator | Func1<i64, i64> | function
* -
= java.util.function.DoubleUnaryOperator | Func1<f64, f64> | function
* -
= java.util.function.IntBinaryOperator | Func2<i32, i32, i32> | function
* -
= java.util.function.LongBinaryOperator | Func2<i64, i64, i64> | function
* -
= java.util.function.DoubleBinaryOperator | Func2<f64, f64, f64> | function
* -
= java.util.function.IntPredicate | Func1<i32, bool> | function
* -
= java.util.function.LongPredicate | Func1<i64, bool> | function
* -
= java.util.function.DoublePredicate | Func1<f64, bool> | function
* -
= java.util.function.IntConsumer | Func1<i32, ()> | function
* -
= java.util.function.LongConsumer | Func1<i64, ()> | function
* -
= java.util.function.DoubleConsumer | Func1<f64, ()> | function
* -
= java.util.function.ObjIntConsumer | Func2<$0, i32, ()> | function
* -
= java.util.function.IntSupplier | Func0<i32> | function
* -
= java.util.function.LongSupplier | Func0<i64> | function
* -
= java.util.function.DoubleSupplier | Func0<f64> | function
* -
= java.util.function.BooleanSupplier | Func0<bool> | function
* -
= java.util.function.IntToLongFunction | Func1<i32, i64> | function
* -
= java.util.function.IntToDoubleFunction | Func1<i32, f64> | function
* -
= java.util.function.LongToIntFunction | Func1<i64, i32> | function
* -
= java.util.function.LongToDoubleFunction | Func1<i64, f64> | function
* -
= java.util.function.DoubleToIntFunction | Func1<f64, i32> | function
* -
= java.util.function.DoubleToLongFunction | Func1<f64, i64> | function
* -
= java.util.stream.Stream | Stream<'static, $0> | stream stages collector
iterate(Object,Predicate,UnaryOperator) iterate_while; sorted(Comparator) sorted_by
reduce(BinaryOperator) reduce_all; reduce(Object,BiFunction,BinaryOperator) fold
= java.util.stream.IntStream | IntStream<'static> | int_stream number_stream stages
iterate(int,IntPredicate,IntUnaryOperator) iterate_while; reduce(IntBinaryOperator) reduce_all
= java.util.stream.LongStream | LongStream<'static> | long_stream number_stream stages
iterate(long,LongPredicate,LongUnaryOperator) iterate_while; reduce(LongBinaryOperator) reduce_all
= java.util.stream.DoubleStream | DoubleStream<'static> | double_stream number_stream stages
reduce(DoubleBinaryOperator) reduce_all
= java.util.stream.Collector | Collector<'static, $0, $2> | collector
= java.util.stream.Collectors | collectors | collectors
toMap(Function,Function,BinaryOperator) to_map_merging; toMap(Function,Function,BinaryOperator,Supplier) to_map_in
groupingBy(Function,Collector) grouping_by_with; groupingBy(Function,Supplier,Collector) grouping_by_in
partitioningBy(Predicate,Collector) partitioning_by_with
joining(CharSequence,CharSequence,CharSequence) joining_between; reducing(BinaryOperator) reducing_all
= java.util.OptionalInt | OptionalInt | optional_int
getAsInt() -; orElseThrow(Supplier) or_else_throw_with; toString() to_jstring
= java.util.OptionalLong | OptionalLong | optional_long optional_int
getAsLong() -; orElseThrow(Supplier) or_else_throw_with; toString() to_jstring
= java.util.OptionalDouble | OptionalDouble | optional_double optional_int
getAsDouble() -; orElseThrow(Supplier) or_else_throw_with; toString() to_jstring
= java.util.IntSummaryStatistics | IntSummaryStatistics | int_summary_statistics
toString() to_jstring
= java.util.LongSummaryStatistics | LongSummaryStatistics | long_summary_statistics int_summary_statistics
toString() to_jstring
= java.util.DoubleSummaryStatistics | DoubleSummaryStatistics | double_summary_statistics int_summary_statistics
toString() to_jstring
= java.io.Serializable | - |
= java.io.Closeable | - |
* -
";

/// A type of [`TABLE`].
struct Row {
    /// `List<$0>`, `integer`; `None` for `-`.
    rust: Option<&'static str>,
    files: Vec<&'static str>,
    /// Java's member to the Rust name, with `@` and its file.
    members: BTreeMap<&'static str, &'static str>,
}

fn table() -> &'static BTreeMap<&'static str, Row> {
    static ROWS: OnceLock<BTreeMap<&'static str, Row>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let mut rows = BTreeMap::new();
        for block in TABLE.split("\n= ").skip(1) {
            let (head, members) = block.split_once('\n').unwrap_or((block, ""));
            let mut parts = head.split('|').map(str::trim);
            let java = parts.next().unwrap_or_default();
            let row = Row {
                rust: parts.next().filter(|r| *r != "-"),
                files: parts
                    .next()
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect(),
                members: members
                    .split([';', '\n'])
                    .filter_map(|m| m.trim().rsplit_once(' '))
                    .collect(),
            };
            rows.insert(java, row);
        }
        rows
    })
}

/// The exceptions of the JDK are one type.
fn row(java: &str) -> Option<&'static Row> {
    let exception = java.ends_with("Exception") || java.ends_with("Error");
    table().get(if exception {
        "java.lang.Throwable"
    } else {
        java
    })
}

/// A JDK type as Rust, `jvm::List<{0}>` with `args` in place; why not
/// otherwise.
pub(super) fn rust_type(java: &str, args: &[String]) -> Result<String, String> {
    let missing = || format!("the JVM runtime has no {java}");
    let pattern = row(java).and_then(|r| r.rust).ok_or_else(missing)?;
    if pattern.starts_with(|c: char| c.is_lowercase()) || !has_type(java) {
        return Err(missing());
    }
    let mut rust = format!("jvm::{pattern}");
    for i in 0..3 {
        // A raw type (`List` without arguments) holds any object.
        let arg = args.get(i).map_or("jvm::V", String::as_str);
        rust = rust.replace(&format!("${i}"), arg);
    }
    Ok(rust)
}

/// The JDK type that `name` is in a source: `ArrayList`, `Map.Entry`,
/// `java.util.List`.
pub(super) fn java_type(name: &str) -> Option<&'static str> {
    let is = |java: &str| {
        let rest = java.strip_suffix(name);
        rest.is_some_and(|r| r.is_empty() || r.ends_with('.'))
    };
    table().keys().copied().find(|java| is(java))
}

/// Whether the JDK type has type parameters.
pub(super) fn has_parameters(java: &str) -> bool {
    row(java).is_some_and(|row| row.rust.is_some_and(|r| r.contains('$')))
}

/// Whether the objects of the JDK type are those of one Rust type: a
/// `String`, an `Integer`, and no interface.
pub(super) fn is_exact(java: &str) -> bool {
    let rust = row(java).and_then(|row| row.rust);
    java == "java.lang.Boolean" || rust.is_some_and(|_| !has_parameters(java) && !is_function(java))
}

/// Whether a lambda can be an object of the JDK type.
pub(super) fn is_function(java: &str) -> bool {
    java == "java.util.Comparator" || function_arity(java).is_some()
}

/// How many arguments the function type of a JDK interface takes:
/// `Func2<..>` two. `None` for every other type.
pub(super) fn function_arity(java: &str) -> Option<usize> {
    let rust = row(java)?.rust?;
    rust.strip_prefix("Func")?[..1].parse().ok()
}

/// What an object of a JDK interface that is a function takes and gives, for
/// `args` as its type arguments. `None` for every other type, and for one
/// without its arguments.
pub(super) fn function_types(java: &str, args: &[Type]) -> Option<(Vec<Type>, Type)> {
    if java == "java.util.Comparator" {
        let of = args.first()?.clone();
        return Some((vec![of.clone(), of], Type::JvmInt { bits: 32 }));
    }
    let rust = row(java)?.rust?;
    let inner = rust
        .strip_prefix("Func")?
        .split_once('<')?
        .1
        .strip_suffix('>')?;
    let mut types = Vec::new();
    for one in inner.split(", ") {
        types.push(match one {
            "()" => Type::Void,
            "bool" => Type::Boolean,
            "i32" => Type::JvmInt { bits: 32 },
            "i64" => Type::JvmInt { bits: 64 },
            "f64" => Type::JvmFloat { bits: 64 },
            _ => args
                .get(one.strip_prefix('$')?.parse::<usize>().ok()?)?
                .clone(),
        });
    }
    let gives = types.pop()?;
    Some((types, gives))
}

/// Whether the runtime defines the type a value of `java` has.
fn has_type(java: &str) -> bool {
    let Some(row) = row(java) else { return false };
    let Some(rust) = row.rust else { return true };
    let name = rust.split('<').next().unwrap_or(rust);
    // A tag that only makes values (`ArrayList`) gives a type of another file.
    ["struct", "enum", "type"].iter().any(|word| {
        RUNTIME_JVM
            .iter()
            .any(|(_, text)| defines(text, word, name))
    }) || row.files.iter().any(|f| in_macro(f, name))
}

/// Whether a macro makes the type in the file: `optional_number!(OptionalInt,`.
/// What the call names first is what it makes.
fn in_macro(name: &str, made: &str) -> bool {
    file(name).is_some_and(|text| {
        text.lines()
            .zip(text.lines().skip(1).chain([""]))
            .filter_map(|(line, next)| {
                let (name, rest) = line.split_once("!(")?;
                let is_name = name.chars().all(|c| c.is_alphanumeric() || c == '_');
                is_name.then_some(if rest.is_empty() { next.trim() } else { rest })
            })
            .any(|given| given.split(',').next() == Some(made))
    })
}

/// Whether the runtime has the JDK member `member`, written as
/// [`crate::ir::Program::library_calls`] does.
pub(super) fn has(member: &str) -> bool {
    let Some((java, name)) = split(member) else {
        return false;
    };
    let Some(row) = row(java) else { return false };
    let place = match row.members.get(name).or_else(|| row.members.get("*")) {
        Some(&"-") => return row.rust.is_none() || row.files.is_empty() || in_files(row),
        Some(&"out_*") => "out_",
        Some(place) => place,
        None => {
            let word = name.split('(').next().unwrap_or(name);
            let constant = !name.contains('(');
            let rust = if constant {
                names::screaming(word)
            } else {
                names::snake(word)
            };
            return row.files.iter().any(|f| in_file(f, names::bare(&rust)));
        }
    };
    match place.split_once('@') {
        Some((name, file)) => in_file(file, name),
        None => row.files.iter().any(|f| in_file(f, place)),
    }
}

/// Every file of the row is there.
fn in_files(row: &Row) -> bool {
    row.files.iter().all(|f| file(f).is_some())
}

/// `java.util.List.get(int)` as its type and `get(int)`.
pub(super) fn split(member: &str) -> Option<(&str, &str)> {
    let end = member.find('(').unwrap_or(member.len());
    let dot = member[..end].rfind('.')?;
    Some((&member[..dot], &member[dot + 1..]))
}

fn file(name: &str) -> Option<&'static str> {
    let path = match name {
        "mod" => "src/jvm.rs".to_string(),
        _ => format!("src/jvm/{name}.rs"),
    };
    RUNTIME_JVM.iter().find(|(p, _)| *p == path).map(|f| f.1)
}

fn in_file(name: &str, item: &str) -> bool {
    static WORKING: LazyLock<BTreeSet<(&str, &str)>> = LazyLock::new(|| working(RUNTIME_JVM));
    file(name).is_some_and(|text| {
        ["const", "type"]
            .iter()
            .any(|word| defines(text, word, item))
    }) || WORKING.contains(&(name, item))
}

/// Whose function a call in the runtime is.
#[derive(PartialEq, Debug)]
enum Of<'t> {
    /// `name(..)`, `self.name(..)`, `Self::name(..)`: of the same file.
    Own,
    /// `List::name(..)`, `fixed_list::name(..)`.
    Named(&'t str),
    /// `self.0.name(..)`: of each kind of object that can be inside.
    Inside,
}

/// The functions of the runtime, by file and name, that do their work.
///
/// One with `todo!()` is only declared, and so is every one that calls it: a
/// `List` hands its methods on to the kind of list it is. A method of an
/// argument is not followed: there is no object of a kind that no function
/// can make.
fn working<'t>(files: &[(&'t str, &'t str)]) -> BTreeSet<(&'t str, &'t str)> {
    let stem = |path: &'t str| match path.rsplit('/').next().and_then(|f| f.strip_suffix(".rs")) {
        Some("jvm") => "mod",
        name => name.unwrap_or(path),
    };
    let mut defined = Vec::new();
    let mut lacking: BTreeSet<(usize, &str)> = BTreeSet::new();
    let mut types: BTreeMap<&str, usize> = BTreeMap::new();
    let mut said: Vec<BTreeSet<&str>> = Vec::new();
    for (file, (_, text)) in files.iter().enumerate() {
        let words = words(text);
        for pair in words.windows(2) {
            if ["struct", "enum", "trait"].contains(&pair[0].1) {
                types.insert(pair[1].1, file);
            }
            if pair[0].1 == "fn" {
                let (at, name) = pair[1];
                let body = body(&text[at + name.len()..]);
                if body.contains("todo!(") {
                    lacking.insert((file, name));
                }
                defined.push((file, name, calls(body)));
            }
        }
        said.push(words.into_iter().map(|w| w.1).collect());
    }
    // The files with a type of the traits of another: `impl ListOps for ..`.
    let inside = |of: usize| {
        let traits = types
            .iter()
            .filter(move |(name, at)| **at == of && name.ends_with("Ops"));
        let has = |file: usize| traits.clone().any(|(name, _)| said[file].contains(name));
        (0..files.len())
            .filter(|file| has(*file))
            .collect::<Vec<_>>()
    };
    let inside: Vec<Vec<usize>> = (0..files.len()).map(inside).collect();
    loop {
        let before = lacking.len();
        for (file, name, calls) in &defined {
            let reaches = calls.iter().any(|(of, called)| {
                let is = |at: &usize| lacking.contains(&(*at, *called));
                match of {
                    Of::Own => is(file),
                    Of::Named(of) => {
                        let module = || files.iter().position(|(path, _)| stem(path) == *of);
                        types
                            .get(of)
                            .copied()
                            .or_else(module)
                            .is_some_and(|at| is(&at))
                    }
                    Of::Inside => inside[*file].iter().any(is),
                }
            });
            if reaches {
                lacking.insert((*file, *name));
            }
        }
        if lacking.len() == before {
            break;
        }
    }
    let works = defined
        .iter()
        .filter(|(file, name, _)| !lacking.contains(&(*file, *name)));
    works
        .map(|(file, name, _)| (stem(files[*file].0), *name))
        .collect()
}

/// The words of Rust code outside comments, with where they are.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let code = line.find("//").map_or(line, |at| &line[..at]);
        let words = code.split(|c: char| !c.is_alphanumeric() && c != '_');
        // Where a part of the line begins is told by its address in it.
        let at = |word: &str| start + (word.as_ptr() as usize - line.as_ptr() as usize);
        found.extend(words.filter(|w| !w.is_empty()).map(|w| (at(w), w)));
        start += line.len();
    }
    found
}

/// The calls in a body whose function the text tells.
fn calls(body: &str) -> Vec<(Of<'_>, &str)> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    // The last word of a text, and what is before it.
    let last = |text: &'_ str| text.trim_end_matches(part).len();
    let mut found = Vec::new();
    for (at, _) in body.match_indices('(') {
        let (before, name) = body[..at].split_at(last(&body[..at]));
        let of = if let Some(before) = before.strip_suffix("::") {
            match &before[last(before)..] {
                "Self" | "super" => Of::Own,
                of => Of::Named(of),
            }
        } else if let Some(before) = before.strip_suffix('.') {
            let object: String = before.split_whitespace().collect();
            let object = object.strip_suffix(".clone()").unwrap_or(&object);
            if object.ends_with("self") {
                Of::Own
            } else if object.ends_with("self.0") {
                Of::Inside
            } else {
                continue;
            }
        } else {
            Of::Own
        };
        if !name.is_empty() {
            found.push((of, name));
        }
    }
    found
}

/// Whether `text` defines `name` with the keyword `word`, outside comments
/// and with whole words.
fn defines(text: &str, word: &str, name: &str) -> bool {
    let wanted = format!("{word} {name}");
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(&wanted).any(|(at, _)| {
        let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let rest = &text[at + wanted.len()..];
        !text[line..at].contains("//") && !text[..at].ends_with(part) && !rest.starts_with(part)
    })
}

/// The body of a function from after its name on; empty when it has none.
fn body(rest: &str) -> &str {
    let Some(open) = rest
        .find(['{', ';'])
        .filter(|at| rest[*at..].starts_with('{'))
    else {
        return "";
    };
    let mut depth = 0;
    for (i, c) in rest[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &rest[open..open + i];
        }
    }
    &rest[open..]
}

/// Whether the regular expression means one text, so that the runtime's
/// `split` takes it: plain text, escaped characters, one character in
/// brackets, `\\Q..\\E`. The runtime decides the same way when it runs
/// (`fixed_text` in its `string.rs`), and stops the program for any other.
pub(super) fn is_fixed_text(regex: &str) -> bool {
    if let Some(quoted) = regex.strip_prefix("\\Q") {
        return quoted
            .strip_suffix("\\E")
            .is_some_and(|q| !q.contains("\\E"));
    }
    if let ['[', c, ']'] = regex.chars().collect::<Vec<_>>()[..] {
        return c.is_ascii() && !"^[]\\&".contains(c);
    }
    let mut chars = regex.chars();
    while let Some(c) = chars.next() {
        let plain = match c {
            '\\' => chars
                .next()
                .is_some_and(|c| "tnrf".contains(c) || c.is_ascii() && !c.is_ascii_alphanumeric()),
            c => !"^$.|?*+()[{".contains(c),
        };
        if !plain {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_is_found_by_the_name_of_its_function() {
        // By rule, by the table, in another file, and without a function.
        for member in [
            "java.lang.Integer.parseInt(String)",
            "java.lang.Integer.parseInt(String,int)",
            "java.lang.Integer.MAX_VALUE",
            "java.lang.Integer.max(int,int)",
            "java.lang.Double.NaN",
            "java.lang.String.chars()",
            "java.lang.String.valueOf(int)",
            "java.lang.Number.intValue()",
            "java.lang.IllegalStateException.new(String)",
            "java.lang.System.out",
            "java.io.PrintStream.println(Object)",
            "java.io.PrintStream.println(char[])",
            "java.io.PrintStream.write(int)",
            "java.lang.System.in",
            "java.lang.System.arraycopy(Object,int,Object,int,int)",
            "java.io.BufferedReader.new(Reader,int)",
            "java.util.Scanner.new(String)",
            "java.util.Scanner.new(File)",
            "java.util.Scanner.nextInt()",
        ] {
            assert!(has(member), "{member}");
        }
    }

    #[test]
    fn a_member_without_a_function_is_not_there() {
        for member in [
            "java.lang.Math.sin(double)",
            "java.lang.Math.exp(double)",
            "java.lang.Math.log(double)",
            "java.lang.String.replaceAll(String,String)",
            "java.util.stream.Stream.parallel()",
            "java.util.stream.Collectors.teeing(Collector,Collector,BiFunction)",
            "java.lang.IndexOutOfBoundsException.new(int)",
            "nothing",
        ] {
            assert!(!has(member), "{member}");
        }
    }

    /// A slip in [`TABLE`] would stop programs that the runtime can run, or
    /// ask for a function that does something else.
    #[test]
    fn the_table_names_what_the_frontend_and_the_runtime_have() {
        let list = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/frontends/java/LibraryTable.java"
        ));
        let mut allowed: BTreeSet<(&str, &str)> = BTreeSet::new();
        let mut of = "";
        for line in list.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix("= ") {
                of = name.split(' ').next().unwrap();
                allowed.insert((of, ""));
            } else {
                for member in line.split("; ") {
                    allowed.insert((of, member.split(' ').next().unwrap()));
                }
            }
        }
        let known = |java: &str, member: &str| {
            // Every exception has the row of `Throwable`.
            let one = allowed.iter().any(|(of, m)| {
                *m == member && of.starts_with("java.") && java == "java.lang.Throwable"
            });
            one || allowed.contains(&(java, member))
        };
        let mut unknown = Vec::new();
        let mut absent = BTreeSet::new();
        for (java, row) in table() {
            if !known(java, "") {
                unknown.push(java.to_string());
            }
            for (member, place) in &row.members {
                if *member != "*" && !known(java, member) {
                    unknown.push(format!("{java}.{member}"));
                }
                if matches!(*place, "-" | "out_*") {
                    continue;
                }
                let (name, files) = match place.split_once('@') {
                    Some((name, file)) => (name, vec![file]),
                    None => (*place, row.files.clone()),
                };
                // Declared is enough: its body may come later.
                let there = files.iter().any(|f| {
                    file(f).is_some_and(|text| {
                        ["fn", "const"].iter().any(|word| defines(text, word, name))
                    })
                });
                if !there {
                    absent.insert(format!("{java}.{member} {place}"));
                }
            }
        }
        assert_eq!(unknown, [] as [&str; 0]);
        // Not declared yet.
        assert_eq!(
            absent.into_iter().collect::<Vec<_>>(),
            [
                "java.lang.String.new(char[],int,int) from_char_array_range",
                "java.lang.StringBuilder.append(CharSequence,int,int) append_range",
                "java.lang.StringBuilder.indexOf(String,int) index_of_from",
                "java.lang.Throwable.new(int) for_index",
            ]
        );
    }

    #[test]
    fn a_jdk_type_takes_its_arguments() {
        let ty = |java: &str, args: &[&str]| {
            rust_type(
                java,
                &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            ty("java.util.ArrayList", &["i32"]).unwrap(),
            "jvm::List<i32>"
        );
        assert_eq!(ty("java.util.List", &[]).unwrap(), "jvm::List<jvm::V>");
        assert_eq!(
            ty("java.util.function.BinaryOperator", &["i64"]).unwrap(),
            "jvm::Func2<i64, i64, i64>"
        );
        assert_eq!(ty("java.lang.Exception", &[]).unwrap(), "jvm::Throwable");
        assert_eq!(ty("java.util.Scanner", &[]).unwrap(), "jvm::Scanner");
        assert_eq!(
            ty("java.util.stream.Stream", &["i32"]).unwrap(),
            "jvm::Stream<'static, i32>"
        );
        assert_eq!(
            ty("java.util.stream.LongStream", &[]).unwrap(),
            "jvm::LongStream<'static>"
        );
        // What a collector keeps on the way has no part in it.
        assert_eq!(
            ty("java.util.stream.Collector", &["i32", "jvm::V", "bool"]).unwrap(),
            "jvm::Collector<'static, i32, bool>"
        );
        // A macro makes these.
        for name in [
            "OptionalInt",
            "OptionalLong",
            "OptionalDouble",
            "IntSummaryStatistics",
            "LongSummaryStatistics",
            "DoubleSummaryStatistics",
        ] {
            assert_eq!(
                ty(&format!("java.util.{name}"), &[]).unwrap(),
                format!("jvm::{name}")
            );
        }
        for java in [
            "java.lang.Integer",
            "java.lang.CharSequence",
            "java.util.stream.Collectors",
        ] {
            assert_eq!(
                ty(java, &[]).unwrap_err(),
                format!("the JVM runtime has no {java}")
            );
        }
        assert_eq!(function_arity("java.lang.Runnable"), Some(0));
        assert_eq!(function_arity("java.util.function.IntPredicate"), Some(1));
        assert_eq!(function_arity("java.util.List"), None);
    }

    #[test]
    fn a_macro_makes_the_type_that_it_names_first() {
        assert!(in_macro("optional_int", "OptionalInt"));
        assert!(in_macro(
            "double_summary_statistics",
            "DoubleSummaryStatistics"
        ));
        for (file, name) in [
            ("optional_int", "i32"),
            ("optional_int", "OptionalLong"),
            // It makes the stream, and names what the stream gives.
            ("int_stream", "OptionalInt"),
            ("no_such_file", "OptionalInt"),
        ] {
            assert!(!in_macro(file, name), "{file} {name}");
        }
    }

    /// The members of a stream with one name and other arguments: each has a
    /// function of its own.
    #[test]
    fn a_member_of_a_stream_goes_to_the_function_for_its_arguments() {
        for (member, name) in [
            ("java.util.Arrays.stream(int[])", "int_stream"),
            ("java.util.Arrays.stream(long[])", "long_stream"),
            ("java.util.Arrays.stream(double[])", "double_stream"),
            ("java.util.Arrays.stream(int[],int,int)", "int_stream_range"),
            ("java.util.Arrays.stream(Object[],int,int)", "stream_range"),
            (
                "java.util.stream.Stream.iterate(Object,Predicate,UnaryOperator)",
                "iterate_while",
            ),
            ("java.util.stream.Stream.sorted(Comparator)", "sorted_by"),
            (
                "java.util.stream.Stream.reduce(BinaryOperator)",
                "reduce_all",
            ),
            (
                "java.util.stream.Stream.reduce(Object,BiFunction,BinaryOperator)",
                "fold",
            ),
            (
                "java.util.stream.IntStream.reduce(IntBinaryOperator)",
                "reduce_all",
            ),
            (
                "java.util.stream.Collectors.toMap(Function,Function,BinaryOperator)",
                "to_map_merging",
            ),
            (
                "java.util.stream.Collectors.groupingBy(Function,Supplier,Collector)",
                "grouping_by_in",
            ),
            (
                "java.util.stream.Collectors.reducing(BinaryOperator)",
                "reducing_all",
            ),
        ] {
            let (java, called) = split(member).unwrap();
            assert_eq!(row(java).unwrap().members.get(called), Some(&name));
            assert!(has(member), "{member}");
        }
        // The rest is found by the name alone.
        for member in [
            "java.util.Arrays.stream(Object[])",
            "java.util.List.stream()",
            "java.util.Optional.stream()",
            "java.lang.String.lines()",
            "java.util.stream.Stream.map(Function)",
            "java.util.stream.Stream.reduce(Object,BinaryOperator)",
            "java.util.stream.IntStream.average()",
            "java.util.stream.DoubleStream.sum()",
            "java.util.stream.LongStream.rangeClosed(long,long)",
            "java.util.stream.Collectors.groupingBy(Function)",
            "java.util.OptionalInt.getAsInt()",
            "java.util.OptionalDouble.orElse(double)",
            "java.util.LongSummaryStatistics.getAverage()",
        ] {
            assert!(has(member), "{member}");
        }
    }

    /// The runtime itself says which patterns it takes.
    #[test]
    fn a_pattern_is_known_when_the_runtime_takes_it() {
        use super::super::super::runtime_jvm_tests::JString;
        let mut known = 0;
        for regex in [
            ",",
            "",
            "::",
            "\\.",
            "\\|",
            "\\t",
            "[.]",
            "[^]",
            "[&]",
            "[[]",
            "\\Qa+b\\E",
            "\\Qa",
            "\\Qa\\Eb\\E",
            " ",
            "a\\-b",
            "}",
            "]",
            "\\s+",
            "a|b",
            ".",
            "[ab]",
            "[^a]",
            "\\d",
            "a*",
            "(a)",
            "x{2}",
            "\\",
            "^",
            "[",
            "\u{e9}",
            "[\u{e9}]",
            "\\\u{e9}",
            "\\\\",
        ] {
            let split = std::panic::catch_unwind(|| {
                JString::from("a").split(regex);
            });
            assert_eq!(is_fixed_text(regex), split.is_ok(), "{regex}");
            known += usize::from(split.is_ok());
        }
        assert_eq!(known, 14);
    }

    /// A function that is only declared is not there, nor one that calls it.
    #[test]
    fn a_function_that_reaches_one_without_a_body_is_not_there() {
        let list = "pub struct A;\npub trait ListOps<T> {\n    fn get(&self) -> T;\n    fn size(&self) -> i32;\n}\nimpl A {\n    // fn told() { 1 }\n    pub fn get(&self) -> i32 {\n        self.0.get()\n    }\n    pub fn size(&self) -> i32 {\n        self.0.clone().size()\n    }\n    fn of<T: Fn(i32) -> i32>(\n        x: T,\n    ) -> A {\n        super::fixed::of(x)\n    }\n    fn of_two() -> A {\n        if x { A::of(1) } else { b() }\n    }\n    fn made() -> A {\n        Growing::new()\n    }\n    fn b() -> A {\n        A\n    }\n}\n";
        let growing = "pub struct Growing;\nimpl Growing {\n    pub fn new() -> A {\n        todo!()\n    }\n}\nimpl ListOps<T> for Growing {\n    fn get(&self) -> i32 {\n        if x { y } todo!()\n    }\n    fn size(&self) -> i32 {\n        1\n    }\n}\n";
        let fixed = "pub(super) fn of() -> A {\n    todo!()\n}\npub const M: i32 = 1;\n";
        // What is inside it is not what is inside a list.
        let string = "fn at(&self) -> i32 {\n    self.0.get(1)\n}\n";
        let files = [
            ("src/jvm/list.rs", list),
            ("src/jvm/growing.rs", growing),
            ("src/jvm/fixed.rs", fixed),
            ("src/jvm/string.rs", string),
        ];
        assert_eq!(
            working(&files).into_iter().collect::<Vec<_>>(),
            [
                ("growing", "size"),
                ("list", "b"),
                ("list", "size"),
                ("string", "at")
            ]
        );
        assert_eq!(
            calls(
                "{ a(B::b(self.c(x.d()))); self\n    .0\n    .clone()\n    .e(1); (self.0.f)(2) }"
            ),
            [
                (Of::Own, "a"),
                (Of::Named("B"), "b"),
                (Of::Own, "c"),
                (Of::Inside, "clone"),
                (Of::Inside, "e"),
            ]
        );
        assert!(defines(fixed, "const", "M"));
        assert!(!defines(fixed, "const", "N"));
        assert!(!defines(list, "fn", "tol"));
        assert!(!defines(list, "fn", "told"));
    }
}
