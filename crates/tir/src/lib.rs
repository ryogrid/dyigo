//! TIR, the typed intermediate representation between the checker and code
//! generation (design/01-architecture.md).
//!
//! It is monomorphic: all types are concrete and interned. Calls and other
//! operations with side effects are statements; expressions only read memory,
//! allocate, or panic. The lowering hoists calls out of expressions in source
//! order, which fixes the order of evaluation the way gc's order pass does.

pub mod types;
pub use dyigo_syntax::hash;
mod scc;
pub mod callers;
mod visit;

use num_bigint::BigInt;
pub use types::{Basic, Field, Kind, MethodDecl, Named, Sig, Ty, Types};
pub use scc::{callees, components, components_for_inlining};
pub use visit::{walk, walk_mut};

pub type VarId = u32;
pub type FuncId = u32;
pub type GlobalId = u32;
/// Loops, switches and labels that branches refer to; unique in the program.
pub type LabelId = u32;

#[derive(Default)]
pub struct Program {
    /// Go functions that the runtime calls, in the order it expects them.
    pub hooks: Vec<FuncId>,
    /// Functions that generated code or C code calls by their symbols.
    pub called: Vec<FuncId>,
    pub types: Types,
    /// Local variables of all functions.
    pub vars: Vec<Var>,
    pub funcs: Vec<Func>,
    pub globals: Vec<Global>,
    /// Initialises all packages and calls main.main.
    pub start: FuncId,
    /// Globals that assembly uses: assembly may write them (design/goasm/04).
    pub asm_globals: Vec<GlobalId>,
    /// The contents of `go_asm.h` for each package with assembly, by the path given to the assembler (design/goasm/04).
    pub asm_headers: Vec<(String, String)>,
    /// Method sets of the types whose values can be in interfaces, in the order
    /// of `types::method_order`.
    pub methods: dyigo_syntax::hash::HashMap<Ty, Vec<IfaceMethod>>,
    /// For an unnamed interface type and the index of a method: the functions that calls can reach, as
    /// `IfaceMethod::func`, if all are known.
    pub targets: dyigo_syntax::hash::HashMap<(Ty, usize), Vec<FuncId>>,
    /// The functions that call runtime.GC, by static calls; see `liveness.rs` in crates/emit.
    /// Nothing of theirs is on the stack except plain variables.
    pub collecting: dyigo_syntax::hash::HashSet<FuncId>,
}

#[derive(Clone, Debug)]
pub struct IfaceMethod {
    pub name: String,
    pub sig: Ty,
    /// Takes the interface data word as receiver. `None` if the method cannot be
    /// called through any interface of the program.
    pub func: Option<FuncId>,
    /// Takes the receiver itself; only if reflection can ask for it.
    pub direct: Option<FuncId>,
}

#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub ty: Ty,
    /// The function that declares it. Other functions refer to it by capture.
    pub owner: FuncId,
    pub addr_taken: bool,
    pub captured: bool,
    /// Assigned other than by its declaration.
    pub reassigned: bool,
    /// Assigned after the first closure captured it, or large: closures need its address.
    pub changed: bool,
    /// Outlives its scope. Set by the escape analysis, only if `by_ref`.
    pub heap: bool,
}

impl Var {
    /// Is the variable more than its value, so that closures capture its address?
    pub fn by_ref(&self) -> bool {
        self.addr_taken || (self.captured && self.changed)
    }
}

/// Where the memory comes from that an expression or statement allocates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Storage {
    #[default]
    Heap,
    /// The frame of the function. An operation in a loop gets the same memory each time.
    Stack,
    /// At this offset in memory of the caller, whose address is the first parameter (variants of functions, see
    /// crates/escape/src/variant.rs).
    Caller(u64),
    /// The operand of a conversion between string and bytes: nothing modifies the result, or
    /// nothing keeps it.
    Shared,
    /// During the escape analysis: the number of the allocation in its function.
    Site(u32),
}

/// Slices of a size that is not constant are on the stack up to this many bytes. In the oracle it is 32
/// (VariableMakeThreshold in cmd/compile/internal/base/debug.go).
pub const MAX_VARIABLE: u64 = 128;
/// The size of the first array of an append on the stack, as in the oracle, since programs see the capacity.
pub const MAX_FIRST: u64 = 32;

