//! Signal handlers. Oracle: runtime/signal_unix.go, sigqueue.go.

use crate::asm::getg;
use crate::lock::{futexsleep, futexwakeup};
use crate::proc::readgstatus;
use crate::runtime2::*;
use crate::symtab::fatal_signal;
use crate::write_stderr;
use std::fmt::Write;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering::*};

type Handler = extern "C" fn(i32, *mut libc::siginfo_t, *mut libc::c_void);

unsafe fn handle(sig: i32, f: Handler, flags: i32) {
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = f as *const () as usize;
    sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | flags;
    libc::sigfillset(&mut sa.sa_mask);
    libc::sigaction(sig, &sa, null_mut());
}

// ---- forwarding to handlers that C code installed before the program started. Oracle: sigfwdgo, dieFromSignal.

/// The handlers before the runtime's own, and whether they take three arguments.
static FWD: [std::sync::atomic::AtomicUsize; 65] = [const { std::sync::atomic::AtomicUsize::new(0) }; 65];
/// Signals that the runtime handles; dieFromSignal clears its bit (handlingSig).
static HANDLING: AtomicU64 = AtomicU64::new(!0);

unsafe fn save_handlers() {
    for s in 1..65 {
        let mut old: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(s, std::ptr::null(), &mut old) == 0 {
            FWD[s as usize].store(old.sa_sigaction, Relaxed);
        }
    }
}
fn is_panic_signal(sig: i32) -> bool {
    matches!(sig, libc::SIGSEGV | libc::SIGBUS | libc::SIGFPE)
}
/// Is the signal not the runtime's matter, and has it been passed on to the handler before it, or ignored? Oracle: sigfwdgo.
unsafe fn forwarded(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) -> bool {
    let Some(f) = FWD.get(sig as usize).map(|f| f.load(Relaxed)) else { return false };
    if HANDLING.load(Relaxed) & 1 << sig == 0 {
        if f == libc::SIG_IGN {
            return true;
        }
        if f == libc::SIG_DFL {
            libc::signal(sig, libc::SIG_DFL);
            die_from_signal(sig);
        }
        call(f, sig, info, uc);
        return true;
    }
    if f == libc::SIG_DFL {
        return false;
    }
    let code = (*info).si_code;
    let from_user = code == libc::SI_USER || code == libc::SI_TKILL;
    if (from_user || !is_panic_signal(sig)) && sig != libc::SIGPIPE {
        return false;
    }
    // In Go code the runtime handles it.
    let g = getg();
    if !g.is_null() && !(*g).m.is_null() && !(*(*g).m).curg.is_null() && !(*(*g).m).incgo && !only_c(g) {
        return false;
    }
    if f != libc::SIG_IGN {
        call(f, sig, info, uc);
    }
    true
}
unsafe fn call(f: usize, sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    // A handler of one argument ignores the others.
    let f: Handler = std::mem::transmute(f);
    f(sig, info, uc)
}
/// Ends the process with `sig`, through a handler of C code if one was there before the runtime's. Oracle: dieFromSignal.
pub unsafe fn die_from_signal(sig: i32) -> ! {
    let mut set = std::mem::zeroed();
    libc::sigemptyset(&mut set);
    libc::sigaddset(&mut set, sig);
    libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, null_mut());
    HANDLING.fetch_and(!(1 << sig), SeqCst);
    libc::raise(sig);
    libc::usleep(1000);
    libc::signal(sig, libc::SIG_DFL);
    libc::raise(sig);
    libc::usleep(1000);
    libc::_exit(2)
}

pub unsafe fn init() {
    save_handlers();
    // Not blocked while handled: a fault in Go code does not return from here.
    for s in [libc::SIGSEGV, libc::SIGBUS] {
        handle(s, fault, libc::SA_NODEFER);
    }
    // Writes to broken pipes fail; package os asks for the signal if it matters.
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    for s in 1..65 {
        set_default(s);
    }
    // For good, so that a signal still pending after a profile has stopped does nothing (crates/rt/src/cpuprof.rs).
    handle(libc::SIGPROF, crate::cpuprof::prof, libc::SA_RESTART);
}

const ALT_STACK: usize = 1 << 20;

