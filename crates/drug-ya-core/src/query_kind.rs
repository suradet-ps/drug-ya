//! Patient search input classification.
//!
//! The pharmacy search box accepts:
//! - HN: 5-10 digits, or an explicit `HN` prefix
//! - CID: exactly 13 digits
//! - queue: `Q` / `QH` / `QN` / `คิว` prefix, 1-4 digits (QN), a department
//!   queue code such as `AC0001`, or the explicit queue mode
//! - name: anything else

use serde::{Deserialize, Serialize};

/// The search modes offered by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SearchKind {
    /// Infer from the input shape.
    #[default]
    Auto,
    /// Hospital number.
    Hn,
    /// Thai national ID.
    Cid,
    /// Patient name.
    Name,
    /// Today's queue: the day's QN or a department queue code.
    Queue,
}

/// A queue search term resolved to the HOSxP lookup it addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueTerm {
    /// Numeric day queue (QN) from `ovst_queue_server.opdq` / `ovst.oqueue`.
    Qn(String),
    /// Department queue code with a letter prefix, e.g. `AC0001`.
    Department(String),
}

/// Resolve a queue search term to its lookup form.
///
/// Numeric terms are canonicalised as the day's QN (leading zeros removed so
/// `05` and `5` address the same `opdq`). Other terms are treated as
/// department queue codes (`ovst_queue_server.depq`) and upper-cased.
pub fn parse_queue_term(input: &str) -> QueueTerm {
    let trimmed = input.trim();
    if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
        let canonical = trimmed.trim_start_matches('0');
        QueueTerm::Qn(if canonical.is_empty() {
            "0".to_string()
        } else {
            canonical.to_string()
        })
    } else {
        QueueTerm::Department(trimmed.to_ascii_uppercase())
    }
}

/// A parsed search term and its resolved kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSearch {
    /// Resolved search kind (never `Auto`).
    pub kind: SearchKind,
    /// The term to bind into the query, with mode prefixes removed.
    pub term: String,
}

/// Parse and classify one search input.
pub fn parse_search(input: &str, requested: SearchKind) -> ParsedSearch {
    let trimmed = input.trim();
    if requested != SearchKind::Auto {
        return ParsedSearch {
            kind: requested,
            term: strip_prefix(trimmed, requested),
        };
    }

    let lower = trimmed.to_lowercase();
    if let Some(rest) = lower.strip_prefix("hn") {
        let rest = rest.trim_start_matches([' ', ':', '-', '/']);
        if !rest.is_empty() {
            return ParsedSearch {
                kind: SearchKind::Hn,
                term: rest.to_string(),
            };
        }
    }
    // Keep department codes whose prefix starts with Q (e.g. QD0001) intact:
    // only Q, QH, and QN are queue prefixes.
    if department_queue_without_queue_prefix(&lower) {
        return ParsedSearch {
            kind: SearchKind::Queue,
            term: trimmed.to_string(),
        };
    }
    if let Some(rest) = strip_queue_prefix(&lower) {
        return ParsedSearch {
            kind: SearchKind::Queue,
            term: rest,
        };
    }
    if trimmed.len() == 13 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return ParsedSearch {
            kind: SearchKind::Cid,
            term: trimmed.to_string(),
        };
    }
    if (5..=10).contains(&trimmed.len()) && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return ParsedSearch {
            kind: SearchKind::Hn,
            term: trimmed.to_string(),
        };
    }
    if (1..=4).contains(&trimmed.len()) && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return ParsedSearch {
            kind: SearchKind::Queue,
            term: trimmed.to_string(),
        };
    }
    ParsedSearch {
        kind: SearchKind::Name,
        term: trimmed.to_string(),
    }
}

/// Maximum stacked queue prefixes to strip, e.g. `คิว QN12` takes two. The
/// bound keeps parsing linear for arbitrarily long pasted input.
const MAX_QUEUE_PREFIX_STEPS: usize = 4;

fn strip_queue_prefix(lower: &str) -> Option<String> {
    let mut current = lower;
    for _ in 0..MAX_QUEUE_PREFIX_STEPS {
        let rest = ["qn", "qh", "q", "คิว"]
            .iter()
            .find_map(|prefix| current.strip_prefix(prefix))?;
        let rest = rest.trim_start_matches([' ', ':', '-', '/', '.']);
        if rest.is_empty() {
            return None;
        }
        if looks_like_queue_term(rest) {
            return Some(rest.to_string());
        }
        current = rest;
    }
    None
}

fn looks_like_queue_term(term: &str) -> bool {
    (!term.is_empty() && term.chars().all(|c| c.is_ascii_digit()))
        || split_department_queue(term).is_some()
}

/// Split a department queue code (`ovst_queue_server.depq`) into its letter
/// prefix and digit suffix. Codes are 1-3 ASCII letters plus 3-4 digits, e.g.
/// `AC0001`, `ER0012`, `A0005`, `D0010`, `QD0001`. The work is bounded so long
/// pasted input is rejected in constant time.
fn split_department_queue(input: &str) -> Option<(&str, &str)> {
    let prefix_len = input
        .bytes()
        .take(4)
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    if !(1..=3).contains(&prefix_len) {
        return None;
    }
    let (prefix, suffix) = input.split_at(prefix_len);
    if (3..=4).contains(&suffix.len()) && suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        Some((prefix, suffix))
    } else {
        None
    }
}