/// What is known of a static callee's use of its arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// Its body, or the directives of the external function.
    #[default]
    Known,
    /// Called through a declaration without body, whose directives count. Oracle: paramTag in
    /// cmd/compile/internal/escape.
    Escapes,
    NoEscape,
}

#[derive(Debug, Default)]
pub struct Func {
    pub symbol: String,
    /// The name gc gives it, for tracebacks and runtime.Func. Not unique.
    pub name: String,
    /// Made by the compiler; tracebacks leave it out.
    pub wrapper: bool,
    /// Import path of the package it is compiled with.
    pub package: String,
    /// 0 for generated functions.
    pub pos: u32,
    /// The closing brace.
    pub end: u32,
    pub params: Vec<VarId>,
    pub results: Vec<VarId>,
    /// Variables of enclosing functions, in closure object order. Captured by
    /// value, or by reference if `Var::by_ref`.
    pub captures: Vec<VarId>,
    pub body: Vec<Stmt>,
    /// Holds a pointer to the defer frame, if the function or the body of a
    /// range-over-func loop in it contains `defer`.
    pub frame: Option<VarId>,
    /// Holds the token of the recover handshake, if needed.
    pub token: Option<VarId>,
    /// Declared without body: implemented elsewhere.
    pub external: bool,
    /// Nothing refers to it any more, since it has been inlined everywhere.
    pub unused: bool,
    /// `//go:noinline`, and the outermost functions of the main goroutine, which tracebacks show
    /// as such.
    pub noinline: bool,
    /// In the runtime: it is no point where the goroutine can be preempted, and does not check the stack.
    pub nosplit: bool,
    /// Parameters and results form one C struct: the function passes the address of the first
    /// one to C (`//go:cgo_unsafe_args`).
    pub c_frame: bool,
    /// For closures: the function around it.
    pub outer: Option<FuncId>,
    /// `//go:noescape`, for external functions.
    pub noescape: bool,
    /// For a function without body that calls assembly (design/goasm/03): the ABI0 symbol and the size of its argument area, which
    /// its only parameter points to.
    pub abi0: Option<(String, u64)>,
    /// For the body of an ABI0 entry of a Go function that assembly calls (design/goasm/03): the entry's symbol. Its only parameter
    /// points to the caller's argument area.
    pub abi0_entry: Option<String>,
    /// `//go:uintptrescapes`
    pub uintptr_escapes: bool,
    /// For method wrappers: the method behind it, to forward the handshake.
    pub wrapper_of: Option<FuncId>,
}

pub struct Global {
    pub symbol: String,
    pub ty: Ty,
    pub init: Data,
    /// Defined by C code, with exactly this symbol.
    pub foreign: bool,
}

