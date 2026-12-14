//! Constant values. Port of go/constant.
//!
//! Float values are fractions as long as numerator and denominator are of
//! reasonable size, and 512-bit floating-point numbers otherwise. Once a value
//! has lost precision by becoming a `BigFloat`, results stay `BigFloat`s.

use dyigo_syntax::ast::BinOp;
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Unknown,
    Bool(bool),
    Str(Rc<[u8]>),
    Int(BigInt),
    /// A Float represented as a fraction (even if it is integral).
    Rat(BigRational),
    /// A Float too large or small for a fraction.
    Float(BigFloat),
    Complex(Box<Const>, Box<Const>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Unknown, Bool, String, Int, Float, Complex }

/// Mantissa precision of floating-point numbers.
const PREC: u64 = 512;
/// Fractions with components of fewer bits are kept as such.
const MAX_EXP: i64 = 4 << 10;

// ---- 512-bit floating-point numbers

/// `mant * 2^exp`, normalized: the mantissa is odd, or zero with exponent 0.
/// Where an operation may overflow, `None` stands for infinity.
#[derive(Clone, Debug, PartialEq)]
pub struct BigFloat {
    mant: BigInt,
    exp: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Round { NearestEven, ToZero, AwayFromZero }

impl BigFloat {
    fn exact(mant: BigInt, exp: i64) -> BigFloat {
        match mant.trailing_zeros() {
            None => BigFloat { mant, exp: 0 },
            Some(0) => BigFloat { mant, exp },
            Some(n) => BigFloat { mant: mant >> n, exp: exp + n as i64 },
        }
    }
    /// The exponent if the mantissa is scaled to [0.5, 1) (`MantExp`); 0 for zero.
    fn mant_exp(&self) -> i64 {
        if self.mant.is_zero() { 0 } else { self.exp + self.mant.bits() as i64 }
    }
    fn round(self, prec: u64, mode: Round) -> Option<BigFloat> {
        let bits = self.mant.bits();
        let mut r = self;
        if bits > prec {
            let n = bits - prec;
            let (neg, m) = (r.mant.is_negative(), r.mant.abs());
            let mut q: BigInt = &m >> n;
            let rem = m - (&q << n);
            let half = BigInt::one() << (n - 1);
            let up = match mode {
                Round::NearestEven => rem > half || (rem == half && q.is_odd()),
                Round::ToZero => false,
                Round::AwayFromZero => !rem.is_zero(),
            };
            if up {
                q += 1;
            }
            r = BigFloat::exact(if neg { -q } else { q }, r.exp + n as i64);
        }
        let e = r.mant_exp();
        if e > i32::MAX as i64 {
            return None;
        }
        Some(if e < i32::MIN as i64 { BigFloat::exact(BigInt::zero(), 0) } else { r })
    }
    fn nearest(self) -> Option<BigFloat> {
        self.round(PREC, Round::NearestEven)
    }
    fn from_int(i: &BigInt) -> BigFloat {
        // Constant integers are far too small to overflow.
        BigFloat::exact(i.clone(), 0).nearest().expect("integer constant overflows float")
    }
    fn from_rat(r: &BigRational) -> BigFloat {
        let (n, d) = (BigFloat::exact(r.numer().clone(), 0), BigFloat::exact(r.denom().clone(), 0));
        n.quo(&d, PREC).expect("fraction overflows float")
    }
    fn neg(&self) -> BigFloat {
        BigFloat { mant: -&self.mant, exp: self.exp }
    }
    fn add(&self, y: &BigFloat) -> Option<BigFloat> {
        if self.mant.is_zero() {
            return y.clone().nearest();
        }
        if y.mant.is_zero() {
            return self.clone().nearest();
        }
        // An operand far below the precision of the other has no effect.
        // Don't align the mantissas then: the exponents may be huge.
        let d = self.mant_exp() - y.mant_exp();
        if d.abs() > PREC as i64 + 8 {
            return if d > 0 { self } else { y }.clone().nearest();
        }
        let e = self.exp.min(y.exp);
        let sum = (&self.mant << (self.exp - e)) + (&y.mant << (y.exp - e));
        BigFloat::exact(sum, e).nearest()
    }
    fn mul(&self, y: &BigFloat, prec: u64) -> Option<BigFloat> {
        BigFloat::exact(&self.mant * &y.mant, self.exp + y.exp).round(prec, Round::NearestEven)
    }
    /// Infinite if `y` is zero.
    fn quo(&self, y: &BigFloat, prec: u64) -> Option<BigFloat> {
        if y.mant.is_zero() {
            return None;
        }
        // Compute at least two more bits than needed, and let the lowest one
        // tell whether the remainder is zero.
        let s = (prec as i64 + 2 + y.mant.bits() as i64 - self.mant.bits() as i64).max(0);
        let (q, rem) = (self.mant.abs() << s).div_rem(&y.mant.abs());
        let mut q: BigInt = q << 1;
        if !rem.is_zero() {
            q += 1;
        }
        if self.mant.is_negative() != y.mant.is_negative() {
            q = -q;
        }
        BigFloat::exact(q, self.exp - y.exp - s - 1).round(prec, Round::NearestEven)
    }
    /// 5^n with the given precision, computed like the oracle.
    fn pow5(mut n: u64, prec: u64) -> Option<BigFloat> {
        const M: u64 = 27; // 5^27 fits into 64 bits
        if n <= M {
            return Some(BigFloat::exact(BigInt::from(5).pow(n as u32), 0));
        }
        let mut z = BigFloat::exact(BigInt::from(5).pow(M as u32), 0);
        n -= M;
        let mut f = BigFloat::exact(5.into(), 0);
        while n > 0 {
            if n & 1 != 0 {
                z = z.mul(&f, prec)?;
            }
            n >>= 1;
            if n > 0 {
                f = f.mul(&f, prec + 64)?;
            }
        }
        Some(z)
    }
    fn compare(&self, y: &BigFloat) -> Ordering {
        let (a, b) = (self.mant.sign(), y.mant.sign());
        if a != b || self.mant.is_zero() {
            return a.cmp(&b);
        }
        let magnitude = self.mant_exp().cmp(&y.mant_exp());
        if magnitude != Ordering::Equal {
            return if self.mant.is_negative() { magnitude.reverse() } else { magnitude };
        }
        let e = self.exp.min(y.exp);
        (&self.mant << (self.exp - e)).cmp(&(&y.mant << (y.exp - e)))
    }
    /// A fraction may reasonably represent this value.
    fn is_small(&self) -> bool {
        self.mant_exp().abs() < MAX_EXP
    }
    fn to_int(&self) -> Option<BigInt> {
        (self.exp >= 0).then(|| &self.mant << self.exp)
    }
    /// Only for values within or close to the range of float64.
    fn to_rat(&self) -> BigRational {
        if self.exp >= 0 {
            BigRational::from(&self.mant << self.exp)
        } else {
            BigRational::new_raw(self.mant.clone(), BigInt::one() << -self.exp)
        }
    }
    fn to_f64(&self) -> f64 {
        match self.mant_exp() {
            e if e > 1100 => self.signum() * f64::INFINITY,
            e if e < -1100 => self.signum() * 0.0,
            _ => rat_to_f64(&self.to_rat()),
        }
    }
    fn to_f32(&self) -> f32 {
        match self.mant_exp() {
            e if e > 200 => self.signum() as f32 * f32::INFINITY,
            e if e < -200 => self.signum() as f32 * 0.0,
            _ => rat_to_f32(&self.to_rat()),
        }
    }
    fn signum(&self) -> f64 {
        if self.mant.is_negative() { -1.0 } else { 1.0 }
    }
    /// Hexadecimal mantissa in [0.5, 1) and binary exponent (format 'p').
    fn exact_string(&self) -> String {
        if self.mant.is_zero() {
            return "0".into();
        }
        let m = self.mant.abs();
        let pad = (4 - m.bits() % 4) % 4;
        let digits = (m << pad).to_str_radix(16);
        let sign = if self.mant.is_negative() { "-" } else { "" };
        format!("{sign}0x.{}p{:+}", digits.trim_end_matches('0'), self.mant_exp())
    }
}

impl fmt::Display for BigFloat {
    /// A decimal approximation.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let x = self.to_f64();
        if self.mant.is_zero() == (x == 0.0) && !x.is_infinite() {
            let mut s = format_g(x, Some(6));
            if self.exp < 0 && !s.contains('.') {
                // Not an integer, but it looks like one. Use more digits.
                s = format_g(x, None);
            }
            return f.write_str(&s);
        }
        // Out of float64 range: f ~ m * 10^e.
        let exp = self.mant_exp();
        let mut m = BigFloat { mant: self.mant.clone(), exp: self.exp - exp }.to_f64(); // 0.5 <= |m| < 1
        let d = exp as f64 * std::f64::consts::LOG10_2;
        let mut e = d as i64;
        m *= 10f64.powf(d - e as f64);
        // Ensure 1 <= |m| < 10, even after rounding below.
        if m.abs() < 1.0 - 0.5e-6 {
            m *= 10.0;
            e -= 1;
        } else if m.abs() >= 10.0 {
            m /= 10.0;
            e += 1;
        }
        write!(f, "{}e{e:+}", format_g(m, Some(6)))
    }
}

