//! Structural module bindings. The grammar recovers around BVI declarations
//! and attributes, so scan their tokens without interpreting method bodies.
use lsp_types::{Position, Range};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Default)]
pub struct Design {
    pub packages: Vec<(String, Range)>,
    pub imports: Vec<(String, Range)>,
    pub modules: Vec<Module>,
}
pub struct Module {
    pub name: String,
    pub package: Option<String>,
    pub selection: Range,
    pub range: Range,
    pub synthesized: bool,
    pub foreign: Option<(String, Range)>,
    pub instances: Vec<(String, String, Range)>,
}

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)//[^\n]*|/\*.*?(?:\*/|$)|"(?:\\.|[^"\\])*(?:"|$)|[a-zA-Z_][a-zA-Z0-9_$]*|<-|::|\(\*|\*\)|\S"#).unwrap()
});

pub fn extract(text: &str) -> Design {
    let mut result = Design::default();
    let mut package = None;
    let mut active: Option<Module> = None;
    let mut previous = Vec::<(&str, Range)>::new();
    let mut pos = Position::default();
    let mut offset = 0;
    let advance = |pos: &mut Position, s: &str| {
        for c in s.chars() {
            if c == '\n' {
                pos.line += 1;
                pos.character = 0;
            } else {
                pos.character += c.len_utf16() as u32;
            }
        }
    };
    let identifier = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    for token in TOKENS.find_iter(text) {
        let s = token.as_str();
        advance(&mut pos, &text[offset..token.start()]);
        let start = pos;
        advance(&mut pos, s);
        offset = token.end();
        if s.starts_with("//") || s.starts_with("/*") {
            continue;
        }
        let range = Range::new(start, pos);
        if s == "endmodule" {
            if let Some(mut m) = active.take() {
                m.range.end = pos;
                result.modules.push(m);
            }
            previous.clear();
        } else if s == "endpackage" {
            package = None;
            previous.clear();
        } else if identifier(s) {
            match previous.as_slice() {
                [.., ("package", _)] => {
                    package = Some(s.to_owned());
                    result.packages.push((s.into(), range));
                }
                [.., ("import", _)] => result.imports.push((s.into(), range)),
                [prefix @ .., ("module", keyword)] => {
                    let foreign = match prefix {
                        [.., ("import", _), ("\"BVI\"", _), (name, r), ("=", _)]
                            if identifier(name) =>
                        {
                            Some(((*name).to_string(), *r))
                        }
                        [.., ("import", _), ("\"BVI\"", _)] => Some((s.into(), range)),
                        _ => None,
                    };
                    let synthesized = prefix.last().is_some_and(|t| t.0 == "*)")
                        && prefix
                            .iter()
                            .rev()
                            .take_while(|t| t.0 != "(*")
                            .any(|t| t.0 == "synthesize");
                    active = Some(Module {
                        name: s.into(),
                        package: package.clone(),
                        selection: range,
                        range: Range::new(keyword.start, pos),
                        synthesized,
                        foreign,
                        instances: vec![],
                    });
                }
                [.., (label, _), ("<-", _)] if identifier(label) && s.starts_with("mk") => {
                    if let Some(m) = &mut active {
                        m.instances.push(((*label).into(), s.into(), range));
                    }
                }
                _ => {}
            }
        }
        if s == ";" {
            previous.clear();
        } else {
            if previous.len() == 32 {
                previous.remove(0);
            }
            previous.push((s, range));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn packages_attributes_and_bvi() {
        let d = super::extract(
            r#"package X; import Types::*;
        // module fake(); endmodule
        import "BVI" rtl = module mkForeign(Empty); endmodule
        (* synthesize *) module mkTop(Empty);
            let child <- mkForeign();
            let str = "module hidden(); endmodule";
        endmodule endpackage"#,
        );
        assert_eq!(d.modules.len(), 2);
        assert_eq!(d.modules[0].foreign.as_ref().unwrap().0, "rtl");
        assert!(d.modules[1].synthesized);
        assert_eq!(d.modules[1].instances[0].1, "mkForeign");
    }
}
