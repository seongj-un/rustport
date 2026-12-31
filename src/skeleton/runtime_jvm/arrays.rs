//! `java.util.Arrays`.

use super::array::{Initial, bad_copy};
use super::comparator::natural;
use super::exceptions::illegal_argument;
use super::pipeline::Pipe;
use super::stream_sources::{of_array, of_places};
use super::{
    Array, Comparator, DoubleStream, IntStream, JString, List, LongStream, Object, Stream,
    StringBuilder, Throwable, hash, sorting,
};

/// `Arrays.asList(a)`: a list of the array's places. `set` changes the
/// array, `add` and `remove` are not supported.
pub fn as_list<T: Object>(a: &Array<T>) -> List<T> {
    super::fixed_list::of_array(a)
}

/// `Arrays.sort(a)`: in natural order, stable for objects.
pub fn sort<T: Object>(a: &Array<T>) {
    sorting::sort(a.places(), 0, a.length() as usize, None, &|| ());
}

/// `Arrays.sort(a, from, to)`.
pub fn sort_range<T: Object>(a: &Array<T>, from: i32, to: i32) -> Result<(), Throwable> {
    let (from, to) = range(a, from, to)?;
    sorting::sort(a.places(), from, to, None, &|| ());
    Ok(())
}

/// `Arrays.sort(a, by)`: stable, as [`List::sort`].
pub fn sort_with<T: Object>(a: &Array<T>, by: &Comparator<T>) {
    sorting::sort(a.places(), 0, a.length() as usize, Some(by), &|| ());
}

/// `Arrays.stream(a)`, `Stream.of(a)`: the elements as they are when it runs.
pub fn stream<'a, T: Object>(a: &Array<T>) -> Stream<'a, T> {
    Stream(of_array(a))
}

/// `Arrays.stream(a, from, to)`.
pub fn stream_range<'a, T: Object>(
    a: &Array<T>,
    from: i32,
    to: i32,
) -> Result<Stream<'a, T>, Throwable> {
    Ok(Stream(part(a, from, to)?))
}

/// `Arrays.stream(a)` for an `int[]`, `IntStream.of(a)`.
pub fn int_stream<'a>(a: &Array<i32>) -> IntStream<'a> {
    IntStream(of_array(a))
}

/// `Arrays.stream(a, from, to)` for an `int[]`.
pub fn int_stream_range<'a>(
    a: &Array<i32>,
    from: i32,
    to: i32,
) -> Result<IntStream<'a>, Throwable> {
    Ok(IntStream(part(a, from, to)?))
}

/// `Arrays.stream(a)` for a `long[]`, `LongStream.of(a)`.
pub fn long_stream<'a>(a: &Array<i64>) -> LongStream<'a> {
    LongStream(of_array(a))
}

/// `Arrays.stream(a)` for a `double[]`, `DoubleStream.of(a)`.
pub fn double_stream<'a>(a: &Array<f64>) -> DoubleStream<'a> {
    DoubleStream(of_array(a))
}

/// The places `from..to` for a stream.
fn part<'a, T: Object>(a: &Array<T>, from: i32, to: i32) -> Result<Pipe<'a, T>, Throwable> {
    let message = match () {
        () if from > to => format!("origin({from}) > fence({to})"),
        () if from < 0 => format!("Array index out of range: {from}"),
        () if to > a.length() => format!("Array index out of range: {to}"),
        () => return Ok(of_places(a, from, to)),
    };
    let class = "java.lang.ArrayIndexOutOfBoundsException";
    Err(Throwable::new(class, message))
}

fn range<T: Clone>(a: &Array<T>, from: i32, to: i32) -> Result<(usize, usize), Throwable> {
    if from > to {
        return Err(illegal_argument(format!(
            "fromIndex({from}) > toIndex({to})"
        )));
    }
    for (i, bad) in [(from, from < 0), (to, to > a.length())] {
        if bad {
            return Err(Throwable::new(
                "java.lang.ArrayIndexOutOfBoundsException",
                format!("Array index out of range: {i}"),
            ));
        }
    }
    Ok((from as usize, to as usize))
}

/// `Arrays.toString(a)`: `[1, 2]`.
pub fn to_string<T: Object>(a: &Array<T>) -> JString {
    listed(a, T::to_jstring)
}

