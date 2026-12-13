//! Additional evidence for lexical lookup. Missing declarations or unsupported
//! argument syntax must never make an arbitrary overload appear unique.
use super::*;
pub(super) type Imports = BTreeMap<usize, BTreeMap<String, Vec<usize>>>;

#[derive(Default)]
pub(super) struct Uses {
    fields: BTreeMap<(usize, String, String), Vec<usize>>,
    selections: Vec<(usize, Vec<(String, Range)>)>,
    calls: BTreeMap<usize, Vec<String>>,
}

pub(super) fn signature(src: &Source, n: Node) -> Option<Vec<String>> {
    let spec = child(n, "function_specification")?;
    let Some(params) = child(spec, "parameter_list_specification") else {
        return Some(vec![]);
    };
    let mut result = vec![];
    for item in children(child(params, "interface_list")?) {
        let names = child(item, "identifier_list")?;
        let mode = child(item, "simple_mode_indication")?;
        let ty = src
            .slice(child(mode, "subtype_indication")?)
            .to_ascii_lowercase();
        if src.slice(item).contains(":=") || ty.len() > 256 {
            return None;
        }
        for _ in children(names) {
            if result.len() >= 128 {
                return None;
            }
            result.push(ty.clone())
        }
    }
    Some(result)
}

impl Uses {
    pub(super) fn field(&mut self, src: &Source, n: Node, scope: usize, symbol: usize, vhdl: bool) {
        // Only fields directly owned by this type may participate in lookup.
        let Some(mut node) = n.parent().and_then(|x| x.parent()) else {
            return;
        };
        let mut member = false;
        while let Some(p) = node.parent() {
            if matches!(node.kind(), "struct_union_member" | "element_declaration") {
                if member {
                    return;
                }
                member = true;
            }
            if p.kind() == "type_declaration" {
                if let Some(name) = p.child_by_field_name(if vhdl { "type" } else { "type_name" }) {
                    self.fields
                        .entry((scope, key(src.slice(name), vhdl), key(src.slice(n), vhdl)))
                        .or_default()
                        .push(symbol);
                }
                return;
            }
            node = p;
        }
    }

    pub(super) fn reference(&mut self, src: &Source, n: Node, id: usize, vhdl: bool) {
        let Some(p) = n.parent() else { return };
        if p.named_child(0) != Some(n) || !matches!(p.kind(), "hierarchical_identifier" | "name") {
            return;
        }
        let mut path = vec![];
        for part in children(p).skip(1) {
            let member = match part.kind() {
                "simple_identifier" | "escaped_identifier" if !vhdl => part,
                "selection" if vhdl => match part.named_child(0) {
                    Some(n) => n,
                    None => break,
                },
                "parenthesis_group" if path.is_empty() && vhdl => {
                    if let Some(list) = child(part, "association_or_range_list") {
                        let mut args = vec![];
                        for arg in children(list) {
                            let text = src.slice(arg);
                            if arg.kind() != "association_element"
                                || text.contains("=>")
                                || args.len() >= 128
                                || text.len() > 1024
                            {
                                return;
                            }
                            args.push(text.trim().to_ascii_lowercase());
                        }
                        self.calls.insert(id, args);
                    }
                    break;
                }
                _ => break,
            };
            if path.len() >= 32 {
                break;
            }
            path.push((src.slice(member).into(), src.range(member)));
        }
        if !path.is_empty() {
            self.selections.push((id, path))
        }
    }
}

pub(super) struct Lookup<'a> {
    pub scopes: &'a [Scope],
    pub symbols: &'a [Symbol],
    pub owners: &'a BTreeMap<usize, usize>,
    pub imports: &'a Imports,
    pub budget: usize,
}

