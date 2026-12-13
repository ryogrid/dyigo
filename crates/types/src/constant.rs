//! Untyped constant values. Oracle: go/constant.

use crate::types::{Basic, Ty, Types};
use dyigo_syntax::ast::BinOp;
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Pow, Signed, ToPrimitive, Zero};

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Bool(bool),
    Str(Vec<u8>),
    Int(BigInt),
    Float(BigRational),
}

/// Largest decimal/binary exponent accepted before we refuse to build the rational.
const MAX_EXP: i64 = 20_000;

impl Const {
    pub fn int(v: i64) -> Const {
        Const::Int(v.into())
    }

    pub fn parse_int(text: &str) -> Const {
        let s = text.replace('_', "");
        let (radix, body) = match s.get(..2) {
            Some("0x" | "0X") => (16, &s[2..]),
            Some("0b" | "0B") => (2, &s[2..]),
            Some("0o" | "0O") => (8, &s[2..]),
            _ if s.len() > 1 && s.starts_with('0') => (8, &s[1..]),
            _ => (10, &s[..]),
        };
        Const::Int(BigInt::parse_bytes(body.as_bytes(), radix).unwrap_or_default())
    }

    /// `None` if the exponent is beyond what the prototype supports.
    pub fn parse_float(text: &str) -> Option<Const> {
        let s = text.replace('_', "").to_lowercase();
        let (hex, body) = match s.strip_prefix("0x") {
            Some(b) => (true, b),
            None => (false, &s[..]),
        };
        let (mant, exp) = body.split_once(if hex { 'p' } else { 'e' }).unwrap_or((body, "0"));
        let (ip, fp) = mant.split_once('.').unwrap_or((mant, ""));
        let radix = if hex { 16 } else { 10 };
        let digits = format!("0{ip}{fp}");
        let m = BigInt::parse_bytes(digits.as_bytes(), radix)?;
        let exp: i64 = exp.parse().ok()?;
        if exp.abs() > MAX_EXP {
            return None;
        }
        let r = BigRational::from(m) / BigRational::from(BigInt::from(radix).pow(fp.len() as u32));
        Some(Const::Float(r * BigRational::from(BigInt::from(if hex { 2 } else { 10 })).pow(exp as i32)))
    }

    /// The value as an integer, if it is one.
    pub fn to_int(&self) -> Option<BigInt> {
        match self {
            Const::Int(i) => Some(i.clone()),
            Const::Float(f) if f.is_integer() => Some(f.to_integer()),
            _ => None,
        }
    }
    pub fn to_i64(&self) -> Option<i64> {
        self.to_int()?.to_i64()
    }
    pub fn to_rat(&self) -> Option<BigRational> {
        match self {
            Const::Int(i) => Some(BigRational::from(i.clone())),
            Const::Float(f) => Some(f.clone()),
            _ => None,
        }
    }
    pub fn to_f64(&self) -> f64 {
        rat_to_f64(&self.to_rat().unwrap_or_default())
    }

    /// Converts to a value representable in basic type `b`, rounding floats.
    pub fn represent(&self, b: Basic) -> Option<Const> {
        use Basic::*;
        match b {
            Bool | UntypedBool => matches!(self, Const::Bool(_)).then(|| self.clone()),
            String | UntypedString => matches!(self, Const::Str(_)).then(|| self.clone()),
            UntypedInt | UntypedRune => self.to_int().map(Const::Int),
            UntypedFloat => self.to_rat().map(Const::Float),
            Float32 => {
                let f = rat_to_f32(&self.to_rat()?);
                BigRational::from_float(f).map(Const::Float)
            }
            Float64 => BigRational::from_float(rat_to_f64(&self.to_rat()?)).map(Const::Float),
            _ => {
                let (bits, signed) = b.int_info()?;
                let i = self.to_int()?;
                let (lo, hi) = if signed {
                    (-(BigInt::one() << (bits - 1)), BigInt::one() << (bits - 1))
                } else {
                    (BigInt::zero(), BigInt::one() << bits)
                };
                (i >= lo && i < hi).then_some(Const::Int(i))
            }
        }
    }
}

/// Rounds to nearest even with `prec` significant bits. Returns an integer
/// mantissa and a power of two, honouring the subnormal limit `min_exp`.
fn round(r: &BigRational, prec: i64, min_exp: i64) -> (BigInt, i64) {
    let (n, d) = (r.numer().abs(), r.denom().clone());
    let mut e = n.bits() as i64 - d.bits() as i64 - prec;
    if (if e >= 0 { &n / (&d << e) } else { (&n << -e) / &d }).bits() as i64 > prec {
        e += 1;
    } else if (if e > 0 { &n / (&d << (e - 1)) } else { (&n << (1 - e)) / &d }).bits() as i64 <= prec {
        e -= 1;
    }
    e = e.max(min_exp);
    let (n, d) = if e >= 0 { (n, d << e) } else { (n << -e, d) };
    let (mut q, rem) = n.div_rem(&d);
    let twice = rem << 1;
    if twice > d || (twice == d && q.is_odd()) {
        q += 1;
    }
    (if r.is_negative() { -q } else { q }, e)
}

