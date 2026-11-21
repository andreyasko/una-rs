//! HTML as a normalized tree, for the snapshot guardrail: a template's
//! output and its Solid component's are the same page when their trees
//! are (docs/web-public.md, "The snapshot guardrail").
//!
//! The rules, which `web/scripts/test-blocks.mjs` follows to the letter:
//! comments go; character references are decoded; text has its runs of
//! white space made one space and is trimmed, and text that is only white
//! space goes; adjacent text is one; attributes are sorted by name, with a
//! `class`'s names sorted and deduplicated. One node a line, indented two
//! spaces a level: an element as `<tag name="value" …>`, text as a JSON
//! string, attribute values as JSON strings.

use std::fmt::Write as _;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// An element still open: its tag, its attributes, what it holds so far.
type Open = (String, Vec<(String, String)>, Vec<Node>);

#[derive(Debug)]
enum Node {
    Element {
        tag: String,
        attributes: Vec<(String, String)>,
        children: Vec<Node>,
    },
    Text(String),
}

/// `html`, normalized; an error for markup this reader doesn't take
/// (an element closed that isn't open, one left open).
pub(crate) fn normalize(html: &str) -> Result<String, String> {
    let mut stack: Vec<Open> = vec![(String::new(), Vec::new(), Vec::new())];
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").ok_or("a comment isn't closed")?;
            rest = &after[end + 3..];
        } else if rest.starts_with("<!") {
            let end = rest.find('>').ok_or("a declaration isn't closed")?;
            rest = &rest[end + 1..];
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or("a closing tag isn't closed")?;
            let tag = after[..end].trim().to_ascii_lowercase();
            rest = &after[end + 1..];
            let (open, attributes, children) = stack.pop().ok_or("nothing is open")?;
            if open != tag || stack.is_empty() {
                return Err(format!("</{tag}> closes <{open}>"));
            }
            push(
                &mut stack,
                Node::Element {
                    tag,
                    attributes,
                    children,
                },
            );
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic())
        {
            let (tag, attributes, self_closed, after) = open_tag(&rest[1..])?;
            rest = after;
            if self_closed || VOID.contains(&tag.as_str()) {
                push(
                    &mut stack,
                    Node::Element {
                        tag,
                        attributes,
                        children: Vec::new(),
                    },
                );
            } else {
                stack.push((tag, attributes, Vec::new()));
            }
        } else {
            let end = rest[1..].find('<').map_or(rest.len(), |at| at + 1);
            push(&mut stack, Node::Text(decode(&rest[..end])));
            rest = &rest[end..];
        }
    }
    if stack.len() != 1 {
        return Err(format!("<{}> isn't closed", stack[stack.len() - 1].0));
    }
    let (_, _, nodes) = stack.pop().unwrap_or_default();
    let mut out = String::new();
    write(&nodes, 0, &mut out);
    Ok(out)
}

fn push(stack: &mut [Open], node: Node) {
    if let Some((_, _, children)) = stack.last_mut() {
        if let (Node::Text(more), Some(Node::Text(text))) = (&node, children.last_mut()) {
            text.push_str(more);
            return;
        }
        children.push(node);
    }
}

type OpenTag<'a> = (String, Vec<(String, String)>, bool, &'a str);

/// A start tag after its `<`: its name, attributes, whether it ends `/>`,
/// and what follows it.
fn open_tag(text: &str) -> Result<OpenTag<'_>, String> {
    let name_end = text
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .ok_or("a tag isn't closed")?;
    let tag = text[..name_end].to_ascii_lowercase();
    let mut rest = &text[name_end..];
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return Ok((tag, sorted(attributes), true, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Ok((tag, sorted(attributes), false, after));
        }
        if rest.is_empty() {
            return Err(format!("<{tag}> isn't closed"));
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
            .unwrap_or(rest.len());
        if end == 0 {
            // A stray `/` inside a tag.
            rest = &rest[1..];
            continue;
        }
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let value = if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (value, after) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inner = &after[1..];
                    let end = inner.find(quote).ok_or("an attribute isn't closed")?;
                    (&inner[..end], &inner[end + 1..])
                }
                _ => {
                    let end = after
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(after.len());
                    (&after[..end], &after[end..])
                }
            };
            rest = after;
            decode(value)
        } else {
            String::new()
        };
        attributes.push((name, value));
    }
}

fn sorted(mut attributes: Vec<(String, String)>) -> Vec<(String, String)> {
    for (name, value) in &mut attributes {
        if name == "class" {
            let mut names: Vec<&str> = value.split_whitespace().collect();
            names.sort_unstable();
            names.dedup();
            *value = names.join(" ");
        }
    }
    attributes.retain(|(name, value)| !(name == "class" && value.is_empty()));
    attributes.sort();
    attributes
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find(';').filter(|end| *end <= 10);
        let decoded = end.and_then(|end| {
            let name = &after[..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn write(nodes: &[Node], depth: usize, out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    let _ = writeln!(out, "{}{}", "  ".repeat(depth), json(&text));
                }
            }
            Node::Element {
                tag,
                attributes,
                children,
            } => {
                let _ = write!(out, "{}<{tag}", "  ".repeat(depth));
                for (name, value) in attributes {
                    let _ = write!(out, " {name}={}", json(value));
                }
                out.push_str(">\n");
                write(children, depth + 1, out);
            }
        }
    }
}

fn json(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_that_means_the_same_is_the_same_tree() {
        let a = normalize(
            "<p class=\"b a b\" id=x>Hello <b>world</b> &amp;&#x2f; you</p><!-- c --><img src='/i' alt>",
        )
        .unwrap();
        let b = normalize(
            "<p id=\"x\" class=\"a b\">Hello<b>world</b>\n  &/ you</p><img alt=\"\" src=\"/i\"/>",
        )
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(
            a,
            "<p class=\"a b\" id=\"x\">\n  \"Hello\"\n  <b>\n    \"world\"\n  \"&/ you\"\n<img alt=\"\" src=\"/i\">\n"
        );
    }

    #[test]
    fn markup_that_differs_is_another_tree() {
        assert_ne!(
            normalize("<p>a</p>").unwrap(),
            normalize("<p>b</p>").unwrap()
        );
        assert_ne!(
            normalize("<p class=\"a\">x</p>").unwrap(),
            normalize("<p>x</p>").unwrap()
        );
        assert!(normalize("<p>x").is_err());
        assert!(normalize("<p>x</b>").is_err());
    }
}
