use super::{key, Values};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Layout {
    pub kind: String,
    pub bits: i64,
    pub signed: bool,
    pub unpacked: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Field>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Field {
    pub name: String,
    pub layout: Layout,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsb: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TypeId(pub usize);

/// Layout identity is local to one snapshot and includes field order and shape.
#[derive(Default)]
pub struct TypeTable(BTreeMap<Layout, TypeId>);
impl TypeTable {
    pub fn intern(&mut self, layout: &Layout) -> TypeId {
        if let Some(&id) = self.0.get(layout) {
            return id;
        }
        let id = TypeId(self.0.len());
        self.0.insert(layout.clone(), id);
        id
    }
    pub fn into_layouts(self) -> Vec<Layout> {
        let mut entries = self.0.into_iter().collect::<Vec<_>>();
        entries.sort_unstable_by_key(|(_, id)| id.0);
        entries.into_iter().map(|(layout, _)| layout).collect()
    }
}

fn split_outer(s: &str, sep: char) -> Option<Vec<&str>> {
    let mut start = 0;
    let mut stack = Vec::new();
    let mut parts = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            '{' => stack.push('}'),
            ')' | ']' | '}' if stack.pop() != Some(c) => return None,
            _ if c == sep && stack.is_empty() => {
                parts.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => (),
        }
    }
    parts.push(s[start..].trim());
    stack.is_empty().then_some(parts)
}
fn member_parts(member: &str, record: bool) -> Option<(&str, Vec<&str>)> {
    if record {
        let (names, ty) = member.split_once(':')?;
        return Some((ty.trim(), split_outer(names, ',')?));
    }
    let mut names = split_outer(member, ',')?;
    let (ty, first) = names[0].rsplit_once(char::is_whitespace)?;
    names[0] = first;
    Some((ty.trim(), names))
}
fn field_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
}

fn shape(kind: &str, bits: i64, signed: bool) -> Layout {
    Layout {
        kind: kind.to_owned(),
        bits,
        signed,
        unpacked: Vec::new(),
        members: Vec::new(),
    }
}

