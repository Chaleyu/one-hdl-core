use crate::{Component, Dialect, Member, Statement};
use hdl_core::Source;
use tree_sitter::Node;

pub(crate) fn field<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.child_by_field_name(name).filter(|v| !v.is_missing())
}

pub(crate) fn call<'a>(src: &'a Source, n: Node<'_>) -> Option<&'a str> {
    if n.kind() != "call_expression" {
        return None;
    }
    src.slice(field(n, "function")?).rsplit('.').next()
}

pub(crate) fn arg(n: Node<'_>) -> Option<Node<'_>> {
    let args = field(n, "arguments")?;
    let mut c = args.walk();
    let result = args.named_children(&mut c).find(|child| !child.is_extra());
    result
}

pub(crate) fn member(
    src: &Source,
    n: Node<'_>,
    name: Node<'_>,
    kind: &'static str,
    value: Option<Node<'_>>,
) -> Member {
    Member {
        name: src.slice(name).into(),
        kind,
        range: src.range(n),
        selection: src.range(name),
        expression: value.map(|n| src.slice(n).to_owned()).unwrap_or_default(),
        data_type: field(n, "type").map(|t| src.slice(t).to_owned()),
        width: None,
        direction: None,
        target: None,
        target_range: None,
    }
}

pub(crate) fn new_type(n: Node<'_>) -> Option<Node<'_>> {
    if n.kind() != "instance_expression" {
        return None;
    }
    let mut cursor = n.walk();
    let result = n.named_children(&mut cursor).find(|c| {
        matches!(
            c.kind(),
            "type_identifier" | "stable_type_identifier" | "generic_type"
        )
    });
    result
}

// Inspect statements without expanding Scala loops, macros or helper methods.
fn statements(src: &Source, body: Node<'_>, dialect: Dialect) -> Vec<Statement> {
    let mut result = vec![];
    let mut cursor = body.walk();
    loop {
        let n = cursor.node();
        match n.kind() {
            "infix_expression" => {
                if let (Some(op), Some(left), Some(right)) =
                    (field(n, "operator"), field(n, "left"), field(n, "right"))
                {
                    let connection = match src.slice(op) {
                        ":=" | "<>" => true,
                        ":<>=" | ":<=" | ":>=" | ":#=" => dialect == Dialect::Chisel,
                        // Ignore shifts inside arithmetic expressions and initializers.
                        "<<" | ">>" | "<<=" | ">>=" | "<->" => {
                            dialect == Dialect::SpinalHdl
                                && n.parent().is_some_and(|p| {
                                    matches!(p.kind(), "template_body" | "block" | "indented_block")
                                })
                        }
                        _ => false,
                    };
                    if connection {
                        result.push(Statement {
                            operator: src.slice(op).into(),
                            left: src.slice(left).into(),
                            right: src.slice(right).into(),
                            range: src.range(n),
                        });
                    }
                }
            }
            "call_expression" if call(src, n) == Some("when") => {
                if let Some(cond) = arg(n) {
                    result.push(Statement {
                        operator: "when".into(),
                        left: src.slice(cond).into(),
                        right: String::new(),
                        range: src.range(n),
                    });
                }
            }
            _ => {}
        }
        if !matches!(
            n.kind(),
            "class_definition" | "function_definition" | "object_definition"
        ) && cursor.goto_first_child()
        {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return result;
            }
        }
    }
}

pub(crate) fn import_path(src: &Source, n: Node<'_>) -> String {
    src.slice(n).trim_start_matches("import").trim().to_owned()
}

// Imports inside one object or block must not affect its siblings.
fn visible_imports<'a>(
    src: &Source,
    mut n: Node<'_>,
    global: &'a [String],
) -> std::borrow::Cow<'a, [String]> {
    let mut imports = std::borrow::Cow::Borrowed(global);
    while let Some(parent) = n.parent().filter(|p| p.kind() != "compilation_unit") {
        while let Some(prev) = n.prev_named_sibling() {
            if prev.kind() == "import_declaration" {
                imports.to_mut().push(import_path(src, prev));
            }
            n = prev;
        }
        n = parent;
    }
    imports
}

fn imports_name(imports: &[String], namespace: &str, name: &str) -> bool {
    imports.iter().any(|i| {
        let Some(items) = i.trim_start_matches("_root_.").strip_prefix(namespace) else {
            return false;
        };
        items
            .trim_matches(['{', '}'])
            .split(',')
            .map(str::trim)
            .any(|item| matches!(item, "_" | "*") || item == name)
    })
}

fn classify(base: &str, imports: &[String]) -> Option<(Dialect, &'static str)> {
    let base = base.strip_prefix("_root_.").unwrap_or(base);
    let short = base.rsplit('.').next()?;
    let visible = |namespace| {
        if base.contains('.') {
            base.strip_prefix(namespace) == Some(short)
        } else {
            imports_name(imports, namespace, short)
        }
    };
    let chisel = match short {
        "Bundle" | "Record" => Some("bundle"),
        "Module" | "RawModule" | "MultiIOModule" | "BlackBox" | "ExtModule" => Some("module"),
        _ => None,
    }
    .filter(|_| visible("chisel3.") || visible("chisel3.experimental."));
    let spinal = match short {
        "Bundle" => Some("bundle"),
        "Component" | "Module" | "BlackBox" => Some("module"),
        "Area" | "ClockingArea" => Some("area"),
        _ => None,
    }
    .filter(|_| visible("spinal.core."));
    match (chisel, spinal) {
        (Some(kind), None) => Some((Dialect::Chisel, kind)),
        (None, Some(kind)) => Some((Dialect::SpinalHdl, kind)),
        _ => None, // Ambiguous imports need Scala type resolution.
    }
}

pub(crate) fn component(src: &Source, n: Node<'_>, imports: &[String]) -> Option<Component> {
    let name = field(n, "name")?;
    let base = src.slice(field(field(n, "extend")?, "type")?);
    let (dialect, kind) = classify(base, &visible_imports(src, n, imports))?;
    let mut members = vec![];
    if let Some(params) = field(n, "class_parameters") {
        for p in params
            .named_children(&mut params.walk())
            .filter(|p| p.kind() == "class_parameter")
        {
            if let Some(id) = field(p, "name") {
                members.push(member(src, p, id, "parameter", field(p, "default_value")));
            }
        }
    }
    let mut operations = vec![];
    if let Some(body) = field(n, "body") {
        for child in body
            .named_children(&mut body.walk())
            .filter(|v| v.kind() == "val_definition")
        {
            match dialect {
                Dialect::Chisel => {
                    crate::chisel::declaration(src, child, kind == "bundle", "", &mut members)
                }
                Dialect::SpinalHdl => {
                    crate::spinalhdl::declaration(src, child, kind == "bundle", "", &mut members)
                }
            }
        }
        operations = statements(src, body, dialect);
    }
    Some(Component {
        dialect,
        name: src.slice(name).into(),
        kind,
        base: base.into(),
        range: src.range(n),
        selection: src.range(name),
        members,
        statements: operations,
    })
}