/// Formats like %g, with the given precision or the shortest exact representation.
fn format_g(x: f64, prec: Option<usize>) -> String {
    let s = match prec {
        Some(p) => format!("{:.*e}", p - 1, x.abs()),
        None => format!("{:e}", x.abs()),
    };
    let (mant, exp) = s.split_once('e').expect("exponent");
    let exp: i32 = exp.parse().expect("exponent");
    let mut digits = mant.replace('.', "");
    digits.truncate(digits.trim_end_matches('0').len().max(1));
    let sign = if x < 0.0 { "-" } else { "" };
    // The limit is 6 for the shortest representation as well.
    if exp < -4 || exp >= prec.unwrap_or(6) as i32 {
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() { "" } else { "." };
        let esign = if exp < 0 { '-' } else { '+' };
        return format!("{sign}{first}{dot}{rest}e{esign}{:02}", exp.abs());
    }
    if exp < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat(-exp as usize - 1));
    }
    let int = exp as usize + 1;
    if digits.len() <= int {
        return format!("{sign}{digits}{}", "0".repeat(int - digits.len()));
    }
    format!("{sign}{}.{}", &digits[..int], &digits[int..])
}

/// Rounds to nearest even with `prec` significant bits. Returns an integer
/// mantissa and a power of two, honouring the subnormal limit `min_exp`.
fn round_rat(r: &BigRational, prec: i64, min_exp: i64) -> (BigInt, i64) {
    let (n, d) = (r.numer().abs(), r.denom().clone());
    let mut e = n.bits() as i64 - d.bits() as i64 - prec;
    // The quotient now has prec or prec+1 bits.
    if (if e >= 0 { &n / (&d << e) } else { (&n << -e) / &d }).bits() as i64 > prec {
        e += 1;
    }
    e = e.max(min_exp);
    let (n, d) = if e >= 0 { (n, d << e) } else { (n << -e, d) };
    let (mut q, rem) = n.div_rem(&d);
    let twice: BigInt = rem << 1;
    if twice > d || (twice == d && q.is_odd()) {
        q += 1;
    }
    (if r.is_negative() { -q } else { q }, e)
}

/// The nearest float64; infinite if out of range.
pub fn rat_to_f64(r: &BigRational) -> f64 {
    if r.is_zero() {
        return 0.0;
    }
    let (m, e) = round_rat(r, 53, -1074);
    let m = if r.is_negative() { -1.0 } else { 1.0 } * m.abs().to_f64().unwrap_or(f64::INFINITY);
    if e > 1100 {
        return m * f64::INFINITY;
    }
    // Two steps, because 2^e itself may not be a normal number.
    let h = (e / 2) as i32;
    m * 2f64.powi(h) * 2f64.powi(e as i32 - h)
}

/// The nearest float32; infinite if out of range. Not the same as rounding twice.
pub fn rat_to_f32(r: &BigRational) -> f32 {
    if r.is_zero() {
        return 0.0;
    }
    let (m, e) = round_rat(r, 24, -149);
    let m = if r.is_negative() { -1.0 } else { 1.0 } * m.abs().to_f64().unwrap_or(f64::INFINITY);
    if e > 200 {
        return m as f32 * f32::INFINITY;
    }
    (m * 2f64.powi(e as i32)) as f32
}

