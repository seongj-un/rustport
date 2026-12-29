//! `java.util.stream.IntStream`.

use super::number_stream::{number_stream, ranges};
use super::pipeline::Pipe;
use super::{DoubleStream, LongStream, Object, Throwable};

/// An `IntStream`: a [`Stream`](super::Stream) of `int`s.
pub struct IntStream<'a>(pub(super) Pipe<'a, i32>);

number_stream!(IntStream, i32, OptionalInt, IntSummaryStatistics, false);
ranges!(IntStream, i32);

impl<'a> IntStream<'a> {
    /// `s.sum()`: it wraps.
    pub fn sum(&self) -> Result<i32, Throwable> {
        Ok(self.summary_statistics()?.get_sum() as i32)
    }

    /// `s.asLongStream()`.
    pub fn as_long_stream(&self) -> LongStream<'a> {
        LongStream(self.0.cast(i64::from))
    }

    /// `s.asDoubleStream()`.
    pub fn as_double_stream(&self) -> DoubleStream<'a> {
        DoubleStream(self.0.cast(f64::from))
    }

    /// `s.mapToLong(change)`.
    pub fn map_to_long(
        &self,
        change: impl FnMut(i32) -> Result<i64, Throwable> + 'a,
    ) -> LongStream<'a> {
        LongStream(self.0.map(change))
    }

    /// `s.mapToDouble(change)`.
    pub fn map_to_double(
        &self,
        change: impl FnMut(i32) -> Result<f64, Throwable> + 'a,
    ) -> DoubleStream<'a> {
        DoubleStream(self.0.map(change))
    }
}