fn base(ty: &str) -> &str {
    let name = ty.split(['(', ' ']).next().unwrap_or(ty);
    match name {
        "positive" | "natural" => "integer",
        _ => name,
    }
}
fn compatible(actual: &str, formal: &str) -> bool {
    let known = |name: &str| {
        matches!(
            name,
            "integer"
                | "boolean"
                | "real"
                | "bit"
                | "bit_vector"
                | "std_logic"
                | "std_logic_vector"
                | "signed"
                | "unsigned"
        )
    };
    let (a, b) = (base(actual), base(formal));
    a == b || !known(a) || !known(b)
}
impl Lookup<'_> {
    fn spend(&mut self, n: usize) -> Result<(), &'static str> {
        self.budget = self.budget.checked_sub(n).ok_or("semantic lookup limit")?;
        Ok(())
    }
    fn find(&mut self, scope: usize, name: &str) -> Result<Vec<usize>, &'static str> {
        let mut next = Some(scope);
        while let Some(i) = next {
            self.spend(1)?;
            let s = &self.scopes[i];
            if let Some(ids) = s
                .names
                .get(name)
                .or_else(|| {
                    self.owners
                        .get(&i)
                        .and_then(|&j| self.scopes[j].names.get(name))
                })
                .or_else(|| self.imports.get(&i).and_then(|map| map.get(name)))
            {
                self.spend(ids.len())?;
                let mut ids = ids.clone();
                ids.sort_unstable();
                ids.dedup();
                return Ok(ids);
            }
            next = s.parent;
        }
        Ok(vec![])
    }
    fn argument(&mut self, scope: usize, arg: &str) -> Result<String, &'static str> {
        if matches!(arg, "true" | "false") {
            return Ok("boolean".into());
        }
        if arg.starts_with(|c: char| c.is_ascii_digit())
            && arg.bytes().all(|c| c.is_ascii_digit() || c == b'_')
        {
            return Ok("integer".into());
        }
        if let [id] = self.find(scope, arg)?.as_slice() {
            if let Some(ty) = self.symbols[*id].ty.as_deref().filter(|t| t.len() <= 256) {
                return Ok(ty.to_ascii_lowercase());
            }
        }
        Ok(String::new())
    }
    fn field(
        &mut self,
        uses: &Uses,
        symbol: usize,
        name: &str,
        vhdl: bool,
    ) -> Result<Vec<usize>, &'static str> {
        let mut current = symbol;
        for _ in 0..20 {
            let sym = &self.symbols[current];
            let Some(ty) = sym.ty.as_deref() else { break };
            if ty.len() > 256 {
                break;
            }
            let ty = key(ty.trim(), vhdl);
            let ids = self.find(sym.scope, &ty)?;
            let [id] = ids.as_slice() else { break };
            let decl = &self.symbols[*id];
            if decl.kind != "type" {
                break;
            }
            let k = (decl.scope, key(&decl.name, vhdl), key(name, vhdl));
            if let Some(ids) = uses.fields.get(&k) {
                self.spend(ids.len())?;
                return Ok(ids.clone());
            }
            current = *id;
        }
        Ok(vec![])
    }
    pub fn resolve(&mut self, refs: &mut Vec<Reference>, uses: &Uses) -> Result<(), &'static str> {
        for (idx, r) in refs.iter_mut().enumerate() {
            let name = key(&r.name, self.scopes[r.scope].language == "vhdl");
            let mut ids = self.find(r.scope, &name)?;
            if let Some(args) = uses.calls.get(&idx) {
                if ids.iter().all(|&id| self.symbols[id].signature.is_some()) {
                    self.spend(ids.len().saturating_mul(args.len()))?;
                    let types = args
                        .iter()
                        .map(|a| self.argument(r.scope, a))
                        .collect::<Result<Vec<_>, _>>()?;
                    ids.retain(|&id| {
                        let params = self.symbols[id].signature.as_ref().unwrap();
                        params.len() == types.len()
                            && types.iter().zip(params).all(|(a, b)| compatible(a, b))
                    });
                }
            }
            r.candidates = ids;
            r.state = state(&r.candidates);
        }
        for (base, path) in &uses.selections {
            let scope = refs[*base].scope;
            let vhdl = self.scopes[scope].language == "vhdl";
            let mut previous = *base;
            for (name, range) in path {
                if refs.len() + self.symbols.len() + self.scopes.len() >= 250_000 {
                    return Err("semantic index limit");
                }
                let ids = match refs[previous].candidates.as_slice() {
                    [id] => self.field(uses, *id, name, vhdl)?,
                    _ => vec![],
                };
                previous = refs.len();
                refs.push(Reference {
                    scope,
                    name: name.clone(),
                    range: *range,
                    state: state(&ids),
                    candidates: ids,
                });
            }
        }
        Ok(())
    }
}
fn state(ids: &[usize]) -> &'static str {
    match ids.len() {
        0 => "unresolved",
        1 => "resolved",
        _ => "ambiguous",
    }
}
