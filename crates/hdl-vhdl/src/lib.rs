//! VHDL design units and direct entity instantiations from the incremental CST.
pub mod navigation;

use hdl_core::{Analysis, Source};
use lsp_types::{DocumentSymbol, Range, SymbolKind};
use serde::Serialize;
use tree_sitter::Node;

#[derive(Default)]
pub struct Vhdl {
    pub entities: Vec<Entity>,
    pub packages: Vec<(String, Range)>,
    pub imports: Vec<(String, String, Range)>,
    /// Component binding is a candidate for the mixed design, separate from direct entity navigation.
    pub components: Vec<ComponentCall>,
    pub declarations: Vec<(Range, Entity)>,
    pub signals: Vec<(Range, String, String)>,
    pub architectures: Vec<Architecture>,
}

pub struct ComponentCall {
    pub label_range: Range,
    pub owner: Range,
    pub label: String,
    pub target: String,
    pub selection: Range,
    pub parameters: Vec<hdl_core::interface::Actual>,
    pub ports: Vec<hdl_core::interface::Actual>,
}

#[derive(Serialize)]
pub struct Entity {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub generics: Vec<Interface>,
    pub ports: Vec<Interface>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub mode: Option<String>,
    pub data_type: String,
    pub default_expression: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Architecture {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub entity: String,
    pub entity_range: Range,
    pub library: Option<String>,
    pub instances: Vec<Instance>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub library: Option<String>,
    pub entity: String,
    pub entity_range: Range,
    pub architecture: Option<String>,
    pub architecture_range: Option<Range>,
    #[serde(skip)]
    pub actual_generics: Vec<hdl_core::interface::Actual>,
    #[serde(skip)]
    pub actual_ports: Vec<hdl_core::interface::Actual>,
    pub generic_map: Vec<Formal>,
    pub port_map: Vec<Formal>,
}

#[derive(Serialize)]
pub struct Formal {
    pub name: String,
    pub selection: Range,
}

fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.named_child_count())
        .filter_map(move |i| n.named_child(i))
        .filter(|c| !c.is_extra() && !c.is_missing() && !c.is_error())
}

fn child<'a>(n: Node<'a>, kind: &str) -> Option<Node<'a>> {
    children(n).find(|c| c.kind() == kind)
}

fn field<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.child_by_field_name(name)
        .filter(|n| !n.is_missing() && !n.byte_range().is_empty())
}

fn interfaces(
    src: &Source,
    entity: Node<'_>,
    generic: bool,
    symbols: &mut Vec<DocumentSymbol>,
) -> Vec<Interface> {
    let clause = if generic {
        "generic_clause"
    } else {
        "port_clause"
    };
    let mut items = Vec::new();
    let Some(list) = child(entity, "entity_head")
        .or_else(|| child(entity, "component_body"))
        .and_then(|head| child(head, clause))
        .and_then(|c| child(c, "interface_list"))
    else {
        return items;
    };
    for decl in children(list) {
        let (Some(names), Some(indication)) = (
            child(decl, "identifier_list"),
            child(decl, "simple_mode_indication"),
        ) else {
            continue;
        };
        let Some(ty) = child(indication, "subtype_indication") else {
            continue;
        };
        let mode = (!generic).then(|| {
            child(indication, "mode")
                .map_or("in", |n| src.slice(n))
                .to_ascii_lowercase()
        });
        let default = child(indication, "initialiser")
            .and_then(|init| child(init, "conditional_expression"))
            .map(|n| src.slice(n).to_owned());
        // Built-in spellings (e.g. WIDTH) can have different token kinds in an identifier list.
        for name in children(names) {
            let mut symbol = src.symbol(
                decl,
                name,
                if generic {
                    SymbolKind::CONSTANT
                } else {
                    SymbolKind::FIELD
                },
            );
            symbol.detail = Some(src.slice(indication).to_owned());
            items.push(Interface {
                name: symbol.name.clone(),
                selection: symbol.selection_range,
                range: symbol.range,
                data_type: src.slice(ty).into(),
                mode: mode.clone(),
                default_expression: default.clone(),
            });
            symbols.push(symbol);
        }
    }
    items
}

fn actuals(src: &Source, n: Node<'_>, kind: &str) -> Vec<hdl_core::interface::Actual> {
    let Some(list) = child(n, kind).and_then(|m| child(m, "association_list")) else {
        return vec![];
    };
    children(list)
        .enumerate()
        .filter_map(|(slot, assoc)| {
            let mut parts = children(assoc);
            let first = parts.next()?;
            let expression = parts.next();
            Some(hdl_core::interface::Actual {
                slot,
                range: src.range(first),
                name: expression.map(|_| src.slice(first).to_owned()),
                expression: src.slice(expression.unwrap_or(first)).trim().into(),
            })
        })
        .collect()
}

fn formals(src: &Source, n: Node<'_>, kind: &str) -> Vec<Formal> {
    let Some(list) = child(n, kind).and_then(|m| child(m, "association_list")) else {
        return vec![];
    };
    children(list)
        .filter_map(|assoc| {
            let name = children(assoc).next()?;
            // Positional actuals are wrapped in conditional_expression.
            (name.kind() == "name"
                && name.named_child_count() == 1
                && children(assoc).nth(1).is_some())
            .then(|| Formal {
                name: src.slice(name).into(),
                selection: src.range(name),
            })
        })
        .collect()
}

