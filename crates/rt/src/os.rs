//! Services of the operating system.

use crate::types::Pair;
use std::ptr::null_mut;

unsafe fn clock(id: libc::clockid_t) -> libc::timespec {
    let mut t = std::mem::zeroed();
    libc::clock_gettime(id, &mut t);
    t
}
#[no_mangle]
pub unsafe extern "C" fn rt_nanotime() -> i64 {
    let t = clock(libc::CLOCK_MONOTONIC);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}
#[no_mangle]
pub unsafe extern "C" fn rt_walltime() -> Pair {
    let t = clock(libc::CLOCK_REALTIME);
    Pair(t.tv_sec as usize, t.tv_nsec as usize)
}

#[no_mangle]
pub unsafe extern "C" fn rt_exit(code: i32) -> ! {
    libc::_exit(code)
}
#[no_mangle]
pub unsafe extern "C" fn rt_abort() -> ! {
    libc::signal(libc::SIGABRT, libc::SIG_DFL);
    libc::abort()
}
/// Opens /dev/null in place of standard file descriptors that are closed. Oracle: fds_unix.go.
pub unsafe fn checkfds() {
    for i in 0..3 {
        if libc::fcntl(i, libc::F_GETFD) < 0 && libc::open(c"/dev/null".as_ptr(), libc::O_RDWR) != i {
            crate::fatal("cannot open standard fds");
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_breakpoint() {
    std::arch::asm!("int3");
}
/// Returns the negated error number on failure, as runtime.write does.
#[no_mangle]
pub unsafe extern "C" fn rt_write(fd: usize, p: *const u8, n: i32) -> i32 {
    match libc::write(fd as i32, p.cast(), n as usize) {
        -1 => -*libc::__errno_location(),
        n => n as i32,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_read(fd: i32, p: *mut u8, n: i32) -> i32 {
    match libc::read(fd, p.cast(), n as usize) {
        -1 => -*libc::__errno_location(),
        n => n as i32,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_fcntl(fd: i32, cmd: i32, arg: i32) -> Pair {
    match libc::fcntl(fd, cmd, arg) {
        -1 => Pair(usize::MAX, *libc::__errno_location() as usize),
        n => Pair(n as usize, 0),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_getrandom(p: *mut u8, n: usize) -> i64 {
    libc::getrandom(p.cast(), n, 0) as i64
}
#[no_mangle]
pub unsafe extern "C" fn rt_numcpu() -> i64 {
    let mut set: libc::cpu_set_t = std::mem::zeroed();
    if libc::sched_getaffinity(0, size_of_val(&set), &mut set) != 0 {
        return 1;
    }
    libc::CPU_COUNT(&set).max(1) as i64
}
#[no_mangle]
pub unsafe extern "C" fn rt_yield() {
    libc::sched_yield();
}
#[no_mangle]
pub unsafe extern "C" fn rt_usleep(us: u32) {
    let t = libc::timespec { tv_sec: us as i64 / 1_000_000, tv_nsec: us as i64 % 1_000_000 * 1000 };
    libc::nanosleep(&t, null_mut());
}
#[no_mangle]
pub extern "C" fn rt_spin(n: u32) {
    (0..n).for_each(|_| std::hint::spin_loop());
}

/// Memory that is never freed and not scanned by the collector.
#[no_mangle]
pub unsafe extern "C" fn rt_persistentalloc(size: usize, align: usize) -> *mut u8 {
    let mut p = null_mut();
    if libc::posix_memalign(&mut p, align.max(8), size) != 0 {
        crate::fatal("runtime: cannot allocate memory");
    }
    libc::memset(p, 0, size);
    p.cast()
}
#[no_mangle]
pub extern "C" fn rt_itabs() -> Pair {
    let p = crate::program();
    Pair(p.itabs as usize, p.nitabs)
}
#[no_mangle]
pub extern "C" fn rt_typelinks() -> Pair {
    let p = crate::program();
    Pair(p.typelinks as usize, p.ntypelinks)
}
#[no_mangle]
pub unsafe extern "C" fn rt_cpuid(eax: u32, ecx: u32, out: &mut [u32; 4]) {
    let r = std::arch::x86_64::__cpuid_count(eax, ecx);
    *out = [r.eax, r.ebx, r.ecx, r.edx];
}
/// For C code of the program. `v` is null to remove the variable.
#[no_mangle]
pub unsafe extern "C" fn rt_setenv(k: *const libc::c_char, v: *const libc::c_char) {
    if v.is_null() {
        libc::unsetenv(k);
    } else {
        libc::setenv(k, v, 1);
    }
}
