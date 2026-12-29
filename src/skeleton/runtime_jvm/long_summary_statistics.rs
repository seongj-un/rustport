//! `java.util.LongSummaryStatistics`.

use super::int_summary_statistics::{Whole, summary_statistics};

summary_statistics!(
    LongSummaryStatistics,
    i64,
    Whole,
    i64,
    i64::MAX,
    i64::MIN,
    "{count=%d, sum=%d, min=%d, average=%f, max=%d}"
);