// ---- factories

impl Const {
    pub fn int(v: i64) -> Const {
        Const::Int(v.into())
    }
    pub fn str(s: &[u8]) -> Const {
        Const::Str(s.into())
    }
    pub fn kind(&self) -> Kind {
        match self {
            Const::Unknown => Kind::Unknown,
            Const::Bool(_) => Kind::Bool,
            Const::Str(_) => Kind::String,
            Const::Int(_) => Kind::Int,
            Const::Rat(_) | Const::Float(_) => Kind::Float,
            Const::Complex(..) => Kind::Complex,
        }
    }
    pub fn is_unknown(&self) -> bool {
        matches!(self, Const::Unknown)
    }
    /// The complete value, where `Display` may shorten or approximate.
    pub fn exact_string(&self) -> String {
        match self {
            Const::Str(s) => quote_bytes(s),
            Const::Rat(r) => r.to_string(), // n or n/d
            Const::Float(f) => f.exact_string(),
            Const::Complex(re, im) => format!("({} + {}i)", re.exact_string(), im.exact_string()),
            _ => self.to_string(),
        }
    }
}

fn make_rat(r: BigRational) -> Const {
    if (r.numer().bits() as i64) < MAX_EXP && (r.denom().bits() as i64) < MAX_EXP {
        Const::Rat(r)
    } else {
        Const::Float(BigFloat::from_rat(&r))
    }
}

fn make_float(f: Option<BigFloat>) -> Const {
    f.map_or(Const::Unknown, Const::Float)
}

fn make_complex(re: Const, im: Const) -> Const {
    if re.is_unknown() || im.is_unknown() { Const::Unknown } else { Const::Complex(Box::new(re), Box::new(im)) }
}

/// The Float value of `x`, or Unknown if it is not finite.
pub fn make_float64(x: f64) -> Const {
    // All finite values are small enough for fractions.
    BigRational::from_float(x).map_or(Const::Unknown, Const::Rat)
}

/// `x*i` for an Int, Float or Unknown value.
pub fn make_imag(x: &Const) -> Const {
    make_complex(Const::int(0), x.clone())
}

/// The value of an integer literal; Unknown if it is malformed.
pub fn make_int_literal(lit: &str) -> Const {
    let (radix, digits) = match split_prefix(lit) {
        (10, d) if d.len() > 1 && d.starts_with('0') => (8, &d[1..]),
        x => x,
    };
    parse_digits(digits, radix).map_or(Const::Unknown, Const::Int)
}

/// The value of a floating-point literal; Unknown if it is out of range.
pub fn make_float_literal(lit: &str) -> Const {
    parse_float(lit).unwrap_or(Const::Unknown)
}

/// The value of an imaginary literal. The `i` may be missing, as the scanner
/// drops it. A leading 0 does not make its digits octal.
pub fn make_imag_literal(lit: &str) -> Const {
    let im = parse_float(lit.strip_suffix('i').unwrap_or(lit));
    im.map_or(Const::Unknown, |im| make_complex(Const::int(0), im))
}

fn split_prefix(lit: &str) -> (u32, &str) {
    match lit.get(..2) {
        Some("0x" | "0X") => (16, &lit[2..]),
        Some("0b" | "0B") => (2, &lit[2..]),
        Some("0o" | "0O") => (8, &lit[2..]),
        _ => (10, lit),
    }
}

fn parse_digits(s: &str, radix: u32) -> Option<BigInt> {
    let s = s.replace('_', "");
    if s.starts_with(['+', '-']) { None } else { BigInt::parse_bytes(s.as_bytes(), radix) }
}

fn parse_float(lit: &str) -> Option<Const> {
    let (radix, body) = split_prefix(lit);
    let exp_char = if radix == 10 { ['e', 'E'] } else { ['p', 'P'] };
    let (mant, exp) = body.split_once(exp_char).unwrap_or((body, "0"));
    let exp: i64 = exp.replace('_', "").parse().ok()?;
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let m = parse_digits(&format!("{int}{frac}"), radix)?;
    let nfrac = frac.bytes().filter(|b| *b != b'_').count() as i64;
    if m.is_zero() {
        return Some(Const::Rat(BigRational::zero()));
    }

    // value = m * 2^exp2 * 5^exp5
    let (exp2, exp5) = match radix {
        10 => (exp.saturating_sub(nfrac), exp.saturating_sub(nfrac)),
        _ => (exp.saturating_sub(nfrac * radix.ilog2() as i64), 0),
    };
    if i32::try_from(exp2.saturating_add(m.bits() as i64)).is_err() {
        return None;
    }
    // Compute a float first to see how large the value is.
    let z = BigFloat::exact(m.clone(), exp2);
    let f = match exp5 {
        0 => z.nearest(),
        n if n > 0 => BigFloat::pow5(n as u64, PREC + 64).and_then(|p| z.mul(&p, PREC)),
        n => match BigFloat::pow5(n.unsigned_abs(), PREC + 64) {
            Some(p) => z.quo(&p, PREC),
            None => Some(BigFloat::exact(BigInt::zero(), 0)),
        },
    };
    let Some(f) = f else { return Some(Const::Unknown) };
    if f.mant.is_zero() {
        return Some(Const::Rat(BigRational::zero())); // underflow
    }
    if !f.is_small() {
        return Some(Const::Float(f));
    }
    let base = BigInt::from(if radix == 10 { 10 } else { 2 });
    let scale = base.pow(u32::try_from(exp2.unsigned_abs()).ok()?);
    Some(Const::Rat(if exp2 >= 0 { BigRational::from(m * scale) } else { BigRational::new(m, scale) }))
}

// ---- accessors

