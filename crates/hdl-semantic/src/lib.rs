//! Snapshot-local symbols, lexical scopes and references from active syntax.
//! Scope and symbol IDs index their respective vectors, never another snapshot.
mod functions;
mod gates;
mod resolve;
use hdl_core::Source;
use hdl_elab::{generate::Gate, key};
use hdl_types::{Constant, Values};
use lsp_types::{Position, Range};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.named_child_count())
        .filter_map(move |i| n.named_child(i))
        .filter(|n| !n.is_extra() && !n.is_missing())
}
fn child<'a>(n: Node<'a>, kind: &str) -> Option<Node<'a>> {
    children(n).find(|x| x.kind() == kind)
}

#[derive(Serialize)]
pub struct Scope {
    pub source: usize,
    pub parent: Option<usize>,
    pub kind: String,
    pub range: Range,
    pub language: &'static str,
    pub library: String,
    #[serde(skip)]
    imports: Vec<(String, String, Option<String>)>,
    #[serde(skip)]
    names: BTreeMap<String, Vec<usize>>,
    #[serde(skip)]
    pub facts: Facts,
}

#[derive(Default)]
pub struct Facts {
    pub drives: Vec<Drive>,
    pub aliases: BTreeMap<String, String>,
    pub constants: BTreeMap<String, Constant>,
    pub functions: BTreeMap<String, hdl_elab::sv::Function>,
    pub signals: BTreeMap<String, String>,
    pub assignments: Vec<(String, String, Range)>,
}

impl Facts {
    pub fn apply(&self, env: &mut Values) -> Vec<String> {
        env.aliases.extend(self.aliases.clone());
        env.resolve_constants(&self.constants)
    }
}

/// Keep the CST assignment class and generate conditions. Procedural
/// assignments are trace boundaries, never unconditional connectivity.
pub struct Drive {
    pub assignment: usize,
    pub range: Range,
    pub continuous: bool,
    pub gates: Vec<Gate>,
}

#[derive(Serialize)]
pub struct Symbol {
    pub id: usize,
    pub scope: usize,
    pub name: String,
    pub kind: String,
    pub range: Range,
    pub ty: Option<String>,
    pub layout: Option<hdl_types::Layout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<Vec<String>>,
}

#[derive(Serialize)]
pub struct Reference {
    pub scope: usize,
    pub name: String,
    pub range: Range,
    pub candidates: Vec<usize>,
    pub state: &'static str,
}

