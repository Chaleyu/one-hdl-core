//! Normalize Slang's elaborated AST. Numeric addresses are private to one
//! export. Resolve them here, never persist them as cross-snapshot IDs.
use crate::invalid;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Site {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Symbol {
    pub declaration: Site,
    pub name: String,
    pub kind: &'static str,
    pub reference: Option<Site>,
}

#[derive(Debug, Serialize)]
pub struct Shape {
    pub bits: i64,
    pub signed: Option<bool>,
    pub unpacked: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

#[derive(Debug, Serialize)]
pub struct Field {
    pub name: String,
    pub lsb: Option<i64>,
    pub shape: Shape,
}

pub struct Parameter {
    pub number: Option<i64>,
    pub literal: Option<String>,
    pub shape: Option<Shape>,
}

pub struct Instance {
    pub module: String,
    pub definition: Option<Site>,
    pub values: BTreeMap<String, Parameter>,
    pub types: BTreeMap<String, Option<Shape>>,
}

#[derive(Default)]
pub struct Facts {
    pub instances: BTreeMap<String, Instance>,
    pub symbols: std::collections::BTreeSet<Symbol>,
    pub skipped: usize,
    pub unresolved: usize,
    pub links: std::collections::BTreeSet<(String, String, &'static str)>,
    pub opaque_links: usize,
}

fn site(x: &Value, reference: bool) -> Option<Site> {
    let (file, line, column) = if reference {
        (
            "source_file_start",
            "source_line_start",
            "source_column_start",
        )
    } else {
        ("source_file", "source_line", "source_column")
    };
    let file = x[file].as_str()?;
    Some(Site {
        file: file.replace('\\', "/").trim_start_matches("./").into(),
        line: u32::try_from(x[line].as_u64()?).ok()?.checked_sub(1)?,
        column: u32::try_from(x[column].as_u64()?).ok()?.checked_sub(1)?,
    })
}

fn members(x: &Value) -> &[Value] {
    x["members"].as_array().map_or(&[], Vec::as_slice)
}
fn name(x: &Value) -> &str {
    x["name"].as_str().unwrap_or("")
}
fn kind(x: &Value) -> &str {
    x["kind"].as_str().unwrap_or("")
}
fn number(x: &Value) -> Option<i64> {
    x.as_i64().or_else(|| x.as_str()?.parse().ok())
}

type Addresses<'a> = HashMap<u64, &'a Value>;
fn resolve<'a>(x: &'a Value, ids: &Addresses<'a>) -> Option<&'a Value> {
    if x.is_object() {
        return Some(x);
    }
    let (id, label) = x.as_str()?.split_once(' ')?;
    let target = *ids.get(&id.parse::<u64>().ok()?)?;
    let prefix = label.strip_suffix(name(target))?;
    (prefix.is_empty() || prefix.ends_with('.') || prefix.ends_with("::")).then_some(target)
}

fn shape(x: &Value, ids: &Addresses<'_>, budget: &mut usize, depth: u8) -> Option<Shape> {
    *budget = budget.checked_sub(1)?;
    if depth > 32 {
        return None;
    }
    let x = resolve(x, ids)?;
    let simple = |bits, signed| {
        Some(Shape {
            bits,
            signed,
            unpacked: vec![],
            fields: vec![],
        })
    };
    match kind(x) {
        "TypeAlias" => shape(&x["target"], ids, budget, depth + 1),
        "ScalarType" => simple(1, x["isSigned"].as_bool()),
        "PredefinedIntegerType" => simple(
            match name(x) {
                "byte" => 8,
                "shortint" => 16,
                "int" | "integer" => 32,
                "longint" | "time" => 64,
                _ => return None,
            },
            x["isSigned"].as_bool(),
        ),
        "PackedArrayType" | "FixedSizeUnpackedArrayType" => {
            let mut inner = shape(&x["elementType"], ids, budget, depth + 1)?;
            let (a, b) = x["range"]
                .as_str()?
                .strip_prefix('[')?
                .strip_suffix(']')?
                .split_once(':')?;
            let length = a
                .parse::<i64>()
                .ok()?
                .checked_sub(b.parse().ok()?)?
                .checked_abs()?
                .checked_add(1)?;
            if kind(x) == "PackedArrayType" {
                inner.bits = inner.bits.checked_mul(length)?;
            } else {
                inner.unpacked.insert(0, length);
            }
            Some(inner)
        }
        "EnumType" => shape(&x["baseType"], ids, budget, depth + 1),
        "PackedStructType" | "PackedUnionType" => {
            let mut fields = vec![];
            let mut bits = 0i64;
            for field in members(x) {
                let s = shape(&field["type"], ids, budget, depth + 1)?;
                if !s.unpacked.is_empty() {
                    return None;
                }
                if name(field).is_empty() || kind(field) != "Field" {
                    return None;
                }
                if kind(x) == "PackedUnionType" {
                    if bits != 0 && bits != s.bits {
                        return None;
                    }
                    bits = s.bits;
                } else {
                    bits = bits.checked_add(s.bits)?;
                }
                fields.push(Field {
                    name: name(field).into(),
                    lsb: field["bitOffset"].as_i64(),
                    shape: s,
                });
            }
            if bits == 0 {
                return None;
            }
            Some(Shape {
                bits,
                signed: x["isSigned"].as_bool(),
                unpacked: vec![],
                fields,
            })
        }
        _ => None,
    }
}

fn index<'a>(v: &'a Value, ids: &mut Addresses<'a>, refs: &mut Vec<&'a Value>) {
    if let Some(map) = v.as_object() {
        if let Some(id) = v["addr"].as_u64() {
            ids.insert(id, v);
        }
        if matches!(kind(v), "NamedValue" | "MemberAccess") {
            refs.push(v);
        }
        for value in map.values() {
            index(value, ids, refs);
        }
    } else if let Some(items) = v.as_array() {
        for value in items {
            index(value, ids, refs);
        }
    }
}

fn symbol(x: &Value, reference: Option<Site>) -> Option<Symbol> {
    let kind = match kind(x) {
        "Definition" => match x["definitionKind"].as_str()? {
            "Module" => "module",
            "Interface" => "interface",
            _ => return None,
        },
        "Parameter" => "parameter",
        "Genvar" => "iterator",
        "Field" => "field",
        "TypeAlias" => "type",
        "Package" => "package",
        "Variable" | "Net" => "signal",
        "Port" | "FormalArgument" => "port",
        "Subroutine" if x["subroutineKind"] == "Function" => "function",
        "Instance" => "instance",
        _ => return None,
    };
    if name(x).is_empty() || x["flags"] == "compiler_generated" {
        return None;
    }
    Some(Symbol {
        declaration: site(x, false)?,
        name: name(x).into(),
        kind,
        reference,
    })
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.into()
    } else {
        format!("{prefix}.{name}")
    }
}

// Resolve expression symbols against the enclosing instance's own declared
// nets. A matching spelling in another scope is not a connection.
#[derive(Default)]
struct Nets(HashMap<u64, String>);

impl Nets {
    fn new(body: &Value, path: &str) -> Self {
        Self(
            members(body)
                .iter()
                .filter(|m| matches!(kind(m), "Variable" | "Net" | "Port") && !name(m).is_empty())
                .filter_map(|m| Some((m["addr"].as_u64()?, join(path, name(m)))))
                .collect(),
        )
    }
    fn get(&self, expr: &Value) -> Option<&str> {
        if kind(expr) != "NamedValue" {
            return None;
        }
        let (id, _) = expr["symbol"].as_str()?.split_once(' ')?;
        self.0.get(&id.parse::<u64>().ok()?).map(String::as_str)
    }
}

impl Facts {
    fn connections(&mut self, x: &Value, path: &str, parent: &Nets) {
        for c in x["connections"].as_array().into_iter().flatten() {
            let port = &c["port"];
            let expr = &c["expr"];
            if expr.is_null() || kind(expr) == "EmptyArgument" {
                continue;
            }
            let pin = join(path, name(port));
            let edge = match port["direction"].as_str() {
                Some("In") => parent
                    .get(expr)
                    .map(|actual| (actual.to_owned(), pin, "port")),
                Some("Out") if kind(expr) == "Assignment" => parent
                    .get(&expr["left"])
                    .map(|actual| (pin, actual.to_owned(), "port")),
                _ => None,
            };
            if let Some(edge) = edge {
                self.links.insert(edge);
            } else {
                self.opaque_links += 1;
            }
        }
    }
    fn instance(
        &mut self,
        x: &Value,
        path: String,
        ids: &Addresses<'_>,
        nets: &Nets,
        nested: bool,
    ) -> io::Result<()> {
        // Only concrete bodies are safe to traverse. Never follow shared or cyclic handles.
        let body = &x["body"];
        if kind(body) != "InstanceBody" || name(body).is_empty() {
            return Err(invalid("Invalid Slang instance"));
        }

        let mut inst = Instance {
            module: name(body).into(),
            definition: site(body, false),
            values: BTreeMap::new(),
            types: BTreeMap::new(),
        };
        for item in members(body) {
            match kind(item) {
                "Parameter" => {
                    inst.values.insert(
                        name(item).into(),
                        Parameter {
                            number: number(&item["value"]),
                            literal: item["value"]
                                .as_str()
                                .filter(|s| s.len() <= 131072)
                                .map(str::to_owned),
                            shape: shape(&item["type"], ids, &mut 1024, 0),
                        },
                    );
                }
                "Port" | "Variable" | "Net" if !name(item).is_empty() => {
                    inst.types
                        .insert(name(item).into(), shape(&item["type"], ids, &mut 1024, 0));
                }
                _ => {}
            }
        }
        if self.instances.insert(path.clone(), inst).is_some() {
            return Err(invalid("Duplicate Slang instance path"));
        }
        if nested {
            self.connections(x, &path, nets);
        }
        self.walk(body, &path, ids, &Nets::new(body, &path))?;

        Ok(())
    }

    fn array(&mut self, x: &Value, path: &str, ids: &Addresses<'_>, nets: &Nets) -> io::Result<()> {
        let bounds = x["range"]
            .as_str()
            .and_then(|s| s.strip_prefix('[')?.strip_suffix(']')?.split_once(':'))
            .and_then(|(l, r)| Some((l.parse::<i64>().ok()?, r.parse::<i64>().ok()?)));
        let Some((l, r)) = bounds else {
            return Err(invalid("Invalid Slang instance range"));
        };
        let items = members(x);
        if path.len() > 4096 || items.is_empty() || l.abs_diff(r) != items.len() as u64 - 1 {
            return Err(invalid("Inconsistent Slang instance array"));
        }
        // Slang serializes array elements in increasing numeric index order.
        for (offset, item) in items.iter().enumerate() {
            let index = l.min(r) + offset as i64;
            let path = format!("{path}[{index}]");
            match kind(item) {
                "InstanceArray" => self.array(item, &path, ids, nets)?,
                "Instance" => self.instance(item, path, ids, nets, true)?,
                _ => return Err(invalid("Invalid Slang array element")),
            }
        }
        Ok(())
    }

    fn walk(
        &mut self,
        scope: &Value,
        prefix: &str,
        ids: &Addresses<'_>,
        nets: &Nets,
    ) -> io::Result<()> {
        if prefix.len() > 4096 || self.instances.len() > 100_000 {
            return Err(invalid("Slang hierarchy too large"));
        }
        for x in members(scope) {
            match kind(x) {
                "Instance" => {
                    if name(x).is_empty() {
                        return Err(invalid("Unnamed Slang instance"));
                    }
                    self.instance(x, join(prefix, name(x)), ids, nets, !prefix.is_empty())?;
                }
                "InstanceArray" if !name(x).is_empty() => {
                    self.array(x, &join(prefix, name(x)), ids, nets)?;
                }
                "Net" if !x["initializer"].is_null() => {
                    let to = x["addr"].as_u64().and_then(|id| nets.0.get(&id));
                    if let (Some(from), Some(to)) = (nets.get(&x["initializer"]), to) {
                        self.links.insert((from.to_owned(), to.clone(), "assign"));
                    } else {
                        self.opaque_links += 1;
                    }
                }
                "ContinuousAssign" => {
                    let a = &x["assignment"];
                    if let (Some(from), Some(to)) = (nets.get(&a["right"]), nets.get(&a["left"])) {
                        self.links
                            .insert((from.to_owned(), to.to_owned(), "assign"));
                    } else {
                        self.opaque_links += 1;
                    }
                }
                "GenerateBlockArray" if !name(x).is_empty() => {
                    let var = x["loopVariable"]
                        .as_str()
                        .and_then(|v| v.split_once(' '))
                        .map(|(_, n)| n);
                    for block in members(x)
                        .iter()
                        .filter(|b| kind(b) == "GenerateBlock" && b["isUninstantiated"] != true)
                    {
                        let index = members(block)
                            .iter()
                            .find(|m| kind(m) == "Parameter" && Some(name(m)) == var)
                            .and_then(|p| number(&p["value"]));
                        let Some(index) = index else {
                            self.skipped += 1;
                            continue;
                        };
                        self.walk(
                            block,
                            &format!("{}[{index}]", join(prefix, name(x))),
                            ids,
                            nets,
                        )?;
                    }
                }
                "GenerateBlock" if x["isUninstantiated"] == true => {}
                "GenerateBlock" if !name(x).is_empty() => {
                    self.walk(x, &join(prefix, name(x)), ids, nets)?
                }
                "InstanceArray" | "GenerateBlock" | "GenerateBlockArray" => self.skipped += 1,
                _ => {}
            }
        }
        Ok(())
    }
}

/// Import the detailed, source-annotated output of Slang with instance caching disabled.
pub fn parse(bytes: &[u8]) -> io::Result<Facts> {
    if bytes.len() > 16 << 20 {
        return Err(invalid("Oversized Slang AST"));
    }
    let root: Value = serde_json::from_slice(bytes)?;
    let design = &root["design"];
    if kind(design) != "Root" || !design["members"].is_array() || !root["definitions"].is_array() {
        return Err(invalid("Unsupported Slang AST schema"));
    }
    let mut facts = Facts::default();
    let mut ids = Addresses::new();
    let mut refs = Vec::new();
    index(&root, &mut ids, &mut refs);
    // Slang may give a loop's synthetic evaluator a different address
    // from the Genvar declaration. Only alias a unique direct child.
    let mut aliases = HashMap::new();
    for block in ids.values().filter(|b| kind(b) == "GenerateBlockArray") {
        let Some((handle, label)) = block["loopVariable"]
            .as_str()
            .and_then(|s| s.split_once(' '))
        else {
            continue;
        };
        let Ok(handle) = handle.parse::<u64>() else {
            continue;
        };
        let mut vars = members(block)
            .iter()
            .filter(|m| kind(m) == "Genvar" && name(m) == label);
        if let (Some(var), None) = (vars.next(), vars.next()) {
            aliases
                .entry(handle)
                .and_modify(|v| *v = None)
                .or_insert(Some(var));
        }
    }
    for (handle, target) in aliases {
        if let Some(var) = target {
            ids.entry(handle).or_insert(var);
        }
    }
    facts.walk(design, "", &ids, &Nets::default())?;
    for x in ids.values() {
        if kind(x) == "Instance" && site(x, false) == site(&x["body"], false) {
            continue;
        }
        if let Some(s) = symbol(x, None) {
            facts.symbols.insert(s);
        }
    }
    for x in refs {
        let binding = if kind(x) == "MemberAccess" {
            // The start is the base object. The exclusive end identifies the selected field.
            resolve(&x["member"], &ids).and_then(|target| {
                let field = name(target);
                if kind(target) != "Field"
                    || !field
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'))
                {
                    return None;
                }
                let at = Site {
                    file: x["source_file_end"]
                        .as_str()?
                        .replace('\\', "/")
                        .trim_start_matches("./")
                        .into(),
                    line: u32::try_from(x["source_line_end"].as_u64()?)
                        .ok()?
                        .checked_sub(1)?,
                    column: u32::try_from(x["source_column_end"].as_u64()?)
                        .ok()?
                        .checked_sub(1 + field.len() as u32)?,
                };
                symbol(target, Some(at))
            })
        } else {
            resolve(&x["symbol"], &ids).and_then(|target| symbol(target, Some(site(x, true)?)))
        };
        if let Some(s) = binding {
            facts.symbols.insert(s);
        } else {
            facts.unresolved += 1;
        }
    }
    if facts.instances.is_empty() && facts.symbols.is_empty() {
        return Err(invalid("No Slang evidence"));
    }
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layouts_follow_aliases_and_preserve_unpacked_shape() {
        let alias = json!({"kind":"TypeAlias","name":"word","target":{
            "kind":"PackedArrayType","range":"[-2:5]",
            "elementType":{"kind":"ScalarType","name":"logic","isSigned":true}
        }});
        let ids = Addresses::from([(9, &alias)]);
        let array = json!({"kind":"FixedSizeUnpackedArrayType","range":"[2:0]","elementType":"9 pkg::word"});
        let layout = shape(&array, &ids, &mut 100, 0).unwrap();
        assert_eq!(
            (layout.bits, layout.signed, layout.unpacked),
            (8, Some(true), vec![3])
        );
        assert!(resolve(&json!("9 notword"), &ids).is_none());
        let cycle = json!({"kind":"TypeAlias","name":"word","target":"9 word"});
        assert!(shape(&cycle, &Addresses::from([(9, &cycle)]), &mut 100, 0).is_none());
    }

    #[test]
    fn sparse_loop_uses_parameter_not_construct_order() {
        let child =
            json!({"kind":"Instance","name":"u","body":{"name":"slave","kind":"InstanceBody"}});
        let root = json!({"definitions":[],"design":{"kind":"Root","members":[
            {"name":"top","kind":"Instance","body":{"kind":"InstanceBody","name":"top","members":[
                {"kind":"GenerateBlockArray","name":"g","loopVariable":"99 j","members":[
                    {"kind":"GenerateBlock","constructIndex":0,"members":[{"kind":"Parameter","name":"j","value":"7"},child]},
                    {"kind":"GenerateBlock","isUninstantiated":true,"members":[child]}
                ]}
            ]}}
        ]}});
        let facts = parse(&serde_json::to_vec(&root).unwrap()).unwrap();
        assert_eq!(facts.instances.len(), 2);
        assert_eq!(facts.instances["top.g[7].u"].module, "slave");
    }

    #[test]
    fn instance_array_range_must_match_exported_members() {
        let child =
            json!({"kind":"Instance","name":"","body":{"kind":"InstanceBody","name":"leaf"}});
        let mut array =
            json!({"kind":"InstanceArray","name":"lanes","range":"[2:1]","members":[child,child]});
        let export = |a: &Value| {
            serde_json::to_vec(&json!({"definitions":[],"design":{"kind":"Root","members":[a]}}))
                .unwrap()
        };
        let facts = parse(&export(&array)).unwrap();
        assert_eq!(facts.instances["lanes[1]"].module, "leaf");
        assert_eq!(facts.instances["lanes[2]"].module, "leaf");
        array["range"] = json!("[4:1]");
        assert!(parse(&export(&array)).is_err());
    }

    #[test]
    fn rejects_invalid_or_incomplete_exports() {
        for doc in [
            json!({}),
            json!({"definitions":[],"design":{"kind":"Root","members":[]}}),
            json!({"definitions":[],"design":{"kind":"Root","members":[{"name":"top","kind":"Instance","body":"5 top"}]}}),
        ] {
            assert!(parse(&serde_json::to_vec(&doc).unwrap()).is_err());
        }
    }
}
