//! Incremental Scala parsing and syntax-level Chisel and SpinalHDL declarations.
mod chisel;
pub mod mapping;
pub mod model;
pub mod navigation;
mod scala;
mod spinalhdl;
use hdl_core::{Analysis, Source};
use lsp_types::{DocumentSymbol, SymbolKind};
pub use model::{Component, Dialect, Member, Statement};
use tree_sitter::Node;

#[derive(Default)]
pub struct Scala {
    pub components: Vec<Component>,
    pub package: String,
    pub imports: Vec<String>,
}

impl Analysis for Scala {
    const DIALECT: &'static str = "Scala";
    const SOURCE: &'static str = "one-hdl-scala";

    fn language() -> tree_sitter::Language {
        tree_sitter_scala::LANGUAGE.into()
    }

    fn targets(&self) -> Vec<&str> {
        self.components
            .iter()
            .flat_map(|m| m.members.iter())
            .filter(|f| f.kind == "instance")
            .filter_map(|f| f.target.as_deref())
            .map(|name| name.rsplit('.').next().unwrap_or(name))
            .collect()
    }

    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
        match n.kind() {
            "package_clause" => {
                if let Some(name) = n.child_by_field_name("name") {
                    if !self.package.is_empty() {
                        self.package.push('.')
                    }
                    self.package.push_str(src.slice(name));
                }
            }
            "import_declaration" if n.parent().is_some_and(|p| p.kind() == "compilation_unit") => {
                self.imports.push(scala::import_path(src, n));
            }
            "class_definition" => {
                let Some(component) = scala::component(src, n, &self.imports) else {
                    return;
                };
                let kind = if component.kind != "module" {
                    SymbolKind::STRUCT
                } else {
                    SymbolKind::MODULE
                };
                let mut sym = src.symbol(n, n.child_by_field_name("name").unwrap(), kind);
                sym.detail = Some(format!("{} {}", component.dialect.label(), component.base));
                sym.children = Some(component.members.iter().map(Member::symbol).collect());
                symbols.push(sym);
                self.components.push(component);
            }
            _ => {}
        }
    }
}
