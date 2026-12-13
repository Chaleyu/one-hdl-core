use super::tokens::{args, next, Kind};
use super::{Context, Expansion, Macro};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub name: String,
    pub definition: Option<(usize, u32)>,
    pub parent: Option<usize>,
    // A substituted argument can appear zero or more times. Only direct
    // body expansions have a single unambiguous output interval.
    pub expanded: Option<[u32; 2]>,
    pub pastes: usize,
    pub stringifications: usize,
}

fn columns(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}
type Result<T> = std::result::Result<T, String>;

impl Context {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.budget = self.budget.checked_sub(n).ok_or("macro expansion limit")?;
        Ok(())
    }

    pub(super) fn expand(
        &mut self,
        text: &str,
        line: u32,
        maps: &mut Vec<Expansion>,
    ) -> Result<String> {
        if !text.contains('`') {
            return Ok(text.into());
        }
        if text.len() > 65536 {
            return Err("macro line too large".into());
        }
        let mut out = String::new();
        let mut rest = text;
        let mut original = 0;
        let mut expanded = 0;
        let mut count = 0;
        while !rest.is_empty() {
            let (kind, t) = next(rest);
            let before = rest;
            rest = &rest[t.len()..];
            if kind == Kind::Tick {
                count += 1;
                if count > 1024 || maps.len() >= 100_000 {
                    return Err("too many macro expansions".into());
                }
                let mut frames = Vec::new();
                let (value, tail) = self.invoke(rest, 0, None, Some(expanded), &mut frames)?;
                rest = tail;
                let end = expanded + columns(&value);
                let consumed = columns(&before[..before.len() - rest.len()]);
                maps.push(Expansion {
                    name: frames[0].name.clone(),
                    definition: frames[0].definition,
                    line,
                    original: [original, original + consumed],
                    expanded: [expanded, end],
                    frames,
                });
                original += consumed;
                expanded = end;
                out.push_str(&value);
            } else {
                let n = columns(t);
                original += n;
                expanded += n;
                out.push_str(t);
            }
            if out.len() > 1 << 20 {
                return Err("expanded line too large".into());
            }
        }
        Ok(out)
    }

    fn invoke<'s>(
        &mut self,
        rest: &'s str,
        depth: u8,
        parent: Option<usize>,
        base: Option<u32>,
        frames: &mut Vec<Frame>,
    ) -> Result<(String, &'s str)> {
        if depth >= 24 || frames.len() >= 4096 {
            return Err("macro recursion limit".into());
        }
        let name = super::ident(rest);
        let def = self
            .macros
            .get(name)
            .ok_or_else(|| format!("undefined or unsupported macro {name}"))?;
        let cost = def.body.len() + def.parameter_bytes + name.len() + 128;
        self.charge(cost)?;
        let Macro {
            args: formals,
            body,
            site,
            ..
        } = self.macros[name].clone();
        let id = frames.len();
        frames.push(Frame {
            name: name.into(),
            definition: site,
            parent,
            expanded: None,
            pastes: 0,
            stringifications: 0,
        });
        let mut rest = &rest[name.len()..];
        let mut bindings = BTreeMap::new();
        if let Some(formals) = formals {
            let (actuals, tail) =
                args(rest.trim_start()).ok_or_else(|| format!("invalid arguments to {name}"))?;
            rest = tail;
            if actuals.len() > formals.len() {
                return Err(format!("wrong argument count for {name}"));
            }
            for (i, (key, default)) in formals.into_iter().enumerate() {
                let actual = actuals
                    .get(i)
                    .copied()
                    .filter(|s| !s.is_empty())
                    .or(default.as_deref());
                let actual = match actual {
                    Some(s) => s,
                    None if i < actuals.len() || (i == 0 && actuals.is_empty()) => "",
                    None => return Err(format!("missing argument {key} to {name}")),
                };
                self.charge(actual.len())?;
                let value = self.rescan(actual, depth + 1, id, None, frames)?;
                bindings.insert(key, value);
            }
        }
        let replaced = self.substitute(&body, &bindings, &mut frames[id])?;
        let value = self.rescan(&replaced, depth + 1, id, base, frames)?;
        frames[id].expanded = base.map(|b| [b, b + columns(&value)]);
        Ok((value, rest))
    }

    fn rescan(
        &mut self,
        mut rest: &str,
        depth: u8,
        parent: usize,
        base: Option<u32>,
        frames: &mut Vec<Frame>,
    ) -> Result<String> {
        let mut out = String::new();
        let mut col = base;
        while !rest.is_empty() {
            let (kind, t) = next(rest);
            rest = &rest[t.len()..];
            if kind == Kind::Tick {
                let (v, tail) = self.invoke(rest, depth, Some(parent), col, frames)?;
                rest = tail;
                col = col.map(|c| c + columns(&v));
                out.push_str(&v);
            } else {
                col = col.map(|c| c + columns(t));
                out.push_str(t);
            }
            if out.len() > 1 << 20 {
                return Err("expanded line too large".into());
            }
        }
        Ok(out)
    }

    fn substitute(
        &mut self,
        mut rest: &str,
        bindings: &BTreeMap<String, String>,
        frame: &mut Frame,
    ) -> Result<String> {
        let mut out = String::new();
        let mut quote = false;
        let mut paste = false;
        while !rest.is_empty() {
            let (kind, t) = next(rest);
            rest = &rest[t.len()..];
            match kind {
                Kind::Paste => {
                    if paste || out.trim_end().is_empty() {
                        return Err("missing left paste operand".into());
                    }
                    out.truncate(out.trim_end().len());
                    rest = rest.trim_start();
                    paste = true;
                    frame.pastes += 1;
                    continue;
                }
                Kind::Quote => {
                    if !quote {
                        frame.stringifications += 1
                    }
                    quote = !quote;
                    out.push('"');
                }
                Kind::EscapedQuote if quote => out.push_str("\\\""),
                Kind::Word if bindings.contains_key(t) => {
                    let value = &bindings[t];
                    self.charge(value.len())?;
                    if quote {
                        for c in value.chars() {
                            if matches!(c, '"' | '\\') {
                                out.push('\\')
                            }
                            out.push(c);
                        }
                    } else {
                        out.push_str(value)
                    }
                }
                _ => out.push_str(t),
            }
            paste = false;
            if out.len() > 1 << 20 {
                return Err("macro output limit".into());
            }
        }
        if quote {
            return Err("unterminated macro quote".into());
        }
        if paste {
            return Err("missing right paste operand".into());
        }
        Ok(out)
    }
}