#[derive(Default, Serialize)]
pub struct Model {
    pub scopes: Vec<Scope>,
    pub symbols: Vec<Symbol>,
    pub references: Vec<Reference>,
    #[serde(skip)]
    uses: resolve::Uses,
    #[serde(skip)]
    pub gates: BTreeMap<(usize, Position), Vec<Gate>>,
    #[serde(skip)]
    pub call_scopes: BTreeMap<(usize, Position), usize>,
    #[serde(skip)]
    pub units: BTreeMap<(usize, Position), usize>,
    #[serde(skip)]
    packages: BTreeMap<(&'static str, String, String), Vec<usize>>,
}

fn scope_kind(n: Node) -> Option<&'static str> {
    match n.kind() {
        "module_declaration" => Some("module"),
        "interface_declaration" => Some("interface"),
        "package_declaration" => Some("package"),
        "architecture_definition" => Some("architecture"),
        "entity_declaration" => Some("entity"),
        "class_declaration" => Some("class"),
        "function_declaration" | "function_body" => Some("function"),
        "subprogram_definition" | "subprogram_declaration"
            if child(n, "function_specification").is_some() =>
        {
            Some("function")
        }
        "task_declaration" => Some("task"),
        "modport_item" => Some("modport"),
        "component_declaration" => Some("component"),
        "seq_block" | "par_block" => Some("block"),
        "rule_declaration" => Some("rule"),
        "method_declaration" => Some("method"),
        "generate_block" | "loop_generate_construct" | "for_generate_statement" => Some("generate"),
        "struct_union_member" | "element_declaration" => Some("member"),
        _ => None,
    }
}
fn scope_name(n: Node<'_>) -> Option<Node<'_>> {
    for field in ["name", "package", "entity", "architecture", "component"] {
        if let Some(id) = n.child_by_field_name(field) {
            if field == "entity" && n.kind() == "architecture_definition" {
                continue;
            }
            return Some(id);
        }
    }
    if let Some(spec) = child(n, "function_specification") {
        return spec.child_by_field_name("function");
    }
    if n.kind() == "modport_item" {
        return n.named_child(0);
    }
    children(n)
        .filter(|x| x.kind().ends_with("_header") || x.kind().ends_with("_body_declaration"))
        .find_map(|x| x.child_by_field_name("name"))
}

fn kind(n: Node) -> Option<&'static str> {
    let p = n.parent()?;
    let first = p.named_child(0) == Some(n);
    let field = |k| p.child_by_field_name(k) == Some(n);
    match p.kind() {
        "param_assignment" if first => Some("parameter"),
        "parameter" | "type_parameter" if field("name") => Some("parameter"),
        "net_decl_assignment" | "variable_decl_assignment" if first => Some("signal"),
        "var_declaration" | "let_declaration" if field("name") => Some("variable"),
        "ansi_port_declaration" if field("port_name") => Some("port"),
        "port" | "tf_port_item" if field("name") || first => Some("port"),
        "type_declaration" | "subtype_declaration" if field("type_name") || field("type") => {
            Some("type")
        }
        "typedef_declaration" if field("name") => Some("type"),
        "enum_name_declaration" if first => Some("enum"),
        "name_of_instance" if field("instance_name") => Some("instance"),
        "genvar_initialization" | "parameter_specification" if first => Some("iterator"),
        "identifier_list" => Some(match p.parent()?.kind() {
            "constant_declaration" => "constant",
            "signal_declaration" => "signal",
            "interface_declaration" if field("generic") => "generic",
            "interface_declaration" => "port",
            "element_declaration" => "field",
            _ => "variable",
        }),
        _ => None,
    }
}

