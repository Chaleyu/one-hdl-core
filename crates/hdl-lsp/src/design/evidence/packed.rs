use super::*;
use hdl_elab::sv::BitVector;
use hdl_tools::evidence::slang::{Parameter, Shape};

fn decode(param: &Parameter) -> Option<BitVector> {
    let shape = param.shape.as_ref()?;
    if !shape.unpacked.is_empty() {
        return None;
    }
    let width = usize::try_from(shape.bits).ok()?;

    if let Some(n) = param.number {
        let value = BitVector::from_int(n, width, shape.signed?).ok()?;
        return (value.to_i64() == Some(n)).then_some(value);
    }
    let raw = param.literal.as_deref()?;
    let (negative, raw) = raw.strip_prefix('-').map_or((false, raw), |s| (true, s));
    let (size, _) = raw.split_once('\'')?;
    if size.parse::<usize>().ok()? != width {
        return None;
    }
    let value = BitVector::literal(raw).ok()?;
    let signed = shape.signed.unwrap_or(value.signed());
    let value = if negative {
        value.unary("-").ok()?
    } else {
        value
    };
    Some(value.with_signedness(signed))
}

fn describe(v: &BitVector) -> Value {
    let digits = v.binary_digits();
    let mut out = json!({"bits":v.width(),"signed":v.signed()});
    if digits.len() <= 512 {
        out["binary"] = json!(digits);
    } else {
        out["binarySha256"] = json!(format!("{:x}", Sha256::digest(digits)));
    }
    out
}

impl Comparison {
    pub(super) fn parameter(&mut self, inst: &hdl_trace::Instance, name: &str, p: &Parameter) {
        let key = json!([inst.path, name]);
        let local = inst.constants.vectors.get(name);
        let external = decode(p);
        if let Some((l, v)) = inst.values.get(name).zip(p.number) {
            self.record("parameter", key.clone(), json!(l), json!(v), Some(*l == v));
            if *l != v || p.shape.is_none() {
                return;
            }
            if p.shape.as_ref().is_some_and(|s| s.signed.is_none()) {
                let bits = local.map(BitVector::width);
                let exported = p.shape.as_ref().map(|s| s.bits);
                self.record(
                    "parameterWidth",
                    key,
                    json!(bits),
                    json!(exported),
                    bits.zip(exported).map(|(a, b)| a as i64 == b),
                );
                return;
            }
        }
        let equal = local.zip(external.as_ref()).map(|(l, v)| l == v);
        self.record(
            "packedParameter",
            key,
            json!(local.map(describe)),
            json!(external.as_ref().map(describe)),
            equal,
        );
    }

    pub(super) fn fields(&mut self, path: &str, ty: Option<&hdl_types::Layout>, shape: &Shape) {
        if shape.fields.is_empty() {
            return;
        }
        for (i, f) in shape.fields.iter().enumerate() {
            let member = ty.and_then(|t| t.members.get(i));
            let name = format!("{path}.{}", f.name);
            let equal = member.and_then(|m| {
                if m.name != f.name
                    || m.layout.bits != f.shape.bits
                    || f.shape.signed.is_some_and(|s| s != m.layout.signed)
                {
                    return Some(false);
                }
                m.lsb.zip(f.lsb).map(|(a, b)| a == b)
            });
            self.record(
                "field",
                json!(name),
                json!(member.map(|m| (&m.name, m.layout.bits, m.lsb, m.layout.signed))),
                json!([f.name, f.shape.bits, f.lsb, f.shape.signed]),
                equal,
            );
            self.fields(
                &name,
                member.filter(|m| m.name == f.name).map(|m| &m.layout),
                &f.shape,
            );
        }
    }
}