/// The value of an Int that fits.
pub fn int64_val(x: &Const) -> Option<i64> {
    match x {
        Const::Int(i) => i.to_i64(),
        Const::Unknown => None,
        _ => panic!("{x} not an Int"),
    }
}
pub fn uint64_val(x: &Const) -> Option<u64> {
    match x {
        Const::Int(i) => i.to_u64(),
        Const::Unknown => None,
        _ => panic!("{x} not an Int"),
    }
}
pub fn bool_val(x: &Const) -> bool {
    match x {
        Const::Bool(b) => *b,
        Const::Unknown => false,
        _ => panic!("{x} not a Bool"),
    }
}
/// The bytes of a String; empty for Unknown.
pub fn string_val(x: &Const) -> Rc<[u8]> {
    match x {
        Const::Str(s) => s.clone(),
        Const::Unknown => Rc::new([]),
        _ => panic!("{x} not a String"),
    }
}
pub fn string_len(x: &Const) -> i64 {
    string_val(x).len() as i64
}

/// The nearest float32 of an Int or Float; infinite if out of range, 0 for Unknown.
pub fn float32_val(x: &Const) -> f32 {
    match x {
        Const::Int(i) => BigFloat::from_int(i).to_f32(),
        Const::Rat(r) => rat_to_f32(r),
        Const::Float(f) => f.to_f32(),
        Const::Unknown => 0.0,
        _ => panic!("{x} not a Float"),
    }
}
/// The nearest float64 of an Int or Float; infinite if out of range, 0 for Unknown.
pub fn float64_val(x: &Const) -> f64 {
    match x {
        Const::Int(i) => BigFloat::from_int(i).to_f64(),
        Const::Rat(r) => rat_to_f64(r),
        Const::Float(f) => f.to_f64(),
        Const::Unknown => 0.0,
        _ => panic!("{x} not a Float"),
    }
}

/// Number of bits of the absolute value of an Int; 0 for Unknown.
pub fn bit_len(x: &Const) -> u64 {
    match x {
        Const::Int(i) => i.bits(),
        Const::Unknown => 0,
        _ => panic!("{x} not an Int"),
    }
}

/// -1, 0 or 1. For complex values only whether it is 0 is meaningful. 1 for
/// Unknown, to avoid spurious division by zero errors.
pub fn sign(x: &Const) -> i32 {
    let of = |i: &BigInt| i.signum().to_i32().unwrap_or(0);
    match x {
        Const::Int(i) => of(i),
        Const::Rat(r) => of(r.numer()),
        Const::Float(f) => of(&f.mant),
        Const::Complex(re, im) => sign(re) | sign(im),
        Const::Unknown => 1,
        _ => panic!("{x} not numeric"),
    }
}

pub fn real(x: &Const) -> Const {
    match x {
        Const::Complex(re, _) => (**re).clone(),
        Const::Bool(_) | Const::Str(_) => panic!("{x} not numeric"),
        _ => x.clone(),
    }
}
pub fn imag(x: &Const) -> Const {
    match x {
        Const::Complex(_, im) => (**im).clone(),
        Const::Bool(_) | Const::Str(_) => panic!("{x} not numeric"),
        Const::Unknown => Const::Unknown,
        _ => Const::int(0),
    }
}

// ---- conversions

/// `x` as an Int if it is representable as one, else Unknown.
pub fn to_int(x: &Const) -> Const {
    match x {
        Const::Int(_) => x.clone(),
        Const::Rat(r) if r.is_integer() => Const::Int(r.numer().clone()),
        // Avoid the creation of huge integers.
        Const::Float(f) if f.is_small() => {
            if let Some(i) = f.to_int() {
                return Const::Int(i);
            }
            // If rounding up or down a little gives an integer, assume that
            // only rounding errors of earlier computations prevent it.
            const DELTA: u64 = 4;
            for mode in [Round::ToZero, Round::AwayFromZero] {
                if let Some(i) = f.clone().round(PREC - DELTA, mode).and_then(|t| t.to_int()) {
                    return Const::Int(i);
                }
            }
            Const::Unknown
        }
        Const::Complex(..) => match to_float(x) {
            Const::Unknown => Const::Unknown,
            re => to_int(&re),
        },
        _ => Const::Unknown,
    }
}

/// `x` as a Float if it is representable as one, else Unknown.
pub fn to_float(x: &Const) -> Const {
    match x {
        Const::Int(i) if (i.bits() as i64) < MAX_EXP => Const::Rat(BigRational::from(i.clone())),
        Const::Int(i) => Const::Float(BigFloat::from_int(i)),
        Const::Rat(_) | Const::Float(_) => x.clone(),
        Const::Complex(re, im) if sign(im) == 0 => to_float(re),
        _ => Const::Unknown,
    }
}

/// `x` as a Complex if it is numeric, else Unknown.
pub fn to_complex(x: &Const) -> Const {
    match x {
        Const::Int(_) | Const::Rat(_) | Const::Float(_) => make_complex(x.clone(), Const::int(0)),
        Const::Complex(..) => x.clone(),
        _ => Const::Unknown,
    }
}

// ---- operations

pub use dyigo_syntax::ast::UnOp;

/// `op y` for the operators + - ^ !. If `prec` is not 0, it is the size in bits
/// of the result of ^ for an unsigned type.
pub fn unary_op(op: UnOp, y: &Const, prec: u32) -> Const {
    match (op, y) {
        (_, Const::Unknown) => Const::Unknown,
        (UnOp::Plus, Const::Int(_) | Const::Rat(_) | Const::Float(_) | Const::Complex(..)) => y.clone(),
        (UnOp::Neg, Const::Int(i)) => Const::Int(-i),
        (UnOp::Neg, Const::Rat(r)) => make_rat(-r),
        (UnOp::Neg, Const::Float(f)) => Const::Float(f.neg()),
        (UnOp::Neg, Const::Complex(re, im)) => make_complex(unary_op(op, re, 0), unary_op(op, im, 0)),
        (UnOp::Compl, Const::Int(i)) => {
            let z = !i;
            // For unsigned types the result would be negative.
            Const::Int(if prec > 0 { z & ((BigInt::one() << prec) - 1) } else { z })
        }
        (UnOp::Not, Const::Bool(b)) => Const::Bool(!b),
        _ => panic!("invalid unary operation {op:?} {y}"),
    }
}

fn ord(x: &Const) -> i32 {
    match x {
        Const::Unknown => 0,
        Const::Bool(_) | Const::Str(_) => 1,
        Const::Int(_) => 2,
        Const::Rat(_) => 4,
        Const::Float(_) => 5,
        Const::Complex(..) => 6,
    }
}