/// Signals are handled on a stack of their own, unless C code has given the thread one.
pub unsafe fn minit(mp: *mut M) {
    let mut ss: libc::stack_t = std::mem::zeroed();
    libc::sigaltstack(std::ptr::null(), &mut ss);
    (*mp).own_altstack = ss.ss_flags & libc::SS_DISABLE != 0;
    if (*mp).own_altstack {
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        let p = libc::mmap(null_mut(), ALT_STACK, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        ss = libc::stack_t { ss_sp: p, ss_flags: 0, ss_size: ALT_STACK };
        libc::sigaltstack(&ss, null_mut());
    }
}
pub unsafe fn unminit(mp: *mut M) {
    if (*mp).own_altstack {
        let mut old: libc::stack_t = std::mem::zeroed();
        let off = libc::stack_t { ss_sp: null_mut(), ss_flags: libc::SS_DISABLE, ss_size: 0 };
        libc::sigaltstack(&off, &mut old);
        libc::munmap(old.ss_sp, old.ss_size);
    }
}

// ---- system calls on every thread

/// Arguments and result of a system call that each thread makes in the handler of SIGURG.
static THREAD_SYSCALL: AtomicPtr<[usize; 8]> = AtomicPtr::new(null_mut());

/// Result and errno.
unsafe fn raw_syscall(a: &[usize; 8]) -> (usize, usize) {
    match libc::syscall(a[0] as i64, a[1], a[2], a[3], a[4], a[5], a[6]) {
        -1 => (usize::MAX, *libc::__errno_location() as usize),
        r => (r as usize, 0),
    }
}
extern "C" fn perthread_syscall(_: i32, _: *mut libc::siginfo_t, _: *mut libc::c_void) {
    unsafe {
        let (g, call) = (getg(), THREAD_SYSCALL.load(Acquire));
        if g.is_null() || call.is_null() || !(*(*g).m).need_perthread_syscall.swap(false, SeqCst) {
            return; // an ordinary SIGURG, which nobody minds
        }
        let errno = *libc::__errno_location();
        if raw_syscall(&*call) != ((*call)[7], 0) {
            // The state of the process is inconsistent.
            write_stderr(b"AllThreadsSyscall results differ between threads\n");
            crate::fatal("AllThreadsSyscall6 results differ between threads; runtime corrupted");
        }
        *libc::__errno_location() = errno;
        DONE.fetch_add(1, SeqCst);
    }
}
/// Threads that have made the system call.
static DONE: AtomicU32 = AtomicU32::new(0);

/// See proc::rt_all_threads_syscall.
pub unsafe fn all_threads_syscall(a: *mut [usize; 8], others: impl Iterator<Item = *mut M>) -> usize {
    let (r, errno) = raw_syscall(&*a);
    if errno == 0 {
        (*a)[7] = r;
        let mut old = std::mem::zeroed();
        libc::sigaction(libc::SIGURG, std::ptr::null(), &mut old);
        THREAD_SYSCALL.store(a, SeqCst);
        DONE.store(0, SeqCst);
        handle(libc::SIGURG, perthread_syscall, libc::SA_RESTART);
        let mut n = 0;
        for mp in others {
            (*mp).need_perthread_syscall.store(true, SeqCst);
            libc::pthread_kill((*mp).thread, libc::SIGURG);
            n += 1;
        }
        while DONE.load(SeqCst) != n {
            libc::sched_yield();
        }
        THREAD_SYSCALL.store(null_mut(), SeqCst);
        libc::sigaction(libc::SIGURG, &old, null_mut());
    }
    errno
}

/// What sigtable (sigtab_linux_generic.go) says about signals that the program has not asked for.
unsafe fn set_default(sig: i32) {
    match sig {
        libc::SIGQUIT | libc::SIGABRT | libc::SIGTRAP | libc::SIGSTKFLT | libc::SIGSYS | libc::SIGILL | libc::SIGFPE => handle(sig, throw, 0),
        // They end or stop the process by default, unless its parent has them ignored.
        libc::SIGHUP | libc::SIGINT if INITIALLY_IGNORED.load(Relaxed) & 1 << sig != 0 => drop(libc::signal(sig, libc::SIG_IGN)),
        libc::SIGHUP | libc::SIGINT => {
            let mut old: libc::sigaction = std::mem::zeroed();
            libc::sigaction(sig, std::ptr::null(), &mut old);
            if old.sa_sigaction == libc::SIG_IGN {
                INITIALLY_IGNORED.fetch_or(1 << sig, Relaxed);
            } else {
                libc::signal(sig, libc::SIG_DFL);
            }
        }
        libc::SIGTERM | libc::SIGCONT | libc::SIGTSTP | libc::SIGTTIN | libc::SIGTTOU => drop(libc::signal(sig, libc::SIG_DFL)),
        // Those without effect are not ignored, because child processes would inherit that.
        _ if !reserved(sig) && sig != libc::SIGPIPE => handle(sig, nothing, libc::SA_RESTART),
        _ => {}
    }
}
static INITIALLY_IGNORED: AtomicU64 = AtomicU64::new(0);
/// SIGHUP and SIGINT as bits, if they were ignored when the program started.
#[no_mangle]
pub extern "C" fn rt_signals_ignored() -> u64 {
    INITIALLY_IGNORED.load(Relaxed)
}

extern "C" fn nothing(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe { forwarded(sig, info, uc) };
}

extern "C" fn throw(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    if unsafe { forwarded(sig, info, uc) } {
        return;
    }
    let name = match sig {
        libc::SIGQUIT => "SIGQUIT: quit",
        libc::SIGABRT => "SIGABRT: abort",
        libc::SIGTRAP => "SIGTRAP: trace trap",
        libc::SIGSTKFLT => "SIGSTKFLT: stack fault",
        libc::SIGSYS => "SIGSYS: bad system call",
        libc::SIGILL => "SIGILL: illegal instruction",
        libc::SIGSEGV => "SIGSEGV: segmentation violation",
        libc::SIGBUS => "SIGBUS: bus error",
        _ => "SIGFPE: floating-point exception",
    };
    unsafe {
        crate::rt_crashing();
        let pc = (*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RIP as usize];
        write_stderr(format!("{name}\nPC={pc:#x} m=0 sigcode={}\n\n", (*info).si_code).as_bytes());
        crate::symtab::trace_signal(uc.cast())
    }
}

/// Signals of the runtime and of libc, and those that cannot be handled.
fn reserved(sig: i32) -> bool {
    [0, libc::SIGKILL, libc::SIGSTOP, libc::SIGSEGV, libc::SIGBUS, 32, 33].contains(&sig)
}

/// For signals that mean a fault in C code. Go code does not cause them.
pub unsafe fn init_cgo() {
    for s in [libc::SIGABRT, libc::SIGFPE, libc::SIGILL] {
        handle(s, fatal_in_c, 0);
    }
}

/// Writes to standard error without the allocator, whose lock may be held.
struct Stderr;
impl std::fmt::Write for Stderr {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        unsafe { write_stderr(s.as_bytes()) };
        Ok(())
    }
}