impl Values {
    pub fn width(&self, ty: &str) -> Option<i64> {
        self.layout(ty)
            .filter(|t| t.unpacked.is_empty())
            .map(|t| t.bits)
    }
    pub fn layout(&self, ty: &str) -> Option<Layout> {
        self.describe(ty.trim(), &mut 128, 0)
    }
    fn describe(&self, ty: &str, work: &mut usize, depth: u8) -> Option<Layout> {
        *work = work.checked_sub(1)?;
        if depth > 20 || ty.len() > 8192 {
            return None;
        }
        let name = key(ty.trim(), self.vhdl);
        let t = name.as_str();
        if let Some(alias) = self.aliases.get(t) {
            return self.describe(alias, work, depth + 1);
        }
        if let Some((base, dims)) = t.split_once(" @ ") {
            let mut l = self.describe(base, work, depth + 1)?;
            for d in dims.split(']').map(str::trim).filter(|d| !d.is_empty()) {
                let d = d.strip_prefix('[')?;
                let n = if let Some((a, b)) = d.split_once(':') {
                    self.eval(a)?
                        .checked_sub(self.eval(b)?)?
                        .checked_abs()?
                        .checked_add(1)?
                } else {
                    self.eval(d)?
                };
                if n <= 0 {
                    return None;
                }
                l.unpacked.push(n);
            }
            return Some(l);
        }
        for base in ["Bit", "UInt", "Int"] {
            if let Some(arg) = t
                .strip_prefix(base)
                .and_then(|x| x.trim().strip_prefix("#("))
                .and_then(|x| x.strip_suffix(')'))
            {
                let n = self.eval(arg)?;
                return (n > 0).then(|| shape(base, n, base == "Int"));
            }
        }
        if let Some(base) = t
            .strip_prefix("enum ")
            .and_then(|x| x.split_once('{'))
            .map(|x| x.0.trim())
        {
            let mut l =
                self.describe(if base.is_empty() { "int" } else { base }, work, depth + 1)?;
            l.kind = "enum".into();
            return Some(l);
        }
        if let Some(rest) = t.strip_prefix("array") {
            let (bounds, elem) = rest.trim().strip_prefix('(')?.split_once(')')?;
            let ty = elem.trim().strip_prefix("of ")?;
            let mut l = self.describe(ty, work, depth + 1)?;
            let size = self.primitive_width(&format!("bit_vector({bounds})"))?;
            l.unpacked.insert(0, size);
            return Some(l);
        }
        let record = t.starts_with("record");
        if record || t.starts_with("struct packed") || t.starts_with("union packed") {
            let body = if record {
                t.strip_prefix("record")?.rsplit_once("end")?.0
            } else {
                t.split_once('{')?.1.strip_suffix('}')?
            };
            let union = t.starts_with("union");
            let mut out = shape(
                t.split_whitespace().next()?,
                0,
                t.starts_with("struct packed signed") || t.starts_with("union packed signed"),
            );
            for member in split_outer(body, ';')?
                .into_iter()
                .filter(|s| !s.is_empty())
            {
                let (ty, names) = member_parts(member, record)?;
                for name in names {
                    if !field_name(name) || out.members.iter().any(|f| f.name == name) {
                        return None;
                    }
                    let layout = self.describe(ty, work, depth + 1)?;
                    if !layout.unpacked.is_empty() {
                        return None;
                    }
                    if union {
                        if out.bits != 0 && out.bits != layout.bits {
                            return None;
                        }
                        out.bits = layout.bits;
                    } else {
                        out.bits = out.bits.checked_add(layout.bits)?
                    }
                    out.members.push(Field {
                        name: name.into(),
                        layout,
                        lsb: None,
                    });
                }
            }
            if !record {
                let mut offset = 0;
                for field in out.members.iter_mut().rev() {
                    field.lsb = Some(offset);
                    if !union {
                        offset += field.layout.bits
                    }
                }
            }
            return (out.bits > 0).then_some(out);
        }
        let base = t.split(['[', '(']).next()?.trim();
        let signed = base.split_whitespace().any(|x| {
            matches!(
                x,
                "signed" | "int" | "integer" | "byte" | "shortint" | "longint"
            )
        }) && !base.split_whitespace().any(|x| x == "unsigned");
        Some(shape(
            if base.is_empty() { "logic" } else { base },
            self.primitive_width(t)?,
            signed,
        ))
    }