/// Converts both values to the representation of the more complex one. Both
/// are Unknown if one is.
fn match_kinds(x: &Const, y: &Const) -> (Const, Const) {
    let lift = |x: &Const, to: &Const| match (to, x) {
        (_, Const::Unknown) => Const::Unknown,
        (Const::Rat(_), Const::Int(i)) => Const::Rat(BigRational::from(i.clone())),
        (Const::Float(_), Const::Int(i)) => Const::Float(BigFloat::from_int(i)),
        (Const::Float(_), Const::Rat(r)) => Const::Float(BigFloat::from_rat(r)),
        (Const::Complex(..), Const::Int(_) | Const::Rat(_) | Const::Float(_)) => to_complex(x),
        _ => x.clone(),
    };
    if x.is_unknown() || y.is_unknown() {
        return (Const::Unknown, Const::Unknown);
    }
    match ord(x).cmp(&ord(y)) {
        Ordering::Less => (lift(x, y), y.clone()),
        Ordering::Greater => (x.clone(), lift(y, x)),
        Ordering::Equal => (x.clone(), y.clone()),
    }
}

/// `x op y`, except for comparisons and shifts. The quotient of Ints is a
/// Float; see `int_quo`. Panics for division by zero.
pub fn binary_op(x: &Const, op: BinOp, y: &Const) -> Const {
    use BinOp::*;
    match match_kinds(x, y) {
        (Const::Unknown, _) => return Const::Unknown,
        (Const::Bool(a), Const::Bool(b)) => match op {
            LAnd => return Const::Bool(a && b),
            LOr => return Const::Bool(a || b),
            _ => {}
        },
        (Const::Int(a), Const::Int(b)) => {
            return match op {
                Add => Const::Int(a + b),
                Sub => Const::Int(a - b),
                Mul => Const::Int(a * b),
                Div => make_rat(BigRational::new(a, b)),
                Rem => Const::Int(a % b),
                And => Const::Int(a & b),
                Or => Const::Int(a | b),
                Xor => Const::Int(a ^ b),
                AndNot => Const::Int(a & !b),
                _ => panic!("invalid binary operation {x} {} {y}", op.text()),
            }
        }
        (Const::Rat(a), Const::Rat(b)) => match op {
            Add => return make_rat(a + b),
            Sub => return make_rat(a - b),
            Mul => return make_rat(a * b),
            Div => return make_rat(a / b),
            _ => {}
        },
        (Const::Float(a), Const::Float(b)) => match op {
            Add => return make_float(a.add(&b)),
            Sub => return make_float(a.add(&b.neg())),
            Mul => return make_float(a.mul(&b, PREC)),
            Div => return make_float(a.quo(&b, PREC)),
            _ => {}
        },
        (Const::Complex(a, b), Const::Complex(c, d)) => {
            let add = |x: &Const, y: &Const| binary_op(x, Add, y);
            let sub = |x: &Const, y: &Const| binary_op(x, Sub, y);
            let mul = |x: &Const, y: &Const| binary_op(x, Mul, y);
            match op {
                Add => return make_complex(add(&a, &c), add(&b, &d)),
                Sub => return make_complex(sub(&a, &c), sub(&b, &d)),
                Mul => {
                    // (ac-bd) + i(bc+ad)
                    return make_complex(sub(&mul(&a, &c), &mul(&b, &d)), add(&mul(&b, &c), &mul(&a, &d)));
                }
                Div => {
                    // (ac+bd)/s + i(bc-ad)/s, with s = cc + dd
                    let s = add(&mul(&c, &c), &mul(&d, &d));
                    let re = add(&mul(&a, &c), &mul(&b, &d));
                    let im = sub(&mul(&b, &c), &mul(&a, &d));
                    return make_complex(binary_op(&re, Div, &s), binary_op(&im, Div, &s));
                }
                _ => {}
            }
        }
        (Const::Str(a), Const::Str(b)) if op == Add => return Const::Str([&a[..], &b[..]].concat().into()),
        _ => {}
    }
    panic!("invalid binary operation {x} {} {y}", op.text())
}

/// Truncated division of Ints (BinaryOp with token.QUO_ASSIGN).
pub fn int_quo(x: &Const, y: &Const) -> Const {
    match (x, y) {
        (Const::Unknown, _) | (_, Const::Unknown) => Const::Unknown,
        (Const::Int(a), Const::Int(b)) => Const::Int(a / b),
        _ => panic!("invalid integer division {x} / {y}"),
    }
}

/// `x << s` or `x >> s` for an Int.
pub fn shift(x: &Const, op: BinOp, s: u32) -> Const {
    match (x, op) {
        (Const::Unknown, _) => Const::Unknown,
        (Const::Int(i), BinOp::Shl) => Const::Int(i << s),
        (Const::Int(i), BinOp::Shr) => Const::Int(i >> s), // rounds down
        _ => panic!("invalid shift {x} {} {s}", op.text()),
    }
}

/// `x op y` for a comparison operator; false if a value is Unknown.
pub fn compare(x: &Const, op: BinOp, y: &Const) -> bool {
    let o = match match_kinds(x, y) {
        (Const::Unknown, _) => return false,
        (Const::Bool(a), Const::Bool(b)) if matches!(op, BinOp::Eq | BinOp::Ne) => a.cmp(&b),
        (Const::Int(a), Const::Int(b)) => a.cmp(&b),
        (Const::Rat(a), Const::Rat(b)) => a.cmp(&b),
        (Const::Float(a), Const::Float(b)) => a.compare(&b),
        (Const::Str(a), Const::Str(b)) => a.cmp(&b),
        (Const::Complex(a, b), Const::Complex(c, d)) if matches!(op, BinOp::Eq | BinOp::Ne) => {
            return (compare(&a, BinOp::Eq, &c) && compare(&b, BinOp::Eq, &d)) == (op == BinOp::Eq);
        }
        _ => panic!("invalid comparison {x} {} {y}", op.text()),
    };
    match op {
        BinOp::Eq => o.is_eq(),
        BinOp::Ne => o.is_ne(),
        BinOp::Lt => o.is_lt(),
        BinOp::Le => o.is_le(),
        BinOp::Gt => o.is_gt(),
        BinOp::Ge => o.is_ge(),
        _ => panic!("invalid comparison {x} {} {y}", op.text()),
    }
}