/// Static data of a global.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Zero,
    Int(BigInt),
    Float(f64),
    Complex(f64, f64),
    Str(Vec<u8>),
    /// An array of bytes.
    Bytes(Vec<u8>),
    /// Address of a global.
    Addr(GlobalId),
    /// Address of a part of a global, by its offset.
    Part(GlobalId, u64),
    /// A func value without captures.
    Func(FuncId),
    /// Pointer to a backing array and length.
    Slice(GlobalId, i64),
    /// Struct fields or array elements by index; missing ones are zero.
    Aggregate(Vec<(i64, Data)>),
    /// Interface holding a value of the type; pointer-shaped values directly,
    /// others in a global.
    Iface(Ty, Box<Data>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub ty: Ty,
    /// Where a panic happens; 0 for that of the expression or statement around it.
    pub pos: u32,
    /// For expressions that allocate: Closure, Concat, Convert, ToIface, New, SliceLit. Index with `Stack` is known to be
    /// in range.
    pub mem: Storage,
    pub kind: ExprKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp { Neg, Not, Compl }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp { Add, Sub, Mul, Div, Rem, And, Or, Xor, AndNot, Shl, Shr }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp { Eq, Ne, Lt, Le, Gt, Ge }

#[derive(Clone, Debug)]
pub enum ExprKind {
    Zero,
    Bool(bool),
    Int(BigInt),
    Float(f64),
    Complex(f64, f64),
    Str(Vec<u8>),

    // Places: also usable as assignment targets and with `Addr`.
    Var(VarId),
    Global(GlobalId),
    /// Nil-checked.
    Deref(Box<Expr>),
    Field(Box<Expr>, usize),
    /// Element of an array, slice or string. Bounds-checked.
    Index(Box<Expr>, Box<Expr>),

    Addr(Box<Expr>),
    /// The code of a function without captures, as a func value.
    Func(FuncId),
    Closure(FuncId),
    /// The code address of a func value (internal/abi.FuncPCABI0).
    CodePtr(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    /// Operands have the type of the result, except shift counts.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Concat(Vec<Expr>),
    /// Operands have identical types.
    Compare(CmpOp, Box<Expr>, Box<Expr>),
    /// Comparison with nil; true if nil.
    IsNil(Box<Expr>),
    /// Short-circuit operators; the right side needs no statements.
    AndAnd(Box<Expr>, Box<Expr>),
    OrOr(Box<Expr>, Box<Expr>),
    /// Explicit conversion between non-interface types.
    Convert(Box<Expr>),
    /// Concrete value to interface, or interface to (statically implemented) interface.
    ToIface(Box<Expr>),
    /// Does the interface value hold this type (or implement this interface)?
    TypeIs(Box<Expr>, Ty),
    /// The value of the expression's type in an interface known to hold it.
    Unpack(Box<Expr>),
    /// Base, low, high, max. The base is a slice, string, or pointer to array.
    Slice(Box<Expr>, [Option<Box<Expr>>; 3]),
    Len(Box<Expr>),
    Cap(Box<Expr>),
    /// Real and imaginary part.
    MakeComplex(Box<Expr>, Box<Expr>),
    Real(Box<Expr>),
    Imag(Box<Expr>),
    /// The address of so many bytes, aligned to 8, for results of the called function: in the frame, or as `mem` tells.
    Buffer(u64),
    /// A new object holding the value.
    New(Box<Expr>),
    /// Struct or array; missing parts are zero.
    Aggregate(Vec<(i64, Expr)>),
    /// Slice literal with its length.
    SliceLit(i64, Vec<(i64, Expr)>),
    MinMax { max: bool, args: Vec<Expr> },

    // package unsafe
    PtrAdd(Box<Expr>, Box<Expr>),
    /// Pointer and length; checked.
    UnsafeSlice(Box<Expr>, Box<Expr>),
    UnsafeString(Box<Expr>, Box<Expr>),
    /// Data pointer of a slice or string, data word of an interface value.
    DataPtr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum Callee {
    Static(FuncId),
    /// A func value; nil-checked.
    Value(Expr),
    /// The same if it can only be this function.
    Known(FuncId, Expr),
    /// The interface value and the index of the method in its type.
    Method(Expr, usize),
}

#[derive(Clone, Debug)]
pub struct SelectCase {
    pub chan: Expr,
    /// The value to send, or `None` for a receive.
    pub send: Option<Expr>,
    pub dst: Option<VarId>,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// The source position of the following statements.
    At(u32),
    /// Creates a new instance of the variable.
    Declare(VarId, Expr),
    /// Assigns to a place, or to the blank identifier (evaluates only).
    Assign(Option<Expr>, Expr),
    /// Simultaneous evaluation is the lowering's business; this is sequential.
    Call { dsts: Vec<Option<VarId>>, callee: Callee, args: Vec<Expr>, link: Link },
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// `Break` leaves it, `Continue` runs `post` and repeats.
    Loop { label: LabelId, body: Vec<Stmt>, post: Vec<Stmt> },
    /// `Break` leaves it.
    Block { label: LabelId, body: Vec<Stmt> },
    /// The body of a function, called at the current position.
    Inlined { func: FuncId, body: Vec<Stmt> },
    Break(LabelId),
    Continue(LabelId),
    Label(LabelId),
    Goto(LabelId),
    /// Returns the values of the result variables.
    Return,
    /// Runs a closure without parameters and results. `direct` if it is the
    /// deferred function itself rather than a thunk.
    Defer { frame: VarId, closure: Expr, direct: bool, mem: Storage },
    /// In a deferred thunk: names the function about to be called.
    DeferCallee(Callee),
    /// In a function that stands between a deferred call and a method it calls (`wrapper`): passes the right to recover on to the
    /// callee, which is not static (design/o4/08-compatibility.md, A).
    Forward { wrapper: FuncId, callee: Callee },
    Go(Expr),
    Recover { dst: Option<VarId>, token: Option<VarId> },
    Panic(Expr),
    Print { args: Vec<Expr>, newline: bool },
    Send(Expr, Expr),
    Recv { dst: Option<VarId>, ok: Option<VarId>, chan: Expr },
    /// `chosen` receives the case index, or -1 for default.
    Select { cases: Vec<SelectCase>, default: bool, chosen: VarId, ok: VarId },
    Close(Expr),
    /// Panics if it fails and there is no `ok`.
    TypeAssert { dst: Option<VarId>, ok: Option<VarId>, x: Expr },
    MakeSlice { dst: VarId, len: Expr, cap: Expr, mem: Storage },
    MakeMap { dst: VarId, hint: Option<Expr>, mem: Storage },
    MakeChan { dst: VarId, size: Option<Expr> },
    MapGet { dst: Option<VarId>, ok: Option<VarId>, map: Expr, key: Expr },
    MapSet { map: Expr, key: Expr, value: Expr },
    /// The address of the element for a key, which is added if missing.
    MapSlot { dst: VarId, map: Expr, key: Expr },
    MapDelete { map: Expr, key: Expr },
    /// Map or slice.
    Clear(Expr),
    /// Appends elements, or all elements of a slice or string. `mem` is for the first array.
    Append { dst: VarId, slice: Expr, elems: Vec<Expr>, spread: Option<Expr>, mem: Storage },
    /// Appends zero values: append(s, make([]T, n)...)
    Extend { dst: VarId, slice: Expr, by: Expr },
    Copy { dst: Option<VarId>, to: Expr, from: Expr },
    /// Iterator state in `it` (type `Types::map_iter`).
    MapIterInit { it: VarId, map: Expr },
    MapIterNext { it: VarId, more: VarId, key: Option<VarId>, value: Option<VarId> },
    /// Decodes the rune at `pos` and its width.
    DecodeRune { s: Expr, pos: Expr, rune: VarId, width: VarId },
    /// The values are in use until here, as far as the collector can see.
    KeepAlive(Vec<Expr>),
    /// Loop body of a range-over-func called in the wrong state.
    PanicRangeState(Expr),
}

impl Expr {
    pub fn new(ty: Ty, kind: ExprKind) -> Expr {
        Expr { ty, pos: 0, mem: Storage::Heap, kind }
    }
    pub fn int(ty: Ty, v: i64) -> Expr {
        Expr::new(ty, ExprKind::Int(v.into()))
    }
    pub fn bool(v: bool) -> Expr {
        Expr::new(Basic::Bool.ty(), ExprKind::Bool(v))
    }
    pub fn zero(ty: Ty) -> Expr {
        Expr::new(ty, ExprKind::Zero)
    }
    pub fn field(self, types: &Types, i: usize) -> Expr {
        let Kind::Struct(f) = types.ukind(self.ty) else { panic!("field of a non-struct") };
        Expr::new(f[i].ty, ExprKind::Field(Box::new(self), i))
    }
    pub fn deref(self, types: &Types) -> Expr {
        let ty = types.elem(self.ty);
        Expr::new(ty, ExprKind::Deref(Box::new(self)))
    }
    /// Evaluation has no effect and gives the same value at any time.
    pub fn is_const(&self) -> bool {
        use ExprKind::*;
        matches!(self.kind, Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Str(_) | Func(_))
    }
    /// The value as static data, if it is constant or made of constants.
    pub fn data(&self) -> Option<Data> {
        Some(match &self.kind {
            ExprKind::Zero => Data::Zero,
            ExprKind::Bool(b) => Data::Int((*b as i64).into()),
            ExprKind::Int(i) => Data::Int(i.clone()),
            ExprKind::Float(f) => Data::Float(*f),
            ExprKind::Complex(r, i) => Data::Complex(*r, *i),
            ExprKind::Str(s) => Data::Str(s.clone()),
            ExprKind::Func(f) => Data::Func(*f),
            ExprKind::Aggregate(v) => Data::Aggregate(v.iter().map(|(i, x)| Some((*i, x.data()?))).collect::<Option<_>>()?),
            _ => return None,
        })
    }
    /// Has an address.
    pub fn is_place(&self) -> bool {
        match &self.kind {
            ExprKind::Var(_) | ExprKind::Global(_) | ExprKind::Deref(_) => true,
            ExprKind::Field(x, _) => x.is_place(),
            ExprKind::Index(..) => true,
            _ => false,
        }
    }
}
