//! The only crate that talks to LLVM: textual IR in, object file out.
//! See design/00-overview.md, decision D1.

mod keep;
mod late;
#[path = "../../rt/src/level.rs"]
mod level;

pub use level::{has, ZEN3};

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null_mut, NonNull};
use std::sync::Once;

type Ref = *mut c_void;

extern "C" {
    fn LLVMParseCommandLineOptions(argc: c_int, argv: *const *const c_char, overview: *const c_char);
    fn malloc_trim(pad: usize) -> c_int;
    fn LLVMContextCreate() -> Ref;
    fn LLVMGetFirstFunction(m: Ref) -> Ref;
    fn LLVMGetNextFunction(f: Ref) -> Ref;
    fn LLVMCreateStringAttribute(c: Ref, key: *const c_char, n: c_uint, value: *const c_char, m: c_uint) -> Ref;
    fn LLVMAddAttributeAtIndex(f: Ref, index: c_uint, a: Ref);
    fn LLVMContextDispose(c: Ref);
    fn LLVMContextSetDiscardValueNames(c: Ref, discard: c_int);
    fn LLVMCreateMemoryBufferWithMemoryRangeCopy(data: *const c_char, len: usize, name: *const c_char) -> Ref;
    fn LLVMParseIRInContext(ctx: Ref, buf: Ref, module: *mut Ref, msg: *mut *mut c_char) -> c_int;
    fn LLVMVerifyModule(m: Ref, action: c_int, msg: *mut *mut c_char) -> c_int;
    fn LLVMDisposeModule(m: Ref);
    fn LLVMDisposeMessage(m: *mut c_char);
    fn LLVMPrintModuleToString(m: Ref) -> *mut c_char;
    fn LLVMInitializeX86TargetInfo();
    fn LLVMInitializeX86Target();
    fn LLVMInitializeX86TargetMC();
    fn LLVMInitializeX86AsmPrinter();
    fn LLVMInitializeX86AsmParser();
    fn LLVMGetTargetFromTriple(triple: *const c_char, target: *mut Ref, msg: *mut *mut c_char) -> c_int;
    fn LLVMCreateTargetMachine(
        t: Ref, triple: *const c_char, cpu: *const c_char, features: *const c_char,
        level: c_int, reloc: c_int, model: c_int,
    ) -> Ref;
    fn LLVMDisposeTargetMachine(t: Ref);
    fn LLVMGetHostCPUName() -> *mut c_char;
    fn LLVMGetHostCPUFeatures() -> *mut c_char;
    fn LLVMPassBuilderOptionsSetDebugLogging(o: Ref, on: c_int);
    fn LLVMCreatePassBuilderOptions() -> Ref;
    fn LLVMDisposePassBuilderOptions(o: Ref);
    fn LLVMRunPasses(m: Ref, passes: *const c_char, tm: Ref, o: Ref) -> Ref;
    fn LLVMGetErrorMessage(e: Ref) -> *mut c_char;
    fn LLVMDisposeErrorMessage(m: *mut c_char);
    fn LLVMTargetMachineEmitToFile(tm: Ref, m: Ref, file: *const c_char, kind: c_uint, msg: *mut *mut c_char) -> c_int;
}

pub const TRIPLE: &str = "x86_64-unknown-linux-gnu";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptLevel {
    None,
    Default,
}

/// LLVM's own limit is 250 with O3.
const INLINE_THRESHOLD: u32 = 600;
/// In modules with more text than this, the limit is that of LLVM: inlining takes far more than linear time
/// there. Only generated programs have such modules, since packages are split.
const LARGE_MODULE: usize = 6 << 20;

/// How to generate code.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Target {
    pub opt: OptLevel,
    /// Names of LLVM for the processor and its features.
    pub cpu: String,
    pub features: String,
    /// The pipeline of passes, and options of LLVM as for `opt`. For experiments, the variables
    /// DYIGO_PASSES and DYIGO_LLVM_ARGS set them.
    pub passes: Option<String>,
    pub args: Vec<String>,
}