// ---- printing

impl fmt::Display for Const {
    /// `String`: long strings are shortened, Float values are approximated.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Const::Unknown => f.write_str("unknown"),
            Const::Bool(b) => write!(f, "{b}"),
            Const::Str(s) => {
                const MAX_LEN: usize = 72;
                // More than enough bytes to find out whether the result is too long.
                let q = quote_bytes(&s[..s.len().min(4 * MAX_LEN + 4)]);
                if q.chars().count() > MAX_LEN {
                    f.write_str(&q.chars().take(MAX_LEN - 3).collect::<String>())?;
                    return f.write_str("...");
                }
                f.write_str(&q)
            }
            Const::Int(i) => write!(f, "{i}"),
            Const::Rat(r) => write!(f, "{}", BigFloat::from_rat(r)),
            Const::Float(x) => write!(f, "{x}"),
            Const::Complex(re, im) => write!(f, "({re} + {im}i)"),
        }
    }
}

fn quote_char(c: char, quote: char, out: &mut String) {
    let code = c as u32;
    match c {
        '\x07' => out.push_str("\\a"),
        '\x08' => out.push_str("\\b"),
        '\x0c' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\x0b' => out.push_str("\\v"),
        '\\' => out.push_str("\\\\"),
        _ if c == quote => {
            out.push('\\');
            out.push(c);
        }
        ' '..='~' => out.push(c),
        _ if code < 0x80 => out.push_str(&format!("\\x{code:02x}")),
        // Invisible marks and letters, which Go considers printable and Rust does not.
        '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180d}' | '\u{180f}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}' | '\u{e0100}'..='\u{e01ef}' => out.push(c),
        // Not at the start, where combining characters are escaped as well.
        _ if !format!("a{c}").escape_debug().to_string().contains('\\') => out.push(c),
        _ if code < 0x10000 => out.push_str(&format!("\\u{code:04x}")),
        _ => out.push_str(&format!("\\U{code:08x}")),
    }
}

/// Quotes a string that need not be valid UTF-8, like strconv.Quote.
pub fn quote_bytes(s: &[u8]) -> String {
    let mut out = String::from("\"");
    for chunk in s.utf8_chunks() {
        chunk.valid().chars().for_each(|c| quote_char(c, '"', &mut out));
        chunk.invalid().iter().for_each(|b| out.push_str(&format!("\\x{b:02x}")));
    }
    out.push('"');
    out
}

