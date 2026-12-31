//! The JVM runtime every converted Java or Kotlin crate gets as
//! `src/jvm.rs` and its submodules in `src/jvm/`: the parts of the JDK's
//! standard library a converted program needs, with the results and
//! messages of JDK 25 (`JvmExpected.java` in rustport checks them against a
//! real run).
//!
//! Conventions, so converted code reads the same everywhere:
//! - A Java class is a module or a type of the same name, a Java method the
//!   function of the same name in snake_case: `Integer.parseInt(s)` is
//!   `jvm::integer::parse_int(&s)?`, `s.charAt(i)` is `s.char_at(i)?`.
//! - An array, a collection, a `StringBuilder` or a `Random` is a handle:
//!   `clone()` gives the same object, as an assignment in Java does, and
//!   `a.same(&b)` is `a == b`. Every method takes `&self`.
//! - A method takes `&T` for what it looks at (`list.contains(&x)`) and `T`
//!   for what it keeps (`list.add(x)`).
//! - What can throw gives `Result<T, jvm::Throwable>`, and so does a method
//!   that is given a closure; closures take values and give a `Result`:
//!   `list.for_each(|x| { ..; Ok(()) })?`.
//! - Where a `Result` has no place the exception is thrown ([`throw`]): one
//!   from the `equals`, `hashCode`, `toString`, `compareTo` or `Comparator`
//!   that a collection calls, `UnsupportedOperationException`, a `null`
//!   where a collection takes none, and `ConcurrentModificationException`
//!   in a `for` loop. [`attempt`] catches both, so a `try` is always
//!   `jvm::attempt(|| ..)`, and `main` is `jvm::run_main(|| ..)`.
//!   `x.or_throw()` throws the exception of a `Result`.
//! - `int` is `i32`, `long` `i64`, `short` `i16`, `byte` `i8`, `char` `u16`
//!   (a UTF-16 unit), `String` [`JString`]. A value that can be `null` is
//!   an `Option`.
//! - `+`, `-` and `*` on `int` and `long` wrap: `a.wrapping_add(b)`. `/`,
//!   `%` and the shifts are [`div`], [`rem`], [`shl`], [`shr`] and
//!   [`ushr`]. `/` and `%` on `double` and `float` are Rust's own.
//! - A cast between integer types is Rust's `as` (`(byte) i` is `i as i8`,
//!   `(int) c` is `c as i32`), and so is one from an integer to `double` or
//!   `float`. From `double` or `float` it is [`to_int`] and the others.
//! - A constructor that opens a file is `open`, not `new`:
//!   `FileReader::open(name)?`. The functions of `Files` are in [`files`].
//!   As in the JDK, a writer that is never closed or flushed loses the text
//!   it still keeps.
//! - What makes a file or a folder, or opens a file to write, has a name
//!   that starts with `rt_`: `new FileWriter(name)` is
//!   `FileWriter::rt_open(name)?`, `f.mkdirs()` is `f.rt_mkdirs()` and
//!   `Files.createFile(path)` is `files::rt_create_file(&path)?`. What
//!   writes to a stream that is open keeps its name.
//! - Where the JDK's answer is not known here, the program stops with a
//!   message (a panic, which no `catch` sees) instead of going on with
//!   another one.

#![allow(dead_code, unused_macros)]
// Converted crates are edition 2021, which has no `if let` chains.
#![allow(clippy::collapsible_if)]

mod array;
mod array_deque;
mod array_list;
pub mod arrays;
mod buffered_reader;
mod buffered_writer;
pub mod byte;
pub mod character;
mod class_init;
mod collection;
pub mod collections;
mod collector;
pub mod collectors;
mod comparator;
mod decimal;
mod deque;
mod disk;
pub mod double;
mod double_stream;
mod double_summary_statistics;
mod entry;
mod enum_map;
mod enum_set;
pub mod enums;
mod erased;
mod exceptions;
mod field;
mod file;
mod file_input_stream;
mod file_output_stream;
mod file_reader;
mod file_writer;
pub mod files;
mod fixed_list;
mod fixed_map;
mod fixed_set;
pub mod float;
pub mod format;
mod function;
pub mod hash;
mod hash_map;
mod hash_set;
mod hash_table;
mod hash_trees;
mod input_stream;
mod input_stream_reader;
mod int_stream;
mod int_summary_statistics;
pub mod integer;
mod iterator;
mod linked_list;
mod list;
mod list_iterator;
pub mod long;
mod long_stream;
mod long_summary_statistics;
mod map;
pub mod math;
mod number_stream;
mod object;
pub mod objects;
mod optional;
mod optional_double;
mod optional_int;
mod optional_long;
mod output_stream;
mod output_stream_writer;
mod partition;
mod past_arrays;
mod path;
mod pipeline;
mod print_stream;
mod print_writer;
mod priority_queue;
mod queue;
mod radix;
mod random;
mod reader;
mod red_black;
mod reversed_list;
mod scanned;
mod scanner;
mod set;
pub mod short;
mod sorted_set;
mod sorting;
mod stack;
mod stages;
mod standard_open_option;
mod stream;
mod stream_sources;
pub mod strict_math;
mod string;
mod string_builder;
mod string_reader;
mod string_writer;
mod sub_list;
mod sub_map;
pub mod system;
mod tables;
mod throw;
mod throwable;
mod tree;
mod tree_map;
mod tree_set;
mod utf8;
mod views;
mod writer;

