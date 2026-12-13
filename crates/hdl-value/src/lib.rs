//! Bounded, arbitrary-width, packed four-state integral values.
//! Unknown HDL bits are data. Failure to evaluate an expression is a separate error.
use num_bigint::{BigInt, BigUint, Sign};
use num_traits::{One, ToPrimitive, Zero};
mod literal;
mod ops;

pub const MAX_BITS: usize = 65_536;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Syntax,
    Unsupported,
    Unresolved,
    InvalidRange,
    Limit,
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logic {
    Zero,
    One,
    X,
    Z,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BitVector {
    width: usize,
    signed: bool,
    ones: BigUint,
    x: BigUint,
    z: BigUint,
}

fn check_width(width: usize) -> Result<usize> {
    match width {
        0 => Err(Error::InvalidRange),
        1..=MAX_BITS => Ok(width),
        _ => Err(Error::Limit),
    }
}
fn mask(width: usize) -> BigUint {
    (BigUint::one() << width) - 1u8
}

impl BitVector {
    fn packed(width: usize, signed: bool, ones: BigUint, x: BigUint, z: BigUint) -> Self {
        debug_assert!((1..=MAX_BITS).contains(&width));
        let m = mask(width);
        debug_assert!((&ones & (&x | &z)).is_zero() && (&x & &z).is_zero());
        Self {
            width,
            signed,
            ones: ones & &m,
            x: x & &m,
            z: z & m,
        }
    }
    pub fn from_int(value: impl Into<BigInt>, width: usize, signed: bool) -> Result<Self> {
        check_width(width)?;
        let n = value.into() & BigInt::from(mask(width));
        Ok(Self {
            width,
            signed,
            ones: n.into_parts().1,
            x: BigUint::ZERO,
            z: BigUint::ZERO,
        })
    }
    pub fn fill(bit: Logic, width: usize, signed: bool) -> Result<Self> {
        check_width(width)?;
        let plane = |state| {
            if bit == state {
                mask(width)
            } else {
                BigUint::ZERO
            }
        };
        Ok(Self {
            width,
            signed,
            ones: plane(Logic::One),
            x: plane(Logic::X),
            z: plane(Logic::Z),
        })
    }
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn signed(&self) -> bool {
        self.signed
    }
    pub fn is_known(&self) -> bool {
        self.x.is_zero() && self.z.is_zero()
    }
    pub fn integer(&self) -> Option<BigInt> {
        if !self.is_known() {
            return None;
        }
        let n = BigInt::from(self.ones.clone());
        Some(if self.signed && self.ones.bit((self.width - 1) as u64) {
            n - (BigInt::one() << self.width)
        } else {
            n
        })
    }
    pub fn to_i64(&self) -> Option<i64> {
        self.integer()?.to_i64()
    }
    pub fn bit(&self, index: usize) -> Logic {
        let i = index as u64;
        if index >= self.width || self.x.bit(i) {
            Logic::X
        } else if self.z.bit(i) {
            Logic::Z
        } else if self.ones.bit(i) {
            Logic::One
        } else {
            Logic::Zero
        }
    }
    pub fn binary_digits(&self) -> String {
        (0..self.width)
            .rev()
            .map(|i| match self.bit(i) {
                Logic::Zero => '0',
                Logic::One => '1',
                Logic::X => 'x',
                Logic::Z => 'z',
            })
            .collect()
    }
    pub fn with_signedness(mut self, signed: bool) -> Self {
        self.signed = signed;
        self
    }
    /// Assignment conversion extends according to the source sign before retagging.
    pub fn resize(&self, width: usize, signed: bool) -> Result<Self> {
        check_width(width)?;
        let extend = |plane: &BigUint| {
            if width > self.width && self.signed && plane.bit((self.width - 1) as u64) {
                plane | (mask(width) ^ mask(self.width))
            } else {
                plane.clone()
            }
        };
        Ok(Self::packed(
            width,
            signed,
            extend(&self.ones),
            extend(&self.x),
            extend(&self.z),
        ))
    }
    pub fn two_state(mut self) -> Self {
        self.x = BigUint::ZERO;
        self.z = BigUint::ZERO;
        self
    }
    pub fn slice(&self, low: usize, width: usize) -> Result<Self> {
        check_width(width)?;
        let n = low.min(self.width);
        let valid = width.min(self.width - n);
        let high_x = mask(width) ^ mask(valid);
        Ok(Self::packed(
            width,
            false,
            &self.ones >> n,
            (&self.x >> n) | high_x,
            &self.z >> n,
        ))
    }
    pub fn concat(parts: &[Self]) -> Result<Self> {
        let width = parts.iter().try_fold(0, |n, v| check_width(n + v.width))?;
        check_width(width)?;
        let mut out = Self::fill(Logic::Zero, width, false)?;
        for v in parts {
            out.ones = (out.ones << v.width) | &v.ones;
            out.x = (out.x << v.width) | &v.x;
            out.z = (out.z << v.width) | &v.z;
        }
        Ok(out)
    }
    pub fn repeat(&self, count: usize) -> Result<Self> {
        let width = check_width(self.width.checked_mul(count).ok_or(Error::Limit)?)?;
        let factor = mask(width) / mask(self.width);
        Ok(Self::packed(
            width,
            false,
            &self.ones * &factor,
            &self.x * &factor,
            &self.z * factor,
        ))
    }
}