/// Is the thread executing C code called by Go?
unsafe fn in_c(g: *const G) -> bool {
    !g.is_null() && g == (*(*g).m).g0 && (*(*g).m).incgo
}
/// Is it a thread of C code outside of calls to Go?
unsafe fn only_c(g: *const G) -> bool {
    g.is_null() || g == (*(*g).m).g0 && (*(*g).m).isextra && (*(*g).m).ncgo == 0
}

/// Ends the program as sighandler and fatalsignal of the oracle do.
extern "C" fn fatal_in_c(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    if unsafe { forwarded(sig, info, uc) } {
        return;
    }
    let name = match sig {
        libc::SIGSEGV => "SIGSEGV: segmentation violation",
        libc::SIGBUS => "SIGBUS: bus error",
        libc::SIGFPE => "SIGFPE: floating-point exception",
        libc::SIGILL => "SIGILL: illegal instruction",
        _ => "SIGABRT: abort",
    };
    unsafe {
        let g = getg();
        if only_c(g) {
            // raisebadsignal: the matter of C code alone.
            libc::signal(sig, libc::SIG_DFL);
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, sig);
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, null_mut());
            libc::raise(sig);
        }
        let pc = (*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RIP as usize];
        let _ = write!(Stderr, "{name}\nPC={pc:#x} m=0 sigcode={}", (*info).si_code as i64 as u64);
        if sig == libc::SIGSEGV || sig == libc::SIGBUS {
            let _ = write!(Stderr, " addr={:#x}", (*info).si_addr() as usize);
        }
        if in_c(g) {
            write_stderr(b"\nsignal arrived during cgo execution\n\n");
            // The frames of the C code, if SetCgoTraceback has given the means. Oracle: cgoSigtramp, printCgoTraceback.
            let mut buf = [0usize; 32];
            let n = crate::cgo::traceback(0, uc as usize, &mut buf, true);
            if n > 0 {
                crate::cgo::print_traceback(&buf[..n], true);
            }
            // The C code may hold the lock of malloc, which the traceback needs.
            libc::signal(libc::SIGALRM, libc::SIG_DFL);
            libc::alarm(3);
            crate::symtab::trace_syscall((*(*g).m).curg);
        }
        write_stderr(b"\n");
        libc::_exit(2)
    }
}