#[allow(unused_imports)]
pub use array::{Array, Initial};
#[allow(unused_imports)]
pub use array_deque::ArrayDeque;
#[allow(unused_imports)]
pub use array_list::ArrayList;
#[allow(unused_imports)]
pub use buffered_reader::BufferedReader;
#[allow(unused_imports)]
pub use buffered_writer::BufferedWriter;
#[allow(unused_imports)]
pub use class_init::ClassInit;
#[allow(unused_imports)]
pub use collection::{Collection, ToCollection};
#[allow(unused_imports)]
pub use collector::Collector;
#[allow(unused_imports)]
pub use comparator::Comparator;
#[allow(unused_imports)]
pub use deque::Deque;

pub(crate) use disk::seal_mode_caps;
#[allow(unused_imports)]
pub use double_stream::DoubleStream;
#[allow(unused_imports)]
pub use double_summary_statistics::DoubleSummaryStatistics;
#[allow(unused_imports)]
pub use entry::{Entry, SimpleEntry};
#[allow(unused_imports)]
pub use enum_map::EnumMap;
#[allow(unused_imports)]
pub use enum_set::EnumSet;
#[allow(unused_imports)]
pub use enums::Enum;
#[allow(unused_imports)]
pub use field::{Constants, Field, Late, Static};
#[allow(unused_imports)]
pub use file::{File, FileName};
#[allow(unused_imports)]
pub use file_input_stream::FileInputStream;
#[allow(unused_imports)]
pub use file_output_stream::FileOutputStream;
#[allow(unused_imports)]
pub use file_reader::FileReader;
#[allow(unused_imports)]
pub use file_writer::FileWriter;
#[allow(unused_imports)]
pub use function::{Func0, Func1, Func2};
#[allow(unused_imports)]
pub use hash_map::{HashMap, LinkedHashMap};
#[allow(unused_imports)]
pub use hash_set::{HashSet, LinkedHashSet};
#[allow(unused_imports)]
pub use input_stream::InputStream;
#[allow(unused_imports)]
pub use input_stream_reader::InputStreamReader;
#[allow(unused_imports)]
pub use int_stream::IntStream;
#[allow(unused_imports)]
pub use int_summary_statistics::IntSummaryStatistics;
#[allow(unused_imports)]
pub use iterator::{Iterable, Iterate, Iterator};
#[allow(unused_imports)]
pub use linked_list::LinkedList;
#[allow(unused_imports)]
pub use list::List;
#[allow(unused_imports)]
pub use long_stream::LongStream;
#[allow(unused_imports)]
pub use long_summary_statistics::LongSummaryStatistics;
#[allow(unused_imports)]
pub use map::Map;
#[allow(unused_imports)]
pub use math::{Int, Num};
#[allow(unused_imports)]
pub use object::{Object, V, Value, identity_text};
#[allow(unused_imports)]
pub use optional::Optional;
#[allow(unused_imports)]
pub use optional_double::OptionalDouble;
#[allow(unused_imports)]
pub use optional_int::OptionalInt;
#[allow(unused_imports)]
pub use optional_long::OptionalLong;
#[allow(unused_imports)]
pub use output_stream::OutputStream;
#[allow(unused_imports)]
pub use output_stream_writer::OutputStreamWriter;
#[allow(unused_imports)]
pub use path::Path;
#[allow(unused_imports)]
pub use print_stream::{Chars, PrintStream};
#[allow(unused_imports)]
pub use print_writer::{PrintTarget, PrintWriter};
#[allow(unused_imports)]
pub use priority_queue::PriorityQueue;
#[allow(unused_imports)]
pub use queue::Queue;
#[allow(unused_imports)]
pub use random::Random;
#[allow(unused_imports)]
pub use reader::Reader;
#[allow(unused_imports)]
pub use scanner::{Scanned, Scanner};
#[allow(unused_imports)]
pub use set::Set;
#[allow(unused_imports)]
pub use stack::Stack;
#[allow(unused_imports)]
pub use standard_open_option::StandardOpenOption;
#[allow(unused_imports)]
pub use stream::Stream;
#[allow(unused_imports)]
#[cfg(test)]
pub use string::COPIES;
#[allow(unused_imports)]
pub use string::{JString, Needle, Text};
#[allow(unused_imports)]
pub use string_builder::StringBuilder;
#[allow(unused_imports)]
pub use string_reader::StringReader;
#[allow(unused_imports)]
pub use string_writer::StringWriter;
#[allow(unused_imports)]
pub use throw::{OrThrow, attempt, run_main, throw};
#[allow(unused_imports)]
pub use throwable::{Declared, Throwable};
#[allow(unused_imports)]
pub use tree_map::{ToMap, TreeMap};
#[allow(unused_imports)]
pub use tree_set::TreeSet;
#[allow(unused_imports)]
pub use writer::Writer;