pub fn rat_to_f64(r: &BigRational) -> f64 {
    if r.is_zero() {
        return 0.0;
    }
    let (m, e) = round(r, 53, -1074);
    let m = m.to_f64().unwrap();
    if e > 1100 {
        return m.signum() * f64::INFINITY;
    }
    // Two steps, because 2^e itself may not be a normal number.
    let h = (e / 2) as i32;
    m * 2f64.powi(h) * 2f64.powi(e as i32 - h)
}

pub fn rat_to_f32(r: &BigRational) -> f32 {
    if r.is_zero() {
        return 0.0;
    }
    let (m, e) = round(r, 24, -149);
    if e > 200 {
        return m.to_f32().unwrap().signum() * f32::INFINITY;
    }
    (m.to_f64().unwrap() * 2f64.powi(e as i32)) as f32
}

/// `int_div` selects truncated integer division.
pub fn binary(op: BinOp, x: &Const, y: &Const, int_div: bool) -> Result<Const, String> {
    use BinOp::*;
    use Const as C;
    Ok(match (x, y) {
        (C::Bool(a), C::Bool(b)) => C::Bool(match op {
            LAnd => *a && *b,
            LOr => *a || *b,
            Eq => a == b,
            Ne => a != b,
            _ => return Err("operator not defined on bool".into()),
        }),
        (C::Str(a), C::Str(b)) => match op {
            Add => C::Str([&a[..], &b[..]].concat()),
            _ => C::Bool(compare(op, a.cmp(b))),
        },
        (C::Int(a), C::Int(b)) => match op {
            Add => C::Int(a + b),
            Sub => C::Int(a - b),
            Mul => C::Int(a * b),
            Div | Rem if b.is_zero() => return Err("invalid operation: division by zero".into()),
            Div if int_div => C::Int(a / b),
            Div => C::Float(BigRational::new(a.clone(), b.clone())),
            Rem => C::Int(a % b),
            And => C::Int(a & b),
            Or => C::Int(a | b),
            Xor => C::Int(a ^ b),
            AndNot => C::Int(a & !b.clone()),
            _ => C::Bool(compare(op, a.cmp(b))),
        },
        _ => {
            let (Some(a), Some(b)) = (x.to_rat(), y.to_rat()) else {
                return Err("mismatched constant kinds".into());
            };
            match op {
                Add => C::Float(a + b),
                Sub => C::Float(a - b),
                Mul => C::Float(a * b),
                Div if b.is_zero() => return Err("invalid operation: division by zero".into()),
                Div => C::Float(a / b),
                Rem | And | Or | Xor | AndNot => return Err(format!("operator {} not defined on float constant", op.text())),
                _ => C::Bool(compare(op, a.cmp(&b))),
            }
        }
    })
}

pub fn compare(op: BinOp, o: std::cmp::Ordering) -> bool {
    match op {
        BinOp::Eq => o.is_eq(),
        BinOp::Ne => o.is_ne(),
        BinOp::Lt => o.is_lt(),
        BinOp::Le => o.is_le(),
        BinOp::Gt => o.is_gt(),
        _ => o.is_ge(),
    }
}

/// Bitwise complement in type `t`.
pub fn complement(v: &BigInt, types: &Types, t: Ty) -> BigInt {
    match types.basic(t).and_then(|b| b.int_info()) {
        Some((bits, false)) if !types.is_untyped(t) => ((BigInt::one() << bits) - 1) ^ v,
        _ => !v.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(s: &str) -> f64 {
        Const::parse_float(s).unwrap().to_f64()
    }
    #[test]
    fn floats_round_like_rust() {
        for s in ["0.1", "1e23", "5e-324", "2.2250738585072011e-308", "1.7976931348623157e308", "123456789.125", "3.", ".5"] {
            assert_eq!(f(s).to_bits(), s.parse::<f64>().unwrap().to_bits(), "{s}");
        }
        assert_eq!(f("0x1.8p1"), 3.0);
        assert_eq!(f("1e400"), f64::INFINITY);
        for s in ["0.1", "16777217.0", "1e-45", "3.4028235e38"] {
            assert_eq!(rat_to_f32(&Const::parse_float(s).unwrap().to_rat().unwrap()), s.parse::<f32>().unwrap(), "{s}");
        }
    }
    #[test]
    fn ints() {
        assert_eq!(Const::parse_int("0x_ff").to_i64(), Some(255));
        assert_eq!(Const::parse_int("017").to_i64(), Some(15));
        assert_eq!(Const::int(256).represent(Basic::Uint8), None);
        assert!(Const::int(-128).represent(Basic::Int8).is_some());
    }
}
