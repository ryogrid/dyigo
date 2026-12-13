//! The dyigo runtime, generation 1 (design/04-runtime.md): one kernel thread per
//! goroutine and a stop-the-world mark and sweep collector.
//!
//! Conventions: `rt_*` functions are called by generated code. Go pointers must
//! never be stored in Rust heap memory, which the collector does not scan.
#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref)]
#![allow(non_upper_case_globals)]

pub mod chan;
pub mod gc;
pub mod map;
pub mod panic;
pub mod print;
pub mod sched;
pub mod strings;
pub mod types;

use types::{RType, Str};

/// What the compiler tells the runtime about the program.
#[repr(C)]
pub struct Program {
    pub main: extern "C" fn(),
    pub roots: *const Root,
    pub nroots: usize,
    /// Type of `func() string`, the signature of `error.Error`.
    pub error_sig: *const RType,
    pub string_type: *const RType,
}
#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
}

pub static mut PROGRAM: *const Program = std::ptr::null();

#[no_mangle]
pub unsafe extern "C" fn rt_start(p: *const Program) -> ! {
    PROGRAM = p;
    gc::init();
    panic::init();
    sched::run_main()
}

pub unsafe fn write_stderr(mut b: &[u8]) {
    while !b.is_empty() {
        let n = libc::write(2, b.as_ptr().cast(), b.len());
        if n < 0 {
            if *libc::__errno_location() == libc::EINTR {
                continue;
            }
            return;
        }
        b = &b[n as usize..];
    }
}

/// Reports an unrecoverable error and exits, like the Go function of this name.
pub unsafe fn fatal(msg: &str) -> ! {
    write_stderr(format!("fatal error: {msg}\n").as_bytes());
    libc::_exit(2)
}

pub(crate) unsafe fn bytes<'a>(s: Str) -> &'a [u8] {
    if s.len == 0 { &[] } else { std::slice::from_raw_parts(s.ptr, s.len as usize) }
}
