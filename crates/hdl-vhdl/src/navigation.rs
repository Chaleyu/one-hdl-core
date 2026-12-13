//! Resolve only explicit references in the current workspace root's work library.
use crate::{Architecture, Entity, Instance, Vhdl};
use hdl_core::Workspace;
use lsp_types::*;
use std::collections::BTreeMap;

fn key(name: &str) -> String {
    if name.starts_with('\\') {
        name.into()
    } else {
        name.to_lowercase()
    }
}

fn local_library(name: Option<&str>) -> bool {
    name.is_none_or(|l| l.eq_ignore_ascii_case("work"))
}

fn unique<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

pub struct Index<'a> {
    docs: BTreeMap<&'a Url, &'a Vhdl>,
    entities: BTreeMap<String, Vec<(&'a Url, &'a Entity)>>,
    architectures: BTreeMap<String, Vec<(&'a Url, &'a Architecture)>>,
}

impl<'a> Index<'a> {
    pub fn new(w: &'a Workspace<Vhdl>, origin: &Url) -> Self {
        let root = w.owner(origin);
        let docs: BTreeMap<_, _> = w
            .docs
            .iter()
            .filter(|(u, _)| {
                *u == origin || ((root.is_some() || !w.has_roots()) && w.owner(u) == root)
            })
            .map(|(u, d)| (u, &d.analysis))
            .collect();
        let mut index = Self {
            docs,
            entities: BTreeMap::new(),
            architectures: BTreeMap::new(),
        };
        for (&uri, doc) in &index.docs {
            for e in &doc.entities {
                index
                    .entities
                    .entry(key(&e.name))
                    .or_default()
                    .push((uri, e));
            }
            for a in &doc.architectures {
                if !local_library(a.library.as_deref()) {
                    continue;
                }
                index
                    .architectures
                    .entry(key(&a.entity))
                    .or_default()
                    .push((uri, a));
            }
        }
        index
    }

    fn entity(&self, name: &str) -> Option<(&'a Url, &'a Entity)> {
        unique(self.entities.get(&key(name))?.iter().copied())
    }

    pub fn entity_definition(&self, name: &str) -> Option<Location> {
        self.entity(name)
            .map(|(uri, e)| Location::new(uri.clone(), e.selection))
    }

    fn target(&self, i: &Instance) -> Option<(&'a Url, &'a Entity)> {
        if !local_library(i.library.as_deref()) {
            return None;
        }
        self.entity(&i.entity)
    }

    pub fn instance_definition(&self, i: &Instance) -> Option<Location> {
        self.target(i)
            .map(|(u, e)| Location::new(u.clone(), e.selection))
    }

    pub fn architecture_candidates(&self, i: &Instance) -> Vec<Location> {
        if self.target(i).is_none() {
            return vec![];
        }
        let selector = i.architecture.as_deref().map(key);
        self.architectures
            .get(&key(&i.entity))
            .into_iter()
            .flatten()
            .filter(|(_, a)| selector.as_ref().is_none_or(|s| key(&a.name) == *s))
            .map(|(u, a)| Location::new((*u).clone(), a.selection))
            .collect()
    }

    // Declaration and use sites share one resolver for definition, hover and references.
    fn sites(&self, uri: &Url, mut emit: impl FnMut(Range, Location, bool)) {
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        let local = |r| Location::new(uri.clone(), r);
        for e in &doc.entities {
            emit(e.selection, local(e.selection), true);
            for member in e.generics.iter().chain(&e.ports) {
                emit(member.selection, local(member.selection), true);
            }
        }
        for a in &doc.architectures {
            emit(a.selection, local(a.selection), true);
            if local_library(a.library.as_deref()) {
                if let Some(loc) = self.entity_definition(&a.entity) {
                    emit(a.entity_range, loc, false);
                }
            }
            for i in &a.instances {
                let Some((u, e)) = self.target(i) else {
                    continue;
                };
                emit(i.entity_range, Location::new(u.clone(), e.selection), false);
                if let Some(r) = i.architecture_range {
                    if let Some(loc) = unique(self.architecture_candidates(i).into_iter()) {
                        emit(r, loc, false);
                    }
                }
                for (formals, items) in [(&i.generic_map, &e.generics), (&i.port_map, &e.ports)] {
                    for formal in formals {
                        let name = key(&formal.name);
                        if let Some(m) = unique(items.iter().filter(|m| key(&m.name) == name)) {
                            emit(
                                formal.selection,
                                Location::new(u.clone(), m.selection),
                                false,
                            );
                        }
                    }
                }
            }
        }
    }

