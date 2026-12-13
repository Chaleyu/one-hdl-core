use super::*;

pub(super) fn parse<'a>(
    text: &'a str,
    constants: &Constants,
    names: &Env,
    locals: &BTreeMap<String, V>,
    budget: &mut Budget,
    depth: u8,
) -> Result<Expr<'a>> {
    if text.len() > 8192 || depth > 40 {
        return Err(Error::Limit);
    }
    if text.contains("++") || text.contains("--") {
        return Err(Error::Syntax);
    }
    let mut p = Parser {
        rest: text,
        constants,
        names,
        locals,
        budget,
    };
    let e = p.expr(0, depth)?;
    if !p.rest.trim().is_empty() {
        return Err(Error::Syntax);
    }
    Ok(e)
}
struct Parser<'a, 'b> {
    rest: &'a str,
    constants: &'b Constants,
    names: &'b Env,
    locals: &'b BTreeMap<String, V>,
    budget: &'b mut Budget,
}
const OPS: &[(&str, u8)] = &[
    ("||", 1),
    ("&&", 2),
    ("|", 3),
    ("^~", 4),
    ("~^", 4),
    ("^", 4),
    ("&", 5),
    ("===", 6),
    ("!==", 6),
    ("==", 6),
    ("!=", 6),
    ("<=", 7),
    (">=", 7),
    ("<<<", 8),
    (">>>", 8),
    ("<<", 8),
    (">>", 8),
    ("<", 7),
    (">", 7),
    ("+", 9),
    ("-", 9),
    ("**", 11),
    ("*", 10),
    ("/", 10),
    ("%", 10),
];
impl<'a> Parser<'a, '_> {
    fn eat(&mut self, s: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(s) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn require(&mut self, s: &str) -> Result<()> {
        self.eat(s).then_some(()).ok_or(Error::Syntax)
    }
    fn expr(&mut self, min: u8, d: u8) -> Result<Expr<'a>> {
        if d > 40 {
            return Err(Error::Limit);
        }
        let mut left = self.atom(d)?;
        loop {
            self.rest = self.rest.trim_start();
            let Some(&(op, prec)) = OPS.iter().find(|(op, _)| self.rest.starts_with(op)) else {
                break;
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[op.len()..];
            let right = self.expr(prec + 1, d + 1)?;
            left = Expr::new(
                Kind::Binary(op, Box::new(left), Box::new(right)),
                self.budget,
            )?;
        }
        if min == 0 && self.eat("?") {
            let yes = self.expr(0, d + 1)?;
            self.require(":")?;
            let no = self.expr(0, d + 1)?;
            left = Expr::new(
                Kind::Conditional(Box::new(left), Box::new(yes), Box::new(no)),
                self.budget,
            )?;
        }
        Ok(left)
    }
    fn atom(&mut self, d: u8) -> Result<Expr<'a>> {
        if d > 40 {
            return Err(Error::Limit);
        }
        self.budget.spend(1)?;
        for op in ["~&", "~|", "~^", "^~", "+", "-", "!", "~", "&", "|", "^"] {
            if self.eat(op) {
                let e = self.atom(d + 1)?;
                return Expr::new(Kind::Unary(op, Box::new(e)), self.budget);
            }
        }
        let mut e = if self.eat("(") {
            let inner = self.expr(0, d + 1)?;
            self.require(")")?;
            inner
        } else if self.eat("{") {
            Expr::value(self.concat(d + 1)?)
        } else {
            self.primary(d)?
        };
        while self.eat("[") {
            let high = index(&self.expr(0, d + 1)?)?;
            let low = if self.eat(":") {
                index(&self.expr(0, d + 1)?)?
            } else {
                high
            };
            self.require("]")?;
            let width = high
                .checked_sub(low)
                .and_then(|n| n.checked_add(1))
                .ok_or(Error::InvalidRange)?;
            self.budget.spend(width)?;
            e = Expr::value(e.eval()?.slice(low, width)?);
        }
        Ok(e)
    }
    fn concat(&mut self, d: u8) -> Result<V> {
        let first = self.expr(0, d)?;
        if self.eat("{") {
            let n = index(&first)?;
            let body = self.concat(d + 1)?;
            self.require("}")?;
            self.budget
                .spend(n.checked_mul(body.width()).ok_or(Error::Limit)?)?;
            return body.repeat(n);
        }
        let mut parts = vec![first.eval()?];
        while self.eat(",") {
            parts.push(self.expr(0, d)?.eval()?)
        }
        self.require("}")?;
        V::concat(&parts)
    }
    fn primary(&mut self, d: u8) -> Result<Expr<'a>> {
        let mut len = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'\''))
            .count();
        if len == 0 {
            return Err(Error::Syntax);
        }
        // A '?' in based digits is Z. Elsewhere it starts a conditional.
        if self.rest[..len].contains('\'') && len > 2 {
            len += self.rest[len..]
                .bytes()
                .take_while(|c| {
                    matches!(c, b'?' | b'_' | b'x' | b'X' | b'z' | b'Z') || c.is_ascii_hexdigit()
                })
                .count();
        }
        let (word, rest) = self.rest.split_at(len);
        self.rest = rest;
        let bit = match word {
            "'0" => Some(Logic::Zero),
            "'1" => Some(Logic::One),
            "'x" | "'X" => Some(Logic::X),
            "'z" | "'Z" => Some(Logic::Z),
            _ => None,
        };
        if let Some(b) = bit {
            return Expr::new(Kind::Fill(b), self.budget);
        }
        let v = if word.starts_with(|c: char| c.is_ascii_digit() || c == '\'') {
            if let Some(size) = word.strip_suffix('\'') {
                self.require("(")?;
                let ty = self.expr(0, d + 1)?;
                self.require(")")?;
                let width = size.parse().map_err(|_| Error::InvalidRange)?;
                let target = Shape {
                    width,
                    signed: ty.ty.signed,
                };
                return ty.assign(Some(target)).map(Expr::value);
            }
            V::literal(word)?
        } else if self.eat("(") {
            if word == "$bits" {
                if let Some(bits) = self.type_bits(d + 1)? {
                    self.require(")")?;
                    return Ok(Expr::value(V::from_int(bits, 32, true)?));
                }
            }
            let mut args = Vec::new();
            if !self.eat(")") {
                loop {
                    args.push(self.expr(0, d + 1)?);
                    if self.eat(")") {
                        break;
                    }
                    self.require(",")?;
                }
            }
            self.call(word, &args, d + 1)?
        } else if let Some(v) = self
            .locals
            .get(word)
            .or_else(|| self.constants.vectors.get(word))
        {
            v.clone()
        } else if let Some(n) = self.names.get(word) {
            V::from_int(*n, if i32::try_from(*n).is_ok() { 32 } else { 64 }, true)?
        } else {
            return Expr::new(Kind::Missing, self.budget);
        };
        self.budget.spend(v.width())?;
        Ok(Expr::value(v))
    }
    // Primitive integral types are unambiguous keywords. Keep unknown names
    // on the expression path so a missing symbol cannot invent a width.
    fn type_bits(&mut self, d: u8) -> Result<Option<usize>> {
        let mut iter = self
            .rest
            .split(|c: char| c.is_whitespace() || matches!(c, '[' | ')'))
            .filter(|s| !s.is_empty());
        let Some(base) = iter.next() else {
            return Ok(None);
        };
        let mut bits: usize = match base {
            "logic" | "bit" | "reg" => 1,
            "byte" => 8,
            "shortint" => 16,
            "int" | "integer" => 32,
            "longint" | "time" => 64,
            _ => return Ok(None),
        };
        self.require(base)?;
        if let Some(sign @ ("unsigned" | "signed")) = iter.next() {
            self.require(sign)?;
        }
        while self.eat("[") {
            let a = self.expr(0, d)?.eval()?.to_i64().ok_or(Error::Unresolved)?;
            self.require(":")?;
            let b = self.expr(0, d)?.eval()?.to_i64().ok_or(Error::Unresolved)?;
            self.require("]")?;
            let dim = usize::try_from(a.abs_diff(b))
                .ok()
                .and_then(|n| n.checked_add(1))
                .ok_or(Error::Limit)?;
            bits = bits
                .checked_mul(dim)
                .filter(|&w| w <= MAX_BITS)
                .ok_or(Error::Limit)?;
        }
        Ok(Some(bits))
    }
    fn call(&mut self, word: &str, args: &[Expr<'_>], d: u8) -> Result<V> {
        if let Some(f) = self.constants.functions.get(word) {
            if f.inputs.len() != args.len() {
                return Err(Error::Syntax);
            }
            let convert = |v: V| if f.two_state { v.two_state() } else { v };
            let mut locals = BTreeMap::new();
            for ((name, ty), arg) in f.inputs.iter().zip(args) {
                locals.insert(name.clone(), convert(arg.assign(Some(*ty))?));
            }
            return parse(&f.body, self.constants, self.names, &locals, self.budget, d)?
                .assign(Some(f.result))
                .map(convert);
        }
        let [arg] = args else {
            return Err(Error::Unsupported);
        };
        let value = arg.eval()?;
        let width = value.width();
        match word {
            "$clog2" => value.clog2(),
            "$signed" | "signed'" => Ok(value.with_signedness(true)),
            "$unsigned" | "unsigned'" => Ok(value.with_signedness(false)),
            "$bits" | "$size" => V::from_int(width, 32, true),
            "$left" | "$high" => V::from_int(width - 1, 32, true),
            "$right" | "$low" => V::from_int(0, 32, true),
            "$isunknown" => V::from_int(u8::from(!value.is_known()), 1, false),
            "$countones" => V::from_int(value.count_ones(), 32, true),
            "byte'" | "shortint'" | "int'" | "longint'" | "integer'" | "bit'" | "logic'" => {
                let w = match word {
                    "byte'" => 8,
                    "shortint'" => 16,
                    "longint'" => 64,
                    "bit'" | "logic'" => 1,
                    _ => 32,
                };
                let v = arg.assign(Some(Shape {
                    width: w,
                    signed: w != 1,
                }))?;
                Ok(if matches!(word, "logic'" | "integer'") {
                    v
                } else {
                    v.two_state()
                })
            }
            _ => Err(Error::Unsupported),
        }
    }
}
fn index(expr: &Expr<'_>) -> Result<usize> {
    expr.eval()?
        .to_i64()
        .ok_or(Error::Unresolved)?
        .try_into()
        .map_err(|_| Error::InvalidRange)
}
