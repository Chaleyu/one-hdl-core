//! Data-only, line-preserving compilation contexts. The caller supplies the
//! complete virtual file system and include resolver. No access to the host.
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
    pub original: [u32; 2],
    pub expanded: [u32; 2],
    pub definition: Option<(usize, u32)>,
}

#[derive(Clone)]
struct Macro {
    args: Option<Vec<String>>,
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

fn args(s: &str) -> Option<(Vec<String>, &str)> {
    let mut fields = vec![];
    let mut start = 1;
    let mut depth = 0;
    let mut quote = false;
    for (i, c) in s.char_indices() {
        if c == '"' {
            quote = !quote;
        }
        if quote {
            continue;
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    if i > start || !fields.is_empty() {
                        fields.push(s[start..i].trim().to_owned());
                    }
                    return Some((fields, &s[i + 1..]));
                }
            }
            ',' if depth == 1 => {
                fields.push(s[start..i].trim().to_owned());
                start = i + 1;
            }
            _ => (),
        }
    }
    None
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
                        let (a, b) = args(rest).ok_or("invalid macro parameters")?;
                        (Some(a), b)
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
                        let mut maps = vec![];
                        let output = self.expand(&stripped, &[], 0, &mut maps)?;
                        for mut m in maps {
                            m.line = line;
                            u.expansions.push(m);
                        }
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
    fn expand(
        &mut self,
        text: &str,
        params: &[(String, String)],
        depth: u8,
        maps: &mut Vec<Expansion>,
    ) -> Result<String, String> {
        if text.len() > 65536 && text.contains('`') {
            return Err("macro line too large".into());
        }
        if depth > 24 {
            return Err("macro recursion limit".into());
        }
        let mut out = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            let first = rest.as_bytes()[0];
            if first == b'"' {
                let mut escape = false;
                let end = rest[1..]
                    .bytes()
                    .position(|b| {
                        let close = b == b'"' && !escape;
                        escape = b == b'\\' && !escape;
                        close
                    })
                    .map_or(rest.len(), |i| i + 2);
                out.push_str(&rest[..end]);
                rest = &rest[end..];
                continue;
            }
            if first != b'`' {
                let word = ident(rest);
                if word.is_empty() {
                    let c = rest.chars().next().unwrap();
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                } else {
                    if let Some((_, arg)) = params.iter().find(|(k, _)| k == word) {
                        self.budget = self
                            .budget
                            .checked_sub(arg.len())
                            .ok_or("macro output limit")?;
                        out.push_str(arg);
                    } else {
                        out.push_str(word);
                    }
                    rest = &rest[word.len()..];
                }
                continue;
            }
            let start = text.len() - rest.len();
            let name = ident(&rest[1..]);
            let Some(def) = self.macros.get(name) else {
                return Err(format!("undefined or unsupported macro {name}"));
            };
            self.budget = self
                .budget
                .checked_sub(def.body.len() + 16)
                .ok_or("macro expansion limit")?;
            let def = def.clone();
            rest = &rest[1 + name.len()..];
            let mut bindings = vec![];
            if let Some(formals) = def.args {
                if !rest.trim_start().starts_with('(') {
                    return Err(format!("missing arguments to {name}"));
                }
                let (actuals, tail) = args(rest.trim_start()).ok_or("invalid macro arguments")?;
                rest = tail;
                if formals.len() != actuals.len() {
                    return Err(format!("wrong argument count for {name}"));
                }
                for (k, v) in formals.into_iter().zip(actuals) {
                    bindings.push((k, self.expand(&v, params, depth + 1, maps)?));
                }
            }
            let result = self.expand(&def.body, &bindings, depth + 1, maps)?;
            if out.len() + result.len() > 1 << 20 {
                return Err("expanded line too large".into());
            }
            if depth == 0 {
                if maps.len() >= 1024 {
                    return Err("too many expansions on one line".into());
                }
                let col = out.encode_utf16().count() as u32;
                maps.push(Expansion {
                    line: 0,
                    name: name.into(),
                    definition: def.site,
                    original: [
                        text[..start].encode_utf16().count() as u32,
                        text[..text.len() - rest.len()].encode_utf16().count() as u32,
                    ],
                    expanded: [col, col + result.encode_utf16().count() as u32],
                });
            }
            out.push_str(&result);
        }
        Ok(out)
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
