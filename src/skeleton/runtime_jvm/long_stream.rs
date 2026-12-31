//! `java.util.stream.LongStream`.

use super::number_stream::{number_stream, ranges};
use super::pipeline::Pipe;
use super::{DoubleStream, IntStream, Object, Throwable};

/// A `LongStream`: a [`Stream`](super::Stream) of `long`s.
pub struct LongStream<'a>(pub(super) Pipe<'a, i64>);

number_stream!(LongStream, i64, OptionalLong, LongSummaryStatistics, false);
ranges!(LongStream, i64);

impl<'a> LongStream<'a> {
    /// `s.sum()`: it wraps.
    pub fn sum(&self) -> Result<i64, Throwable> {
        Ok(self.summary_statistics()?.get_sum())
    }

    /// `s.asDoubleStream()`: great numbers that differ may be the same
    /// `double`.
    pub fn as_double_stream(&self) -> DoubleStream<'a> {
        DoubleStream(self.0.cast_to_fewer(|x| x as f64))
    }

    /// `s.mapToInt(change)`.
    pub fn map_to_int(
        &self,
        change: impl FnMut(i64) -> Result<i32, Throwable> + 'a,
    ) -> IntStream<'a> {
        IntStream(self.0.map(change))
    }

    /// `s.mapToDouble(change)`.
    pub fn map_to_double(
        &self,
        change: impl FnMut(i64) -> Result<f64, Throwable> + 'a,
    ) -> DoubleStream<'a> {
        DoubleStream(self.0.map(change))
    }
}
