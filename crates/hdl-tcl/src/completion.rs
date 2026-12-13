use crate::{
    catalog::{COMMANDS, PROPERTIES},
    Tcl,
};
use hdl_core::{Source, Workspace};
use lsp_types::*;
use std::collections::BTreeMap;

// A command prefix can be incomplete and absent from the recovered CST.
// Track only word boundaries and nested command starts, without substitutions.
#[derive(Default)]
struct Frame {
    words: Vec<String>,
    current: String,
    quoted: bool,
    braces: usize,
}

fn context(prefix: &str) -> Option<Frame> {
    let mut stack = vec![];
    let mut frame = Frame::default();
    let mut chars = prefix.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                frame.current.push(c);
                frame.current.push(chars.next()?);
            }
            '{' if frame.braces > 0 || (!frame.quoted && frame.current.is_empty()) => {
                frame.braces += 1;
                frame.current.push(c);
            }
            '}' if frame.braces > 0 => {
                frame.braces -= 1;
                frame.current.push(c);
            }
            _ if frame.braces > 0 => frame.current.push(c),
            '[' => {
                frame.current.push('[');
                stack.push(std::mem::take(&mut frame));
            }
            ']' if !frame.quoted => {
                frame = stack.pop()?;
                frame.current.push(']');
            }
            '"' => {
                frame.quoted = !frame.quoted;
                frame.current.push(c);
            }
            _ if frame.quoted => frame.current.push(c),
            ';' => frame = Frame::default(),
            '#' if frame.words.is_empty() && frame.current.is_empty() => return None,
            _ if c.is_whitespace() => {
                if !frame.current.is_empty() {
                    frame.words.push(std::mem::take(&mut frame.current));
                }
            }
            _ => frame.current.push(c),
        }
    }
    (!frame.quoted && frame.braces == 0).then_some(frame)
}

fn logical_line(src: &Source, pos: Position) -> Option<String> {
    let mut lines = vec![src.line_prefix(pos)?];
    for row in (0..pos.line).rev().take(64) {
        let previous = src.line_text(row)?;
        if previous.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 0 {
            break;
        }
        lines.push(previous.strip_suffix('\\')?);
    }
    lines.reverse();
    Some(lines.join(" "))
}

pub fn completion(
    w: &Workspace<Tcl>,
    p: &TextDocumentPositionParams,
) -> Option<Vec<CompletionItem>> {
    let uri = &p.text_document.uri;
    let doc = w.docs.get(uri)?;
    let frame = context(&logical_line(doc.source(), p.position)?)?;
    let mut start = p.position;
    start.character = start
        .character
        .checked_sub(frame.current.encode_utf16().count() as u32)?;
    let mut items = BTreeMap::new();
    let mut add = |name: &str, kind, detail: &str| {
        if !name.starts_with(&frame.current) {
            return;
        }
        items
            .entry(name.to_owned())
            .or_insert_with(|| CompletionItem {
                label: name.into(),
                kind: Some(kind),
                detail: Some(detail.into()),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                    Range::new(start, p.position),
                    name.to_owned(),
                ))),
                ..Default::default()
            });
    };
    if let Some(cmd) = frame.words.first() {
        if frame.current.is_empty() || frame.current.starts_with('-') {
            for &flag in &COMMANDS.get(cmd.as_str())?.flags {
                if !frame.words.iter().any(|w| w == flag) {
                    add(flag, CompletionItemKind::FIELD, cmd)
                }
            }
        }
        if cmd == "set_property"
            && frame.words[1..]
                .iter()
                .all(|s| matches!(s.as_str(), "-quiet" | "-verbose"))
        {
            for &property in PROPERTIES {
                add(property, CompletionItemKind::PROPERTY, "XDC property")
            }
        }
    } else {
        let xdc = doc.analysis.is_xdc(uri);
        for (&name, info) in COMMANDS.iter() {
            if !xdc || info.xdc {
                add(
                    name,
                    CompletionItemKind::FUNCTION,
                    if info.xdc { "XDC" } else { "Tcl / Vivado" },
                )
            }
        }
        for (url, d) in &w.docs {
            if crate::navigation::same_root(w, uri, url) {
                for proc in &d.analysis.procedures {
                    add(&proc.name, CompletionItemKind::FUNCTION, "Tcl procedure")
                }
            }
        }
    }
    Some(items.into_values().collect())
}
