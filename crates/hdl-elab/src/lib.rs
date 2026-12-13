//! Static integral expressions and bounded generate branches. The integer adapter
//! only projects known SV values that fit in i64. VHDL keeps checked arithmetic.
use std::collections::BTreeMap;
pub mod generate;
pub mod specialization;
pub mod sv;

pub fn key(name: &str, vhdl: bool) -> String {
    if vhdl {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    }
}

pub type Env = BTreeMap<String, i64>;

pub fn eval(text: &str, names: &Env, vhdl: bool) -> Option<i64> {
    if !vhdl {
        return sv::Constants::default()
            .eval(text, names, None)
            .ok()?
            .to_i64();
    }
    if text.len() > 1024 || text.contains("--") || text.contains("++") {
        return None;
    }
    let mut p = VhdlParser { rest: text, names };
    let n = p.expr(0, 0)?;
    p.rest.trim().is_empty().then_some(n)?
}

struct VhdlParser<'a> {
    rest: &'a str,
    names: &'a Env,
}

fn binary(op: &str, a: i64, b: i64) -> Option<i64> {
    let n = match op {
        "+" => a.checked_add(b)?,
        "-" => a.checked_sub(b)?,
        "*" => a.checked_mul(b)?,
        "/" => a.checked_div(b)?,
        "%" | "rem" => a.checked_rem(b)?,
        "mod" => {
            let r = a.checked_rem(b)?;
            if r != 0 && (r < 0) != (b < 0) {
                r.checked_add(b)?
            } else {
                r
            }
        }
        "**" => a.checked_pow(b.try_into().ok()?)?,
        "<<" | "sll" => (0..32).contains(&b).then(|| a.checked_mul(1i64 << b))??,
        ">>" | "srl" if a >= 0 && (0..32).contains(&b) => a >> b,
        "&" => a & b,
        "|" => a | b,
        "^" | "xor" => a ^ b,
        "&&" | "and" => i64::from(a != 0 && b != 0),
        "||" | "or" => i64::from(a != 0 || b != 0),
        "==" | "=" => i64::from(a == b),
        "!=" | "/=" => i64::from(a != b),
        "<" => i64::from(a < b),
        "<=" => i64::from(a <= b),
        ">" => i64::from(a > b),
        ">=" => i64::from(a >= b),
        _ => return None,
    };
    i32::try_from(n).ok().map(i64::from)
}

impl VhdlParser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn atom(&mut self, d: u8) -> Option<Option<i64>> {
        if d > 40 {
            return None;
        }
        if self.eat("(") {
            let v = self.expr(0, d + 1)?;
            return self.eat(")").then_some(v);
        }
        for op in ["+", "-", "!", "~"] {
            if self.eat(op) {
                return Some(self.atom(d + 1)?.and_then(|n| match op {
                    "-" => n.checked_neg(),
                    "!" => Some(i64::from(n == 0)),
                    "~" => Some(!n),
                    _ => Some(n),
                }));
            }
        }
        let n = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '$' | '\''))
            .unwrap_or(self.rest.len());
        if n == 0 {
            return None;
        }
        let (word, rest) = self.rest.split_at(n);
        self.rest = rest;
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(word.replace('_', "").parse::<i32>().ok().map(i64::from));
        }
        let name = key(word, true);
        match name.as_str() {
            "true" => return Some(Some(1)),
            "false" => return Some(Some(0)),
            "not" => return Some(self.atom(d + 1)?.map(|x| i64::from(x == 0))),
            _ => (),
        }
        Some(self.names.get(&name).copied())
    }
    fn expr(&mut self, min: u8, d: u8) -> Option<Option<i64>> {
        let mut left = self.atom(d)?;
        loop {
            self.rest = self.rest.trim_start();
            let ops = [
                ("||", 1),
                ("&&", 2),
                ("or", 1),
                ("and", 2),
                ("xor", 4),
                ("|", 3),
                ("^", 4),
                ("&", 5),
                ("==", 6),
                ("!=", 6),
                ("/=", 6),
                ("=", 6),
                ("<=", 7),
                (">=", 7),
                ("<<", 8),
                (">>", 8),
                ("sll", 8),
                ("srl", 8),
                ("<", 7),
                (">", 7),
                ("+", 9),
                ("-", 9),
                ("**", 11),
                ("*", 10),
                ("/", 10),
                ("%", 10),
                ("rem", 10),
                ("mod", 10),
            ];
            let Some((op, prec)) = ops.into_iter().find(|(op, _)| {
                let word = op.as_bytes()[0].is_ascii_alphabetic();
                self.rest
                    .get(..op.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(op))
                    && (!word
                        || !self.rest[op.len()..]
                            .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
            }) else {
                break;
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[op.len()..];
            let right = self.expr(if op == "**" { prec } else { prec + 1 }, d + 1)?;
            left = left.zip(right).and_then(|(a, b)| binary(op, a, b));
        }
        if min == 0 && self.eat("?") {
            let yes = self.expr(0, d + 1)?;
            if !self.eat(":") {
                return None;
            }
            let no = self.expr(0, d + 1)?;
            left = left.and_then(|n| if n != 0 { yes } else { no });
        }
        Some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constants() {
        let e = Env::from([("w".into(), 8)]);
        for (s, n) in [
            ("1<<64", 0),
            ("2147483647+1", -2147483648),
            ("2**999999", 0),
            ("8'hff", 255),
            ("8'shff", -1),
            ("4'b0111 + 3'o5", 12),
            ("$clog2(w+1)", 4),
            ("w>=4 && w<12 ? 1<<3 : X", 8),
            ("1+2*3**2", 19),
            ("0?1/0:5", 5),
        ] {
            assert_eq!(eval(s, &e, false), Some(n), "{s}");
        }
        assert_eq!(eval("W mod 3 = 2 AND W > 0", &e, true), Some(1));
        for s in ["3'bx10", "1/0", "x", "1=0", "é"] {
            assert_eq!(eval(s, &e, false), None, "{s}");
        }
    }
}
