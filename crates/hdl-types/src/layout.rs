use super::{key, Values};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Layout {
    pub kind: String,
    pub bits: i64,
    pub signed: bool,
    pub unpacked: Vec<i64>,
}

fn shape(kind: &str, bits: i64, signed: bool) -> Layout {
    Layout {
        kind: kind.to_owned(),
        bits,
        signed,
        unpacked: Vec::new(),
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
            let mut widths = Vec::new();
            for member in body.split(';').map(str::trim).filter(|x| !x.is_empty()) {
                let (ty, names) = if record {
                    let (fields, ty) = member.split_once(':')?;
                    (ty, fields)
                } else {
                    let (ty, name) = member.rsplit_once(char::is_whitespace)?;
                    if name.contains('[') {
                        return None;
                    }
                    (ty, name)
                };
                let l = self.describe(ty, work, depth + 1)?;
                if !l.unpacked.is_empty() {
                    return None;
                }
                widths.push(l.bits.checked_mul(names.split(',').count() as i64)?);
            }
            let union = t.starts_with("union");
            let bits = if union {
                let first = *widths.first()?;
                if widths.iter().any(|n| *n != first) {
                    return None;
                }
                first
            } else {
                widths.into_iter().try_fold(0i64, i64::checked_add)?
            };
            return (bits > 0).then(|| {
                shape(
                    t.split_whitespace().next().unwrap(),
                    bits,
                    t.starts_with("struct packed signed") || t.starts_with("union packed signed"),
                )
            });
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
        if let Some(s) = expr.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            return sub(s);
        }
        if let Some(s) = expr.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let bits = s
                .split(',')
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