impl Target {
    /// As arguments of the command that compiles a module in its own process (`from_args`).
    pub fn to_args(&self) -> Vec<String> {
        let opt = if self.opt == OptLevel::None { "0" } else { "2" };
        let mut v = vec![opt.to_string(), self.cpu.clone(), self.features.clone(), self.passes.clone().unwrap_or_else(|| "-".into())];
        v.extend(self.args.iter().cloned());
        v
    }
    pub fn from_args(a: &[String]) -> Target {
        let opt = if a[0] == "0" { OptLevel::None } else { OptLevel::Default };
        let passes = (a[3] != "-").then(|| a[3].clone());
        Target { opt, cpu: a[1].clone(), features: a[2].clone(), passes, args: a[4..].to_vec() }
    }
    /// For all processors of a level of x86-64, or `ZEN3`.
    pub fn level(opt: OptLevel, n: u8) -> Target {
        let (cpu, features) = match n {
            1 => ("x86-64".into(), ""),
            ZEN3 => ("x86-64-v3".into(), "+aes,+pclmul,+vaes,+vpclmulqdq,+sha,+adx"),
            _ => (format!("x86-64-v{n}"), ""),
        };
        let mut args: Vec<String> = std::env::var("DYIGO_LLVM_ARGS").unwrap_or_default().split_whitespace().map(Into::into).collect();
        if !args.iter().any(|a| a.starts_with("-inline-threshold")) {
            args.push(format!("-inline-threshold={INLINE_THRESHOLD}"));
        }
        // Loops versioned on run-time checks of aliasing, so that loads and stores can leave them: TPC-H on goopg 2 to 4 %
        // faster, text 0.03 % larger (design/llvm-hints/04-05-options.md).
        if !args.iter().any(|a| a.starts_with("-enable-loop-versioning-licm")) {
            args.push("-enable-loop-versioning-licm".into());
        }
        Target { opt, cpu, features: features.into(), passes: std::env::var("DYIGO_PASSES").ok(), args }
    }
    /// For the processor of this machine.
    pub fn native(opt: OptLevel) -> Target {
        let (cpu, features) = unsafe { (take_message(LLVMGetHostCPUName()), take_message(LLVMGetHostCPUFeatures())) };
        Target { cpu, features, ..Target::level(opt, 1) }
    }
}

fn init(args: &[String]) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        LLVMInitializeX86TargetInfo();
        LLVMInitializeX86Target();
        LLVMInitializeX86TargetMC();
        LLVMInitializeX86AsmPrinter();
        LLVMInitializeX86AsmParser();
        // place-safepoints is for loops only: functions begin with a check of the stack.
        // Explicit checks of nil only for modules on which LLVM 18's pass of implicit checks has crashed (`Target::implicit`).
        let implicit = if args.iter().any(|a| a == "-enable-implicit-null-checks=false") { "-enable-implicit-null-checks=false" } else { "-enable-implicit-null-checks" };
        let args: Vec<_> = ["dyigo", "-spp-no-entry", implicit].into_iter().chain(args.iter().map(|a| &**a)).map(|a| CString::new(a).unwrap()).collect();
        let options: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
        LLVMParseCommandLineOptions(options.len() as c_int, options.as_ptr(), std::ptr::null());
    });
}

unsafe fn take_message(msg: *mut c_char) -> String {
    if msg.is_null() {
        return "unknown LLVM error".into();
    }
    let s = CStr::from_ptr(msg).to_string_lossy().into_owned();
    LLVMDisposeMessage(msg);
    s
}

struct Guard(NonNull<c_void>, unsafe extern "C" fn(Ref));
impl Guard {
    fn new(p: Ref, drop: unsafe extern "C" fn(Ref)) -> Guard {
        Guard(NonNull::new(p).expect("LLVM returned null"), drop)
    }
    fn get(&self) -> Ref {
        self.0.as_ptr()
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0.as_ptr()) }
    }
}