/// Quotes a character literal, like strconv.QuoteRune.
pub fn quote_rune(c: u32) -> String {
    let mut out = String::from("'");
    quote_char(char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER), '\'', &mut out);
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use BinOp::*;

    /// A literal, with an optional sign.
    fn c(s: &str) -> Const {
        if let Some(s) = s.strip_prefix('-') {
            return unary_op(UnOp::Neg, &c(s), 0);
        }
        if s.starts_with('"') {
            return Const::str(s.trim_matches('"').as_bytes());
        }
        let hex = s.starts_with("0x");
        if s.ends_with('i') {
            make_imag_literal(s)
        } else if s.contains('.') || s.contains('p') || (!hex && s.contains('e')) {
            make_float_literal(s)
        } else {
            make_int_literal(s)
        }
    }
    fn f64s(s: &str) -> f64 {
        float64_val(&c(s))
    }
    fn bin(x: &str, op: BinOp, y: &str) -> Const {
        binary_op(&c(x), op, &c(y))
    }
    fn complex(re: &str, im: &str) -> Const {
        binary_op(&c(re), Add, &make_imag(&c(im)))
    }

    #[test]
    fn int_literals() {
        for (s, v) in [("0", 0), ("255", 255), ("0x_fF", 255), ("017", 15), ("0o17", 15), ("0b1_01", 5), ("1_000", 1000), ("00", 0)] {
            assert_eq!(c(s), Const::int(v), "{s}");
        }
        assert_eq!(make_int_literal("08"), Const::Unknown);
        assert_eq!(c("0xffffffffffffffff").to_string(), "18446744073709551615");
        assert_eq!(uint64_val(&c("0xffffffffffffffff")), Some(u64::MAX));
        assert_eq!(int64_val(&c("0xffffffffffffffff")), None);
        assert_eq!(uint64_val(&c("-1")), None);
    }

    #[test]
    fn float_literals() {
        for s in [
            "0.1", "1e23", "5e-324", "2e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "2.2250738585072011e-308", "2.2250738585072014e-308",
            "1.7976931348623157e308", "1.7976931348623159e308", "1e400", "123456789.125", "3.", ".5", "1_0.2_5", "0.1e-5", "9007199254740993.0",
        ] {
            assert_eq!(f64s(s).to_bits(), s.replace('_', "").parse::<f64>().unwrap().to_bits(), "{s}");
        }
        for s in ["0.1", "16777217.0", "1e-45", "7e-46", "8e-46", "3.4028235e38", "3.4028236e38", "1.17549435e-38", "1.00000006", "1.00000018"] {
            assert_eq!(float32_val(&c(s)).to_bits(), s.parse::<f32>().unwrap().to_bits(), "{s}");
        }
        // Rounding to float64 first would give a tie, and then 1.
        assert_eq!(float32_val(&c("1.00000005960464477539062500000000001")), 1.0000001);
        assert_eq!(f64s("0x1.8p1"), 3.0);
        assert_eq!(f64s("0x1p-1074"), f64::from_bits(1));
        assert_eq!(f64s("0x1p-1075"), 0.0);
        assert_eq!(f64s("0x1.8p-1075"), f64::from_bits(1));
        assert_eq!(f64s("-0x1p-1074"), -f64::from_bits(1));
        assert_eq!(f64s("0x1.fffffffffffffp1023"), f64::MAX);
        assert_eq!(f64s("0x1.fffffffffffff7p1023"), f64::MAX);
        assert_eq!(f64s("0x1.fffffffffffff8p1023"), f64::INFINITY);
        assert_eq!(f64s("-0x1p1024"), f64::NEG_INFINITY);
    }

    #[test]
    fn representation() {
        assert!(matches!(c("1.0"), Const::Rat(_)));
        assert!(matches!(c("1e1000"), Const::Rat(_)));
        assert!(matches!(c("0x1p-1074"), Const::Rat(_)));
        assert!(matches!(c("1e-1000000"), Const::Float(_)));
        assert!(matches!(c("1e1000000"), Const::Float(_)));
        // The limit is at 4096 bits.
        assert!(matches!(c("0x1p4094"), Const::Rat(_)));
        assert!(matches!(c("0x1p4095"), Const::Float(_)));
        // Underflow to zero, and overflow.
        assert_eq!(c("6e-1886451601"), c("0.0"));
        assert_eq!(c("0e10000000000"), c("0.0"));
        assert_eq!(c("1e1000000000"), Const::Unknown);
        assert_eq!(c("1e99999999999999999999"), Const::Unknown);
        // Fractions switch to floats when they grow, and stay floats.
        let big = bin("1e1000", Mul, "1e1000");
        assert!(matches!(big, Const::Float(_)));
        let one = binary_op(&big, Div, &big);
        assert!(matches!(one, Const::Float(_)));
        assert_eq!(to_int(&one), Const::int(1));
        assert!(compare(&one, Eq, &c("1")));
        // Large integers become fractions or floats.
        assert!(matches!(to_float(&shift(&c("1"), Shl, 4094)), Const::Rat(_)));
        assert!(matches!(to_float(&shift(&c("1"), Shl, 4096)), Const::Float(_)));
    }

    #[test]
    fn tiny_and_huge() {
        let tiny = c("1e-1000000");
        assert_eq!(float64_val(&tiny), 0.0);
        assert_eq!(float32_val(&tiny), 0.0);
        assert_eq!(sign(&tiny), 1);
        assert_eq!(sign(&unary_op(UnOp::Neg, &tiny, 0)), -1);
        assert_eq!(tiny.to_string(), "1e-1000000");
        assert_eq!(c("1e1000000").to_string(), "1e+1000000");
        assert_eq!(c("-2.5e2000").to_string(), "-2.5e+2000");
        assert_eq!(float64_val(&c("1e1000000")), f64::INFINITY);
        assert_eq!(float64_val(&c("-1e1000000")), f64::NEG_INFINITY);
        assert_eq!(to_int(&tiny), Const::Unknown);
        assert_eq!(to_int(&c("1e1000000")), Const::Unknown);
        assert!(compare(&tiny, Gt, &c("0")));
        assert!(compare(&tiny, Lt, &c("1e-999999")));
        assert!(compare(&c("-1e-999999"), Lt, &unary_op(UnOp::Neg, &tiny, 0)));
        let product = binary_op(&tiny, Mul, &c("1e1000000"));
        assert_eq!(to_int(&product), Const::int(1));
        // Adding something far below the precision changes nothing.
        assert!(compare(&binary_op(&c("1.0"), Add, &tiny), Eq, &c("1")));
        assert!(compare(&binary_op(&tiny, Sub, &c("1.0")), Eq, &c("-1")));
        let zero = binary_op(&tiny, Sub, &tiny);
        assert_eq!(sign(&zero), 0);
        assert_eq!(zero.to_string(), "0");
    }

    #[test]
    fn integers() {
        let x = shift(&c("1"), Shl, 500);
        assert_eq!(bit_len(&x), 501);
        assert_eq!(x.to_string(), (BigInt::one() << 500u32).to_string());
        assert_eq!(shift(&x, Shr, 499), Const::int(2));
        assert_eq!(shift(&c("-5"), Shr, 1), Const::int(-3));
        assert_eq!(shift(&c("-1"), Shr, 1000), Const::int(-1));
        for (a, op, b, want) in [
            ("7", Add, "-9", -2), ("-7", Rem, "3", -1), ("7", Rem, "-3", 1), ("12", And, "10", 8), ("12", Or, "3", 15), ("-1", Xor, "5", -6),
            ("15", AndNot, "5", 10), ("-1", AndNot, "255", -256), ("-8", And, "0xff", 248),
        ] {
            assert_eq!(bin(a, op, b), Const::int(want), "{a} {op:?} {b}");
        }
        assert_eq!(int_quo(&c("-7"), &c("2")), Const::int(-3));
        assert_eq!(bin("1", Div, "2"), c("0.5"));
        assert!(matches!(bin("4", Div, "2"), Const::Rat(_)));
        assert_eq!(unary_op(UnOp::Neg, &Const::int(i64::MIN), 0).to_string(), "9223372036854775808");
        assert_eq!(bit_len(&Const::int(i64::MIN)), 64);
        assert_eq!(unary_op(UnOp::Compl, &c("1"), 0), Const::int(-2));
        assert_eq!(unary_op(UnOp::Compl, &c("1"), 8), Const::int(254));
        assert_eq!(unary_op(UnOp::Compl, &c("0"), 64), c("0xffffffffffffffff"));
    }

    #[test]
    fn to_int_forgives_rounding_errors() {
        // 1/3 is exact as a fraction, but not as a float.
        let third = binary_op(&c("1e2000"), Div, &c("3e2000"));
        assert!(matches!(third, Const::Float(_)));
        assert_eq!(to_int(&third), Const::Unknown);
        assert_eq!(to_int(&binary_op(&third, Mul, &c("3"))), Const::int(1));
        assert_eq!(to_int(&c("1.5")), Const::Unknown);
        assert_eq!(to_int(&c("1e3")), Const::int(1000));
        assert_eq!(to_int(&Const::Bool(true)), Const::Unknown);
    }

    #[test]
    fn complex_arithmetic() {
        let (x, y) = (complex("1", "2"), complex("3", "-4"));
        assert_eq!(x.to_string(), "(1 + 2i)");
        assert_eq!(binary_op(&x, Add, &y).to_string(), "(4 + -2i)");
        assert_eq!(binary_op(&x, Sub, &y).to_string(), "(-2 + 6i)");
        assert_eq!(binary_op(&x, Mul, &y).to_string(), "(11 + 2i)");
        assert_eq!(binary_op(&x, Div, &y).to_string(), "(-0.2 + 0.4i)");
        assert_eq!(unary_op(UnOp::Neg, &x, 0).to_string(), "(-1 + -2i)");
        assert!(compare(&bin("1i", Mul, "1i"), Eq, &complex("-1", "0")));
        assert_eq!(to_int(&bin("1i", Mul, "1i")), Const::int(-1));
        assert!(compare(&bin("2i", Mul, "2i"), Eq, &c("-4")));
        assert!(compare(&x, Ne, &y));
        assert!(!compare(&x, Eq, &y));
        assert!(compare(&x, Eq, &x));
        assert_eq!(to_float(&x), Const::Unknown);
        assert_eq!(real(&x), c("1"));
        assert!(compare(&imag(&x), Eq, &c("2")));
        assert_eq!((real(&c("2.5")), imag(&c("2.5"))), (c("2.5"), c("0")));
        assert_eq!(sign(&complex("0", "0")), 0);
        assert_ne!(sign(&x), 0);
        // A leading zero does not mean octal here.
        assert!(compare(&imag(&c("0123i")), Eq, &c("123")));
        assert!(compare(&imag(&c("0x10i")), Eq, &c("16")));
        assert!(compare(&imag(&c("0o17i")), Eq, &c("15")));
        assert!(compare(&imag(&c("1.5e1i")), Eq, &c("15")));
    }

    #[test]
    fn comparisons() {
        for (a, op, b) in [
            ("1", Lt, "2"), ("1.5", Gt, "1"), ("1", Eq, "1.0"), ("0.1", Ne, "0.2"), ("-1e1000000", Lt, "1"), ("1e1000000", Gt, "0x1p4000"),
            ("\"a\"", Lt, "\"b\""), ("\"a\"", Ne, "\"b\""), ("2", Ge, "2"), ("2", Le, "2"),
        ] {
            assert!(compare(&c(a), op, &c(b)), "{a} {op:?} {b}");
        }
        assert!(compare(&Const::Bool(true), Ne, &Const::Bool(false)));
        for op in [Eq, Ne, Lt] {
            assert!(!compare(&Const::Unknown, op, &c("1")));
            assert!(!compare(&c("1"), op, &Const::Unknown));
        }
    }

    #[test]
    fn unknown_is_contagious() {
        let u = Const::Unknown;
        assert_eq!(binary_op(&u, Add, &c("1")), u);
        assert_eq!(binary_op(&c("1i"), Mul, &u), u);
        assert_eq!(binary_op(&c("\"a\""), Add, &u), u);
        assert_eq!(unary_op(UnOp::Neg, &u, 0), u);
        assert_eq!(shift(&u, Shl, 3), u);
        assert_eq!(make_imag(&u), u);
        assert_eq!((to_int(&u), to_float(&u), to_complex(&u)), (u.clone(), u.clone(), u.clone()));
        assert_eq!((sign(&u), bit_len(&u), string_len(&u)), (1, 0, 0));
    }

    #[test]
    fn strings() {
        assert_eq!(bin("\"foo\"", Add, "\"bar\""), Const::str(b"foobar"));
        assert_eq!(Const::str(b"a\"\\\n\x00\xff\xc3\xa9").to_string(), "\"a\\\"\\\\\\n\\x00\\xffé\"");
        assert_eq!(Const::str("\u{a0}\u{feff}\u{e0001}e\u{301}".as_bytes()).to_string(), "\"\\u00a0\\ufeff\\U000e0001e\u{301}\"");
        assert_eq!(Const::str("a\u{34f}\u{fe0f}".as_bytes()).to_string(), "\"a\u{34f}\u{fe0f}\"");
        let long = Const::str(&[b'x'; 100]);
        assert_eq!(long.to_string(), format!("\"{}...", "x".repeat(68)));
        assert_eq!(long.exact_string(), format!("\"{}\"", "x".repeat(100)));
        assert_eq!(Const::str(&[b'x'; 70]).to_string(), format!("\"{}\"", "x".repeat(70)));
        assert_eq!(quote_rune('a' as u32), "'a'");
        assert_eq!(quote_rune('\'' as u32), "'\\''");
        assert_eq!(quote_rune('"' as u32), "'\"'");
    }

    #[test]
    fn formatting() {
        for (s, want) in [
            ("0.0", "0"), ("1.0", "1"), ("0.1", "0.1"), ("3.14159265358979", "3.14159"), ("100000.0", "100000"), ("1e6", "1e+06"), ("1e-4", "0.0001"),
            ("1e-5", "1e-05"), ("1234567.5", "1.23457e+06"), ("100000.5", "100000.5"), ("0x1p-1074", "4.94066e-324"), ("1e308", "1e+308"),
            ("1e309", "1e+309"), ("-1.5", "-1.5"), ("1e1000", "1e+1000"), ("123456.0", "123456"),
        ] {
            assert_eq!(c(s).to_string(), want, "{s}");
        }
        assert_eq!(c("0.75").exact_string(), "3/4");
        assert_eq!(c("2.0").exact_string(), "2");
        assert_eq!(c("0x1p5000").exact_string(), "0x.8p+5001");
        assert_eq!(c("-0x13p5000").exact_string(), "-0x.98p+5005");
        assert_eq!(complex("0.5", "1").exact_string(), "(1/2 + 1i)");
        assert_eq!(Const::Unknown.to_string(), "unknown");
    }

    #[test]
    fn float64_values() {
        for x in [0.1, 1e300, 5e-324, -2.5, f64::MAX, f64::MIN_POSITIVE] {
            assert_eq!(float64_val(&make_float64(x)), x);
        }
        assert_eq!(make_float64(-0.0), c("0.0"));
        assert_eq!(make_float64(f64::NAN), Const::Unknown);
        assert_eq!(make_float64(f64::INFINITY), Const::Unknown);
        assert_eq!(float64_val(&c("9007199254740993")), 9007199254740992.0);
        assert_eq!(float32_val(&c("16777217")), 16777216.0);
        assert_eq!(float32_val(&shift(&c("1"), Shl, 128)), f32::INFINITY);
        // The quotient of huge values is an ordinary number.
        let x = binary_op(&c("1e100000"), Div, &c("8e100000"));
        assert_eq!(float64_val(&x), 0.125);
    }
}
