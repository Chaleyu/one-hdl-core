pub mod interface;
use lsp_types::*;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use tree_sitter::{Node, Parser, Point, Tree};

/// A fresh analysis is built for each immutable document snapshot.
pub trait Analysis: Default {
    const DIALECT: &'static str;
    const SOURCE: &'static str;
    fn targets(&self) -> Vec<&str> {
        Vec::new()
    }
    /// A dialect can recognize a specific valid construct missing from its grammar.
    fn ignore_error(_node: Node<'_>) -> bool {
        false
    }
    fn language() -> tree_sitter::Language;
    fn visit(&mut self, source: &Source, node: Node<'_>, symbols: &mut Vec<DocumentSymbol>);
}

thread_local! {
 static PARSER: std::cell::RefCell<Parser> = std::cell::RefCell::new(Parser::new());
}

#[derive(Default)]
pub struct Workspace<A> {
    roots: Vec<Url>,
    pub callers: BTreeMap<String, std::collections::BTreeSet<Url>>,
    pub libraries: HashMap<Url, String>,
    pub membership: HashMap<Url, std::collections::BTreeSet<Url>>,
    pub docs: HashMap<Url, Arc<Document<A>>>,
    pub names: BTreeMap<String, BTreeMap<Url, Range>>,
}

impl<A: Analysis> Workspace<A> {
    pub fn snapshot(&self) -> Self {
        Self {
            roots: self.roots.clone(),
            membership: self.membership.clone(),
            docs: self.docs.clone(),
            names: self.names.clone(),
            callers: self.callers.clone(),
            libraries: self.libraries.clone(),
        }
    }
    pub fn set_roots(&mut self, mut roots: Vec<Url>) {
        roots.sort_by_key(|u| std::cmp::Reverse(u.path().len()));
        self.roots = roots;
    }

    pub fn has_roots(&self) -> bool {
        !self.roots.is_empty()
    }

    pub fn owner(&self, uri: &Url) -> Option<&Url> {
        self.roots.iter().find(|root| {
            root.scheme() == uri.scheme()
                && root.host_str() == uri.host_str()
                && root.port() == uri.port()
                && root.username() == uri.username()
                && uri
                    .path()
                    .strip_prefix(root.path().trim_end_matches('/'))
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
        })
    }

    pub fn remove(&mut self, uri: &Url) {
        if let Some(old) = self.docs.remove(uri) {
            for name in old.analysis.targets() {
                if let Some(files) = self.callers.get_mut(name) {
                    files.remove(uri);
                    if files.is_empty() {
                        self.callers.remove(name);
                    }
                }
            }
            for symbol in &old.symbols {
                if let Some(files) = self.names.get_mut(&symbol.name) {
                    files.remove(uri);
                    if files.is_empty() {
                        self.names.remove(&symbol.name);
                    }
                }
            }
        }
    }

    pub fn insert(&mut self, uri: Url, doc: Document<A>) {
        self.insert_shared(uri, Arc::new(doc));
    }

    pub fn insert_shared(&mut self, uri: Url, doc: Arc<Document<A>>) {
        self.remove(&uri);
        for name in doc.analysis.targets() {
            self.callers
                .entry(name.to_owned())
                .or_default()
                .insert(uri.clone());
        }
        for s in &doc.symbols {
            self.names
                .entry(s.name.clone())
                .or_default()
                .entry(uri.clone())
                .or_insert(s.selection_range);
        }
        self.docs.insert(uri, doc);
    }

