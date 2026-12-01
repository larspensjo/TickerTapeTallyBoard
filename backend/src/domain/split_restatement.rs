use chrono::NaiveDate;

/// Fetch dates are UTC dates. A fetch on the split date is not a restatement.
/// Kept separate so loaders can evaluate fetch dates lazily without decoding prices.
pub fn split_fetch_is_stale(fetched_on: NaiveDate, split: NaiveDate) -> bool {
    fetched_on <= split
}

pub(super) fn close_needs_restatement(
    split_adjusted_at_fetch: bool,
    fetched_on: NaiveDate,
    split: NaiveDate,
) -> bool {
    !split_adjusted_at_fetch || split_fetch_is_stale(fetched_on, split)
}
