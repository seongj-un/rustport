//! `java.util.stream.DoubleStream`.

use super::number_stream::number_stream;
use super::pipeline::Pipe;
use super::{IntStream, LongStream, Object, Throwable};

/// A `DoubleStream`: a [`Stream`](super::Stream) of `double`s.
pub struct DoubleStream<'a>(pub(super) Pipe<'a, f64>);

number_stream!(
    DoubleStream,
    f64,
    OptionalDouble,
    DoubleSummaryStatistics,
    true
);

impl<'a> DoubleStream<'a> {
    /// `s.sum()`: nearer to the exact sum than one `+` after the other. That
    /// of 0.1, 0.2 and 0.3 is 0.6.
    pub fn sum(&self) -> Result<f64, Throwable> {
        Ok(self.summary_statistics()?.get_sum())
    }

    /// `s.mapToInt(change)`.
    pub fn map_to_int(
        &self,
        change: impl FnMut(f64) -> Result<i32, Throwable> + 'a,
    ) -> IntStream<'a> {
        IntStream(self.0.map(change))
    }

    /// `s.mapToLong(change)`.
    pub fn map_to_long(
        &self,
        change: impl FnMut(f64) -> Result<i64, Throwable> + 'a,
    ) -> LongStream<'a> {
        LongStream(self.0.map(change))
    }
}
