//! Data-only, line-preserving compilation contexts. The caller supplies the
//! complete virtual file system and include resolver. No access to the host.
mod expand;
mod tokens;
pub use expand::Frame;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    pub source: usize,
    pub includes: BTreeSet<usize>,
    pub inactive_lines: Vec<u32>,
    pub expansions: Vec<Expansion>,
    pub issues: Vec<String>,
    #[serde(skip)]
    pub text: String,
}
#[derive(Serialize)]
pub struct Expansion {
    pub line: u32,
    pub name: String,
    pub frames: Vec<Frame>,
    pub original: [u32; 2],
    pub expanded: [u32; 2],
    pub definition: Option<(usize, u32)>,
}

#[derive(Clone)]
struct Macro {
    args: Option<Vec<(String, Option<String>)>>,
    parameter_bytes: usize,
    body: String,
    site: Option<(usize, u32)>,
}
#[derive(Default)]
pub struct Context {
    macros: BTreeMap<String, Macro>,
    budget: usize,
}

fn ident(s: &str) -> &str {
    &s[..s
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
        .unwrap_or(s.len())]
}

// Mask comments without changing byte offsets or interpreting quoted text.
fn clean(line: &str, block: &mut bool) -> String {
    let mut bytes = line.as_bytes().to_vec();
    let mut i = 0;
    let mut quote = false;
    while i < bytes.len() {
        if *block {
            let close = bytes[i..].starts_with(b"*/");
            let end = i + if close { 2 } else { 1 };
            bytes[i..end].fill(b' ');
            i = end;
            *block = !close;
        } else if quote && bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'"' {
            quote = !quote;
            i += 1;
        } else if !quote && bytes[i..].starts_with(b"//") {
            bytes[i..].fill(b' ');
            break;
        } else if !quote && bytes[i..].starts_with(b"/*") {
            bytes[i..i + 2].fill(b' ');
            *block = true;
            i += 2;
        } else {
            i += 1;
        }
    }
    // Comments may contain non-ASCII text. Replace each masked character
    // by its UTF-16 width so projected columns are editor columns.
    let mut result = String::with_capacity(line.len());
    for (i, c) in line.char_indices() {
        if bytes[i] == b' ' && c != '\n' && c != '\r' {
            result.push(' ');
            if c.len_utf16() == 2 {
                result.push(' ');
            }
        } else {
            result.push(c);
        }
    }
    result
}

