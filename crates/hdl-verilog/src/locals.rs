//! Conservative lexical bindings within one module. Never treat a member of
//! a hierarchical path, an instance type or a connection label as a signal.
use super::{contains, identifier, Binding};
use hdl_core::Source;
use lsp_types::{Position, Range};
use tree_sitter::Node;

#[derive(Default)]
pub struct Locals {
    declarations: Vec<(Binding, Range)>,
    uses: Vec<Binding>,
    pub signals: Vec<(String, String)>,
}

impl Locals {
    pub(crate) fn visit(&mut self, src: &Source, n: Node<'_>) {
        let Some(parent) = n.parent() else { return };
        let declaration = match parent.kind() {
            "net_decl_assignment" | "variable_decl_assignment"
                if parent.named_child(0) == Some(n) =>
            {
                true
            }
            "hierarchical_identifier" | "net_lvalue" | "variable_lvalue" | "constant_primary"
                if src.slice(parent) == src.slice(n) =>
            {
                false
            }
            _ => return,
        };
        let mut scope = None;
        let mut ancestor = Some(parent);
        while let Some(node) = ancestor {
            match node.kind() {
                "function_declaration"
                | "task_declaration"
                | "class_declaration"
                | "loop_statement"
                | "struct_union_member"
                | "subroutine_call"
                | "method_call"
                | "hierarchical_instance_path" => return,
                "seq_block" | "par_block" | "generate_block" => {
                    scope.get_or_insert_with(|| src.range(node));
                }
                "module_declaration" | "interface_declaration" => {
                    scope.get_or_insert_with(|| src.range(node));
                    break;
                }
                _ => {}
            }
            ancestor = node.parent();
        }
        let Some(name) = identifier(src, n) else {
            return;
        };
        let binding = Binding {
            name,
            selection: src.range(n),
        };
        if declaration {
            if let Some(scope) = scope {
                if let Some(ty) = super::declarations::local_type(src, parent) {
                    self.signals.push((binding.name.clone(), ty));
                }
                self.declarations.push((binding, scope))
            }
        } else {
            self.uses.push(binding);
        }
    }

    fn resolve(&self, token: &Binding) -> Option<&Binding> {
        let scope = self
            .declarations
            .iter()
            .filter(|(b, s)| b.name == token.name && contains(*s, token.selection.start))
            .max_by_key(|(_, s)| s.start)?
            .1;
        let mut candidates = self
            .declarations
            .iter()
            .filter(|(b, s)| *s == scope && b.name == token.name);
        let found = &candidates.next()?.0;
        candidates.next().is_none().then_some(found)
    }

    pub fn definition(&self, p: Position) -> Option<&Binding> {
        let token = self
            .declarations
            .iter()
            .map(|(b, _)| b)
            .chain(&self.uses)
            .find(|b| contains(b.selection, p))?;
        self.resolve(token)
    }

    pub fn references(&self, decl: &Binding) -> Vec<Range> {
        self.uses
            .iter()
            .filter(|b| b.name == decl.name && self.resolve(b) == Some(decl))
            .map(|b| b.selection)
            .collect()
    }
}
