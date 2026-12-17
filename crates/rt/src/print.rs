//! The print and println builtins. Oracle: runtime/print.go.

use crate::asm::getg;
use crate::lock::{lock, unlock};
use crate::runtime2::Mutex;
use crate::types::Str;
use crate::bytes;

/// Writes what print and println give: to the goroutine's `writebuf` if it has one (runtime tests use it), otherwise to
/// standard error. Oracle: gwrite.
unsafe fn write_stderr(b: &[u8]) {
    let g = getg();
    if g.is_null() || (*g).writebuf.ptr.is_null() || (*(*g).m).dying > 0 {
        return crate::write_stderr(b);
    }
    let w = &mut (*g).writebuf;
    let n = b.len().min((w.cap - w.len) as usize);
    std::ptr::copy_nonoverlapping(b.as_ptr(), w.ptr.cast::<u8>().add(w.len as usize), n);
    w.len += n as i64;
}

/// strconv.AppendFloat(v, 'g', -1, bits), given Rust's shortest `{:e}` form.
/// The exponent form starts at 1e+06 whatever the number of digits (fmtEFG).
fn shortest(v: f64, e: String) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "+Inf" } else { "-Inf" }.into();
    }
    let (sign, e) = e.strip_prefix('-').map_or(("", &e[..]), |r| ("-", r));
    let (m, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if !(-4..6).contains(&exp) {
        return format!("{sign}{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let digits = m.replace('.', "");
    let point = exp + 1;
    if point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat(-point as usize))
    } else if digits.len() as i32 <= point {
        format!("{sign}{digits}{}", "0".repeat(point as usize - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point as usize], &digits[point as usize..])
    }
}
pub fn float(v: f64) -> String {
    shortest(v, format!("{v:e}"))
}
pub fn float32(v: f32) -> String {
    shortest(v as f64, format!("{v:e}"))
}

/// The imaginary part always has a sign.
pub fn complex(r: String, i: String) -> String {
    let sign = if i.starts_with(['+', '-']) { "" } else { "+" };
    format!("({r}{sign}{i}i)")
}

#[no_mangle]
pub unsafe extern "C" fn rt_print_int(v: i64) {
    write_stderr(v.to_string().as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_uint(v: u64) {
    write_stderr(v.to_string().as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_float(v: f64) {
    write_stderr(float(v).as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_float32(v: f32) {
    write_stderr(float32(v).as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_complex(r: f64, i: f64) {
    write_stderr(complex(float(r), float(i)).as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_complex64(r: f32, i: f32) {
    write_stderr(complex(float32(r), float32(i)).as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_bool(v: bool) {
    write_stderr(if v { b"true" } else { b"false" })
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_string(p: *const u8, n: i64) {
    write_stderr(bytes(Str { ptr: p, len: n }))
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_ptr(p: u64) {
    write_stderr(format!("{p:#x}").as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_iface(t: u64, d: u64) {
    write_stderr(format!("({t:#x},{d:#x})").as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_slice(p: u64, n: i64, c: i64) {
    write_stderr(format!("[{n}/{c}]{p:#x}").as_bytes())
}

/// A print statement is not interleaved with those of other goroutines. The
/// lock is recursive because arguments of fatal errors are printed piecewise. While it is held,
/// the goroutine stays on its thread, which counts the calls.
static LOCK: Mutex = Mutex::new();

#[no_mangle]
pub unsafe extern "C" fn rt_print_lock() {
    let mp = (*getg()).m;
    (*mp).printlock += 1;
    if (*mp).printlock == 1 {
        lock(&LOCK);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_unlock() {
    let mp = (*getg()).m;
    (*mp).printlock -= 1;
    if (*mp).printlock == 0 {
        unlock(&LOCK);
    }
}
/// A string in quotes, with escapes for what is not printable ASCII. Oracle: printquoted.
#[no_mangle]
pub unsafe extern "C" fn rt_print_quoted(p: *const u8, n: i64) {
    let s = bytes(Str { ptr: p, len: n });
    let mut out = String::from("\"");
    let mut rest = s;
    while !rest.is_empty() {
        let (r, len) = bstr_decode(rest).map_or((None, 1), |(c, l)| (Some(c), l));
        match r {
            None => out.push_str(&format!("\\x{:02x}", rest[0])),
            Some('\n') => out.push_str("\\n"),
            Some('\r') => out.push_str("\\r"),
            Some('\t') => out.push_str("\\t"),
            Some(c @ ('\\' | '"')) => {
                out.push('\\');
                out.push(c);
            }
            Some(c) if (' '..='~').contains(&c) => out.push(c),
            Some(c) if (c as u32) < 127 => out.push_str(&format!("\\x{:02x}", c as u32)),
            Some(c) if (c as u32) < 0x1_0000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            Some(c) => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
        rest = &rest[len..];
    }
    out.push('"');
    write_stderr(out.as_bytes())
}
/// The first character of `b` and its length, or None if it does not begin with valid UTF-8.
fn bstr_decode(b: &[u8]) -> Option<(char, usize)> {
    let n = match b[0] {
        0..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    std::str::from_utf8(b.get(..n)?).ok().and_then(|s| s.chars().next()).map(|c| (c, n))
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_hex(v: u64) {
    write_stderr(format!("{v:#x}").as_bytes())
}
