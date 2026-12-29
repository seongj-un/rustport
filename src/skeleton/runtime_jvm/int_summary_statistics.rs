//! `java.util.IntSummaryStatistics`, and what the other two do in the same
//! way.

/// `$sum` adds the numbers up, and `$text` is the format of the text.
macro_rules! summary_statistics {
    ($statistics:ident, $t:ty, $sum:ty, $total:ty, $least:expr, $greatest:expr, $text:literal) => {
        #[doc = concat!("A `", stringify!($statistics), "`: what `summaryStatistics()` of a stream gives.")]
        #[derive(Clone)]
        pub struct $statistics(std::rc::Rc<Numbers>);

        #[derive(Clone)]
        struct Numbers {
            count: i64,
            sum: $sum,
            min: $t,
            max: $t,
        }

        /// Of no numbers.
        impl Default for $statistics {
            fn default() -> $statistics {
                $statistics(std::rc::Rc::new(Numbers {
                    count: 0,
                    sum: <$sum>::default(),
                    min: $least,
                    max: $greatest,
                }))
            }
        }

        impl $statistics {
            pub(super) fn accept(&mut self, x: $t) {
                let numbers = std::rc::Rc::make_mut(&mut self.0);
                numbers.count += 1;
                numbers.sum.add(x);
                numbers.min = super::math::min(numbers.min, x);
                numbers.max = super::math::max(numbers.max, x);
            }

            /// `s.getCount()`.
            pub fn get_count(&self) -> i64 {
                self.0.count
            }

            /// `s.getSum()`: 0 without numbers.
            pub fn get_sum(&self) -> $total {
                self.0.sum.total()
            }

            /// `s.getMin()`: the greatest number there is without any.
            pub fn get_min(&self) -> $t {
                self.0.min
            }

            /// `s.getMax()`: the least number there is without any.
            pub fn get_max(&self) -> $t {
                self.0.max
            }

            /// `s.getAverage()`: 0 without numbers.
            pub fn get_average(&self) -> f64 {
                match self.0.count {
                    0 => 0.0,
                    count => self.get_sum() as f64 / count as f64,
                }
            }

            /// `s == other`: the same object.
            pub fn same(&self, other: &$statistics) -> bool {
                std::rc::Rc::ptr_eq(&self.0, &other.0)
            }
        }

        impl super::Object for $statistics {
            super::object::identity_methods!(concat!("java.util.", stringify!($statistics)));

            fn to_jstring(&self) -> super::JString {
                let numbers = [
                    super::v(&self.0.count),
                    super::v(&self.get_sum()),
                    super::v(&self.0.min),
                    super::v(&self.get_average()),
                    super::v(&self.0.max),
                ];
                let text = super::format::format(concat!(stringify!($statistics), $text), &numbers);
                super::OrThrow::or_throw(text)
            }
        }

        impl std::fmt::Debug for $statistics {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", super::Object::to_jstring(self))
            }
        }
    };
}
pub(super) use summary_statistics;

/// A sum that wraps.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Whole(i64);

impl Whole {
    pub(super) fn add(&mut self, x: impl Into<i64>) {
        self.0 = self.0.wrapping_add(x.into());
    }

    pub(super) fn total(self) -> i64 {
        self.0
    }
}

summary_statistics!(
    IntSummaryStatistics,
    i32,
    Whole,
    i64,
    i32::MAX,
    i32::MIN,
    "{count=%d, sum=%d, min=%d, average=%f, max=%d}"
);
