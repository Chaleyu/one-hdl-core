//! Static Tcl and XDC structure. No interpreter, file reads or substitutions.
mod catalog;
mod completion;
pub mod navigation;
mod xdc;
use hdl_core::{Analysis, Source};
use lsp_types::{DocumentSymbol, Range, SymbolKind};
use serde::Serialize;
use tree_sitter::Node;
pub use xdc::Constraint;

pub fn extension(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("tcl") || ext.eq_ignore_ascii_case("xdc")
}

#[derive(Default)]
pub struct Tcl {
    pub xdc: bool,
    pub commands: Vec<Command>,
    pub procedures: Vec<Procedure>,
    pub constraints: Vec<Constraint>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Procedure {
    pub name: String,
    pub parameters: Vec<String>,
    pub selection: Range,
    pub range: Range,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub name: String,
    pub range: Range,
    pub selection: Range,
    pub arguments: Vec<Argument>,
    pub in_procedure: bool,
    pub dynamic: bool,
    pub unresolved: Option<&'static str>,
    #[serde(skip)]
    pub(crate) literal_name: bool,
}

#[derive(Serialize)]
pub struct Argument {
    pub text: String,
    pub range: Range,
    pub literal: Option<String>,
}

fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.named_child_count()).filter_map(move |i| n.named_child(i))
}

fn literal(src: &Source, n: Node<'_>) -> Option<String> {
    if n.has_error() || n.is_missing() {
        return None;
    }
    let text = src.slice(n);
    match n.kind() {
        "simple_word" | "id" => Some(text),
        "braced_word" | "braced_word_simple" => text.strip_prefix('{')?.strip_suffix('}'),
        "quoted_word" if !text.contains(['$', '[', '\\']) => {
            text.strip_prefix('"')?.strip_suffix('"')
        }
        _ => None,
    }
    .map(str::to_owned)
}

fn argument(src: &Source, n: Node<'_>) -> Argument {
    Argument {
        text: src.slice(n).into(),
        range: src.range(n),
        literal: literal(src, n),
    }
}

fn static_name(n: Node<'_>, name: Node<'_>) -> bool {
    name.kind() == "simple_word"
        && !name.is_missing()
        && n.children_by_field_name("name", &mut n.walk()).count() == 1
}

fn procedure(src: &Source, n: Node<'_>) -> Option<(Procedure, DocumentSymbol)> {
    let name = n.child_by_field_name("name")?;
    let args = n.child_by_field_name("arguments")?;
    if !static_name(n, name)
        || args.has_error()
        || n.child_by_field_name("body").is_none()
        || name.end_byte() == args.start_byte()
    {
        return None;
    }
    let mut symbol = src.symbol(n, name, SymbolKind::FUNCTION);
    let parameters = children(args)
        .filter_map(|a| {
            a.child_by_field_name("name")
                .or_else(|| (a.kind() == "simple_word").then_some(a))
        })
        .map(|a| src.slice(a).to_owned())
        .collect();
    symbol.detail = Some(format!("proc {} {}", symbol.name, src.slice(args)));
    Some((
        Procedure {
            name: symbol.name.clone(),
            parameters,
            selection: symbol.selection_range,
            range: symbol.range,
        },
        symbol,
    ))
}

fn command<'a>(src: &Source, n: Node<'a>, in_procedure: bool) -> Option<(Command, Vec<Node<'a>>)> {
    let (name, words) = if n.kind() == "command" {
        let name = n.child_by_field_name("name")?;
        let words = n
            .child_by_field_name("arguments")
            .map(|a| children(a).collect())
            .unwrap_or_default();
        (name, words)
    } else {
        (n.child(0)?, children(n).collect::<Vec<_>>())
    };
    let arguments: Vec<_> = words.iter().map(|&a| argument(src, a)).collect();
    // The grammar can split a single interpolated word into adjacent CST nodes.
    let literal_name =
        n.kind() == "command" && static_name(n, name) && n.start_byte() == name.start_byte();
    let dynamic = !literal_name && n.kind() == "command"
        || n.has_error()
        || arguments.iter().any(|a| a.literal.is_none())
        || words
            .windows(2)
            .any(|w| w[0].end_byte() == w[1].start_byte());
    Some((
        Command {
            name: src.slice(name).into(),
            selection: src.range(name),
            range: src.range(n),
            arguments,
            in_procedure,
            dynamic,
            unresolved: None,
            literal_name,
        },
        words,
    ))
}

impl Analysis for Tcl {
    const DIALECT: &'static str = "Tcl";
    const SOURCE: &'static str = "one-hdl-tcl";

    fn ignore_error(n: Node<'_>) -> bool {
        // The pinned grammar accepts just one result variable after catch.
        // Tcl permits a second one for return options. Match the two exact
        // recovery shapes without suppressing malformed scripts or extra words.
        let Some(parent) = n.parent() else {
            return false;
        };
        if n.child_count() != 1
            || !n.child(0).is_some_and(|word| {
                word.kind() == "simple_word" && word.byte_range() == n.byte_range()
            })
        {
            return false;
        }
        match parent.kind() {
            "command_substitution" | "source_file" | "braced_word" => {
                n.prev_sibling().is_some_and(|c| {
                    c.kind() == "catch"
                        && c.named_child_count() == 2
                        && c.named_child(1).is_some_and(|v| v.kind() == "simple_word")
                        && c.end_byte() < n.start_byte()
                })
            }
            "catch" if parent.named_child_count() == 3 => {
                parent.named_child(1) == Some(n)
                    && n.next_named_sibling()
                        .is_some_and(|v| v.kind() == "simple_word" && n.end_byte() < v.start_byte())
            }
            _ => false,
        }
    }

    fn language() -> tree_sitter::Language {
        tree_sitter_tcl::LANGUAGE.into()
    }

    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
        if !n.is_named() || n.is_error() || n.is_missing() || n.kind() == "comment" {
            return;
        }
        let Some(parent) = n.parent() else { return };
        // Braced data may contain arbitrary nodes shaped like commands. Only a
        // literal procedure body is treated as a nested script here.
        let in_procedure = parent.kind() == "braced_word"
            && parent.parent().is_some_and(|p| {
                p.kind() == "procedure" && p.child_by_field_name("body") == Some(parent)
            });
        if parent.kind() != "source_file" && !in_procedure {
            return;
        }
        if n.kind() == "procedure" {
            if !in_procedure {
                if let Some((p, s)) = procedure(src, n) {
                    self.procedures.push(p);
                    symbols.push(s);
                }
            }
            return;
        }
        let Some((mut c, words)) = command(src, n, in_procedure) else {
            return;
        };
        if n.kind() == "set"
            && !in_procedure
            && words.len() == 2
            && words[0].kind() == "id"
            && words[1].kind() != "array_index"
        {
            symbols.push(src.symbol(n, words[0], SymbolKind::VARIABLE));
        }
        if !in_procedure
            && c.literal_name
            && matches!(c.name.as_str(), "create_clock" | "set_property")
        {
            match xdc::extract(src, n, &c, &words) {
                Ok((fact, port)) => {
                    let mut symbol = src.symbol(n, port, SymbolKind::PROPERTY);
                    symbol.name = fact.port.clone();
                    symbol.detail = Some(c.name.clone());
                    symbols.push(symbol);
                    self.constraints.push(fact);
                    c.dynamic = false;
                }
                Err(reason) => c.unresolved = Some(reason),
            }
        }
        self.commands.push(c);
    }
}

impl Tcl {
    pub fn is_xdc(&self, uri: &lsp_types::Url) -> bool {
        self.xdc
            || uri
                .path()
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("xdc"))
    }
}