// An empty table, in case that the program has none.
std::arch::global_asm!(".section go_faultmaps,\"a\",@progbits", ".byte 1, 0, 0, 0", ".long 0", ".text");

// Continues on the stack of the faulting goroutine as if it had called
// rtSigpanic at the faulting instruction.
std::arch::global_asm!(
    ".globl rt_sigpanic", ".globl rt_sigpanic_end", "rt_sigpanic:", "push rbp", "mov rbp, rsp", "and rsp, -16", "call {f}", "ud2", "rt_sigpanic_end:", f = sym sigpanic,
);
extern "C" {
    pub fn rt_sigpanic();
    pub fn rt_sigpanic_end();
}
extern "C" fn sigpanic(sig: u32, code: usize, addr: usize, pc: usize) -> ! {
    (crate::program().hooks.sigpanic)(sig, code, addr, pc)
}

extern "C" {
    // Made by the linker from the sections that LLVM's pass ImplicitNullChecks emits.
    static __start_go_faultmaps: u8;
    static __stop_go_faultmaps: u8;
}

/// Where to go on if the instruction at `pc` found a nil pointer: the call of rt_panic_nil that the
/// check would have led to. The format is that of llvm/CodeGen/FaultMaps.h.
unsafe fn nil_handler(pc: usize) -> Option<usize> {
    let (mut p, end) = (&raw const __start_go_faultmaps, &raw const __stop_go_faultmaps);
    let word = |p: *const u8| p.cast::<u32>().read_unaligned();
    while p < end {
        // Of each object file: version, number of functions.
        let n = word(p.add(4));
        p = p.add(8);
        for _ in 0..n {
            // Address, number of instructions, and for each: kind, its offset and that of the handler.
            let (start, n) = (p.cast::<usize>().read_unaligned(), word(p.add(8)) as usize);
            p = p.add(16);
            if pc >= start {
                let found = (0..n).map(|i| p.add(12 * i)).find(|e| start + word(e.add(4)) as usize == pc);
                if let Some(e) = found {
                    return Some(start + word(e.add(8)) as usize);
                }
            }
            p = p.add(12 * n);
        }
    }
    None
}

extern "C" fn fault(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        if matches!((*info).si_code, libc::SI_USER | libc::SI_TKILL) {
            return throw(sig, info, uc); // no fault, but sent by somebody
        }
        // A fault in C code, which a handler of C installed before the program started may handle.
        if forwarded(sig, info, uc) {
            return;
        }
        let g = getg();
        if crate::cgo::enabled() && (only_c(g) || in_c(g)) {
            fatal_in_c(sig, info, uc);
        }
        let addr = (*info).si_addr() as usize;
        let regs = &mut (*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
        let sp = regs[libc::REG_RSP as usize] as usize;
        let pc = regs[libc::REG_RIP as usize];
        // Oracle: canpanic.
        let sane = |mp: *const M| g == (*mp).curg && (*mp).locks == 0 && (*mp).mallocing == 0 && (*mp).preemptoff.len == 0 && (*mp).dying == 0;
        if g.is_null() || !sane((*g).m) || sp < (*g).stack.lo || sp >= (*g).stack.hi || readgstatus(g) & !crate::runtime2::Gscan != Grunning {
            write_stderr(format!("unexpected fault address {addr:#x} at pc={pc:#x}\n").as_bytes());
            fatal_signal(&format!("fault (signal {sig})"), uc.cast());
        }
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        (*uc.cast::<libc::ucontext_t>()).uc_sigmask = set;
        if let Some(handler) = nil_handler(pc as usize) {
            regs[libc::REG_RIP as usize] = handler as i64;
            return;
        }
        let sp = sp - 128 - 8; // below the red zone, with the return address
        *(sp as *mut i64) = pc;
        regs[libc::REG_RSP as usize] = sp as i64;
        regs[libc::REG_RDI as usize] = sig as i64;
        regs[libc::REG_RSI as usize] = (*info).si_code as i64;
        regs[libc::REG_RDX as usize] = addr as i64;
        regs[libc::REG_RCX as usize] = pc;
        regs[libc::REG_RIP as usize] = rt_sigpanic as *const () as i64;
    }
}