    fn lookup(&self, p: &TextDocumentPositionParams) -> Option<(Range, Location)> {
        let mut result = None;
        self.sites(&p.text_document.uri, |r, loc, _| {
            if r.start <= p.position && p.position < r.end {
                result = Some((r, loc));
            }
        });
        result
    }

    pub fn definition(&self, p: &TextDocumentPositionParams) -> Option<Location> {
        self.lookup(p).map(|(_, loc)| loc)
    }

    pub fn references(&self, p: &ReferenceParams) -> Option<Vec<Location>> {
        let target = self.definition(&p.text_document_position)?;
        let mut result = vec![];
        for &uri in self.docs.keys() {
            self.sites(uri, |r, loc, decl| {
                if loc == target && (!decl || p.context.include_declaration) {
                    result.push(Location::new(uri.clone(), r));
                }
            });
        }
        Some(result)
    }

    pub fn hover(&self, w: &Workspace<Vhdl>, p: &TextDocumentPositionParams) -> Option<Hover> {
        let (range, loc) = self.lookup(p)?;
        let doc = w.docs.get(&loc.uri)?;
        let sym = doc
            .symbols
            .iter()
            .flat_map(|s| std::iter::once(s).chain(s.children.iter().flatten()))
            .find(|s| s.selection_range == loc.range)?;
        let detail = sym.detail.as_deref()?;
        let value = match sym.kind {
            SymbolKind::MODULE => {
                let mut header = format!("entity {} is", sym.name);
                for (kind, clause) in [
                    (SymbolKind::CONSTANT, "generic"),
                    (SymbolKind::FIELD, "port"),
                ] {
                    let members = sym
                        .children
                        .iter()
                        .flatten()
                        .filter(|f| f.kind == kind)
                        .map(|f| {
                            format!("{} : {}", f.name, f.detail.as_deref().unwrap_or_default())
                        })
                        .collect::<Vec<_>>();
                    if !members.is_empty() {
                        header.push_str(&format!("\n  {clause} ({});", members.join("; ")));
                    }
                }
                header
            }
            SymbolKind::NAMESPACE => {
                let a = doc
                    .analysis
                    .architectures
                    .iter()
                    .find(|a| a.selection == loc.range)?;
                format!("architecture {} of {}", a.name, a.entity)
            }
            _ => format!("{} : {}", sym.name, detail),
        };
        Some(Hover {
            range: Some(range),
            contents: HoverContents::Scalar(MarkedString::LanguageString(LanguageString {
                language: "vhdl".into(),
                value,
            })),
        })
    }

    pub fn completions(&self, prefix: &str) -> Option<Vec<CompletionItem>> {
        let lower = prefix.to_ascii_lowercase();
        let words = lower
            .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
            .strip_suffix("work.")?;
        if words.rsplit(':').next()?.split_whitespace().next_back() != Some("entity")
            || words.contains("--")
        {
            return None;
        }
        let mut items = vec![];
        for entries in self.entities.values() {
            if let [(_, e)] = entries.as_slice() {
                items.push(CompletionItem {
                    label: e.name.clone(),
                    kind: Some(CompletionItemKind::MODULE),
                    detail: Some(format!(
                        "entity ({} generics, {} ports)",
                        e.generics.len(),
                        e.ports.len()
                    )),
                    ..Default::default()
                });
            }
        }
        Some(items)
    }
}
