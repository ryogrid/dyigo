//! Signal handlers. Oracle: runtime/signal_unix.go, sigqueue.go.

use crate::sched::{self, getg};
use crate::symtab::fatal_signal;
use crate::write_stderr;
use std::fmt::Write;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

type Handler = extern "C" fn(i32, *mut libc::siginfo_t, *mut libc::c_void);

unsafe fn handle(sig: i32, f: Handler, flags: i32) {
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = f as *const () as usize;
    sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | flags;
    libc::sigfillset(&mut sa.sa_mask);
    libc::sigaction(sig, &sa, null_mut());
}

pub unsafe fn init() {
    handle(sched::STOP_SIGNAL, sched::stop_handler, libc::SA_RESTART);
    // Not blocked while handled: a fault in Go code does not return from here.
    for s in [libc::SIGSEGV, libc::SIGBUS] {
        handle(s, fault, libc::SA_NODEFER);
    }
    (1..65).filter(|s| harmless(*s)).for_each(|s| handle(s, ignore, libc::SA_RESTART));
    // Writes to broken pipes fail; package os asks for the signal if it matters.
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
}

/// Signals that have no effect on Go programs unless they ask for them, but otherwise end the
/// process: those with just _SigNotify in sigtab_linux_generic.go.
fn harmless(sig: i32) -> bool {
    const LIST: [i32; 9] = [
        libc::SIGUSR1, libc::SIGUSR2, libc::SIGALRM, libc::SIGXCPU, libc::SIGXFSZ, libc::SIGVTALRM, libc::SIGPROF, libc::SIGIO, libc::SIGPWR,
    ];
    LIST.contains(&sig) || sig >= 35
}
extern "C" fn ignore(_: i32, _: *mut libc::siginfo_t, _: *mut libc::c_void) {}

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

/// Ends the program as sighandler and fatalsignal of the oracle do.
extern "C" fn fatal_in_c(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    let name = match sig {
        libc::SIGSEGV => "SIGSEGV: segmentation violation",
        libc::SIGBUS => "SIGBUS: bus error",
        libc::SIGFPE => "SIGFPE: floating-point exception",
        libc::SIGILL => "SIGILL: illegal instruction",
        _ => "SIGABRT: abort",
    };
    unsafe {
        let g = getg();
        // The first thread only waits, and gets signals sent to the process.
        if g.is_null() && libc::gettid() != libc::getpid() {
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
        if !g.is_null() && (*g).status == sched::Status::Foreign {
            let _ = write!(Stderr, "\nsignal arrived during cgo execution\n\ngoroutine {} [syscall]:", (*g).id);
        }
        write_stderr(b"\n");
        libc::_exit(2)
    }
}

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

extern "C" fn fault(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        let g = getg();
        if g.is_null() && crate::cgo::enabled() || !g.is_null() && (*g).status == sched::Status::Foreign {
            fatal_in_c(sig, info, uc);
        }
        let addr = (*info).si_addr() as usize;
        if !g.is_null() && addr < (*g).stack_lo + 65536 && addr + (1 << 20) > (*g).stack_lo {
            let (sp, lo, hi) = ((*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RSP as usize], (*g).stack_lo, (*g).stack_hi);
            let text = format!("runtime: goroutine stack exceeds 1000000000-byte limit\nruntime: sp={sp:#x} stack=[{lo:#x}, {hi:#x}]\n");
            write_stderr(text.as_bytes());
            fatal_signal("stack overflow", uc.cast());
        }
        let regs = &mut (*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
        let sp = regs[libc::REG_RSP as usize] as usize;
        let pc = regs[libc::REG_RIP as usize];
        if g.is_null() || sp < (*g).stack_lo || sp >= (*g).stack_hi || sched::lock_held() {
            write_stderr(format!("unexpected fault address {addr:#x} at pc={pc:#x}\n").as_bytes());
            fatal_signal(&format!("fault (signal {sig})"), uc.cast());
        }
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        (*uc.cast::<libc::ucontext_t>()).uc_sigmask = set;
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

extern "C" fn notify(sig: i32, _: *mut libc::siginfo_t, _: *mut libc::c_void) {
    unsafe {
        let errno = *libc::__errno_location();
        PENDING.fetch_or(1 << (sig - 1), SeqCst);
        ARRIVALS.fetch_add(1, SeqCst);
        sched::futex_wake(&ARRIVALS, 1);
        *libc::__errno_location() = errno;
    }
}

/// Waits for a signal. The goroutine counts as running, so a program that
/// handles signals is never deadlocked.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_recv() -> u32 {
    loop {
        let seen = ARRIVALS.load(SeqCst);
        let p = PENDING.load(SeqCst);
        if p != 0 {
            let s = p.trailing_zeros();
            PENDING.fetch_and(!(1 << s), SeqCst);
            return s + 1;
        }
        RECEIVING.store(1, SeqCst);
        sched::futex_wait(&ARRIVALS, seen);
        RECEIVING.store(0, SeqCst);
    }
}
/// Have all signals that arrived been received?
#[no_mangle]
pub extern "C" fn rt_signal_idle() -> bool {
    PENDING.load(SeqCst) == 0 && RECEIVING.load(SeqCst) == 1
}
/// `action`: 0 = default, 1 = ignore, 2 = report to `rt_signal_recv`.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_set(sig: u32, action: i64) {
    let sig = sig as i32;
    // Signals of the runtime and those that cannot be handled.
    if [0, libc::SIGKILL, libc::SIGSTOP, libc::SIGSEGV, libc::SIGBUS, sched::STOP_SIGNAL, 32, 33].contains(&sig) {
        return;
    }
    match action {
        2 => handle(sig, notify, libc::SA_RESTART),
        0 if harmless(sig) => handle(sig, ignore, libc::SA_RESTART),
        0 if sig != libc::SIGPIPE => drop(libc::signal(sig, libc::SIG_DFL)),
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
/// the child, without the handlers of this program.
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
    // Only threads that collect garbage send STOP_SIGNAL, and wait for an answer.
    if how == 0 {
        sched::lock();
    }
    libc::pthread_sigmask(if how == 0 { libc::SIG_BLOCK } else { libc::SIG_UNBLOCK }, &set, null_mut());
    if how == 1 {
        sched::unlock();
    }
}
