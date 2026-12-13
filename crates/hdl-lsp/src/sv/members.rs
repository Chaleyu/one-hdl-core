use super::{contains, resolve, Index, Module};
use hdl_verilog::{Connections, Instance};
use tower_lsp::lsp_types::*;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Port,
    Parameter,
}

impl Kind {
    fn bindings(self, i: &Instance) -> &Connections {
        match self {
            Self::Port => &i.port_bindings,
            Self::Parameter => &i.parameter_bindings,
        }
    }
    pub(super) fn entries(self, m: &Module) -> &[String] {
        match self {
            Self::Port => &m.ports,
            Self::Parameter => &m.parameters,
        }
    }
    pub(super) fn detail(self, m: &Module, index: usize) -> String {
        match self {
            Self::Port => m.port_details[index].description(),
            Self::Parameter => m.parameter_details[index].description(),
        }
    }
}

pub(super) struct Member<'a> {
    uri: &'a Url,
    module: &'a Module,
    kind: Kind,
    index: usize,
    pub origin: Range,
}

impl Member<'_> {
    pub fn declaration(&self) -> Location {
        let range = match self.kind {
            Kind::Port => self.module.port_details[self.index].selection,
            Kind::Parameter => self.module.parameter_details[self.index].selection,
        };
        Location::new(self.uri.clone(), range)
    }
    pub fn description(&self) -> String {
        self.kind.detail(self.module, self.index)
    }
    pub fn references(&self, w: &Index, include: bool) -> Vec<Location> {
        let mut results = Vec::new();
        if include {
            results.push(self.declaration())
        }
        let name = &self.kind.entries(self.module)[self.index];
        for uri in w.callers.get(&self.module.name).into_iter().flatten() {
            if !resolve(w, uri, &self.module.name)
                .is_some_and(|(u, m)| u == self.uri && m.selection == self.module.selection)
            {
                continue;
            }
            // Multiple instances can share one parameter override list.
            let mut seen = std::collections::BTreeSet::new();
            for i in w.docs[uri]
                .analysis
                .modules
                .iter()
                .flat_map(|m| &m.instances)
                .filter(|i| i.target == self.module.name)
            {
                for b in &self.kind.bindings(i).names {
                    if &b.name == name && seen.insert(b.selection.start) {
                        results.push(Location::new(uri.clone(), b.selection));
                    }
                }
            }
        }
        results
    }
}

pub(super) fn member<'a>(w: &'a Index, p: &TextDocumentPositionParams) -> Option<Member<'a>> {
    let (uri, doc) = w.docs.get_key_value(&p.text_document.uri)?;
    for m in &doc.analysis.modules {
        if !contains(m.range, p.position) {
            continue;
        }
        for kind in [Kind::Port, Kind::Parameter] {
            let direct = match kind {
                Kind::Port => m.port_details.iter().find_map(|d| {
                    [d.selection, d.header_name]
                        .into_iter()
                        .find(|r| contains(*r, p.position))
                        .map(|r| (&d.name, r))
                }),
                Kind::Parameter => m
                    .parameter_details
                    .iter()
                    .find(|d| contains(d.selection, p.position))
                    .map(|d| (&d.name, d.selection)),
            };
            let (uri, module, name, origin) = if let Some((name, range)) = direct {
                (uri, m, name, range)
            } else if let Some((i, b)) = m.instances.iter().find_map(|i| {
                kind.bindings(i)
                    .names
                    .iter()
                    .find(|b| contains(b.selection, p.position))
                    .map(|b| (i, b))
            }) {
                let (uri, module) = resolve(w, uri, &i.target)?;
                (uri, module, &b.name, b.selection)
            } else {
                continue;
            };
            let mut indices = kind
                .entries(module)
                .iter()
                .enumerate()
                .filter(|(_, n)| *n == name);
            let index = indices.next()?.0;
            if indices.next().is_some() {
                return None;
            }
            return Some(Member {
                uri,
                module,
                kind,
                index,
                origin,
            });
        }
    }
    None
}