    pub fn candidates(&self, uri: &Url, name: &str) -> Vec<Location> {
        let Some(files) = self.names.get(name) else {
            return vec![];
        };
        let owner = self.owner(uri);
        let mut candidates = vec![];
        for url in files.keys() {
            if uri != url
                && owner
                    .and_then(|r| self.membership.get(r))
                    .is_some_and(|set| !set.contains(url) || !set.contains(uri))
            {
                continue;
            }
            if url != uri
                && (files.contains_key(uri)
                    || self.owner(url) != owner
                    || (owner.is_none() && !self.roots.is_empty()))
            {
                continue;
            }
            for symbol in self.docs[url].symbols.iter().filter(|s| s.name == name) {
                candidates.push(Location::new(url.clone(), symbol.selection_range));
            }
        }
        if let Some(lib) = self.libraries.get(uri) {
            if candidates
                .iter()
                .any(|c| self.libraries.get(&c.uri) == Some(lib))
            {
                candidates.retain(|c| self.libraries.get(&c.uri) == Some(lib));
            }
        }
        candidates
    }
    pub fn definition(&self, uri: &Url, name: &str) -> Option<Location> {
        let mut c = self.candidates(uri, name);
        if c.len() == 1 {
            c.pop()
        } else {
            None
        }
    }
}

pub struct Document<A> {
    source: Source,
    pub analysis: A,
    pub symbols: Vec<DocumentSymbol>,
}
#[derive(Clone)]
pub struct ColumnEdit {
    pub expanded: [u32; 2],
    pub original: [u32; 2],
}
pub type ColumnMap = BTreeMap<u32, Vec<ColumnEdit>>;
pub struct Source {
    columns: ColumnMap,
    version: i32,
    text: String,
    lines: Vec<usize>,
    tree: Tree,
    has_errors: bool,
}

fn lines(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

fn offset(text: &str, starts: &[usize], p: Position) -> Option<usize> {
    let row = p.line as usize;
    let start = *starts.get(row)?;
    let line = &text[start..starts.get(row + 1).copied().unwrap_or(text.len())];
    let mut left = p.character as usize;
    let mut byte = start;
    for c in line.trim_end_matches(['\r', '\n']).chars() {
        if left == 0 {
            break;
        }
        left = left.checked_sub(c.len_utf16())?;
        byte += c.len_utf8();
    }
    (left == 0).then_some(byte)
}

impl Source {
    pub fn has_errors(&self) -> bool {
        self.has_errors
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Zero-based source line without its CRLF or LF terminator.
    pub fn line_text(&self, line: u32) -> Option<&str> {
        let row = line as usize;
        let start = *self.lines.get(row)?;
        let end = self.lines.get(row + 1).copied().unwrap_or(self.text.len());
        Some(self.text[start..end].trim_end_matches(['\r', '\n']))
    }
    pub fn slice(&self, node: Node<'_>) -> &str {
        &self.text[node.byte_range()]
    }
    #[allow(deprecated)]
    pub fn symbol(&self, n: Node<'_>, name: Node<'_>, kind: SymbolKind) -> DocumentSymbol {
        DocumentSymbol {
            name: self.slice(name).into(),
            kind,
            range: self.range(n),
            selection_range: self.range(name),
            detail: None,
            tags: None,
            deprecated: None,
            children: None,
        }
    }

    pub fn root(&self) -> Node<'_> {
        self.tree.root_node()
    }
    fn position(&self, p: Point, end: bool) -> Position {
        let start = self.lines[p.row];
        let row = p.row as u32;
        let col = self.text[start..start + p.column].encode_utf16().count() as u32;
        if let Some(edits) = self.columns.get(&row) {
            for edit in edits.iter().rev() {
                let [a, b] = edit.expanded;
                if col >= b {
                    return Position::new(row, edit.original[1] + col - b);
                }
                if col >= a {
                    return Position::new(row, edit.original[usize::from(end && col > a)]);
                }
            }
        }
        Position::new(row, col)
    }

    pub fn range(&self, n: Node<'_>) -> Range {
        Range::new(
            self.position(n.start_position(), false),
            self.position(n.end_position(), true),
        )
    }

    pub fn line_prefix(&self, p: Position) -> Option<&str> {
        let byte = offset(&self.text, &self.lines, p)?;
        self.text.get(self.lines[p.line as usize]..byte)
    }

    pub fn token(&self, p: Position) -> Option<(Node<'_>, &str)> {
        let byte = offset(&self.text, &self.lines, p)?;
        let n = self
            .tree
            .root_node()
            .descendant_for_byte_range(byte, byte)?;
        Some((n, self.text.get(n.byte_range())?))
    }
}

impl<A: Analysis> Document<A> {
    pub fn source(&self) -> &Source {
        &self.source
    }
    pub fn version(&self) -> i32 {
        self.source.version
    }
    pub fn parse(text: String, version: i32) -> Option<(Self, Vec<Diagnostic>)> {
        Self::analyze(text, version, None, ColumnMap::default())
    }

    /// Read-only transformed buffer. AST slices remain expanded, ranges point to the original spelling.
    pub fn parse_mapped(text: String, columns: ColumnMap) -> Option<(Self, Vec<Diagnostic>)> {
        Self::analyze(text, 0, None, columns)
    }
    pub fn change(
        &self,
        changes: Vec<TextDocumentContentChangeEvent>,
        version: i32,
    ) -> Option<(Self, Vec<Diagnostic>)> {
        if !self.source.columns.is_empty() || version <= self.source.version || changes.is_empty() {
            return None;
        }
        let mut text = self.source.text.clone();
        let mut tree = Some(self.source.tree.clone());
        for change in changes {
            let Some(range) = change.range else {
                text = change.text;
                tree = None;
                continue;
            };
            let starts = lines(&text);
            let start = offset(&text, &starts, range.start)?;
            let end = offset(&text, &starts, range.end)?;
            if end < start {
                return None;
            }
            if let Some(tree) = tree.as_mut() {
                let row = range.start.line as usize;
                let last = range.end.line as usize;
                let point = Point::new(row, start - starts[row]);
                let inserted = change.text.as_bytes();
                let added = inserted.iter().filter(|&&b| b == b'\n').count();
                let column = inserted
                    .iter()
                    .rposition(|&b| b == b'\n')
                    .map_or(point.column + inserted.len(), |i| inserted.len() - i - 1);
                tree.edit(&tree_sitter::InputEdit {
                    start_byte: start,
                    old_end_byte: end,
                    new_end_byte: start + inserted.len(),
                    start_position: point,
                    old_end_position: Point::new(last, end - starts[last]),
                    new_end_position: Point::new(row + added, column),
                });
            }
            text.replace_range(start..end, &change.text);
        }
        Self::analyze(text, version, tree.as_ref(), ColumnMap::default())
    }

    fn analyze(
        text: String,
        version: i32,
        old: Option<&Tree>,
        columns: ColumnMap,
    ) -> Option<(Self, Vec<Diagnostic>)> {
        let tree = PARSER.with(|parser| {
            let mut parser = parser.borrow_mut();
            let language = A::language();
            if parser.language().as_deref() != Some(&language) {
                parser
                    .set_language(&language)
                    .expect("compatible Tree-sitter grammar");
            }
            parser.parse(&text, old)
        })?;
        let mut source = Source {
            columns,
            has_errors: tree.root_node().has_error(),
            version,
            lines: lines(&text),
            text,
            tree,
        };
        let mut analysis = A::default();
        let mut symbols = Vec::new();
        let mut diagnostics = vec![];
        let mut cursor = source.tree.walk();
        loop {
            let n = cursor.node();
            if n.is_missing() || (n.is_error() && !A::ignore_error(n)) {
                diagnostics.push(Diagnostic {
                    range: source.range(n),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some(A::SOURCE.into()),
                    message: if n.is_missing() {
                        format!("Missing {}", n.kind())
                    } else {
                        format!("Unexpected {} syntax", A::DIALECT)
                    },
                    ..Default::default()
                });
            }
            analysis.visit(&source, n, &mut symbols);
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    drop(cursor);
                    source.has_errors = !diagnostics.is_empty();
                    return Some((
                        Self {
                            source,
                            analysis,
                            symbols,
                        },
                        diagnostics,
                    ));
                }
            }
        }
    }
}
