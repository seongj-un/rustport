//! What `IntStream`, `LongStream` and `DoubleStream` do in the same way.

/// A stream of numbers of type `$t`. `$sum_in_order` says whether a sum
/// depends on the order of the numbers.
macro_rules! number_stream {
    ($stream:ident, $t:ty, $optional:ident, $statistics:ident, $sum_in_order:literal) => {
        super::stages::stream_handle!($stream, [], $t, Some(<$t>::default()));

        impl<'a> $stream<'a> {
            /// `s.map(change)`: `s.map(|x| Ok(x.wrapping_mul(2)))`.
            pub fn map(
                &self,
                change: impl FnMut($t) -> Result<$t, super::Throwable> + 'a,
            ) -> $stream<'a> {
                $stream(self.0.map(change))
            }

            /// `s.mapToObj(change)`.
            pub fn map_to_obj<T: super::Object>(
                &self,
                change: impl FnMut($t) -> Result<T, super::Throwable> + 'a,
            ) -> super::Stream<'a, T> {
                super::Stream(self.0.map(change))
            }

            /// `s.boxed()`: the same numbers as objects.
            pub fn boxed(&self) -> super::Stream<'a, $t> {
                super::Stream(self.0.cast(|x| x))
            }

            /// `s.flatMap(change)`: the numbers of all the streams `change`
            /// gives.
            pub fn flat_map(
                &self,
                mut change: impl FnMut($t) -> Result<$stream<'a>, super::Throwable> + 'a,
            ) -> $stream<'a> {
                $stream(self.0.flat_map(move |x| Ok(change(x)?.0)))
            }

            /// `s.distinct()`.
            pub fn distinct(&self) -> $stream<'a> {
                // The JDK makes objects of them and numbers again.
                $stream(self.0.distinct().map(Ok))
            }

            /// `s.reduce(op)`: empty without numbers.
            pub fn reduce_all(
                &self,
                op: impl FnMut($t, $t) -> Result<$t, super::Throwable>,
            ) -> Result<super::$optional, super::Throwable> {
                Ok(self.0.reduce(op)?.into())
            }

            /// `s.findFirst()`.
            pub fn find_first(&self) -> Result<super::$optional, super::Throwable> {
                Ok(self.0.first()?.into())
            }

            /// `s.findAny()`: the first one too.
            pub fn find_any(&self) -> Result<super::$optional, super::Throwable> {
                self.find_first()
            }

            /// `s.max()`.
            pub fn max(&self) -> Result<super::$optional, super::Throwable> {
                let all = self.statistics(true)?;
                Ok((all.get_count() > 0).then(|| all.get_max()).into())
            }

            /// `s.min()`.
            pub fn min(&self) -> Result<super::$optional, super::Throwable> {
                let all = self.statistics(true)?;
                Ok((all.get_count() > 0).then(|| all.get_min()).into())
            }

            /// `s.average()`: empty without numbers.
            pub fn average(&self) -> Result<super::OptionalDouble, super::Throwable> {
                let all = self.summary_statistics()?;
                Ok((all.get_count() > 0).then(|| all.get_average()).into())
            }

            /// `s.summaryStatistics()`.
            pub fn summary_statistics(&self) -> Result<super::$statistics, super::Throwable> {
                self.statistics(!$sum_in_order)
            }

            fn statistics(&self, any_order: bool) -> Result<super::$statistics, super::Throwable> {
                let how = super::pipeline::How {
                    any_order,
                    ..Default::default()
                };
                let mut all = super::$statistics::default();
                self.0.each(&how, |x| {
                    all.accept(x);
                    Ok(())
                })?;
                Ok(all)
            }
        }
    };
}
pub(super) use number_stream;

/// `IntStream.range(from, to)` and `rangeClosed(from, to)`.
macro_rules! ranges {
    ($stream:ident, $t:ty) => {
        impl<'a> $stream<'a> {
            /// `range(from, to)`: up to before `to`, none when that is not
            /// greater.
            pub fn range(from: $t, to: $t) -> $stream<'a> {
                match from < to {
                    true => $stream::range_closed(from, to - 1),
                    false => $stream::range_closed(0, -1),
                }
            }

            /// `rangeClosed(from, to)`: up to `to` itself.
            pub fn range_closed(from: $t, to: $t) -> $stream<'a> {
                let range = super::stream_sources::Range {
                    next: i64::from(from),
                    last: i64::from(to),
                };
                let facts = super::pipeline::Facts {
                    natural: true,
                    distinct: true,
                    short: false,
                };
                let make: fn(i64) -> $t = |x| x as $t;
                $stream(super::pipeline::Pipe::of((range, make), facts))
            }
        }
    };
}
pub(super) use ranges;
