//! Integral SystemVerilog expressions. Determine natural widths bottom-up,
//! then propagate context into non-self-determined operands before computing.
mod parser;
use super::Env;
pub use hdl_value::{BitVector, Error, Logic, Result, MAX_BITS};
use std::collections::BTreeMap;
use BitVector as V;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shape {
    pub width: usize,
    pub signed: bool,
}
impl Shape {
    pub const INT: Self = Self {
        width: 32,
        signed: true,
    };
    fn unsigned(width: usize) -> Self {
        Self {
            width,
            signed: false,
        }
    }
    fn common(self, other: Self) -> Self {
        Self {
            width: self.width.max(other.width),
            signed: self.signed && other.signed,
        }
    }
}

/// A pure single-expression function with explicit integral input and return types.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Function {
    pub inputs: Vec<(String, Shape)>,
    pub result: Shape,
    pub body: String,
    pub two_state: bool,
}

#[derive(Default, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Constants {
    pub vectors: BTreeMap<String, V>,
    pub functions: BTreeMap<String, Function>,
}
impl Constants {
    pub(crate) fn generate(
        &self,
        text: &str,
        names: &Env,
        bindings: &Env,
        test: bool,
    ) -> Option<i64> {
        let locals = bindings
            .iter()
            .map(|(k, v)| Ok((k.clone(), V::from_int(*v, 32, true)?)))
            .collect::<Result<BTreeMap<_, _>>>()
            .ok()?;
        let v = parser::parse(text, self, names, &locals, &mut Budget::default(), 0)
            .ok()?
            .eval()
            .ok()?;
        if test {
            v.unary("|").ok()?.to_i64()
        } else {
            v.to_i64()
        }
    }

    pub fn eval(&self, text: &str, names: &Env, target: Option<Shape>) -> Result<V> {
        let mut budget = Budget::default();
        let expr = parser::parse(text, self, names, &BTreeMap::new(), &mut budget, 0)?;
        expr.assign(target)
    }
}

struct Budget {
    nodes: usize,
    bits: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            nodes: 256,
            bits: MAX_BITS * 16,
        }
    }
}
impl Budget {
    fn spend(&mut self, width: usize) -> Result<()> {
        self.nodes = self.nodes.checked_sub(1).ok_or(Error::Limit)?;
        self.bits = self.bits.checked_sub(width).ok_or(Error::Limit)?;
        Ok(())
    }
}
struct Expr<'a> {
    ty: Shape,
    kind: Kind<'a>,
    depth: u8,
}
enum Kind<'a> {
    Value(V),
    Fill(Logic),
    Missing,
    Unary(&'a str, Box<Expr<'a>>),
    Binary(&'a str, Box<Expr<'a>>, Box<Expr<'a>>),
    Conditional(Box<Expr<'a>>, Box<Expr<'a>>, Box<Expr<'a>>),
}
fn compare(op: &str) -> bool {
    matches!(op, "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=")
}
fn independent_rhs(op: &str) -> bool {
    matches!(op, "<<" | ">>" | "<<<" | ">>>" | "**")
}
impl<'a> Expr<'a> {
    fn value(v: V) -> Self {
        Self {
            ty: Shape {
                width: v.width(),
                signed: v.signed(),
            },
            kind: Kind::Value(v),
            depth: 1,
        }
    }
    fn new(kind: Kind<'a>, budget: &mut Budget) -> Result<Self> {
        let bit = Shape::unsigned(1);
        let (ty, depth) = match &kind {
            Kind::Unary(op, a) => (
                if matches!(*op, "+" | "-" | "~") {
                    a.ty
                } else {
                    bit
                },
                a.depth + 1,
            ),
            Kind::Binary(op, a, b) => {
                let ty = if compare(op) || matches!(*op, "&&" | "||") {
                    bit
                } else if independent_rhs(op) {
                    a.ty
                } else {
                    a.ty.common(b.ty)
                };
                (ty, a.depth.max(b.depth) + 1)
            }
            Kind::Conditional(c, a, b) => {
                (a.ty.common(b.ty), c.depth.max(a.depth).max(b.depth) + 1)
            }
            Kind::Fill(_) => (bit, 1),
            Kind::Missing => (Shape::INT, 1),
            Kind::Value(v) => return Ok(Self::value(v.clone())),
        };
        if depth > 40 {
            return Err(Error::Limit);
        }
        budget.spend(ty.width)?;
        Ok(Self { ty, kind, depth })
    }
    fn assign(&self, target: Option<Shape>) -> Result<V> {
        let Some(t) = target else { return self.eval() };
        let ctx = Shape {
            width: self.ty.width.max(t.width),
            signed: self.ty.signed,
        };
        self.compute(ctx)?.resize(t.width, t.signed)
    }
    fn eval(&self) -> Result<V> {
        self.compute(self.ty)
    }
    fn compute(&self, ctx: Shape) -> Result<V> {
        let value = match &self.kind {
            Kind::Value(v) => v.clone(),
            Kind::Missing => return Err(Error::Unresolved),
            Kind::Fill(bit) => return V::fill(*bit, ctx.width, ctx.signed),
            Kind::Unary(op, a) if matches!(*op, "+" | "-" | "~") => {
                return a.compute(ctx)?.unary(op)
            }
            Kind::Unary(op, a) => a.eval()?.unary(op)?,
            Kind::Binary(op, a, b) if matches!(*op, "&&" | "||") => {
                let lhs = a.eval()?;
                if matches!((*op, lhs.truth()), ("&&", Logic::Zero) | ("||", Logic::One)) {
                    lhs.unary("|")?
                } else {
                    lhs.binary(op, &b.eval()?)?
                }
            }
            Kind::Binary(op, a, b) if compare(op) => {
                let ty = a.ty.common(b.ty);
                a.compute(ty)?.binary(op, &b.compute(ty)?)?
            }
            Kind::Binary(op, a, b) => {
                let lhs = a.compute(ctx)?;
                let rhs = if independent_rhs(op) {
                    b.eval()?
                } else {
                    b.compute(ctx)?
                };
                return lhs.binary(op, &rhs);
            }
            Kind::Conditional(c, a, b) => {
                return match c.eval()?.truth() {
                    Logic::Zero => b.compute(ctx),
                    Logic::One => a.compute(ctx),
                    _ => a.compute(ctx)?.merge(&b.compute(ctx)?),
                }
            }
        };
        value
            .with_signedness(ctx.signed)
            .resize(ctx.width, ctx.signed)
    }
}