    pub fn infer(&self, expr: &str, vars: &BTreeMap<String, Layout>) -> Option<Layout> {
        self.expression(expr, vars, 0)
    }
    fn expression(&self, expr: &str, vars: &BTreeMap<String, Layout>, depth: u8) -> Option<Layout> {
        if depth > 24 || expr.len() > 1024 {
            return None;
        }
        let expr = expr.trim();
        if let Some(t) = vars.get(&key(expr, self.vhdl)) {
            return Some(t.clone());
        }
        if let Some(bits) = self.literal_width(expr) {
            return Some(shape(
                "literal",
                bits,
                expr.contains("'s") || expr.contains("'S"),
            ));
        }
        if !self.vhdl && expr.parse::<i32>().is_ok() {
            return Some(shape("integer", 32, true));
        }
        let sub = |s: &str| self.expression(s, vars, depth + 1);
        let mut nest = 0i32;
        let mut split = None;
        for (i, c) in expr.char_indices() {
            match c {
                '(' | '[' | '{' => nest += 1,
                ')' | ']' | '}' => nest -= 1,
                '+' | '-' | '*' | '/' | '&' | '^' | '|' if nest == 0 && i > 0 => {
                    split = Some((i, c))
                }
                _ => {}
            }
            if nest < 0 {
                return None;
            }
        }
        if nest != 0 {
            return None;
        }
        if let Some((i, c)) = split {
            let a = sub(&expr[..i])?;
            let b = sub(&expr[i + 1..])?;
            if !a.unpacked.is_empty() || !b.unpacked.is_empty() {
                return None;
            }
            let bits = if self.vhdl && matches!(c, '&' | '*') {
                a.bits.checked_add(b.bits)?
            } else {
                a.bits.max(b.bits)
            };
            return Some(shape("expression", bits, a.signed && b.signed));
        }
        if let Some((base, member)) = expr.rsplit_once('.') {
            if field_name(member.trim()) {
                let ty = sub(base)?;
                if !ty.unpacked.is_empty() {
                    return None;
                }
                let field = key(member.trim(), self.vhdl);
                return ty
                    .members
                    .into_iter()
                    .find(|f| f.name == field)
                    .map(|f| f.layout);
            }
        }
        if !self.vhdl {
            for call in ["$signed", "$unsigned", "signed'", "unsigned'"] {
                if let Some(arg) = expr
                    .strip_prefix(call)
                    .and_then(|s| s.trim().strip_prefix('('))
                    .and_then(|s| s.strip_suffix(')'))
                {
                    let a = sub(arg)?;
                    return a
                        .unpacked
                        .is_empty()
                        .then(|| shape("cast", a.bits, matches!(call, "$signed" | "signed'")));
                }
            }
            if let Some((ty, arg)) = expr.split_once("'(") {
                let arg = arg.strip_suffix(')')?;
                if let Ok(bits) = ty.parse::<i64>() {
                    let sign = sub(arg)?.signed;
                    return (bits > 0).then(|| shape("cast", bits, sign));
                }
                return self.layout(ty);
            }
        }
        if let Some(s) = expr.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            return sub(s);
        }
        if let Some(s) = expr.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let bits = split_outer(s, ',')?
                .into_iter()
                .try_fold(0i64, |sum, x| sum.checked_add(sub(x)?.bits))?;
            return Some(shape("concat", bits, false));
        }
        if let Some((name, select)) = expr.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
            let mut ty = sub(name)?;
            if !ty.unpacked.is_empty() {
                ty.unpacked.remove(0);
                return Some(ty);
            }
            let bits = if select.contains(':') {
                self.primitive_width(&format!("[{select}]"))?
            } else {
                1
            };
            return Some(shape("select", bits, false));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregate_types_and_expressions() {
        let mut v = Values::default();
        v.aliases.insert(
            "packet".into(),
            "struct packed { logic [7:0] payload; bit valid; }".into(),
        );
        assert_eq!(v.width("packet"), Some(9));
        assert_eq!(v.width("enum logic [1:0] {Idle,Run}"), Some(2));
        assert_eq!(
            v.layout("logic signed [7:0] @ [0:3]").unwrap().unpacked,
            [4]
        );
        assert!(v.layout("Int#(32)").unwrap().signed);
        let vars = BTreeMap::from([("x".into(), v.layout("logic [7:0]").unwrap())]);
        assert_eq!(v.infer("{x[3:0],x}", &vars).unwrap().bits, 12);
        v.aliases.insert("loop".into(), "loop".into());
        assert!(v.layout("loop").is_none());
        v.vhdl = true;
        assert_eq!(
            v.width("record a: bit; b: unsigned(7 downto 0); end record"),
            Some(9)
        );
        assert_eq!(v.layout("array (0 to 3) of bit").unwrap().unpacked, [4]);
    }
}

#[cfg(test)]
mod members {
    use super::*;
    #[test]
    fn fields_offsets_aliases_and_identity() {
        let mut v = Values::default();
        v.aliases.insert(
            "pair_t".into(),
            "struct packed {logic [2:0] a,b; logic valid;}".into(),
        );
        let l = v
            .layout("struct packed {pair_t p; union packed {int a; logic [31:0] b;} u;}")
            .unwrap();
        assert_eq!(l.bits, 39);
        assert_eq!(l.members[0].lsb, Some(32));
        assert_eq!(l.members[1].layout.members[0].lsb, Some(0));
        let mut table = TypeTable::default();
        assert_eq!(table.intern(&l), table.intern(&l));
        let vars = BTreeMap::from([("x".into(), l)]);
        assert_eq!(v.infer("x.p.b", &vars).unwrap().bits, 3);
        assert!(v.infer("$signed(x.p.a)", &vars).unwrap().signed);
        assert!(v.infer("x.p.unknown", &vars).is_none());
        assert!(v.layout("struct packed {bit a,a;}").is_none());
        assert!(v.layout("union packed {int a; bit b;}").is_none());
        v.vhdl = true;
        let record = v
            .layout("record A,b: bit; data: unsigned(3 downto 0); end record")
            .unwrap();
        assert_eq!(
            v.infer("R.DATA", &BTreeMap::from([("r".into(), record)]))
                .unwrap()
                .bits,
            4
        );
    }
}
