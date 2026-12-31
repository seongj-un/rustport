//! What the prompt says about streams, whose closures and types a Java
//! source does not show.

use super::source::{self, Token};
use crate::ir::Program;

const NUMBERS: [&str; 3] = ["IntStream", "LongStream", "DoubleStream"];

/// What the prompt says about the streams in `source`.
pub(super) fn facts(program: &Program, source: &str) -> Vec<String> {
    let used = |of: &str| program.library_calls.iter().any(|m| m.starts_with(of));
    if !used("java.util.stream.") {
        return Vec::new();
    }
    let tokens = source::tokens(source, 1);
    let is_type = |t: &Token| t.is("Stream") || NUMBERS.iter().any(|name| t.is(name));
    let makes = ["stream", "chars", "codePoints", "lines"];
    let called = |name: &str| {
        let mut all = tokens.windows(3);
        all.any(|w| w[0].is(".") && w[1].is(name) && w[2].is("("))
    };
    let mut facts = Vec::new();
    if tokens.iter().any(is_type) || makes.iter().any(|name| called(name)) {
        facts.push(
            "A closure of a stream takes the element and gives a `Result`, and so does what ends a stream: `s.filter(|x| Ok(x > 0)).count()?`. A `Comparator` and a `Collector` go in with `&`.".to_string(),
        );
    }
    // `Stream<String> words(..)`, `IntStream all`: not `Stream.of(..)`.
    let mut pairs = tokens.windows(2);
    if pairs.any(|w| is_type(&w[0]) && !w[1].is(".") && !w[1].is(";")) {
        facts.push(
            "A stream that a method gets or gives, or that a field keeps, owns what its closures use: they are `move`, with a clone of each handle.".to_string(),
        );
    }
    if tokens.iter().any(|t| t.is("Collectors")) {
        facts.push(
            "A closure of a collector says the type of its parameter: `jvm::collectors::grouping_by(|r: Row| Ok(r.city()))`.".to_string(),
        );
    }
    let of = |stream: &str| {
        let mut all = tokens.windows(3);
        all.any(|w| w[0].is(stream) && w[1].is(".") && w[2].is("of"))
    };
    if of("Stream") {
        facts.push(
            "`Stream::of([a, b])` takes the values. For an array of objects it is `jvm::arrays::stream(&a)`; an `int[]` is one value of it: `Stream::of([a.clone()])`.".to_string(),
        );
    }
    if NUMBERS.iter().any(|name| of(name)) {
        facts.push(
            "`IntStream::of([a, b])` takes the values. For an array it is `jvm::arrays::int_stream(&a)`, `long_stream(&a)` or `double_stream(&a)`.".to_string(),
        );
    }
    if called("chars") {
        facts.push(
            "`chars()` gives an `i32` for each `char`: `c as u16` is the `char`.".to_string(),
        );
    }
    facts
}
