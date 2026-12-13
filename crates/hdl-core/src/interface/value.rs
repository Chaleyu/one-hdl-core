//! Small, deliberately partial integer language. No macro expansion, casts,
//! signed bit-vector arithmetic, functions or evaluation of project code.
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Values {
    pub vhdl: bool,
    pub names: BTreeMap<String, i64>,
}

pub fn key(name: &str, vhdl: bool) -> String {
    if vhdl {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    }
}

struct Expr<'a> {
    rest: &'a str,
    values: &'a Values,
}

impl Expr<'_> {
    fn eat(&mut self, token: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn atom(&mut self, depth: u8) -> Option<i64> {
        if depth > 24 {
            return None;
        }
        if self.eat('(') {
            let n = self.sum(depth + 1)?;
            return self.eat(')').then_some(n);
        }
        if self.eat('-') {
            return self.atom(depth + 1)?.checked_neg();
        }
        if self.eat('+') {
            return self.atom(depth + 1);
        }
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            word.replace('_', "").parse::<i32>().ok().map(i64::from)
        } else {
            self.values.names.get(&key(word, self.values.vhdl)).copied()
        }
    }
    fn product(&mut self, depth: u8) -> Option<i64> {
        let mut n = self.atom(depth)?;
        loop {
            if self.eat('*') {
                n = n.checked_mul(self.atom(depth)?)?;
            } else if self.eat('/') {
                n = n.checked_div(self.atom(depth)?)?;
            } else {
                return Some(n);
            }
            i32::try_from(n).ok()?;
        }
    }
    fn sum(&mut self, depth: u8) -> Option<i64> {
        let mut n = self.product(depth)?;
        loop {
            if self.eat('+') {
                n = n.checked_add(self.product(depth)?)?;
            } else if self.eat('-') {
                n = n.checked_sub(self.product(depth)?)?;
            } else {
                return Some(n);
            }
            i32::try_from(n).ok()?;
        }
    }
}

impl Values {
    pub fn eval(&self, text: &str) -> Option<i64> {
        if text.len() > 512 || text.contains("--") || text.contains("++") {
            return None;
        }
        let mut parser = Expr {
            rest: text,
            values: self,
        };
        let n = parser.sum(0)?;
        parser.rest.trim().is_empty().then_some(n)
    }

    pub fn width(&self, ty: &str) -> Option<i64> {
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
        let (size, value) = text.split_once('\'')?;
        let value = value.strip_prefix(['s', 'S']).unwrap_or(value);
        let digits = value.strip_prefix(['h', 'H', 'o', 'O', 'b', 'B', 'd', 'D'])?;
        if digits.is_empty()
            || !digits
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b'_' | b'x' | b'z'))
        {
            return None;
        }
        size.parse::<u32>().ok().map(i64::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_and_languages() {
        let mut v = Values::default();
        v.names.insert("n".into(), 4);
        assert_eq!(v.width("logic signed [n*2-1:0][0:1]"), Some(16));
        assert_eq!(v.width("wire [N:0]"), None);
        for s in [
            "4/0",
            "1<<5",
            "f()",
            "1+2 tail",
            "2147483647*2",
            &"- ".repeat(100),
        ] {
            assert_eq!(v.eval(s), None);
        }
        assert_eq!(v.literal_width("4'hf + 1"), None);
        v.vhdl = true;
        assert_eq!(v.width("unsigned((N+2)*2-1 DOWNTO 0)"), Some(12));
        assert_eq!(v.width("std_logic_vector(0 to 7)"), Some(8));
        assert_eq!(v.width("bit_vector(0 downto 7)"), None);
    }
}
