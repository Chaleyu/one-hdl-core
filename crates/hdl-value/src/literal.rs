use super::*;

impl BitVector {
    /// Parse a sized or unsized integer. Unbased fills require the expression context.
    pub fn literal(text: &str) -> Result<Self> {
        if text.len() > MAX_BITS * 2 {
            return Err(Error::Limit);
        }
        let s = text.replace('_', "").to_ascii_lowercase();
        let Some((size, data)) = s.split_once('\'') else {
            if !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(Error::Syntax);
            }
            let n = BigUint::parse_bytes(s.as_bytes(), 10).ok_or(Error::Syntax)?;
            // Match Slang's default unsized decimal integer mode.
            return Self::from_int(n, 32, true);
        };
        let explicit = if size.is_empty() {
            None
        } else {
            Some(check_width(size.parse().map_err(|_| Error::InvalidRange)?)?)
        };
        let signed = data.starts_with('s');
        let data = data.strip_prefix('s').unwrap_or(data);
        let (base, digits) = data.split_at_checked(1).ok_or(Error::Syntax)?;
        let first = digits.as_bytes().first().ok_or(Error::Syntax)?;
        let stride = match base {
            "h" => 4,
            "b" => 1,
            "o" => 3,
            "d" => {
                if let Some(bit) = unknown(digits) {
                    return Self::fill(bit, explicit.unwrap_or(32), signed);
                }
                if !digits.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(Error::Syntax);
                }
                let n = BigUint::parse_bytes(digits.as_bytes(), 10).ok_or(Error::Syntax)?;
                let width = explicit.unwrap_or((n.bits() as usize).max(32));
                return Self::from_int(n, width, signed);
            }
            _ => return Err(Error::Syntax),
        };
        let used = digits.len() * stride;
        let width = check_width(explicit.unwrap_or(used.max(32)))?;
        let mut v = Self::fill(Logic::Zero, width, signed)?;
        for (i, c) in digits.chars().rev().enumerate() {
            let n = match c {
                'x' | 'z' | '?' => 0,
                _ => c.to_digit(1 << stride).ok_or(Error::Syntax)?,
            };
            for j in 0..stride {
                let k = i * stride + j;
                if k >= width {
                    break;
                }
                match c {
                    'x' => v.x.set_bit(k as u64, true),
                    'z' | '?' => v.z.set_bit(k as u64, true),
                    _ if n & (1 << j) != 0 => v.ones.set_bit(k as u64, true),
                    _ => (),
                }
            }
        }
        if used < width {
            let pad = mask(width) ^ mask(used);
            match first {
                b'x' => v.x |= pad,
                b'z' | b'?' => v.z |= pad,
                _ => (),
            }
        }
        Ok(v)
    }
}
fn unknown(digits: &str) -> Option<Logic> {
    match digits {
        "x" => Some(Logic::X),
        "z" | "?" => Some(Logic::Z),
        _ => None,
    }
}