/// Parses, verifies and optimises `ir`, and writes an object file to `out`.
/// With `print`, returns the optimised IR. Gives memory that LLVM has freed back to the system.
pub fn compile(name: &str, ir: String, t: &Target, out: Option<&Path>, print: bool) -> Result<Option<String>, String> {
    init(&t.args);
    let large = ir.len() > 1 << 20;
    let result = compile_module(name, ir, t, out, print);
    if large {
        // SAFETY: no conditions. The allocator would keep it for each thread.
        unsafe { malloc_trim(0) };
    }
    result
}
fn compile_module(name: &str, ir: String, t: &Target, out: Option<&Path>, print: bool) -> Result<Option<String>, String> {
    let opt = t.opt;
    let cname = CString::new(name).map_err(|e| e.to_string())?;
    let triple = CString::new(TRIPLE).unwrap();
    unsafe {
        let ctx = Guard::new(LLVMContextCreate(), LLVMContextDispose);
        // LLVMParseIRInContext takes ownership of the buffer.
        let buf = LLVMCreateMemoryBufferWithMemoryRangeCopy(ir.as_ptr().cast(), ir.len(), cname.as_ptr());
        let large = ir.len() > LARGE_MODULE;
        drop(ir); // it can be large
        let mut module = null_mut();
        let mut msg = null_mut();
        if LLVMParseIRInContext(ctx.get(), buf, &mut module, &mut msg) != 0 {
            return Err(format!("invalid IR: {}", take_message(msg)));
        }
        let module = Guard::new(module, LLVMDisposeModule);
        if !print {
            LLVMContextSetDiscardValueNames(ctx.get(), 1); // those of new values
        }
        let failed = LLVMVerifyModule(module.get(), 2, &mut msg) != 0;
        let text = take_message(msg); // always allocated by the verifier
        if failed {
            return Err(format!("IR verification failed: {text}"));
        }

        if large {
            let (key, value) = ("function-inline-threshold", "225");
            let a = LLVMCreateStringAttribute(ctx.get(), key.as_ptr().cast(), key.len() as c_uint, value.as_ptr().cast(), value.len() as c_uint);
            let mut f = LLVMGetFirstFunction(module.get());
            while !f.is_null() {
                LLVMAddAttributeAtIndex(f, u32::MAX, a); // of the function itself
                f = LLVMGetNextFunction(f);
            }
        }

        let mut target = null_mut();
        if LLVMGetTargetFromTriple(triple.as_ptr(), &mut target, &mut msg) != 0 {
            return Err(take_message(msg));
        }
        let level = if opt == OptLevel::None { 0 } else { 2 };
        let [cpu, features] = [&t.cpu, &t.features].map(|s| CString::new(&**s).unwrap());
        // reloc 1 = static (like gc's default build mode), code model 0 = default
        let tm = LLVMCreateTargetMachine(target, triple.as_ptr(), cpu.as_ptr(), features.as_ptr(), level, 1, 0);
        let tm = Guard::new(tm, LLVMDisposeTargetMachine);

        let passes = t.passes.as_deref().unwrap_or(if opt == OptLevel::None { "default<O0>" } else { "default<O3>" });
        let passes = CString::new(format!("{passes},function(place-safepoints)")).unwrap();
        let opts = Guard::new(LLVMCreatePassBuilderOptions(), LLVMDisposePassBuilderOptions);
        // For finding out what runs: DYIGO_PASS_LOG prints each pass of LLVM's pipeline as it runs.
        if std::env::var_os("DYIGO_PASS_LOG").is_some() {
            LLVMPassBuilderOptionsSetDebugLogging(opts.get(), 1);
        }
        let err = LLVMRunPasses(module.get(), passes.as_ptr(), tm.get(), opts.get());
        if !err.is_null() {
            let m = LLVMGetErrorMessage(err);
            let s = CStr::from_ptr(m).to_string_lossy().into_owned();
            LLVMDisposeErrorMessage(m);
            return Err(s);
        }
        late::remove_marks(module.get());
        // For finding faults: DYIGO_NO_LATE (all, or some of frame, change, keep) leaves out dyigo's own passes after LLVM's.
        let skip = std::env::var("DYIGO_NO_LATE").unwrap_or_default();
        if opt != OptLevel::None && skip != "all" {
            if !skip.contains("frame") {
                keep::drop_frame_barriers(module.get());
            }
            if !skip.contains("change") {
                late::change(ctx.get(), module.get());
            }
            // Last, since it is about what is computed in loops in the end.
            if !skip.contains("keep") {
                keep::run(module.get(), ctx.get());
            }
        }
        // For finding faults: DYIGO_VERIFY checks the module after dyigo's own passes.
        if std::env::var_os("DYIGO_VERIFY").is_some() {
            let mut m = null_mut();
            if LLVMVerifyModule(module.get(), 2, &mut m) != 0 {
                return Err(format!("module {name} is broken after dyigo's passes: {}", take_message(m)));
            }
        }
        let printed = print.then(|| take_message(LLVMPrintModuleToString(module.get())));
        if let Some(out) = out {
            let file = CString::new(out.to_str().ok_or("non-UTF-8 output path")?).map_err(|e| e.to_string())?;
            if LLVMTargetMachineEmitToFile(tm.get(), module.get(), file.as_ptr(), 1, &mut msg) != 0 {
                return Err(take_message(msg));
            }
            rename_sections(out).map_err(|e| e.to_string())?;
        }
        Ok(printed)
    }
}

/// Renames the section that tells linkers about the checks of the stack. They would change the checks
/// in functions that call C code, which in our case has room enough below the guard. The one with the
/// instructions that check for nil gets a name for which linkers define symbols.
fn rename_sections(object: &Path) -> std::io::Result<()> {
    const NAMES: [(&[u8], &[u8]); 2] = [(b".note.GNU-split-stack\0", b".note.xNU-split-stack\0"), (b".llvm_faultmaps\0", b"go_faultmaps\0")];
    let mut data = std::fs::read(object)?;
    for (old, new) in NAMES {
        // Names of sections are near the end. They can be the end of a longer one, ".rela...".
        if let Some(i) = data.windows(old.len()).rposition(|w| w == old) {
            data[i..i + new.len()].copy_from_slice(new);
        }
    }
    std::fs::write(object, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_and_emits() {
        let out = std::env::temp_dir().join(format!("dyigo-llvm-{}.o", std::process::id()));
        let ir = "define i64 @f() {\n %a = add i64 40, 2\n ret i64 %a\n}\n";
        let text = compile("t", ir.into(), &Target::level(OptLevel::Default, 1), Some(&out), true).unwrap().unwrap();
        assert!(text.contains("ret i64 42"), "{text}");
        assert_eq!(&std::fs::read(&out).unwrap()[..4], b"\x7fELF");
        std::fs::remove_file(out).unwrap();
    }

    #[test]
    fn reports_bad_ir() {
        assert!(compile("t", "define i64 @f() { ret i32 0 }".into(), &Target::level(OptLevel::None, 1), None, false).is_err());
    }
}
