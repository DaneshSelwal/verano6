//! A small, forgiving XML reader: enough for P6 XML exports (elements,
//! text, character references, CDATA). Attributes are read but namespaces
//! are ignored: `p6:Activity` and `Activity` are both `Activity`.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    /// First child element with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    /// All child elements with this name.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Trimmed text of a child element; `None` when missing or empty.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.child(name)
            .map(|c| c.text.trim())
            .filter(|t| !t.is_empty())
    }
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_string()
}

fn decode(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse a document and return its root element.
pub fn parse(text: &str) -> Result<Element, String> {
    let b = text.as_bytes();
    let mut i = 0;
    // Stack of open elements; a synthetic root collects top-level ones.
    let mut stack: Vec<Element> = vec![Element::default()];
    while i < b.len() {
        if b[i] != b'<' {
            let end = text[i..].find('<').map_or(b.len(), |k| i + k);
            let t = &text[i..end];
            let depth = stack.len();
            if let Some(top) = stack.last_mut()
                && depth > 1
            {
                top.text.push_str(&decode(t));
            }
            i = end;
            continue;
        }
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").ok_or("unterminated comment")? + 3;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").ok_or("unterminated CDATA")?;
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&rest[9..end]);
            }
            i += end + 3;
        } else if rest.starts_with("<?") {
            i += rest.find("?>").ok_or("unterminated declaration")? + 2;
        } else if rest.starts_with("<!") {
            i += rest.find('>').ok_or("unterminated declaration")? + 1;
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>').ok_or("unterminated end tag")?;
            let name = local(r[..end].trim());
            if stack.len() < 2 {
                return Err(format!("unexpected </{name}>"));
            }
            let el = stack.pop().expect("checked");
            if el.name != name {
                return Err(format!("expected </{}>, found </{name}>", el.name));
            }
            stack.last_mut().expect("root").children.push(el);
            i += 2 + end + 1;
        } else {
            // Start tag: find its end, respecting quoted attribute values.
            let mut k = 1;
            let mut quote = None;
            while k < rest.len() {
                let c = rest.as_bytes()[k];
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'>' => break,
                    None => {}
                }
                k += 1;
            }
            if k >= rest.len() {
                return Err("unterminated start tag".into());
            }
            let inner = &rest[1..k];
            let self_closing = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let name_end = inner
                .find(|c: char| c.is_whitespace())
                .unwrap_or(inner.len());
            let mut el = Element {
                name: local(&inner[..name_end]),
                ..Default::default()
            };
            let mut a = inner[name_end..].trim();
            while let Some(eq) = a.find('=') {
                let key = local(a[..eq].trim());
                let v = a[eq + 1..].trim_start();
                let Some(q) = v.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                    break;
                };
                let Some(close) = v[1..].find(q) else { break };
                el.attrs.push((key, decode(&v[1..1 + close])));
                a = v[close + 2..].trim_start();
            }
            i += k + 1;
            if self_closing {
                stack.last_mut().expect("root").children.push(el);
            } else {
                stack.push(el);
            }
        }
    }
    if stack.len() != 1 {
        return Err(format!(
            "unclosed <{}>",
            stack.last().map_or("", |e| e.name.as_str())
        ));
    }
    stack
        .pop()
        .and_then(|r| r.children.into_iter().next())
        .ok_or_else(|| "no root element".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_elements_text_and_entities() {
        let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- comment -->
<p6:Root xmlns:p6="urn:x" a='1 > 0'>
  <Item id="7"><Name>Fish &amp; chips &#233;&#x41;</Name><Empty/></Item>
  <Item><Name><![CDATA[<raw> & stuff]]></Name></Item>
</p6:Root>"#;
        let r = parse(doc).unwrap();
        assert_eq!(r.name, "Root");
        assert_eq!(r.attrs[1], ("a".into(), "1 > 0".into()));
        let items: Vec<_> = r.all("Item").collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("Name"), Some("Fish & chips éA"));
        assert_eq!(items[0].get("Empty"), None);
        assert_eq!(items[1].get("Name"), Some("<raw> & stuff"));
    }

    #[test]
    fn rejects_broken_documents() {
        assert!(parse("<a><b></a>").is_err());
        assert!(parse("<a>").is_err());
        assert!(parse("<a").is_err());
        assert!(parse("just text").is_err());
    }
}