/// `Arrays.deepToString(a)` for an array of arrays: `[[1, 2], [3]]`.
pub fn deep_to_string<T: Object>(a: &Array<T>) -> JString {
    listed(a, T::deep_text)
}

fn listed<T: Object>(a: &Array<T>, text: impl Fn(&T) -> JString) -> JString {
    let all = StringBuilder::from_text("[");
    for (i, x) in a.into_iter().enumerate() {
        if i > 0 {
            all.append(", ");
        }
        all.append(&text(&x));
    }
    all.append("]").to_jstring()
}

/// `Arrays.fill(a, x)`.
pub fn fill<T: Object>(a: &Array<T>, x: T) {
    a.with(|a| a.fill(x));
}

/// `Arrays.fill(a, from, to, x)`.
pub fn fill_range<T: Object>(a: &Array<T>, from: i32, to: i32, x: T) -> Result<(), Throwable> {
    let (from, to) = range(a, from, to)?;
    a.with(|a| a[from..to].fill(x));
    Ok(())
}

/// `Arrays.copyOf(a, length)`: cut, or filled up with 0 or `null`.
pub fn copy_of<T: Object + Initial>(a: &Array<T>, length: i32) -> Result<Array<T>, Throwable> {
    let length = super::array::size(length)?;
    let mut copy = a.to_vec();
    copy.resize(length, T::initial());
    Ok(copy.into())
}

/// `Arrays.copyOfRange(a, from, to)`: a `to` past the end fills up.
pub fn copy_of_range<T: Object + Initial>(
    a: &Array<T>,
    from: i32,
    to: i32,
) -> Result<Array<T>, Throwable> {
    if from > to {
        return Err(illegal_argument(format!("{from} > {to}")));
    }
    let mut copy = a.to_vec();
    let (size, kind) = (copy.len(), T::ARRAY);
    if from < 0 {
        return Err(bad_copy(&format!(
            "source index {from} out of bounds for {kind}[{size}]"
        )));
    }
    if from as usize > size {
        let length = size as i64 - i64::from(from);
        return Err(bad_copy(&format!("length {length} is negative")));
    }
    copy.resize(copy.len().max(to as usize), T::initial());
    Ok(Array::of(copy.drain(from as usize..to as usize)))
}

/// `Arrays.equals(a, b)`: the same elements.
pub fn equals<T: Object>(a: &Array<T>, b: &Array<T>) -> bool {
    alike(a, b, super::objects::equals)
}

/// `Arrays.deepEquals(a, b)` for arrays of arrays, or of objects that can be
/// some.
pub fn deep_equals<T: Object>(a: &Array<T>, b: &Array<T>) -> bool {
    alike(a, b, |x, y| x.asks() && x.same(y) || x.deep_equals(y))
}

fn alike<T: Object>(a: &Array<T>, b: &Array<T>, equal: impl Fn(&T, &T) -> bool) -> bool {
    a.length() == b.length() && a.into_iter().zip(b).all(|(x, y)| equal(&x, &y))
}

/// `Arrays.hashCode(a)`.
pub fn hash_code<T: Object>(a: &Array<T>) -> i32 {
    hash::of_items(a.into_iter().map(|x| x.hash_code()))
}

/// `Arrays.setAll(a, make)`: `arrays::set_all(&a, |i| Ok(i * i))?`.
pub fn set_all<T: Object>(
    a: &Array<T>,
    mut make: impl FnMut(i32) -> Result<T, Throwable>,
) -> Result<(), Throwable> {
    for i in 0..a.length() {
        a.set(i, make(i)?)?;
    }
    Ok(())
}

/// `Arrays.binarySearch(a, x)` in a sorted array: where `x` is, or `-(where
/// it belongs) - 1`.
pub fn binary_search<T: Object>(a: &Array<T>, x: &T) -> i32 {
    search(a.length(), |i| natural(&a.at(i), x, "\"midVal\""))
}

/// The search of `binarySearch` among `size` places, with how the element
/// at a place compares to what is looked for.
pub(super) fn search(size: i32, compare: impl Fn(i32) -> i32) -> i32 {
    let (mut low, mut high) = (0, size);
    while low < high {
        let middle = low + (high - 1 - low) / 2;
        match compare(middle) {
            0 => return middle,
            order if order < 0 => low = middle + 1,
            _ => high = middle,
        }
    }
    -low - 1
}
