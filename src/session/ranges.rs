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

#[cfg(test)]
mod tests {
    use super::remaining;

    fn covered(x: u64, ranges: &[(u64, u64)]) -> bool {
        ranges.iter().any(|&(a, b)| a <= x && x < b)
    }

    #[test]
    fn single_interval_matches_exact_set_difference() {
        for a in 0..9 {
            for b in a + 1..10 {
                for start in 0..10 {
                    for stop in start..10 {
                        let out = remaining(&[(a, b)], start, stop);
                        assert!(
                            out.iter().all(|&(u, v)| u < v),
                            "empty interval for ({a},{b}) - ({start},{stop}): {out:?}"
                        );
                        for x in 0..10 {
                            let expected = (a <= x && x < b) && !(start <= x && x < stop);
                            assert_eq!(
                                covered(x, &out),
                                expected,
                                "mismatch at x={x} for ({a},{b}) - ({start},{stop}): {out:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn multi_range_subtraction_preserves_exact_remainder() {
        let initial = [(2, 5), (7, 11)];
        let out = remaining(&initial, 4, 9);
        assert_eq!(out, [(2, 4), (9, 11)]);
        for x in 0..13 {
            let expected = covered(x, &initial) && !(4..9).contains(&x);
            assert_eq!(covered(x, &out), expected, "mismatch at x={x}");
        }
    }
}