/// Stops the program where the JDK goes on with an answer this runtime does
/// not know. A panic, not an exception: the program must not catch it and
/// go on with something else. The rules write calls of it into the program.
pub(crate) fn unsupported(what: &str) -> ! {
    panic!("{what} is outside rustport's JVM runtime");
}

/// A value for [`format::format`] and the others: `jvm::v(&x)`.
pub fn v<T: Value + ?Sized>(x: &T) -> V {
    x.to_value_v()
}

/// `String.valueOf(x)`, `"" + x`: the text of any value, `null` for `None`.
pub fn string_of<T: Value + ?Sized>(x: &T) -> JString {
    x.to_value_v().to_jstring()
}

/// `a / b` on `int` or `long`: toward zero, `MIN_VALUE / -1` is
/// `MIN_VALUE`, and `ArithmeticException: / by zero`.
pub fn div<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    if b == T::ZERO {
        return Err(math::by_zero());
    }
    Ok(a.wrapping_div(b))
}

/// `a % b` on `int` or `long`: the sign of `a`, and `ArithmeticException:
/// / by zero`.
pub fn rem<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    if b == T::ZERO {
        return Err(math::by_zero());
    }
    Ok(a.wrapping_rem(b))
}

/// `a << n`: only the low 5 bits of `n` count for an `int`, 6 for a `long`.
pub fn shl<T: Int>(a: T, n: impl Int) -> T {
    a.shift_left(n.low_bits())
}

/// `a >> n`, keeping the sign; `n` as for [`shl`].
pub fn shr<T: Int>(a: T, n: impl Int) -> T {
    a.shift_right(n.low_bits())
}

/// `a >>> n`, filling with zeros; `n` as for [`shl`].
pub fn ushr<T: Int>(a: T, n: impl Int) -> T {
    a.shift_right_zeros(n.low_bits())
}

/// `(int) x` for a `double` or a `float`: toward zero, the nearest end of
/// the range when `x` is outside it, 0 for `NaN`.
pub fn to_int(x: impl Into<f64>) -> i32 {
    x.into() as i32
}

/// `(long) x` for a `double` or a `float`, as [`to_int`].
pub fn to_long(x: impl Into<f64>) -> i64 {
    x.into() as i64
}

/// `(short) x` for a `double` or a `float`: `(short) (int) x`, so the low
/// 16 bits of the `int` (`(short) 70000.0` is 4464).
pub fn to_short(x: impl Into<f64>) -> i16 {
    to_int(x) as i16
}

/// `(byte) x` for a `double` or a `float`: `(byte) (int) x`.
pub fn to_byte(x: impl Into<f64>) -> i8 {
    to_int(x) as i8
}

/// `(char) x` for a `double` or a `float`: `(char) (int) x`.
pub fn to_char(x: impl Into<f64>) -> u16 {
    to_int(x) as u16
}

// The macros name `jvm::` at the place they are used: every converted
// module has `use crate::jvm;`.

/// The arguments of `Object...`: `&jvm::values!(a, b)` is a `&[V]`. Each
/// may be a value or a reference to one.
macro_rules! value_list {
    () => {
        [] as [jvm::V; 0]
    };
    ($($arg:expr),+ $(,)?) => {{
        #[allow(unused_imports)]
        use jvm::Value as _;
        [$(($arg).to_value_v()),+]
    }};
}

/// `Objects.hash(a, b, ...)`: `jvm::hash!(self.name, self.age)`.
macro_rules! hash_values {
    ($($arg:expr),* $(,)?) => {
        jvm::hash::of_values(&jvm::values!($($arg),*))
    };
}

/// `String.format(format, args...)`: `jvm::format!("%d %s", n, name)?`.
macro_rules! format_values {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::format::format($format, &jvm::values!($($arg),*))
    };
}

