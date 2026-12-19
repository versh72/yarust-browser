//! Small WebUI binding for callbacks in about_version.js. Only the selected
//! function is parsed. The host provides strings and a DOM, no other globals.
use super::{reserved, CompileError, Parser};
use scraper::{node::Text, Html, Node, Selector};

#[derive(Debug)]
pub struct Handler<'a> {
    object: bool,
    // Source property (empty for a scalar) and destination element ID.
    writes: Vec<(&'a str, &'a str)>,
}

pub enum Argument<'a> {
    String(&'a str),
    Object(&'a [(&'a str, &'a str)]),
}

#[derive(Debug, PartialEq)]
pub enum DomError<'a> {
    MissingElement(&'a str),
    WrongArgument,
}

impl<'a> Handler<'a> {
    /// Entry points are selected from the known, minified resource by name.
    pub fn from_module(module: &'a str, name: &str) -> Result<Self, CompileError> {
        let marker = format!("function {name}(");
        let pos = module.find(&marker).ok_or(CompileError::Syntax(0))? + marker.len();
        let mut p = Parser {
            source: module,
            pos,
            parameters: vec![],
            locals: vec![],
            remaining: 96,
        };
        let object = p.take("{");
        let mut bindings = Vec::new();
        loop {
            let key = p.identifier()?;
            let local = if object && p.take(":") {
                p.identifier()?
            } else {
                key
            };
            if reserved(local) || bindings.iter().any(|&(n, _)| n == local) {
                return Err(CompileError::Syntax(p.pos));
            }
            bindings.push((local, if object { key } else { "" }));
            if bindings.len() > 64 {
                return Err(CompileError::Limit);
            }
            if !object || !p.take(",") {
                break;
            }
        }
        if object {
            p.expect("}")?;
        }
        p.expect(")")?;
        p.expect("{")?;
        let mut writes = vec![];
        while !p.take("}") {
            if writes.len() >= 256 {
                return Err(CompileError::Limit);
            }
            p.expect("getRequiredElement")?;
            p.expect("(")?;
            let quote = if p.take("\"") {
                "\""
            } else {
                p.expect("'")?;
                "'"
            };
            let id = p
                .tail()
                .split_once(quote)
                .ok_or(CompileError::Syntax(p.pos))?
                .0;
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                || id.as_bytes()[0].is_ascii_digit()
            {
                return Err(CompileError::Syntax(p.pos));
            }
            p.pos += id.len() + 1;
            p.expect(")")?;
            p.expect(".")?;
            p.expect("textContent")?;
            p.expect("=")?;
            let source = p.identifier()?;
            let &(_, key) = bindings
                .iter()
                .find(|&&(local, _)| local == source)
                .ok_or(CompileError::Syntax(p.pos))?;
            writes.push((key, id));
            if !p.take(";") {
                p.expect("}")?;
                break;
            }
        }
        Ok(Self { object, writes })
    }

    pub fn call(&self, dom: &mut Html, arg: Argument<'_>) -> Result<(), DomError<'a>> {
        if self.object != matches!(arg, Argument::Object(_)) {
            return Err(DomError::WrongArgument);
        }
        for &(key, id) in &self.writes {
            let value = match arg {
                Argument::String(s) => s,
                Argument::Object(fields) => fields
                    .iter()
                    .rev()
                    .find(|&&(k, _)| k == key)
                    .map(|&(_, v)| v)
                    .unwrap_or("undefined"),
            };
            let selector =
                Selector::parse(&format!("#{id}")).map_err(|_| DomError::MissingElement(id))?;
            let target = dom
                .select(&selector)
                .next()
                .ok_or(DomError::MissingElement(id))?
                .id();
            let mut element = dom
                .tree
                .get_mut(target)
                .ok_or(DomError::MissingElement(id))?;
            while let Some(mut child) = element.first_child() {
                child.detach();
            }
            if !value.is_empty() {
                element.append(Node::Text(Text { text: value.into() }));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_text_and_descendants() {
        let mut doc = Html::parse_document("<p id=a>before <b>old</b></p><p id=b>old</p>");
        let h=Handler::from_module("function f({x:y,z}){getRequiredElement('a').textContent=y; getRequiredElement('b').textContent=z}","f").unwrap();
        h.call(
            &mut doc,
            Argument::Object(&[("x", "<i>путь</i>"), ("z", "")]),
        )
        .unwrap();
        assert!(doc
            .html()
            .contains(r#"<p id="a">&lt;i&gt;путь&lt;/i&gt;</p><p id="b"></p>"#));
        let h = Handler::from_module("function f(v){getRequiredElement('x').textContent=v}", "f")
            .unwrap();
        assert_eq!(
            h.call(&mut doc, Argument::String("1")),
            Err(DomError::MissingElement("x"))
        );
    }

    #[test]
    fn reject_other_statements() {
        for s in [
            "function f(v){getRequiredElement('a').innerHTML=v}",
            "function f(v){getRequiredElement('a').textContent=w}",
            "function f(v){other(v)}",
        ] {
            assert!(Handler::from_module(s, "f").is_err());
        }
    }
}
