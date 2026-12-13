use hdl_core::Workspace;
use hdl_verilog::{contains, ParameterStyle, Verilog};
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::{Position, Url},
};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Instance,
    Testbench,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    uri: Url,
    version: i32,
    position: Position,
    kind: Kind,
    #[serde(default)]
    parameter_style: ParameterStyle,
}

pub fn preview(w: &Workspace<Verilog>, q: Request) -> Result<serde_json::Value> {
    let doc = w
        .docs
        .get(&q.uri)
        .ok_or_else(|| Error::invalid_params("Unknown document"))?;
    if doc.version() != q.version {
        return Err(Error::invalid_params("Stale document version"));
    }
    let m = doc
        .analysis
        .modules
        .iter()
        .find(|m| m.kind == "module" && contains(m.selection, q.position))
        .ok_or_else(|| Error::invalid_params("Select a module declaration name"))?;
    if m.has_errors {
        return Err(Error::invalid_params("Module contains syntax errors"));
    }
    if m.conditional_header {
        return Err(Error::invalid_params(
            "Resolve preprocessor directives in the module header before generation",
        ));
    }
    let preview = match q.kind {
        Kind::Instance => m.instance_preview(q.parameter_style),
        Kind::Testbench => m.testbench(q.parameter_style),
    };
    Ok(
        serde_json::json!({"schema":1,"uri":q.uri,"version":q.version,"module":m.name,
          "text":preview.text,"warnings":preview.warnings}),
    )
}
