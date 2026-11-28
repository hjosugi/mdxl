//! Small helpers over `roxmltree`.
//!
//! Elements are matched by local name only: transitional and strict OOXML
//! use different namespace URIs for the same vocabulary, and producers pick
//! their own prefixes.

pub use roxmltree::{Document, Node};

pub fn parse(text: &str) -> Result<Document<'_>, String> {
    // DTDs stay disabled (the default), so there are no entities to expand.
    Document::parse(text.trim_start_matches('\u{FEFF}')).map_err(|e| e.to_string())
}

pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

pub fn children<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

pub fn elements<'a, 'i: 'a>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(|n| n.is_element())
}

pub fn descendant<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Follows a path of child element names.
pub fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(node, |n, name| child(n, name))
}

/// An attribute by local name, whatever its namespace (`r:id`, `r:embed`).
pub fn attr_any<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

pub fn attr_f64(node: Node, name: &str) -> Option<f64> {
    node.attribute(name)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

pub fn attr_i64(node: Node, name: &str) -> Option<i64> {
    let v = node.attribute(name)?.trim();
    v.parse::<i64>()
        .ok()
        .or_else(|| v.parse::<f64>().ok().map(|f| f as i64))
}

/// OOXML booleans: `1`, `true`, `on`.
pub fn attr_bool(node: Node, name: &str) -> Option<bool> {
    node.attribute(name)
        .map(|v| matches!(v.trim(), "1" | "true" | "on"))
}

/// A toggle element such as `<b/>` or `<b val="0"/>`: present means on
/// unless `val` says otherwise.
pub fn flag(node: Node, name: &str) -> bool {
    child(node, name).is_some_and(|n| attr_bool(n, "val").unwrap_or(true))
}

/// Concatenated text of an element.
pub fn text(node: Node) -> String {
    node.children()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

/// Decodes the `_xHHHH_` escapes SpreadsheetML uses for control characters.
pub fn unescape_ooxml(s: &str) -> String {
    if !s.contains("_x") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let code = tail.get(2..6).filter(|h| {
            h.len() == 4
                && h.bytes().all(|b| b.is_ascii_hexdigit())
                && tail.as_bytes().get(6) == Some(&b'_')
        });
        match code.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(v) => {
                // Carriage returns only ever accompany a line feed.
                if v != 0x0D
                    && let Some(c) = char::from_u32(v)
                {
                    out.push(c);
                }
                rest = &tail[7..];
            }
            None => {
                out.push_str("_x");
                rest = &tail[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation() {
        let doc = parse(
            r#"<a xmlns:r="urn:r"><b x="1.5" on="true" r:id="rId3"><c/><c val="0"/>hi<d/>there</b></a>"#,
        )
        .unwrap();
        let root = doc.root_element();
        let b = child(root, "b").unwrap();
        assert_eq!(attr_f64(b, "x"), Some(1.5));
        assert_eq!(attr_i64(b, "x"), Some(1));
        assert_eq!(attr_bool(b, "on"), Some(true));
        assert_eq!(attr_any(b, "id"), Some("rId3"));
        assert_eq!(children(b, "c").count(), 2);
        assert!(flag(b, "c"));
        assert!(flag(b, "d"));
        assert!(!flag(b, "e"));
        assert_eq!(text(b), "hithere");
        assert!(path(root, &["b", "d"]).is_some());
        assert!(path(root, &["b", "x"]).is_none());
        assert!(descendant(root, "d").is_some());
    }

    #[test]
    fn escapes() {
        assert_eq!(unescape_ooxml("a_x000D__x000A_b"), "a\nb");
        assert_eq!(unescape_ooxml("tab_x0009_"), "tab\t");
        assert_eq!(unescape_ooxml("keep_xyz_ and _x12"), "keep_xyz_ and _x12");
        assert_eq!(unescape_ooxml("plain"), "plain");
    }

    #[test]
    fn dtd_is_rejected() {
        assert!(parse("<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>").is_err());
    }
}
