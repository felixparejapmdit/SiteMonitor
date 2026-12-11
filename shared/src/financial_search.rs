//! The Financial quick search (Phase 16D; D-92; BMP-366-01..09): what the server answers and the pure rules around it, so
//! the server and the tests agree on them. Materials, sellers, BOQ items and projects, at most ten each, best first.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::financial::Amount;

/// At most this many of each group.
pub const GROUP_LIMIT: i64 = 10;
/// With a project given, only its newest purchases this many are looked through (BMP-366-06).
pub const SCAN_LIMIT: i64 = 40;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialHit {
    pub id: Uuid,
    pub project: Uuid,
    pub project_name: String,
    pub item: String,
    pub supplier: Option<String>,
    /// The purchase's effective price.
    pub price: Amount,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SellerHit {
    pub supplier: String,
    /// The sum of the effective prices of this supplier's purchases.
    pub spend: Amount,
    pub purchases: i64,
    /// The project with most of this supplier's purchases: where a choice opens.
    pub project: Uuid,
    pub project_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoqHit {
    pub id: Uuid,
    pub project: Uuid,
    pub project_name: String,
    pub item: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectHit {
    pub id: Uuid,
    pub name: String,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FinancialSearch {
    pub materials: Vec<MaterialHit>,
    pub sellers: Vec<SellerHit>,
    pub boq: Vec<BoqHit>,
    pub projects: Vec<ProjectHit>,
}

/// Which group a prefix limits the search to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Materials,
    Sellers,
    Boq,
}

/// Splits `@material`, `@seller` or `@boq` off the front of the query. Anything else, including an unknown `@word`, is text.
pub fn parse(q: &str) -> (Option<Only>, String) {
    let q = q.trim();
    for (prefix, only) in [("@material", Only::Materials), ("@seller", Only::Sellers), ("@boq", Only::Boq)] {
        if q.len() >= prefix.len() && q.is_char_boundary(prefix.len()) && q[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let rest = &q[prefix.len()..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return (Some(only), rest.trim().to_string());
            }
        }
    }
    (None, q.to_string())
}

/// The text as a LIKE pattern body: `\`, `%` and `_` mean themselves.
pub fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The three patterns, best first: the name starts with the text, a word in it starts with the text, or it contains it.
pub fn patterns(text: &str) -> [String; 3] {
    let e = escape_like(text);
    [format!("{e}%"), format!("% {e}%"), format!("%{e}%")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_limits_the_search_to_one_group() {
        assert_eq!(parse("@material cement"), (Some(Only::Materials), "cement".into()));
        assert_eq!(parse("  @Seller  Holcim "), (Some(Only::Sellers), "Holcim".into()));
        assert_eq!(parse("@boq"), (Some(Only::Boq), String::new()));
        assert_eq!(parse("@materials"), (None, "@materials".into()), "only the exact words");
        assert_eq!(parse("@unknown x"), (None, "@unknown x".into()));
        assert_eq!(parse("cement @boq"), (None, "cement @boq".into()), "a prefix is at the front");
        assert_eq!(parse("\u{e9}cole"), (None, "\u{e9}cole".into()), "no panic on multi-byte text");
    }

    #[test]
    fn percent_underscore_and_backslash_mean_themselves() {
        assert_eq!(escape_like("100%_a\\b"), "100\\%\\_a\\\\b");
        assert_eq!(patterns("a_b"), ["a\\_b%".to_string(), "% a\\_b%".to_string(), "%a\\_b%".to_string()]);
    }
}
