//! Percent-encoding of the text in a contract's URL and query.
//!
//! A contract stores query names and values decoded, and sending encodes
//! them. Text split off a URL therefore goes through [`decode_query`] first.

use crate::vars::{is_name, variables};

/// Percent-encodes `s` for a URL query entry or path segment, keeping RFC 3986
/// unreserved characters.
pub(crate) fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decodes every `%XX` in `s`. A `%` without two hex digits after it stays.
pub(crate) fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let hex = |i: usize| bytes.get(i).and_then(|b| char::from(*b).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// Splits a query string into its names and values, as written. An entry
/// without `=` has an empty value.
pub fn query_pairs(query: &str) -> impl Iterator<Item = (&str, &str)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
}

/// Decodes one query name or value taken from a URL into the text a contract
/// stores: `%XX` is decoded and `+` becomes a space.
///
/// Variable references are copied as written. A dollar sign outside them is
/// written `$$`, so decoded text is never read as a variable, and `$name`
/// becomes `${name}` when a decoded name character follows it.
///
/// # Arguments
///
/// * `text` - a name or a value, as written in the URL
///
/// # Returns
///
/// The decoded text, or `text` unchanged when it holds nothing to decode or
/// does not decode to UTF-8.
///
/// # Examples
///
/// ```
/// use apic_core::url::decode_query;
/// assert_eq!(decode_query("a%20b+c"), "a b c");
/// assert_eq!(decode_query("%24filter"), "$$filter");
/// assert_eq!(decode_query("$id"), "$id");
/// ```
// vibekit: text that decodes to `{{name}}` reads as a variable, because
// contracts have no escape for `{{`. Escape it here once they do.
pub fn decode_query(text: &str) -> String {
    let decode = |s: &str| percent_decode(&s.replace('+', " "));
    if decode(text) == text.as_bytes() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut variable = 0..0;
    let end = text.len()..text.len();
    for next in variables(text).map(|t| t.range).chain([end]) {
        let between = text[variable.end..next.start].replace("$$", "$");
        let Ok(between) = String::from_utf8(decode(&between)) else {
            return text.to_string();
        };
        let raw = &text[variable];
        match raw.strip_prefix('$') {
            Some(name) if !name.starts_with('{') && between.starts_with(is_name) => {
                out.push_str(&format!("${{{name}}}"));
            }
            _ => out.push_str(raw),
        }
        out.push_str(&between.replace('$', "$$"));
        variable = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vars::{Vars, substitute};

    #[test]
    fn decode_query_reads_percent_and_plus() {
        for (written, stored) in [
            ("a%20b%26c", "a b&c"),
            ("a+b%2Bc", "a b+c"),
            ("caf%C3%A9", "café"),
            ("plain", "plain"),
            ("", ""),
        ] {
            assert_eq!(decode_query(written), stored);
        }
    }

    #[test]
    fn decode_query_keeps_text_that_is_not_an_encoding() {
        for text in ["100%", "%zz", "%", "%2", "$5 100%", "%FF", "%FF+a"] {
            assert_eq!(decode_query(text), text);
        }
        assert_eq!(decode_query("%+5"), "% 5");
    }

    #[test]
    fn decode_query_never_makes_or_changes_a_variable() {
        for (written, stored) in [
            ("%24filter", "$$filter"),
            ("$%24x", "$$$$x"),
            ("$$a%20", "$$a "),
            ("$ab%63", "${ab}c"),
            ("${ab}%63", "${ab}c"),
            ("{{ ab }}%63", "{{ ab }}c"),
            ("$ab%20$ab", "$ab $ab"),
            ("%24{{ab}}", "$${{ab}}"),
        ] {
            assert_eq!(decode_query(written), stored);
        }
        let vars: Vars = ["filter", "ab", "abc", "x", "a"]
            .map(|n| (n.to_string(), format!("<{n}>")))
            .into();
        let filled = |text: &str| substitute(&decode_query(text), &vars);
        assert_eq!(filled("%24filter").0, "$filter");
        assert_eq!(filled("$ab%63").0, "<ab>c");
        assert_eq!(filled("%24{{ab}}").0, "$<ab>");
        assert_eq!(filled("$%24x").0, "$$x");
    }

    #[test]
    fn decode_query_undoes_encode_component() {
        let text = "a b&c=d+e/f%20?é";
        assert_eq!(decode_query(&encode_component(text)), text);
    }

    #[test]
    fn query_pairs_splits_on_the_first_equals() {
        let pairs: Vec<_> = query_pairs("a=b=c&&flag&x=").collect();
        assert_eq!(pairs, [("a", "b=c"), ("flag", ""), ("x", "")]);
    }
}
