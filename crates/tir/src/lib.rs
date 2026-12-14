//! TIR, the typed intermediate representation between the checker and code
//! generation (design/01-architecture.md).
//!
//! It is monomorphic: all types are concrete and interned. Calls and other
//! operations with side effects are statements; expressions only read memory,
//! allocate, or panic. The lowering hoists calls out of expressions in source
//! order, which fixes the order of evaluation the way gc's order pass does.

pub mod types;

use num_bigint::BigInt;
pub use types::{Basic, Field, Kind, MethodDecl, Named, Sig, Ty, Types};

pub type VarId = u32;
pub type FuncId = u32;
pub type GlobalId = u32;
/// Loops, switches and labels that branches refer to; unique in the program.
pub type LabelId = u32;

#[derive(Default)]
pub struct Program {
    /// Go functions that the runtime calls, in the order it expects them.
    pub hooks: Vec<FuncId>,
    pub types: Types,
    /// Local variables of all functions.
    pub vars: Vec<Var>,
    pub funcs: Vec<Func>,
    pub globals: Vec<Global>,
    /// Initialises all packages and calls main.main.
    pub start: FuncId,
    /// Method sets of the types whose values can be in interfaces, in the order
    /// of `types::method_order`.
    pub methods: std::collections::HashMap<Ty, Vec<IfaceMethod>>,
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
}

impl Var {
    /// Must live on the heap (until escape analysis, M4).
    pub fn boxed(&self) -> bool {
        self.addr_taken || (self.captured && self.reassigned)
    }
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
    /// value, or by reference if `boxed`.
    pub captures: Vec<VarId>,
    pub body: Vec<Stmt>,
    /// Holds a pointer to the defer frame, if the function or the body of a
    /// range-over-func loop in it contains `defer`.
    pub frame: Option<VarId>,
    /// Holds the token of the recover handshake, if needed.
    pub token: Option<VarId>,
    /// Declared without body: implemented elsewhere.
    pub external: bool,
    /// `//go:noinline` in the runtime, and the outermost functions of the main goroutine, which tracebacks show as
    /// such.
    pub noinline: bool,
    /// In the runtime: it is no point where the goroutine can be preempted, and does not check the stack.
    pub nosplit: bool,
    /// Parameters and results form one C struct: the function passes the address of the first
    /// one to C (`//go:cgo_unsafe_args`).
    pub c_frame: bool,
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
    /// A heap object holding the value.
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
    /// Data pointer of a slice or string.
    DataPtr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum Callee {
    Static(FuncId),
    /// A func value; nil-checked.
    Value(Expr),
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
    Call { dsts: Vec<Option<VarId>>, callee: Callee, args: Vec<Expr> },
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// `Break` leaves it, `Continue` runs `post` and repeats.
    Loop { label: LabelId, body: Vec<Stmt>, post: Vec<Stmt> },
    /// `Break` leaves it.
    Block { label: LabelId, body: Vec<Stmt> },
    Break(LabelId),
    Continue(LabelId),
    Label(LabelId),
    Goto(LabelId),
    /// Returns the values of the result variables.
    Return,
    /// Runs a closure without parameters and results. `direct` if it is the
    /// deferred function itself rather than a thunk.
    Defer { frame: VarId, closure: Expr, direct: bool },
    /// In a deferred thunk: names the function about to be called.
    DeferCallee(Callee),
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
    MakeSlice { dst: VarId, len: Expr, cap: Expr },
    MakeMap { dst: VarId, hint: Option<Expr> },
    MakeChan { dst: VarId, size: Option<Expr> },
    MapGet { dst: Option<VarId>, ok: Option<VarId>, map: Expr, key: Expr },
    MapSet { map: Expr, key: Expr, value: Expr },
    MapDelete { map: Expr, key: Expr },
    /// Map or slice.
    Clear(Expr),
    /// Appends elements, or all elements of a slice or string.
    Append { dst: VarId, slice: Expr, elems: Vec<Expr>, spread: Option<Expr> },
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
        Expr { ty, pos: 0, kind }
    }
    pub fn int(ty: Ty, v: i64) -> Expr {
        Expr { ty, pos: 0, kind: ExprKind::Int(v.into()) }
    }
    pub fn bool(v: bool) -> Expr {
        Expr { ty: Basic::Bool.ty(), pos: 0, kind: ExprKind::Bool(v) }
    }
    pub fn zero(ty: Ty) -> Expr {
        Expr { ty, pos: 0, kind: ExprKind::Zero }
    }
    pub fn field(self, types: &Types, i: usize) -> Expr {
        let Kind::Struct(f) = types.ukind(self.ty) else { panic!("field of a non-struct") };
        Expr { ty: f[i].ty, pos: 0, kind: ExprKind::Field(Box::new(self), i) }
    }
    pub fn deref(self, types: &Types) -> Expr {
        let ty = types.elem(self.ty);
        Expr { ty, pos: 0, kind: ExprKind::Deref(Box::new(self)) }
    }
    /// Calls `f` for the direct operands.
    pub fn children(&self, f: &mut dyn FnMut(&Expr)) {
        use ExprKind::*;
        match &self.kind {
            Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Str(_) | Var(_) | Global(_) | Func(_) | Closure(_) => {}
            Deref(x) | Field(x, _) | Addr(x) | CodePtr(x) | Unary(_, x) | IsNil(x) | Convert(x) | ToIface(x) | TypeIs(x, _) | Unpack(x)
            | Len(x) | Cap(x) | Real(x) | Imag(x) | New(x) | DataPtr(x) => f(x),
            Index(x, y) | Binary(_, x, y) | Compare(_, x, y) | AndAnd(x, y) | OrOr(x, y) | MakeComplex(x, y) | PtrAdd(x, y)
            | UnsafeSlice(x, y) | UnsafeString(x, y) => {
                f(x);
                f(y);
            }
            Concat(v) | MinMax { args: v, .. } => v.iter().for_each(f),
            Slice(x, v) => {
                f(x);
                v.iter().flatten().for_each(|x| f(x));
            }
            Aggregate(v) | SliceLit(_, v) => v.iter().for_each(|x| f(&x.1)),
        }
    }
    /// Evaluation has no effect and gives the same value at any time.
    pub fn is_const(&self) -> bool {
        use ExprKind::*;
        matches!(self.kind, Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Str(_) | Func(_))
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
