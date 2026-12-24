//! Placeholders such as `${PG_HOST}` in the files a module names. Only names of capital
//! letters, digits and underscores count, so other `${...}` text is left alone. A name without a
//! value is an error rather than left in place, so a typo or a missing setting never reaches a
//! server's files unnoticed. Filled values are not read again, so a value may hold `${`.
//!
//! The core finds the names when a module is uploaded and the agent fills them in at every start,
//! so both use this one reading of a text.

use std::collections::{BTreeMap, BTreeSet};

/// The placeholders the agent fills itself, which win over values of the same name from the list. It also
/// fills `PORT_<NAME>` for every extra port.
pub const AGENT_VALUES: &[&str] = &["PORT", "ADDRESS", "INSTANCE_ID", "MODULE", "SLOTS"];

/// Every placeholder name in the text.
pub fn names(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    scan(text, |name| {
        out.insert(name.to_string());
        None
    });
    out
}

/// The text with every placeholder filled in, or the names that have no value.
pub fn fill(text: &str, values: &BTreeMap<String, String>) -> Result<String, Vec<String>> {
    let mut missing = BTreeSet::new();
    let out = scan(text, |name| match values.get(name) {
        Some(v) => Some(v.clone()),
        None => {
            missing.insert(name.to_string());
            None
        }
    });
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(missing.into_iter().collect())
    }
}

/// Walks the text once, replacing each placeholder with what `f` returns, or keeping it.
fn scan(text: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find('}');
        let name = end.map(|e| &after[..e]);
        match name.filter(|n| is_name(n)) {
            Some(n) => {
                match f(n) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[start..start + 3 + n.len()]),
                }
                rest = &after[n.len() + 1..];
            }
            None => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether a name can be a placeholder: capital letters, digits and underscores, starting with a letter.
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn fills_known_names() {
        let v = values(&[("PG_HOST", "10.0.0.5"), ("PORT", "30001"), ("ODD", "${PG_HOST}")]);
        assert_eq!(
            fill("address: '${PG_HOST}:5432' port=${PORT}", &v).unwrap(),
            "address: '10.0.0.5:5432' port=30001"
        );
        // A filled value is not read again.
        assert_eq!(fill("${ODD}", &v).unwrap(), "${PG_HOST}");
    }

    #[test]
    fn names_missing_values() {
        assert_eq!(
            fill("${A} ${B} ${A}", &values(&[("B", "x")])).unwrap_err(),
            vec!["A".to_string()]
        );
    }

    #[test]
    fn leaves_other_text_alone() {
        let v = values(&[]);
        for text in [
            "${lower}",
            "${}",
            "${A-B}",
            "$PG_HOST",
            "${UNCLOSED",
            "cost: $5 {x}",
            "${ok?}",
        ] {
            assert_eq!(fill(text, &v).unwrap(), text);
        }
        assert_eq!(
            names("${A} ${b} ${C_2}").into_iter().collect::<Vec<_>>(),
            vec!["A", "C_2"]
        );
    }
}