/// True for department codes that are not themselves prefixed with a queue
/// marker, e.g. `AC0001` or `QD0001`. Their full letter prefix is preserved.
fn department_queue_without_queue_prefix(input: &str) -> bool {
    match split_department_queue(input) {
        Some((prefix, _)) => !matches!(prefix.to_ascii_lowercase().as_str(), "q" | "qh" | "qn"),
        None => false,
    }
}

fn strip_prefix(input: &str, kind: SearchKind) -> String {
    match kind {
        SearchKind::Queue => {
            let lower = input.to_lowercase();
            if department_queue_without_queue_prefix(&lower) {
                return input.to_string();
            }
            strip_queue_prefix(&lower).unwrap_or_else(|| input.to_string())
        }
        SearchKind::Hn => {
            let lower = input.to_lowercase();
            if let Some(rest) = lower.strip_prefix("hn") {
                rest.trim_start_matches([' ', ':', '-', '/']).to_string()
            } else {
                input.to_string()
            }
        }
        SearchKind::Cid | SearchKind::Name | SearchKind::Auto => input.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirteen_digits_is_cid() {
        let p = parse_search("1101701234567", SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Cid);
        assert_eq!(p.term, "1101701234567");
    }

    #[test]
    fn five_to_ten_digits_is_hn() {
        assert_eq!(parse_search("12345", SearchKind::Auto).kind, SearchKind::Hn);
        assert_eq!(
            parse_search("1234567890", SearchKind::Auto).kind,
            SearchKind::Hn
        );
    }

    #[test]
    fn short_digits_are_a_queue_in_auto_mode() {
        let p = parse_search("123", SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Queue);
        assert_eq!(p.term, "123");
        let explicit = parse_search("123", SearchKind::Hn);
        assert_eq!(explicit.kind, SearchKind::Hn);
        assert_eq!(explicit.term, "123");
    }

    #[test]
    fn queue_prefixes_are_recognized() {
        for input in [
            "Q12",
            "q 12",
            "QH12",
            "QN12",
            "qn 12",
            "QN:12",
            "คิว 12",
            "คิว QN12",
        ] {
            let p = parse_search(input, SearchKind::Auto);
            assert_eq!(p.kind, SearchKind::Queue, "{input}");
            assert_eq!(p.term, "12", "{input}");
        }
    }

    #[test]
    fn department_queue_codes_are_queues_in_auto_mode() {
        for input in ["AC0001", "ER0012", "A0005", "D0010", "QD0001"] {
            let p = parse_search(input, SearchKind::Auto);
            assert_eq!(p.kind, SearchKind::Queue, "{input}");
            assert_eq!(p.term, input, "{input}");
        }
        let explicit = parse_search("AC0001", SearchKind::Queue);
        assert_eq!(explicit.kind, SearchKind::Queue);
        assert_eq!(explicit.term, "AC0001");

        let q_department = parse_search("QD0001", SearchKind::Queue);
        assert_eq!(q_department.kind, SearchKind::Queue);
        assert_eq!(q_department.term, "QD0001");
        assert_eq!(
            parse_queue_term(&q_department.term),
            QueueTerm::Department("QD0001".into())
        );
    }

    #[test]
    fn department_prefix_starting_with_q_stays_intact() {
        let p = parse_search("QD0001", SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Queue);
        assert_eq!(p.term, "QD0001");
        assert_eq!(
            parse_queue_term(&p.term),
            QueueTerm::Department("QD0001".into())
        );

        let stacked = parse_search("คิว QD0001", SearchKind::Auto);
        assert_eq!(stacked.kind, SearchKind::Queue);
        assert_eq!(
            parse_queue_term(&stacked.term),
            QueueTerm::Department("QD0001".into())
        );

        // Q, QH, and QN prefixes still address the day's QN.
        assert_eq!(parse_search("Q0001", SearchKind::Auto).term, "0001");
        assert_eq!(parse_search("QH0012", SearchKind::Auto).term, "0012");
        assert_eq!(parse_search("QN0001", SearchKind::Auto).term, "0001");
    }

    #[test]
    fn long_queue_like_input_is_bounded() {
        let input = format!("{}12", "q".repeat(100_000));
        let p = parse_search(&input, SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Name);
        let explicit = parse_search(&input, SearchKind::Queue);
        assert_eq!(explicit.kind, SearchKind::Queue);
    }

    #[test]
    fn names_that_start_with_q_are_not_queue_terms() {
        let p = parse_search("qasim", SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Name);
        assert_eq!(p.term, "qasim");
        let bare = parse_search("QN", SearchKind::Auto);
        assert_eq!(bare.kind, SearchKind::Name);
    }

    #[test]
    fn queue_term_splits_qn_from_department_queue() {
        assert_eq!(parse_queue_term("12"), QueueTerm::Qn("12".into()));
        assert_eq!(parse_queue_term("012"), QueueTerm::Qn("12".into()));
        assert_eq!(parse_queue_term("0"), QueueTerm::Qn("0".into()));
        assert_eq!(
            parse_queue_term("ac0001"),
            QueueTerm::Department("AC0001".into())
        );
    }

    #[test]
    fn hn_prefix_is_recognized() {
        let p = parse_search("HN 0012345", SearchKind::Auto);
        assert_eq!(p.kind, SearchKind::Hn);
        assert_eq!(p.term, "0012345");

        // An HN prefix still wins over the department-code shape.
        let compact = parse_search("HN0012", SearchKind::Auto);
        assert_eq!(compact.kind, SearchKind::Hn);
        assert_eq!(compact.term, "0012");
    }

    #[test]
    fn names_stay_names() {
        assert_eq!(
            parse_search("สมชาย ใจดี", SearchKind::Auto).kind,
            SearchKind::Name
        );
    }
}