fn declaration_type(src: &Source, n: Node) -> Option<String> {
    let p = n.parent()?;
    let ty = match p.kind() {
        "var_declaration" | "let_declaration" | "port" | "typedef_declaration" => child(p, "type")?,
        "identifier_list" => {
            let decl = p.parent()?;
            child(
                child(decl, "simple_mode_indication").unwrap_or(decl),
                "subtype_indication",
            )?
        }
        "type_declaration" | "subtype_declaration" => children(p).find(|x| {
            matches!(
                x.kind(),
                "data_type"
                    | "subtype_indication"
                    | "record_type_definition"
                    | "array_type_definition"
            )
        })?,
        "variable_decl_assignment" | "net_decl_assignment" => {
            let list = p.parent()?;
            let decl = list.parent()?;
            let mut ty = src
                .text()
                .get(decl.start_byte()..list.start_byte())?
                .trim()
                .to_string();
            let dims = children(p)
                .filter(|x| x.kind() == "unpacked_dimension")
                .map(|x| src.slice(x))
                .collect::<String>();
            if !dims.is_empty() {
                ty.push_str(" @ ");
                ty.push_str(&dims);
            }
            return Some(ty);
        }
        "ansi_port_declaration" | "tf_port_item" => {
            let text = src.text().get(p.start_byte()..n.start_byte())?.trim();
            if text.is_empty() {
                return None;
            }
            return Some(
                text.split_whitespace()
                    .filter(|w| !matches!(*w, "input" | "output" | "inout"))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        _ => return None,
    };
    Some(src.slice(ty).into())
}

impl Model {
    fn declare(&mut self, scope: usize, src: &Source, n: Node, kind: &str, ty: Option<String>) {
        let name = src.slice(n).to_owned();
        let s = &mut self.scopes[scope];
        let id = self.symbols.len();
        let vhdl = s.language == "vhdl";
        let kind = if s.kind == "member" && kind == "signal" {
            "field"
        } else {
            kind
        };
        if kind == "field" {
            if let Some(owner) = s.parent {
                self.uses.field(src, n, owner, id, vhdl)
            }
        }
        let k = key(&name, vhdl);
        s.names.entry(k.clone()).or_default().push(id);
        let mut layout = None;
        if let Some(t) = &ty {
            let env = Values {
                vhdl,
                ..Values::default()
            };
            layout = env.layout(t);
            if kind == "type" {
                s.facts.aliases.insert(k.clone(), t.clone());
            } else if matches!(kind, "signal" | "variable") {
                s.facts.signals.insert(k.clone(), t.clone());
            }
        }
        self.symbols.push(Symbol {
            id,
            scope,
            name,
            kind: kind.into(),
            range: src.range(n),
            ty,
            layout,
            signature: None,
        });
    }

    pub fn add(
        &mut self,
        id: usize,
        language: &'static str,
        library: &str,
        src: &Source,
    ) -> Result<(), &'static str> {
        let vhdl = language == "vhdl";
        let library = library.to_ascii_lowercase();
        let mut stack: Vec<(usize, usize)> = vec![];
        let mut declared = BTreeSet::new();
        let mut numbers = BTreeMap::new();
        let mut counts = BTreeMap::<usize, usize>::new();
        let mut cursor = src.root().walk();
        loop {
            let n = cursor.node();
            let k = n.kind();
            let parent = stack.last().map(|(_, i)| *i);
            if matches!(
                k,
                "loop_generate_construct" | "conditional_generate_construct"
            ) {
                if let Some(owner) = parent {
                    let number = counts.entry(owner).or_default();
                    *number += 1;
                    numbers.insert(n.id(), *number);
                }
            }
            let kind_scope = if parent.is_none() {
                Some("file")
            } else if vhdl && k == "interface_declaration" {
                None
            } else {
                scope_kind(n)
            };
            if let Some(what) = kind_scope {
                let scope = self.scopes.len();
                if let (Some(p), Some(name)) = (parent, scope_name(n)) {
                    self.declare(p, src, name, what, None);
                    declared.insert(name.id());
                    if what == "function" && vhdl {
                        let f = self.symbols.last_mut().unwrap();
                        f.signature = resolve::signature(src, n);
                        f.ty = child(n, "function_specification")
                            .and_then(|spec| spec.child_by_field_name("type"))
                            .map(|t| src.slice(t).into());
                    }
                    if what == "function" && k == "function_declaration" {
                        let key = src.slice(name).to_string();
                        let scope = &mut self.scopes[p];
                        if scope.names[&key].len() == 1 {
                            if let Some(f) = functions::single_return(src, n) {
                                scope.facts.functions.insert(key, f);
                            }
                        } else {
                            scope.facts.functions.remove(&key);
                        }
                    }
                    if what == "package" {
                        self.packages
                            .entry((language, library.clone(), key(src.slice(name), vhdl)))
                            .or_default()
                            .push(scope);
                    }
                }
                if matches!(
                    what,
                    "module" | "architecture" | "entity" | "interface" | "package"
                ) {
                    self.units.insert((id, src.range(n).start), scope);
                }
                self.scopes.push(Scope {
                    source: id,
                    parent,
                    kind: what.into(),
                    range: src.range(n),
                    language,
                    library: library.clone(),
                    names: BTreeMap::new(),
                    imports: vec![],
                    facts: Facts::default(),
                });
                stack.push((n.id(), scope));
            }
            let scope = stack.last().unwrap().1;
            let s = &mut self.scopes[scope];
            match k {
                "module_instantiation"
                | "interface_instantiation"
                | "component_instantiation_statement" => {
                    let pos = if k == "component_instantiation_statement" {
                        child(n, "label_declaration").and_then(|x| x.named_child(0))
                    } else {
                        n.child_by_field_name("instance_type")
                    };
                    if let Some(pos) = pos {
                        self.call_scopes.insert((id, src.range(pos).start), scope);
                        self.gates
                            .insert((id, src.range(pos).start), gates::collect(src, n, &numbers));
                    }
                }
                "package_import_item" | "import_declaration" => {
                    if let Some((p, m)) = src
                        .slice(n)
                        .trim_start_matches("import")
                        .trim()
                        .trim_end_matches(';')
                        .split_once("::")
                    {
                        s.imports.push((
                            library.clone(),
                            p.trim().into(),
                            (m != "*").then(|| m.trim().into()),
                        ));
                    }
                }
                "use_clause" => {
                    let text = src.slice(n).to_ascii_lowercase();
                    let parts: Vec<_> = text
                        .trim_start_matches("use")
                        .trim()
                        .trim_end_matches(';')
                        .split('.')
                        .collect();
                    if let [lib, p, m] = parts.as_slice() {
                        s.imports.push((
                            if *lib == "work" {
                                library.clone()
                            } else {
                                lib.to_string()
                            },
                            p.to_string(),
                            (*m != "all").then(|| m.to_string()),
                        ));
                    }
                }
                "net_decl_assignment" if src.slice(n).contains('=') => {
                    if let (Some(lhs), Some(rhs)) = (n.named_child(0), child(n, "expression")) {
                        s.facts.drives.push(Drive {
                            assignment: s.facts.assignments.len(),
                            range: src.range(n),
                            continuous: !n.has_error(),
                            gates: gates::collect(src, n, &numbers),
                        });
                        s.facts.assignments.push((
                            src.slice(lhs).into(),
                            src.slice(rhs).into(),
                            src.range(rhs),
                        ));
                    }
                }
                "concurrent_simple_signal_assignment"
                | "net_assignment"
                | "operator_assignment"
                | "nonblocking_assignment"
                | "simple_waveform_assignment" => {
                    if let (Some(a), Some(b)) = (n.named_child(0), children(n).last()) {
                        if a != b {
                            s.facts.drives.push(Drive {
                                assignment: s.facts.assignments.len(),
                                range: src.range(n),
                                continuous: matches!(
                                    k,
                                    "net_assignment" | "concurrent_simple_signal_assignment"
                                ) && !n.has_error(),
                                gates: gates::collect(src, n, &numbers),
                            });
                            s.facts.assignments.push((
                                src.slice(a).into(),
                                src.slice(b).trim_end_matches(';').into(),
                                src.range(b),
                            ));
                        }
                    }
                }
                "param_assignment"
                    if n.parent().and_then(|p| p.parent()).is_some_and(|x| {
                        x.kind() == "local_parameter_declaration"
                            || matches!(s.kind.as_str(), "file" | "package")
                    }) =>
                {
                    if let (Some(name), Some(expr)) =
                        (n.named_child(0), child(n, "constant_param_expression"))
                    {
                        let ty = n
                            .parent()
                            .and_then(|p| p.parent())
                            .and_then(|decl| child(decl, "data_type_or_implicit"))
                            .map(|t| src.slice(t).to_owned())
                            .unwrap_or_default();
                        s.facts.constants.insert(
                            src.slice(name).into(),
                            Constant {
                                ty,
                                expr: src.slice(expr).into(),
                            },
                        );
                    }
                }
                "constant_declaration" if vhdl => {
                    if let (Some(names), Some(value)) = (
                        child(n, "identifier_list"),
                        child(n, "initialiser").and_then(|i| child(i, "conditional_expression")),
                    ) {
                        for name in children(names) {
                            s.facts.constants.insert(
                                key(src.slice(name), true),
                                Constant {
                                    ty: String::new(),
                                    expr: src.slice(value).into(),
                                },
                            );
                        }
                    }
                }
                _ => (),
            }
            if matches!(
                k,
                "simple_identifier"
                    | "escaped_identifier"
                    | "identifier"
                    | "library_constant"
                    | "library_function"
            ) && !declared.contains(&n.id())
            {
                if let Some(what) = kind(n) {
                    self.declare(scope, src, n, what, declaration_type(src, n));
                } else if n.parent().is_some_and(|p| {
                    matches!(
                        p.kind(),
                        "hierarchical_identifier"
                            | "genvar_iteration"
                            | "constant_primary"
                            | "net_lvalue"
                            | "name"
                            | "expression"
                            | "primary"
                            | "type_name"
                            | "call_expression"
                            | "binary_expression"
                            | "var_declaration"
                            | "return_statement"
                            | "method_declaration"
                            | "rule_declaration"
                            | "action_block"
                            | "argument_list"
                            | "modport_simple_port"
                            | "assignment_statement"
                            | "register_write"
                            | "net_declaration"
                            | "data_type"
                            | "conditional_expression"
                    ) && (!matches!(p.kind(), "hierarchical_identifier" | "name")
                        || p.named_child(0) == Some(n))
                        && !(p.kind() == "name"
                            && p.parent().is_some_and(|a| {
                                a.kind() == "association_element" && a.named_child(0) == Some(p)
                            }))
                }) {
                    self.uses.reference(src, n, self.references.len(), vhdl);
                    self.references.push(Reference {
                        scope,
                        name: src.slice(n).into(),
                        range: src.range(n),
                        candidates: vec![],
                        state: "unresolved",
                    });
                }
            }
            if self.references.len() + self.symbols.len() + self.scopes.len() > 250_000
                || stack.len() > 128
            {
                return Err("semantic index limit");
            }
            if cursor.goto_first_child() {
                continue;
            }
            loop {
                if stack
                    .last()
                    .is_some_and(|(node, _)| *node == cursor.node().id())
                {
                    stack.pop();
                }
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    return Ok(());
                }
            }
        }
    }

    /// Import file-level header declarations. Multiple candidates are kept,
    /// so an ambiguous include never silently picks a declaration.
    pub fn headers(&mut self, includes: &[(usize, usize)]) -> Result<(), &'static str> {
        let files: BTreeMap<_, _> = self
            .scopes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == "file")
            .map(|(i, s)| (s.source, i))
            .collect();
        let mut budget = 100_000usize;
        for (src, dest) in includes {
            let (Some(&a), Some(&b)) = (files.get(src), files.get(dest)) else {
                continue;
            };
            let ids: Vec<_> = self.scopes[b]
                .names
                .values()
                .flatten()
                .copied()
                .filter(|id| self.symbols[*id].scope == b)
                .collect();
            budget = budget.checked_sub(ids.len()).ok_or("header import limit")?;
            for id in ids {
                let k = self.symbols[id].name.clone();
                let ty = self.scopes[b].facts.aliases.get(&k).cloned();
                let constant = self.scopes[b].facts.constants.get(&k).cloned();
                let dst = &mut self.scopes[a];
                let names = dst.names.entry(k.clone()).or_default();
                names.push(id);
                if names.len() > 1 {
                    dst.facts.aliases.remove(&k);
                    dst.facts.constants.remove(&k);
                } else {
                    if let Some(t) = ty {
                        dst.facts.aliases.insert(k.clone(), t);
                    }
                    if let Some(c) = constant {
                        dst.facts.constants.insert(k, c);
                    }
                }
            }
        }
        Ok(())
    }
    pub fn resolve(&mut self, owners: &BTreeMap<usize, usize>) -> Result<(), &'static str> {
        let mut budget = 2_000_000usize;
        let mut imports = BTreeMap::<usize, BTreeMap<String, Vec<usize>>>::new();
        for (i, s) in self.scopes.iter().enumerate() {
            for (lib, p, member) in &s.imports {
                for package in self
                    .packages
                    .get(&(s.language, lib.clone(), p.clone()))
                    .into_iter()
                    .flatten()
                {
                    for (name, ids) in &self.scopes[*package].names {
                        budget = budget.checked_sub(ids.len()).ok_or("import limit")?;
                        if member.as_ref().is_none_or(|m| m == name) {
                            imports
                                .entry(i)
                                .or_default()
                                .entry(name.clone())
                                .or_default()
                                .extend(ids);
                        }
                    }
                }
            }
        }
        resolve::Lookup {
            scopes: &self.scopes,
            symbols: &self.symbols,
            owners,
            imports: &imports,
            budget,
        }
        .resolve(&mut self.references, &self.uses)?;
        for (id, names) in imports {
            for (name, ids) in names {
                if let [sym] = ids.as_slice() {
                    let from = &self.scopes[self.symbols[*sym].scope].facts;
                    let alias = from.aliases.get(&name).cloned();
                    let constant = from.constants.get(&name).cloned();
                    let to = &mut self.scopes[id].facts;
                    if let Some(ty) = alias {
                        to.aliases.entry(name.clone()).or_insert(ty);
                    }
                    if let Some(c) = constant {
                        to.constants.entry(name).or_insert(c);
                    }
                }
            }
        }
        Ok(())
    }
}
