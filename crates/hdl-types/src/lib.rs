//! Widths and type layouts evaluated in an instance-specific environment.
use std::collections::BTreeMap;
mod layout;
pub use hdl_elab::{key, sv};
pub use layout::{Field, Layout, TypeId, TypeTable};
#[derive(Clone)]
pub struct Constant {
    pub ty: String,
    pub expr: String,
}
#[derive(Clone, Default)]
pub struct Values {
    pub vhdl: bool,
    pub names: hdl_elab::Env,
    pub sv: sv::Constants,
    pub aliases: BTreeMap<String, String>,
}
impl Values {
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains_key(name) || self.sv.vectors.contains_key(name)
    }

    /// Preserve packed values locally. Only project exact numbers into schema 1.
    fn store(&mut self, name: String, v: sv::BitVector) {
        if let Some(n) = v.to_i64().filter(|n| n.unsigned_abs() < 1 << 53) {
            self.names.insert(name.clone(), n);
        } else {
            self.names.remove(&name);
        }
        self.sv.vectors.insert(name, v);
    }

    pub fn bind(&mut self, name: String, ty: &str, expr: &str, caller: Option<&Values>) -> bool {
        let source = caller.unwrap_or(self);
        if self.vhdl || source.vhdl {
            let Some(n) = source.eval(expr) else {
                return false;
            };
            self.names.insert(name, n);
            return true;
        }
        let ty = ty.trim();
        let target = if matches!(ty, "" | "signed" | "unsigned") {
            // A standalone unbased initializer of an implicitly typed parameter
            // is extended to the default integer width.
            matches!(expr.trim(), "'0" | "'1" | "'x" | "'X" | "'z" | "'Z").then_some(sv::Shape {
                width: 32,
                signed: false,
            })
        } else {
            let Some(layout) = self.layout(ty) else {
                return false;
            };
            if !layout.unpacked.is_empty() {
                return false;
            }
            Some(sv::Shape {
                width: layout.bits as usize,
                signed: layout.signed,
            })
        };
        let Ok(mut v) = source.sv.eval(expr, &source.names, target) else {
            return false;
        };
        if matches!(ty, "signed" | "unsigned") {
            v = v.with_signedness(ty == "signed");
        }
        if matches!(
            ty.split([' ', '[']).next(),
            Some("bit" | "byte" | "shortint" | "int" | "longint")
        ) {
            v = v.two_state();
        }
        self.store(name, v);
        true
    }
    pub fn resolve_constants(&mut self, constants: &BTreeMap<String, Constant>) -> Vec<String> {
        let mut pending = constants.clone();
        for _ in 0..32 {
            let count = pending.len();
            pending.retain(|name, c| !self.bind(name.clone(), &c.ty, &c.expr, None));
            if pending.len() == count {
                break;
            }
        }
        pending.into_keys().collect()
    }
    pub fn eval(&self, text: &str) -> Option<i64> {
        if self.vhdl {
            hdl_elab::eval(text, &self.names, true)
        } else {
            self.sv.eval(text, &self.names, None).ok()?.to_i64()
        }
    }
    fn primitive_width(&self, ty: &str) -> Option<i64> {
        if self.vhdl {
            let ty = ty.trim().to_ascii_lowercase();
            if matches!(ty.as_str(), "std_logic" | "std_ulogic" | "bit" | "boolean") {
                return Some(1);
            }
            let (base, args) = ty.split_once('(')?;
            if !matches!(
                base.trim(),
                "std_logic_vector" | "std_ulogic_vector" | "bit_vector" | "signed" | "unsigned"
            ) {
                return None;
            }
            let args = args.strip_suffix(')')?;
            let words = args.split_whitespace().collect::<Vec<_>>();
            let pos = words.iter().position(|w| matches!(*w, "to" | "downto"))?;
            let a = self.eval(&words[..pos].join(" "))?;
            let b = self.eval(&words[pos + 1..].join(" "))?;
            let diff = if words[pos] == "to" {
                b.checked_sub(a)?
            } else {
                a.checked_sub(b)?
            };
            return (diff >= 0).then_some(diff.checked_add(1)?);
        }
        let (base, mut dims) = ty.split_at(ty.find('[').unwrap_or(ty.len()));
        let mut bits: i64 = 1;
        for word in base.split_whitespace() {
            match word {
                "wire" | "reg" | "logic" | "bit" | "tri" | "signed" | "unsigned" | "var" => (),
                "byte" => bits = 8,
                "shortint" => bits = 16,
                "int" | "integer" => bits = 32,
                "longint" | "time" => bits = 64,
                _ => return None,
            }
        }
        while !dims.trim().is_empty() {
            let (range, rest) = dims.trim_start().strip_prefix('[')?.split_once(']')?;
            let (a, b) = range.split_once(':')?;
            let width = self
                .eval(a)?
                .checked_sub(self.eval(b)?)?
                .checked_abs()?
                .checked_add(1)?;
            bits = bits.checked_mul(width)?;
            dims = rest;
        }
        Some(bits)
    }

    pub fn literal_width(&self, text: &str) -> Option<i64> {
        if self.vhdl {
            if matches!(text, "'0'" | "'1'") {
                return Some(1);
            }
            let s = text.strip_prefix('"')?.strip_suffix('"')?;
            return s
                .bytes()
                .all(|b| matches!(b, b'0' | b'1'))
                .then_some(s.len() as i64);
        }
        let (size, _) = text.split_once('\'')?;
        if size.is_empty() {
            return None;
        }
        Some(sv::BitVector::literal(text).ok()?.width() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_constants_do_not_leak_lossy_numbers() {
        let mut env = Values::default();
        assert!(env.bind("M".into(), "", "'1", None));
        assert_eq!(env.eval("$bits(M)"), Some(32));
        assert!(env.bind("A".into(), "logic [127:0]", "1 << 100", None));
        assert!(env.bind("B".into(), "", "64'h20_0000_0000_0001", None));
        assert!(env.bind("C".into(), "logic [7:0]", "'z", None));
        for name in ["A", "B", "C"] {
            assert!(env.contains(name));
            assert!(!env.names.contains_key(name));
        }
        assert_eq!(env.eval("B[0]"), Some(1));
        assert_eq!(env.eval("C === 8'hzz"), Some(1));
        assert_eq!(env.width("logic [$clog2(A)-1:0]"), Some(100));
        assert!(env.bind("M".into(), "logic [3:0]", "'x", None));
        assert_eq!(env.eval("M"), None);
        assert!(!env.names.contains_key("M"));
    }
    #[test]
    fn bounds_and_languages() {
        let mut v = Values::default();
        v.names.insert("n".into(), 4);
        assert_eq!(v.width("logic signed [n*2-1:0][0:1]"), Some(16));
        assert_eq!(v.width("wire [N:0]"), None);
        for s in ["4/0", "f()", "1+2 tail", &"- ".repeat(100)] {
            assert_eq!(v.eval(s), None);
        }
        assert_eq!(v.eval("1<<65"), Some(0));
        assert_eq!(v.eval("2147483647*2"), Some(-2));
        assert_eq!(v.literal_width("4'hf + 1"), None);
        v.vhdl = true;
        assert_eq!(v.width("unsigned((N+2)*2-1 DOWNTO 0)"), Some(12));
        assert_eq!(v.width("std_logic_vector(0 to 7)"), Some(8));
        assert_eq!(v.width("bit_vector(0 downto 7)"), None);
    }
}
