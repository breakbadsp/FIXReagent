// Subtract a half-open interval without allocating an item for every missing number.
pub(crate) fn remaining(ranges: &[(u64, u64)], start: u64, end: u64) -> Vec<(u64, u64)> {
    let mut result = vec![];
    for &(a, b) in ranges {
        if start > a {
            result.push((a, b.min(start)))
        }
        if end < b {
            result.push((a.max(end), b))
        }
    }
    result
}
