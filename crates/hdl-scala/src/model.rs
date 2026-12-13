//! Shared structural HDL model. Expressions describe source, not elaborated hardware.
use lsp_types::{DocumentSymbol, Range, SymbolKind};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Dialect {
    #[serde(rename = "chisel")]
    Chisel,
    #[serde(rename = "spinalhdl")]
    SpinalHdl,
}

impl Dialect {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chisel => "Chisel",
            Self::SpinalHdl => "SpinalHDL",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    pub dialect: Dialect,
    pub name: String,
    pub kind: &'static str,
    pub base: String,
    pub range: Range,
    pub selection: Range,
    pub members: Vec<Member>,
    pub statements: Vec<Statement>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub name: String,
    pub kind: &'static str,
    pub selection: Range,
    pub range: Range,
    pub expression: String,
    pub data_type: Option<String>,
    /// Explicit width expression without DSL units. No constant folding.
    pub width: Option<String>,
    pub direction: Option<&'static str>,
    pub target: Option<String>,
    pub target_range: Option<Range>,
}

#[derive(Serialize)]
pub struct Statement {
    pub operator: String,
    pub left: String,
    pub right: String,
    pub range: Range,
}

impl Member {
    pub fn description(&self) -> String {
        if self.kind == "parameter" {
            let ty = self.data_type.as_deref().unwrap_or("?");
            let value = if self.expression.is_empty() {
                String::new()
            } else {
                format!(" = {}", self.expression)
            };
            return format!("{}: {ty}{value}", self.name);
        }
        format!("val {} = {}", self.name, self.expression)
    }
    #[allow(deprecated)]
    pub(crate) fn symbol(&self) -> DocumentSymbol {
        DocumentSymbol {
            name: self.name.clone(),
            detail: Some(self.description()),
            kind: match self.kind {
                "parameter" => SymbolKind::CONSTANT,
                "instance" => SymbolKind::OBJECT,
                "area" | "clockingArea" | "stateMachine" => SymbolKind::NAMESPACE,
                "state" => SymbolKind::ENUM_MEMBER,
                "register" | "wire" | "memory" | "clockDomain" => SymbolKind::VARIABLE,
                _ => SymbolKind::FIELD,
            },
            range: self.range,
            selection_range: self.selection,
            tags: None,
            deprecated: None,
            children: None,
        }
    }
}