// A library qualifier may be a separate field on an instantiation or
// part of a selected name, notably in "architecture rtl of work.Child".
fn entity_name<'a>(src: &Source, unit: Node<'a>) -> Option<(Option<String>, Node<'a>)> {
    let target = field(unit, "entity")?;
    let mut parts = children(target);
    let first = parts.next()?;
    let mut library = field(unit, "library");
    let entity = match parts.next() {
        None => first,
        Some(selection)
            if selection.kind() == "selection" && library.is_none() && parts.next().is_none() =>
        {
            library = Some(first);
            children(selection).next()?
        }
        _ => return None,
    };
    Some((library.map(|l| src.slice(l).to_owned()), entity))
}

fn instance(src: &Source, n: Node<'_>) -> Option<(Instance, DocumentSymbol)> {
    let label = child(child(n, "label_declaration")?, "label")?;
    let unit = child(n, "instantiated_unit")?;
    let (library, entity) = entity_name(src, unit)?;
    let arch = field(unit, "architecture");
    let mut symbol = src.symbol(n, label, SymbolKind::OBJECT);
    symbol.detail = Some(src.slice(unit).into());
    Some((
        Instance {
            name: symbol.name.clone(),
            selection: symbol.selection_range,
            range: symbol.range,
            library,
            entity: src.slice(entity).into(),
            entity_range: src.range(entity),
            architecture: arch.map(|a| src.slice(a).into()),
            architecture_range: arch.map(|a| src.range(a)),
            actual_generics: actuals(src, n, "generic_map_aspect"),
            actual_ports: actuals(src, n, "port_map_aspect"),
            generic_map: formals(src, n, "generic_map_aspect"),
            port_map: formals(src, n, "port_map_aspect"),
        },
        symbol,
    ))
}

impl Analysis for Vhdl {
    const DIALECT: &'static str = "VHDL";
    const SOURCE: &'static str = "one-hdl-vhdl";
    fn language() -> tree_sitter::Language {
        tree_sitter_vhdl::LANGUAGE.into()
    }
    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
        match n.kind() {
            "package_declaration" => {
                if let Some(name) = field(n, "package") {
                    self.packages
                        .push((src.slice(name).into(), src.range(name)));
                }
            }
            "selected_name"
                if n.parent().is_some_and(|p| {
                    p.kind() == "selected_name_list"
                        && p.parent().is_some_and(|p| p.kind() == "use_clause")
                }) =>
            {
                if let (Some(lib), Some(pkg)) = (field(n, "library"), field(n, "package")) {
                    self.imports.push((
                        src.slice(lib).into(),
                        src.slice(pkg).into(),
                        src.range(pkg),
                    ));
                }
            }
            "entity_declaration" => {
                let Some(name) = field(n, "entity") else {
                    return;
                };
                let mut symbol = src.symbol(n, name, SymbolKind::MODULE);
                let mut members = vec![];
                self.entities.push(Entity {
                    name: symbol.name.clone(),
                    selection: symbol.selection_range,
                    range: symbol.range,
                    generics: interfaces(src, n, true, &mut members),
                    ports: interfaces(src, n, false, &mut members),
                });
                symbol.detail = Some("entity".into());
                symbol.children = Some(members);
                symbols.push(symbol);
            }
            "architecture_definition" => {
                let (Some(name), Some((library, entity))) =
                    (field(n, "architecture"), entity_name(src, n))
                else {
                    return;
                };
                let mut symbol = src.symbol(n, name, SymbolKind::NAMESPACE);
                symbol.detail = Some(format!("architecture of {}", src.slice(entity)));
                symbol.children = Some(vec![]);
                self.architectures.push(Architecture {
                    name: symbol.name.clone(),
                    selection: symbol.selection_range,
                    range: symbol.range,
                    entity: src.slice(entity).into(),
                    entity_range: src.range(entity),
                    library,
                    instances: vec![],
                });
                symbols.push(symbol);
            }
            "component_declaration" | "signal_declaration"
                if n.parent().is_some_and(|p| p.kind() == "architecture_head") =>
            {
                let Some(owner) = self.architectures.last() else {
                    return;
                };
                if let Some(name) = field(n, "component") {
                    self.declarations.push((
                        owner.selection,
                        Entity {
                            name: src.slice(name).into(),
                            selection: src.range(name),
                            range: src.range(n),
                            generics: interfaces(src, n, true, &mut vec![]),
                            ports: interfaces(src, n, false, &mut vec![]),
                        },
                    ));
                } else if let (Some(names), Some(ty)) =
                    (child(n, "identifier_list"), child(n, "subtype_indication"))
                {
                    for name in children(names) {
                        self.signals.push((
                            owner.selection,
                            src.slice(name).into(),
                            src.slice(ty).into(),
                        ));
                    }
                }
            }
            "component_instantiation_statement" => {
                let (Some(owner), Some(symbol)) =
                    (self.architectures.last_mut(), symbols.last_mut())
                else {
                    return;
                };
                let range = src.range(n);
                if range.start >= owner.range.start && range.end <= owner.range.end {
                    if let Some((item, sym)) = instance(src, n) {
                        owner.instances.push(item);
                        symbol.children.get_or_insert_default().push(sym);
                    } else if let (Some(label), Some(component)) = (
                        child(n, "label_declaration").and_then(|l| child(l, "label")),
                        field(n, "component").or_else(|| {
                            child(n, "instantiated_unit").and_then(|u| field(u, "component"))
                        }),
                    ) {
                        if children(component).count() == 1 {
                            self.components.push(ComponentCall {
                                label_range: src.range(label),
                                owner: owner.selection,
                                label: src.slice(label).into(),
                                target: src.slice(component).into(),
                                selection: src.range(component),
                                parameters: actuals(src, n, "generic_map_aspect"),
                                ports: actuals(src, n, "port_map_aspect"),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn extension(suffix: &str) -> bool {
    suffix.eq_ignore_ascii_case("vhd") || suffix.eq_ignore_ascii_case("vhdl")
}