// ---- os/signal

static PENDING: AtomicU64 = AtomicU64::new(0);
/// Changes with every arrival; a futex.
static ARRIVALS: AtomicU32 = AtomicU32::new(0);
static RECEIVING: AtomicU32 = AtomicU32::new(0);

/// Signals that the program wants to receive.
static WANTED: AtomicU64 = AtomicU64::new(0);
/// Handlers that have not finished.
static DELIVERING: AtomicU32 = AtomicU32::new(0);

extern "C" fn notify(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        if forwarded(sig, info, uc) {
            return;
        }
        let errno = *libc::__errno_location();
        DELIVERING.fetch_add(1, SeqCst);
        if WANTED.load(SeqCst) & 1 << (sig - 1) != 0 {
            PENDING.fetch_or(1 << (sig - 1), SeqCst);
            ARRIVALS.fetch_add(1, SeqCst);
            futexwakeup(&ARRIVALS, 1);
        } else {
            // It arrived just before signal.Stop: as if it had been after.
            libc::raise(sig);
        }
        DELIVERING.fetch_sub(1, SeqCst);
        *libc::__errno_location() = errno;
    }
}

/// The number of signals received so far, for `rt_signal_wait`.
#[no_mangle]
pub extern "C" fn rt_signal_arrivals() -> u32 {
    ARRIVALS.load(SeqCst)
}
/// A signal that has arrived, or 0.
#[no_mangle]
pub extern "C" fn rt_signal_poll() -> u32 {
    let p = PENDING.load(SeqCst);
    if p == 0 {
        return 0;
    }
    PENDING.fetch_and(!(p & p.wrapping_neg()), SeqCst);
    p.trailing_zeros() + 1
}
/// Sleeps until there are more arrivals than `seen`. In a system call for the scheduler, so a
/// program that handles signals is never deadlocked.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_wait(seen: u32) {
    RECEIVING.store(1, SeqCst);
    futexsleep(&ARRIVALS, seen, -1);
    RECEIVING.store(0, SeqCst);
}
/// Have all signals that arrived been received?
#[no_mangle]
pub extern "C" fn rt_signal_idle() -> bool {
    DELIVERING.load(SeqCst) == 0 && PENDING.load(SeqCst) == 0 && RECEIVING.load(SeqCst) == 1
}
/// `action`: 0 = default, 1 = ignore, 2 = report to `rt_signal_recv`.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_set(sig: u32, action: i64) {
    let sig = sig as i32;
    if reserved(sig) {
        return;
    }
    let bit = 1 << (sig - 1);
    if action == 2 {
        WANTED.fetch_or(bit, SeqCst);
    } else {
        WANTED.fetch_and(!bit, SeqCst);
    }
    match action {
        2 => handle(sig, notify, libc::SA_RESTART),
        0 if sig != libc::SIGPIPE => set_default(sig),
        _ => drop(libc::signal(sig, libc::SIG_IGN)),
    }
}
/// After a write to a broken standard output.
#[no_mangle]
pub unsafe extern "C" fn rt_sigpipe() {
    let mut old = std::mem::zeroed();
    libc::sigaction(libc::SIGPIPE, std::ptr::null(), &mut old);
    if old.sa_sigaction == libc::SIG_IGN {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::raise(libc::SIGPIPE);
        libc::_exit(2);
    }
}

/// Around fork: 0 blocks all signals, 1 unblocks them in the parent. 2 does so in
/// the child, without the handlers of this program. Neither must be interrupted in between.
#[no_mangle]
pub unsafe extern "C" fn rt_signals_block(how: i64) {
    let mut set = std::mem::zeroed();
    libc::sigfillset(&mut set);
    if how == 2 {
        for s in 1..65 {
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(s, std::ptr::null(), &mut old) == 0 && (old.sa_sigaction != libc::SIG_IGN || s == libc::SIGPIPE) {
                libc::signal(s, libc::SIG_DFL);
            }
        }
    }
    static mut OLD: libc::sigset_t = unsafe { std::mem::zeroed() };
    if how == 0 {
        // The caller holds syscall.ForkLock.
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, &raw mut OLD);
    } else {
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const OLD, null_mut());
    }
}

/// The signal that led to the current panic, for overlay/runtime/panic.go.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_info() -> *mut usize {
    (&raw mut (*getg()).signal).cast()
}
