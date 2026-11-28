//! How close a headword is to a query nothing matched, for "did you mean"
//! (see `Library::search`).

/// The largest edit distance a suggestion may be from a folded query of
/// `len` characters: one typo in a short word, more in longer ones.
pub(crate) fn max_distance(len: usize) -> usize {
    match len {
        0..=4 => 1,
        5..=8 => 2,
        _ => 3,
    }
}

/// The edit distance between `query` and `candidate`, counting an insertion,
/// a deletion, a substitution or a swap of two neighbouring characters as
/// one edit each (optimal string alignment). `None` if it is over `max`.
pub(crate) fn distance(query: &[char], candidate: &str, max: usize) -> Option<usize> {
    let candidate: Vec<char> = candidate.chars().collect();
    if query.len().abs_diff(candidate.len()) > max {
        return None;
    }
    let width = candidate.len() + 1;
    // Rows `i - 2`, `i - 1` and `i` of the distance table.
    let mut before: Vec<usize> = vec![0; width];
    let mut previous: Vec<usize> = (0..width).collect();
    let mut row: Vec<usize> = vec![0; width];
    for i in 1..=query.len() {
        row[0] = i;
        for j in 1..width {
            let cost = usize::from(query[i - 1] != candidate[j - 1]);
            let mut best = (previous[j] + 1).min(row[j - 1] + 1).min(previous[j - 1] + cost);
            if i > 1 && j > 1 && query[i - 1] == candidate[j - 2] && query[i - 2] == candidate[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row[j] = best;
        }
        // Every path to the last cell passes through this row.
        if row.iter().min().is_some_and(|&least| least > max) {
            return None;
        }
        std::mem::swap(&mut before, &mut previous);
        std::mem::swap(&mut previous, &mut row);
    }
    Some(previous[width - 1]).filter(|&d| d <= max)
}

#[cfg(test)]
mod tests {
    use super::distance;

    fn d(query: &str, candidate: &str) -> Option<usize> {
        let query: Vec<char> = query.chars().collect();
        distance(&query, candidate, 3)
    }

    #[test]
    fn counts_single_edits() {
        assert_eq!(d("hello", "hello"), Some(0));
        assert_eq!(d("helo", "hello"), Some(1), "insertion");
        assert_eq!(d("helllo", "hello"), Some(1), "deletion");
        assert_eq!(d("hallo", "hello"), Some(1), "substitution");
        assert_eq!(d("bnak", "bank"), Some(1), "swap");
        assert_eq!(d("recieve", "receive"), Some(1));
    }

    #[test]
    fn adds_up_edits() {
        assert_eq!(d("chian0", "chain1"), Some(2));
        assert_eq!(d("", "abc"), Some(3));
        assert_eq!(d("日本", "日本語"), Some(1));
    }

    #[test]
    fn gives_up_past_the_limit() {
        assert_eq!(d("a", "abcde"), None, "length alone is too far");
        assert_eq!(d("abcd", "wxyz"), None);
        let query: Vec<char> = "polish".chars().collect();
        assert_eq!(distance(&query, "pong", 1), None);
    }
}
