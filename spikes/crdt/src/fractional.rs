//! Fractional sibling keys for the Automerge tree emulation (parent id + `rank` field).
//!
//! Base-62 keys with an implicit leading "0."; a key never ends in the zero digit. The midpoint
//! algorithm is the well-known one from David Greenspan's "Implementing Fractional Indexing".

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit_at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(DIGITS[0])
}

fn index_of(d: u8) -> usize {
    DIGITS.iter().position(|&x| x == d).expect("valid digit")
}

fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        let mut n = 0;
        while n < b.len() && digit_at(a, n) == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().map(|&d| index_of(d)).unwrap_or(0);
    let db = b.map(|b| index_of(b[0])).unwrap_or(DIGITS.len());
    if db - da > 1 {
        vec![DIGITS[(da + db).div_ceil(2)]]
    } else if let Some(b) = b.filter(|b| b.len() > 1) {
        b[..1].to_vec()
    } else {
        let mut out = vec![DIGITS[da]];
        out.extend(midpoint(a.get(1..).unwrap_or(&[]), None));
        out
    }
}

/// A key strictly between `lo` and `hi` (`None` = unbounded). `lo` must be less than `hi`.
pub fn between(lo: Option<&str>, hi: Option<&str>) -> String {
    let lo = lo.unwrap_or("").as_bytes();
    String::from_utf8(midpoint(lo, hi.map(str::as_bytes))).expect("ascii")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn first_key_and_append() {
        let first = between(None, None);
        assert_eq!(first, "V");
        assert!(between(Some(&first), None) > first);
    }

    #[test]
    fn random_insertions_stay_ordered_and_never_end_in_zero() {
        let mut rng = Rng::new(7);
        let mut keys: Vec<String> = Vec::new();
        for _ in 0..2000 {
            let i = rng.below(keys.len() + 1);
            let lo = if i == 0 {
                None
            } else {
                Some(keys[i - 1].as_str())
            };
            let hi = keys.get(i).map(String::as_str);
            let k = between(lo, hi);
            assert!(!k.ends_with('0'));
            if let Some(lo) = lo {
                assert!(lo < k.as_str(), "{lo} < {k}");
            }
            if let Some(hi) = hi {
                assert!(k.as_str() < hi, "{k} < {hi}");
            }
            keys.insert(i, k);
        }
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
    }
}
