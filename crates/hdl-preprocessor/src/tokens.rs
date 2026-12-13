//! A line-oriented SV macro lexer. Offsets into UTF-8 are converted to editor
//! columns only at the boundary. Strings and escaped names are opaque tokens.
use super::ident;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Space,
    Tick,
    Paste,
    Quote,
    EscapedQuote,
    Other,
}

pub(super) fn next(s: &str) -> (Kind, &str) {
    use Kind::*;
    let token = match s.as_bytes()[0] {
        b'`' if s.starts_with("``") => (Paste, 2),
        b'`' if s.starts_with("`\"") => (Quote, 2),
        b'`' if s.starts_with("`\\`\"") => (EscapedQuote, 4),
        b'`' => (Tick, 1),
        b'\\' => (Other, s.find(char::is_whitespace).unwrap_or(s.len())),
        b'"' => {
            let mut escaped = false;
            let end = s[1..].bytes().position(|b| {
                let close = b == b'"' && !escaped;
                escaped = b == b'\\' && !escaped;
                close
            });
            (Other, end.map_or(s.len(), |i| i + 2))
        }
        c if c.is_ascii_whitespace() => (Space, s.len() - s.trim_start().len()),
        c if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$') => (Word, ident(s).len()),
        _ => (Other, s.chars().next().unwrap().len_utf8()),
    };
    (token.0, &s[..token.1])
}

pub(super) fn args(s: &str) -> Option<(Vec<&str>, &str)> {
    let mut rest = s.strip_prefix('(')?;
    let mut delimiters = vec![")"];
    let mut fields = Vec::new();
    let mut start = 1;
    while !rest.is_empty() {
        let pos = s.len() - rest.len();
        let (_, t) = next(rest);
        rest = &rest[t.len()..];
        match t {
            "(" => delimiters.push(")"),
            "[" => delimiters.push("]"),
            "{" => delimiters.push("}"),
            ")" | "]" | "}" => {
                if delimiters.pop()? != t {
                    return None;
                }
                if delimiters.is_empty() {
                    let field = s[start..pos].trim();
                    if !field.is_empty() || !fields.is_empty() {
                        fields.push(field)
                    }
                    return Some((fields, rest));
                }
            }
            "," if delimiters.len() == 1 => {
                fields.push(s[start..pos].trim());
                start = pos + 1;
            }
            _ => (),
        }
        if fields.len() > 256 || delimiters.len() > 256 {
            return None;
        }
    }
    None
}

pub(super) fn formal(s: &str) -> Result<(String, Option<String>), String> {
    let name = ident(s);
    if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
        return Err("invalid macro formal".into());
    }
    let tail = s[name.len()..].trim_start();
    let default = if tail.is_empty() {
        None
    } else {
        Some(
            tail.strip_prefix('=')
                .ok_or("invalid macro default")?
                .trim()
                .into(),
        )
    };
    Ok((name.to_owned(), default))
}
