use std::cmp::Ordering;

/// Versioned natural-order policy used by folder sessions.
pub const NATURAL_ORDER_POLICY_VERSION: u32 = 1;

/// Compares native file-name payloads with policy v1.
///
/// Numeric runs are compared as unsigned big integers without parsing into a machine integer.
/// Text runs are compared as raw bytes. Equal numeric values are then ordered by the original
/// digit-run length so `2` sorts before `02`. Callers must still break remaining ties with the
/// exact native path key.
#[must_use]
pub fn cmp_natural_file_names(left: &[u8], right: &[u8]) -> Ordering {
    let mut left_rest = left;
    let mut right_rest = right;
    loop {
        if left_rest.is_empty() && right_rest.is_empty() {
            return Ordering::Equal;
        }
        if left_rest.is_empty() {
            return Ordering::Less;
        }
        if right_rest.is_empty() {
            return Ordering::Greater;
        }
        let (left_segment, left_next, left_digits) = next_segment(left_rest);
        let (right_segment, right_next, right_digits) = next_segment(right_rest);
        let ordering = match (left_digits, right_digits) {
            (true, true) => cmp_digit_runs(left_segment, right_segment),
            _ => left_segment.cmp(right_segment),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
        left_rest = left_next;
        right_rest = right_next;
    }
}

fn next_segment(bytes: &[u8]) -> (&[u8], &[u8], bool) {
    let is_digit = bytes[0].is_ascii_digit();
    let length = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit() == is_digit)
        .count();
    (&bytes[..length], &bytes[length..], is_digit)
}

fn cmp_digit_runs(left: &[u8], right: &[u8]) -> Ordering {
    let left_significant = strip_leading_zeros(left);
    let right_significant = strip_leading_zeros(right);
    match left_significant.len().cmp(&right_significant.len()) {
        Ordering::Equal => match left_significant.cmp(right_significant) {
            Ordering::Equal => left.len().cmp(&right.len()),
            other => other,
        },
        other => other,
    }
}

fn strip_leading_zeros(digits: &[u8]) -> &[u8] {
    digits.iter().position(|byte| *byte != b'0').map_or_else(
        || &digits[digits.len().saturating_sub(1)..],
        |index| &digits[index..],
    )
}

#[cfg(test)]
mod tests {
    use super::{NATURAL_ORDER_POLICY_VERSION, cmp_natural_file_names};

    #[test]
    fn orders_natural_names_without_integer_overflow() {
        assert_eq!(NATURAL_ORDER_POLICY_VERSION, 1);
        let names = ["1.jpg", "2.jpg", "02.jpg", "10.jpg", "a.jpg"];
        let mut sorted = names;
        sorted.sort_by(|left, right| cmp_natural_file_names(left.as_bytes(), right.as_bytes()));
        assert_eq!(sorted, ["1.jpg", "2.jpg", "02.jpg", "10.jpg", "a.jpg"]);

        let huge_low = "1".repeat(80);
        let huge_high = format!("{}2", "1".repeat(79));
        assert_eq!(
            cmp_natural_file_names(huge_low.as_bytes(), huge_high.as_bytes()),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            cmp_natural_file_names("café-2.jpg".as_bytes(), "café-10.jpg".as_bytes()),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            cmp_natural_file_names(b"A.jpg", b"a.jpg"),
            std::cmp::Ordering::Less
        );
    }
}
