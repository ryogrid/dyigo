//! Random bytes from the vDSO's getrandom (Linux 6.11 and later), as gc's runtime/vgetrandom_linux.go: no system call per read.
//! crypto/rand reaches it through `runtime.vgetrandom` (overlay/runtime/misc.go).

use std::sync::OnceLock;

type GetRandom = unsafe extern "C" fn(buf: *mut u8, len: usize, flags: u32, state: *mut u8, state_len: usize) -> isize;

struct Vdso {
    f: GetRandom,
    state_size: usize,
    prot: i32,
    flags: i32,
}

/// The vDSO's `__vdso_getrandom` and the parameters of its states, if the kernel has it.
fn vdso() -> Option<&'static Vdso> {
    static V: OnceLock<Option<Vdso>> = OnceLock::new();
    V.get_or_init(|| unsafe { find() }).as_ref()
}

unsafe fn find() -> Option<Vdso> {
    let base = libc::getauxval(libc::AT_SYSINFO_EHDR) as *const u8;
    if base.is_null() {
        return None;
    }
    let ehdr = &*(base as *const libc::Elf64_Ehdr);
    if &ehdr.e_ident[..4] != b"\x7fELF" || ehdr.e_shoff == 0 {
        return None;
    }
    // The load bias: the address of the image minus the virtual address of its first loadable segment.
    let phdrs = std::slice::from_raw_parts(base.add(ehdr.e_phoff as usize) as *const libc::Elf64_Phdr, ehdr.e_phnum as usize);
    let load = phdrs.iter().find(|p| p.p_type == libc::PT_LOAD)?;
    let bias = base as usize - load.p_vaddr as usize + load.p_offset as usize;
    let shdrs = std::slice::from_raw_parts(base.add(ehdr.e_shoff as usize) as *const libc::Elf64_Shdr, ehdr.e_shnum as usize);
    let dynsym = shdrs.iter().find(|s| s.sh_type == 11 /* SHT_DYNSYM */)?;
    let strtab = &shdrs[dynsym.sh_link as usize];
    let syms = std::slice::from_raw_parts(base.add(dynsym.sh_offset as usize) as *const libc::Elf64_Sym, (dynsym.sh_size / dynsym.sh_entsize.max(1)) as usize);
    let names = base.add(strtab.sh_offset as usize);
    let sym = syms.iter().find(|s| {
        let n = std::ffi::CStr::from_ptr(names.add(s.st_name as usize).cast());
        n.to_bytes() == b"__vdso_getrandom" && s.st_value != 0
    })?;
    let f: GetRandom = std::mem::transmute(bias + sym.st_value as usize);
    // The parameters: a null buffer and a state length of all ones (vgetrandomInit).
    let mut params = [0u32; 16];
    if f(std::ptr::null_mut(), 0, 0, params.as_mut_ptr().cast(), usize::MAX) != 0 || params[0] == 0 {
        return None;
    }
    Some(Vdso { f, state_size: params[0] as usize, prot: params[1] as i32, flags: params[2] as i32 })
}

thread_local! {
    /// The state of this thread, which only it uses; null until the first read.
    static STATE: std::cell::Cell<*mut u8> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// One state, from a page that the kernel's parameters say how to map. States do not cross pages.
unsafe fn new_state(v: &Vdso) -> *mut u8 {
    static FREE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let mut free = FREE.lock().unwrap();
    if free.is_empty() {
        let page = 4096;
        let size = v.state_size.next_multiple_of(64);
        let p = libc::mmap(std::ptr::null_mut(), page, v.prot, v.flags, -1, 0);
        if p == libc::MAP_FAILED {
            return std::ptr::null_mut();
        }
        let mut at = p as usize;
        while at + v.state_size <= p as usize + page {
            free.push(at);
            at += size;
        }
    }
    free.pop().map_or(std::ptr::null_mut(), |p| p as *mut u8)
}

/// Fills `n` bytes at `p`: the result of the vDSO call (bytes or -errno), or `isize::MIN` if the vDSO has no getrandom. Called
/// on the goroutine's stack; no goroutine switch happens inside, so the thread's state is used by one call at a time.
#[no_mangle]
pub unsafe extern "C" fn rt_vgetrandom(p: *mut u8, n: usize, flags: u32) -> isize {
    let Some(v) = vdso() else { return isize::MIN };
    let mut state = STATE.with(|s| s.get());
    if state.is_null() {
        state = new_state(v);
        if state.is_null() {
            return isize::MIN;
        }
        STATE.with(|s| s.set(state));
    }
    (v.f)(p, n, flags, state, v.state_size)
}