type Resolver<'a> = dyn Fn(usize, &str) -> Option<usize> + 'a;
impl Context {
    pub fn new(defines: &[String]) -> Self {
        let mut ctx = Self {
            budget: 32 << 20,
            ..Self::default()
        };
        for d in defines {
            let (name, value) = d.split_once('=').unwrap_or((d, "1"));
            ctx.macros.insert(
                name.into(),
                Macro {
                    args: None,
                    parameter_bytes: 0,
                    body: value.into(),
                    site: None,
                },
            );
        }
        ctx
    }
    pub fn process(&mut self, source: usize, files: &[String], resolve: &Resolver) -> Unit {
        let mut unit = Unit {
            source,
            ..Unit::default()
        };
        let mut stack = vec![];
        if let Err(msg) = self.file(source, files, resolve, &mut stack, &mut unit) {
            unit.issues.push(msg);
        }
        unit
    }
    fn file(
        &mut self,
        id: usize,
        files: &[String],
        resolve: &Resolver,
        stack: &mut Vec<usize>,
        u: &mut Unit,
    ) -> Result<(), String> {
        if stack.len() >= 32 || stack.contains(&id) {
            return Err(format!("recursive include of source {id}"));
        }
        let text = files.get(id).ok_or("unknown include source")?;
        self.budget = self
            .budget
            .checked_sub(text.len() + 1)
            .ok_or("preprocessing limit")?;
        let emit = stack.is_empty();
        stack.push(id);
        let mut block = false;
        let mut cond: Vec<(bool, bool, bool)> = vec![];
        let mut active = true;
        let mut lines = text.split_inclusive('\n').enumerate();
        while let Some((row, raw)) = lines.next() {
            let line = row as u32;
            let stripped = clean(raw, &mut block);
            let command = stripped.trim_start().strip_prefix('`').unwrap_or_default();
            let directive = ident(command);
            let tail = command[directive.len()..].trim();
            let mut blank = true;
            match directive {
                "ifdef" | "ifndef" => {
                    let yes = self.macros.contains_key(ident(tail)) ^ (directive == "ifndef");
                    cond.push((active, yes, false));
                    active &= yes;
                }
                "elsif" | "else" => {
                    let (parent, taken, done) = cond.last_mut().ok_or("unpaired conditional")?;
                    if *done {
                        return Err("conditional after else".into());
                    }
                    *done = directive == "else";
                    active = *parent && !*taken && (*done || self.macros.contains_key(ident(tail)));
                    *taken |= active;
                }
                "endif" => active = cond.pop().ok_or("unpaired endif")?.0,
                _ if !active => {
                    if emit {
                        u.inactive_lines.push(line);
                    }
                }
                "define" => {
                    let name = ident(tail);
                    if name.is_empty() {
                        return Err("missing macro name".into());
                    }
                    let rest = &tail[name.len()..];
                    let (params, body) = if rest.starts_with('(') {
                        let (a, b) = tokens::args(rest).ok_or("invalid macro parameters")?;
                        let args = a
                            .into_iter()
                            .map(tokens::formal)
                            .collect::<Result<Vec<_>, _>>()?;
                        if args.iter().map(|(k, _)| k).collect::<BTreeSet<_>>().len() != args.len()
                        {
                            return Err("duplicate macro parameter".into());
                        }
                        (Some(args), b)
                    } else {
                        (None, rest)
                    };
                    let mut body = body.trim().to_owned();
                    while body.ends_with('\\') {
                        body.pop();
                        let (_, more) = lines.next().ok_or("unterminated definition")?;
                        body.push_str(clean(more, &mut block).trim_end());
                        if emit {
                            u.text.push('\n');
                        }
                    }
                    self.macros.insert(
                        name.into(),
                        Macro {
                            parameter_bytes: rest.len(),
                            args: params,
                            body,
                            site: Some((id, line)),
                        },
                    );
                }
                "undef" => {
                    self.macros.remove(ident(tail));
                }
                "include" => {
                    let expanded = self.expand(tail, line, &mut Vec::new())?;
                    let tail = expanded.trim();
                    let name = tail
                        .strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .or_else(|| tail.strip_prefix('<').and_then(|v| v.strip_suffix('>')));
                    if let Some(child) = name.and_then(|s| resolve(id, s)) {
                        u.includes.insert(child);
                        self.file(child, files, resolve, stack, u)?;
                    } else {
                        u.issues
                            .push(format!("{id}:{} unresolved include {tail}", line + 1));
                    }
                }
                "timescale" | "default_nettype" | "resetall" | "celldefine" | "endcelldefine"
                | "pragma" => {}
                _ => {
                    blank = false;
                    if emit {
                        let output = self.expand(&stripped, line, &mut u.expansions)?;
                        u.text.push_str(&output);
                    }
                }
            }
            if emit && blank && raw.ends_with('\n') {
                u.text.push('\n');
            }
        }
        stack.pop();
        if !cond.is_empty() {
            return Err("unterminated conditional".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_comments_and_quoted_macros() {
        let files =
            vec!["`define A 123\n/*🚀*/ `A x; /*\n`A */ wire y; // `A\nstring t=\"`A\";\n".into()];
        let unit = Context::new(&[]).process(0, &files, &|_, _| None);
        assert_eq!(unit.expansions.len(), 1);
        assert_eq!(unit.expansions[0].original, [7, 9]);
        assert!(unit.text.contains("wire y;"));
        assert!(unit.text.contains("\"`A\""));
    }
    #[test]
    fn contexts() {
        let files=vec!["`include \"x.vh\"\n`ifdef OFF\nbad\n`elsif GOOD\nwire [`BITS(`N):0] x; // `N\n`else\nbad\n`endif\n".into(),"`define N 4\n`define BITS(x) ((x)*2-1)\n".into()];
        let mut c = Context::new(&["GOOD".into()]);
        let u = c.process(0, &files, &|_, _| Some(1));
        assert!(u.issues.is_empty(), "{:?}", u.issues);
        assert!(u.text.contains("wire [((4)*2-1):0] x;"));
        assert_eq!(u.expansions[0].definition, Some((1, 1)));
        assert_eq!(u.inactive_lines, [2, 6]);
        assert!(!c.process(0, &files, &|_, _| Some(0)).issues.is_empty());
    }
}

#[cfg(test)]
mod macros {
    use super::*;
    #[test]
    fn nested_paste_and_source_frames() {
        let files = vec![
            r#"`define H "defs.svh"
`include `H
/*🚀*/ wire `OUT(foo,3); wire `CAT(bar,9);
"#
            .into(),
            r#"`define CAT(a,b) a``b
`define OUT(x,n) `CAT(x,n)
"#
            .into(),
        ];
        let u = Context::new(&[]).process(0, &files, &|_, name| (name == "defs.svh").then_some(1));
        assert!(u.issues.is_empty(), "{:?}", u.issues);
        assert!(u.text.contains("wire foo3; wire bar9;"));
        let e = &u.expansions[0];
        assert_eq!(e.original, [12, 23]);
        assert_eq!(e.expanded, [12, 16]);
        assert_eq!(e.frames[1].parent, Some(0));
        assert_eq!(e.frames[1].definition, Some((1, 0)));
        assert_eq!(e.frames[1].expanded, Some([12, 16]));
        assert_eq!(e.frames[1].pastes, 1);
        assert_eq!(u.expansions[1].expanded, [23, 27]);
    }
    #[test]
    fn delimiters_defaults_and_opaque_tokens() {
        let text = r#"`define S(x) `"x`"
`define PAIR(x,y=8) x + y
`define FIRST(x,y) x
`define FIX(x) "x" x \x
string s=`S(hello);
logic [`PAIR(3,):0] b;
`FIRST("a\",b", {a,b})
`FIX(w)
"#;
        let u = Context::new(&[]).process(0, &[text.into()], &|_, _| None);
        assert!(u.issues.is_empty(), "{:?}", u.issues);
        assert!(u.text.contains(r#"string s="hello";"#));
        assert!(u.text.contains("3 + 8"));
        assert!(u.text.contains(r#""a\",b""#));
        assert!(u.text.contains(r#""x" w \x"#));
        assert_eq!(u.expansions[0].frames[0].stringifications, 1);
    }
    #[test]
    fn malformed_and_recursive_calls() {
        for text in [
            "`define A(x) x\n`A({1,2])",
            "`define A `A\n`A",
            "`define A(x,x) x\n`A(1,2)",
            "`define A(x) x``\n`A(1)",
            "`define A(x) `\"x\n`A(1)",
        ] {
            let u = Context::new(&[]).process(0, &[text.into()], &|_, _| None);
            assert!(!u.issues.is_empty(), "{text}");
        }
    }
}