/// `System.out.printf(format, args...)`: `jvm::printf!("%d%n", n)?`.
macro_rules! print_format {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::system::out_printf($format, &jvm::values!($($arg),*))
    };
}

/// `System.err.printf(format, args...)`: `jvm::eprintf!("%d%n", n)?`.
macro_rules! error_print_format {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::system::err_printf($format, &jvm::values!($($arg),*))
    };
}

/// `a + b + ...` where one of the first two is a string: `jvm::concat!(a, 1,
/// "x")`. Numbers before the first string are added first in Java. Each value
/// becomes text before the next one is worked out, which may change it.
macro_rules! concat_values {
    ($($arg:expr),+ $(,)?) => {{
        #[allow(unused_imports)]
        use jvm::Value as _;
        let text = jvm::StringBuilder::new();
        $(text.append(&($arg).to_value_v());)+
        text.to_jstring()
    }};
}

#[allow(unused_imports)]
pub(crate) use {
    concat_values as concat, error_print_format as eprintf, format_values as format,
    hash_values as hash, print_format as printf, value_list as values,
};

/// What the runtime's own tests need and a program does not: streams over
/// something other than the system's, the strict readers and writers of
/// `Files`, and `readAllBytes` with less room.
#[cfg(test)]
pub(crate) mod for_tests {
    use std::io::{Read, Write};

    use super::input_stream::Most;
    use super::{
        Array, BufferedReader, InputStream, InputStreamReader, JString, Object, OutputStream,
        OutputStreamWriter, Path, PrintStream, Reader, Stream, Throwable, Writer, files,
    };

    /// `System.in` when it is a file.
    pub(crate) fn input(from: impl Read + 'static) -> InputStream {
        InputStream::over(from)
    }

    /// `System.in` when it is a pipe.
    pub(crate) fn piped_input(from: impl Read + 'static) -> InputStream {
        InputStream::waited(from)
    }

    pub(crate) fn output(to: impl Write + 'static) -> PrintStream {
        PrintStream::over(to)
    }

    pub(crate) fn strict_reader(from: InputStream) -> Reader {
        InputStreamReader::made(from, "", true)
    }

    pub(crate) fn strict_writer(to: OutputStream) -> Writer {
        OutputStreamWriter::made(to, "", true)
    }

    /// The first `length` bytes of a file, as `Files.lines` reads them.
    pub(crate) fn part(file: std::fs::File, length: u64) -> InputStream {
        InputStream::of_part(file, length, "part".into())
    }

    /// The lines of `from`, which call `on_close` when they are closed.
    pub(crate) fn lines_closing(
        from: &BufferedReader,
        on_close: impl Fn() + 'static,
    ) -> Stream<'static, JString> {
        from.lines_closing(on_close)
    }

    /// The most bytes of a file whose length is known, and of what is
    /// counted as it comes.
    pub(crate) fn most_bytes() -> [u64; 2] {
        [Most::OF_JAVA.known, Most::OF_JAVA.counted]
    }

    fn most([known, counted]: [u64; 2]) -> Most {
        Most { known, counted }
    }

    /// What `readAllBytes` says of a file that long, of that many bytes that
    /// came, and of a file that has that many when its length was another.
    pub(crate) fn check_length(bytes: u64) -> [Result<(), Throwable>; 3] {
        let java = Most::OF_JAVA;
        [
            java.check_known(bytes, JString::default),
            java.check_counted(bytes as usize),
            java.check_grown(bytes as usize),
        ]
    }

    /// `readAllBytes` where an array holds no more than `room`.
    pub(crate) fn rest(from: &InputStream, room: [u64; 2]) -> Result<Array<i8>, Throwable> {
        from.rest(most(room))
    }

    /// `Files.readAllBytes` where an array holds no more than `room`.
    pub(crate) fn file_length(path: &Path, room: [u64; 2]) -> Result<usize, Throwable> {
        files::bytes(path, most(room)).map(|bytes| bytes.len())
    }

    /// The first number of elements that is too many for a stream's array.
    pub(crate) const MOST_OF_A_STREAM: i64 = super::pipeline::LONGEST;

    /// How long `s.toArray()` is where an array is shorter than `longest`.
    pub(crate) fn length_within<T: Object>(
        s: &Stream<'_, T>,
        longest: i64,
    ) -> Result<usize, Throwable> {
        s.0.to_vec_within(longest).map(|all| all.len())
    }

    /// The same for `s.sorted().toArray()`, where only `sorted` has less room.
    pub(crate) fn sorted_within<T: Object>(
        s: &Stream<'_, T>,
        longest: i64,
    ) -> Result<usize, Throwable> {
        s.0.sorted_within(None, longest)
            .to_vec()
            .map(|all| all.len())
    }
}
