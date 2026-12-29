//! `java.util.DoubleSummaryStatistics`.

use super::int_summary_statistics::summary_statistics;

/// The sum of `double`s by the method of Kahan: what is lost when a small
/// number is added to a large one is kept, and taken off the next one.
#[derive(Debug, Clone, Copy, Default)]
struct Kahan {
    sum: f64,
    /// How much `sum` is too high.
    high: f64,
    /// The sum by `+` alone, which has the right infinity.
    plain: f64,
}

impl Kahan {
    fn add(&mut self, x: f64) {
        let less = x - self.high;
        let sum = self.sum + less;
        self.high = (sum - self.sum) - less;
        self.sum = sum;
        self.plain += x;
    }

    fn total(self) -> f64 {
        let sum = self.sum - self.high;
        match sum.is_nan() && self.plain.is_infinite() {
            true => self.plain,
            false => sum,
        }
    }
}

summary_statistics!(
    DoubleSummaryStatistics,
    f64,
    Kahan,
    f64,
    f64::INFINITY,
    f64::NEG_INFINITY,
    "{count=%d, sum=%f, min=%f, average=%f, max=%f}"
);
