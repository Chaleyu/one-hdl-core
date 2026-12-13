use super::*;

impl BitVector {
    pub fn truth(&self) -> Logic {
        if !self.ones.is_zero() {
            Logic::One
        } else if self.is_known() {
            Logic::Zero
        } else {
            Logic::X
        }
    }
    fn unknown(&self) -> BigUint {
        &self.x | &self.z
    }
    fn zeros(&self) -> BigUint {
        mask(self.width) ^ (&self.ones | self.unknown())
    }
    fn logic(value: Logic) -> Result<Self> {
        Self::fill(value, 1, false)
    }
    fn boolean(value: bool) -> Result<Self> {
        Self::from_int(u8::from(value), 1, false)
    }
    fn invert(&self) -> Self {
        Self::packed(
            self.width,
            self.signed,
            self.zeros(),
            self.unknown(),
            BigUint::ZERO,
        )
    }
    pub fn count_ones(&self) -> u64 {
        self.ones.count_ones()
    }
    pub fn clog2(&self) -> Result<Self> {
        // The unsigned two-state argument drops X and Z bits.

        let count = if self.ones.is_zero() {
            0
        } else {
            (&self.ones - 1u8).bits()
        };
        Self::from_int(count, 32, true)
    }
    pub fn unary(&self, op: &str) -> Result<Self> {
        match op {
            "+" => Ok(self.clone()),
            "-" => match self.integer() {
                Some(n) => Self::from_int(-n, self.width, self.signed),
                None => Self::fill(Logic::X, self.width, self.signed),
            },
            "~" => Ok(self.invert()),
            "!" => Ok(Self::logic(self.truth())?.invert()),
            "|" => Self::logic(self.truth()),
            "&" => Ok(Self::logic(self.invert().truth())?.invert()),
            "^" if self.is_known() => Self::boolean(self.ones.count_ones() % 2 == 1),
            "^" => Self::logic(Logic::X),
            "~&" | "~|" | "~^" => Ok(self.unary(&op[1..])?.invert()),
            "^~" => self.unary("~^"),
            _ => Err(Error::Unsupported),
        }
    }
    /// Convert both operands to their common expression type before extending.
    fn pair(&self, rhs: &Self) -> Result<(Self, Self)> {
        let width = self.width.max(rhs.width);
        let signed = self.signed && rhs.signed;
        let convert = |v: &Self| v.clone().with_signedness(signed).resize(width, signed);
        Ok((convert(self)?, convert(rhs)?))
    }
    pub fn merge(&self, rhs: &Self) -> Result<Self> {
        let (a, b) = self.pair(rhs)?;
        // Slang preserves identical branches, including Z. When merging
        // distinct branches only matching known zeroes and ones survive.
        if a == b {
            return Ok(a);
        }
        let ones = &a.ones & &b.ones;
        let x = mask(a.width) ^ (&ones | (a.zeros() & b.zeros()));
        Ok(Self::packed(a.width, a.signed, ones, x, BigUint::ZERO))
    }
    fn shift(&self, op: &str, rhs: &Self) -> Result<Self> {
        if !rhs.is_known() {
            return Self::fill(Logic::X, self.width, self.signed);
        }
        let n = rhs.ones.to_usize().unwrap_or(self.width).min(self.width);
        let shift = |p: &BigUint| match op {
            "<<" | "<<<" => p << n,
            ">>>" if self.signed && p.bit((self.width - 1) as u64) => {
                (p >> n) | (mask(self.width) ^ mask(self.width - n))
            }
            _ => p >> n,
        };
        Ok(Self::packed(
            self.width,
            self.signed,
            shift(&self.ones),
            shift(&self.x),
            shift(&self.z),
        ))
    }
    fn power(&self, rhs: &Self) -> Result<Self> {
        let (Some(base), Some(exp)) = (self.integer(), rhs.integer()) else {
            return Self::fill(Logic::X, self.width, self.signed);
        };
        if exp.sign() == Sign::Minus {
            if base.is_zero() {
                return Self::fill(Logic::X, self.width, self.signed);
            }
            let result = if base.magnitude().is_one() {
                if base.sign() == Sign::Minus && exp.bit(0) {
                    -1
                } else {
                    1
                }
            } else {
                0
            };
            return Self::from_int(result, self.width, self.signed);
        }
        // Bound work even for very wide exponent literals. Never materialize base ** exp.
        if exp.bits() > 64 || self.width > 8192 {
            return Err(Error::Limit);
        }
        let n = self
            .ones
            .modpow(exp.magnitude(), &(BigUint::one() << self.width));
        Self::from_int(n, self.width, self.signed)
    }
    pub fn binary(&self, op: &str, rhs: &Self) -> Result<Self> {
        match op {
            "<<" | ">>" | "<<<" | ">>>" => return self.shift(op, rhs),
            "**" => return self.power(rhs),
            "&&" | "||" => {
                return Self::logic(self.truth())?.binary(&op[..1], &Self::logic(rhs.truth())?)
            }
            _ => (),
        }
        let (a, b) = self.pair(rhs)?;
        let (width, signed) = (a.width, a.signed);
        let m = mask(width);
        let unknown = a.unknown() | b.unknown();
        match op {
            "&" | "|" | "^" | "^~" | "~^" => {
                let (ones, x) = match op {
                    "&" => (&a.ones & &b.ones, &unknown & (&m ^ (a.zeros() | b.zeros()))),
                    "|" => (&a.ones | &b.ones, &unknown & (&m ^ (&a.ones | &b.ones))),
                    _ => ((&a.ones ^ &b.ones) & (&m ^ &unknown), unknown),
                };
                let v = Self::packed(width, signed, ones, x, BigUint::ZERO);
                Ok(if op.len() == 2 { v.invert() } else { v })
            }
            "===" | "!==" => Self::boolean((a == b) == (op == "===")),
            "==" | "!=" => {
                if !((&a.ones ^ &b.ones) & (&m ^ &unknown)).is_zero() {
                    Self::boolean(op == "!=")
                } else if !unknown.is_zero() {
                    Self::logic(Logic::X)
                } else {
                    Self::boolean(op == "==")
                }
            }
            "<" | ">" | "<=" | ">=" if !unknown.is_zero() => Self::logic(Logic::X),
            "+" | "-" | "*" | "/" | "%" if !unknown.is_zero() => {
                Self::fill(Logic::X, width, signed)
            }
            _ => {
                let a = a.integer().ok_or(Error::Unsupported)?;
                let b = b.integer().ok_or(Error::Unsupported)?;
                let n = match op {
                    "<" => return Self::boolean(a < b),
                    ">" => return Self::boolean(a > b),
                    "<=" => return Self::boolean(a <= b),
                    ">=" => return Self::boolean(a >= b),
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" | "%" if b.is_zero() => return Self::fill(Logic::X, width, signed),
                    "/" => a / b,
                    "%" => a % b,
                    _ => return Err(Error::Unsupported),
                };
                Self::from_int(n, width, signed)
            }
        }
    }
}
