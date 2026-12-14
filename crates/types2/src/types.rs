//! Data structures shared by the whole checker.
//!
//! Where types2 uses pointers, this port uses handles into tables owned by the
//! `Checker`. Handle 0 of each kind is `NIL`, which plays the role of a nil
//! pointer. Handle equality is pointer equality, *not* type identity; use
//! `Checker::identical` for that.

use crate::constant::Const;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::{HashMap, HashSet};
use std::rc::Rc;

macro_rules! handle {
    ($($(#[$m:meta])* $n:ident),*) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub struct $n(pub u32);
        impl $n {
            pub const NIL: $n = $n(0);
            pub fn is_nil(self) -> bool { self.0 == 0 }
            pub fn is_some(self) -> bool { self.0 != 0 }
        }
        impl Default for $n { fn default() -> $n { $n::NIL } }
    )*};
}
handle!(
    /// A `Type`.
    Ty,
    /// An `Object`.
    ObjId,
    ScopeId,
    PkgId
);

/// Immutable lists, cheap to clone while the checker is borrowed mutably.
pub type TyList = Rc<[Ty]>;
pub type ObjList = Rc<[ObjId]>;
pub type E = &'static Expr;

pub fn no_types() -> TyList {
    Rc::new([])
}
pub fn no_objs() -> ObjList {
    Rc::new([])
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum BasicKind {
    Invalid, Bool, Int, Int8, Int16, Int32, Int64, Uint, Uint8, Uint16, Uint32, Uint64, Uintptr,
    Float32, Float64, Complex64, Complex128, String, UnsafePointer,
    UntypedBool, UntypedInt, UntypedRune, UntypedFloat, UntypedComplex, UntypedString, UntypedNil,
}

// BasicInfo flags (basic.go)
pub const IS_BOOLEAN: u8 = 1;
pub const IS_INTEGER: u8 = 2;
pub const IS_UNSIGNED: u8 = 4;
pub const IS_FLOAT: u8 = 8;
pub const IS_COMPLEX: u8 = 16;
pub const IS_STRING: u8 = 32;
pub const IS_UNTYPED: u8 = 64;
pub const IS_ORDERED: u8 = IS_INTEGER | IS_FLOAT | IS_STRING;
pub const IS_NUMERIC: u8 = IS_INTEGER | IS_FLOAT | IS_COMPLEX;
pub const IS_CONST_TYPE: u8 = IS_BOOLEAN | IS_NUMERIC | IS_STRING;

pub const BASICS: [(BasicKind, u8, &str); 26] = {
    use BasicKind::*;
    [
        (Invalid, 0, "invalid type"),
        (Bool, IS_BOOLEAN, "bool"),
        (Int, IS_INTEGER, "int"),
        (Int8, IS_INTEGER, "int8"),
        (Int16, IS_INTEGER, "int16"),
        (Int32, IS_INTEGER, "int32"),
        (Int64, IS_INTEGER, "int64"),
        (Uint, IS_INTEGER | IS_UNSIGNED, "uint"),
        (Uint8, IS_INTEGER | IS_UNSIGNED, "uint8"),
        (Uint16, IS_INTEGER | IS_UNSIGNED, "uint16"),
        (Uint32, IS_INTEGER | IS_UNSIGNED, "uint32"),
        (Uint64, IS_INTEGER | IS_UNSIGNED, "uint64"),
        (Uintptr, IS_INTEGER | IS_UNSIGNED, "uintptr"),
        (Float32, IS_FLOAT, "float32"),
        (Float64, IS_FLOAT, "float64"),
        (Complex64, IS_COMPLEX, "complex64"),
        (Complex128, IS_COMPLEX, "complex128"),
        (String, IS_STRING, "string"),
        (UnsafePointer, 0, "Pointer"),
        (UntypedBool, IS_BOOLEAN | IS_UNTYPED, "untyped bool"),
        (UntypedInt, IS_INTEGER | IS_UNTYPED, "untyped int"),
        (UntypedRune, IS_INTEGER | IS_UNTYPED, "untyped rune"),
        (UntypedFloat, IS_FLOAT | IS_UNTYPED, "untyped float"),
        (UntypedComplex, IS_COMPLEX | IS_UNTYPED, "untyped complex"),
        (UntypedString, IS_STRING | IS_UNTYPED, "untyped string"),
        (UntypedNil, IS_UNTYPED, "untyped nil"),
    ]
};

impl BasicKind {
    /// The predeclared type of this kind (`Typ[kind]`).
    pub const fn ty(self) -> Ty {
        Ty(self as u32 + 1)
    }
    pub fn info(self) -> u8 {
        BASICS[self as usize].1
    }
}
/// `Typ[Invalid]`
pub const INVALID: Ty = BasicKind::Invalid.ty();
/// Distinct handles that are identical to uint8 and int32 (`universeByte`, `universeRune`).
pub const BYTE: Ty = Ty(27);
pub const RUNE: Ty = Ty(28);

#[derive(Clone, Debug)]
pub enum Type {
    /// Slot 0 only.
    Nil,
    /// The name differs from that of the kind for byte and rune.
    Basic(BasicKind, &'static str),
    Array { len: i64, elem: Ty },
    Slice(Ty),
    Struct { fields: ObjList, tags: Rc<[String]> },
    Pointer(Ty),
    /// Parameter lists and the type of multi-value expressions.
    Tuple(ObjList),
    Signature(Signature),
    Union(Rc<[Term]>),
    Interface(Interface),
    Map { key: Ty, elem: Ty },
    Chan { dir: ChanDir, elem: Ty },
    Named(Named),
    TypeParam(TypeParam),
    Alias(Alias),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RecvOld {
    #[default]
    None,
    /// Of a method value.
    Recv(ObjId),
    /// Of a method expression: the first parameter (`methodExprSentinel`).
    FirstParam,
}

#[derive(Clone, Debug)]
pub struct Signature {
    /// Receiver type parameters.
    pub rparams: TyList,
    pub tparams: TyList,
    pub scope: ScopeId,
    pub recv: ObjId,
    /// Receiver dropped by a method selection (for `record_instance`).
    pub recvold: RecvOld,
    pub params: ObjList,
    pub results: ObjList,
    /// The last parameter has type []T (or string, for append([]byte, string...)).
    pub variadic: bool,
}
impl Default for Signature {
    fn default() -> Signature {
        Signature {
            rparams: no_types(), tparams: no_types(), scope: ScopeId::NIL, recv: ObjId::NIL, recvold: RecvOld::None,
            params: no_objs(), results: no_objs(), variadic: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Interface {
    /// Explicitly declared methods.
    pub methods: Vec<ObjId>,
    pub embeddeds: Vec<Ty>,
    /// Parallel to `embeddeds`, or empty.
    pub embed_pos: Vec<Pos>,
    /// Wrapper of a constraint literal such as `~int`.
    pub implicit: bool,
    /// All fields have been set up; the type set may be computed.
    pub complete: bool,
    pub tset: Option<Rc<TypeSet>>,
}

/// A term of a union or type set. `typ` NIL is the universe. The empty term of
/// typeterm.go is represented by `None` in `Option<Term>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Term {
    pub tilde: bool,
    pub typ: Ty,
}

#[derive(Clone, Debug)]
pub struct TypeSet {
    /// All methods, sorted by Id.
    pub methods: Vec<ObjId>,
    /// In normal form. The universe is `[Term { typ: NIL }]`; empty is the empty set.
    pub terms: Vec<Term>,
    /// Only meaningful if `terms` is the universe.
    pub comparable: bool,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub orig: Ty,
    pub targs: TyList,
    pub expanded_methods: usize,
}

#[derive(Clone, Debug)]
pub struct Named {
    /// For an instance, use `named_obj` to get the origin's object.
    pub obj: ObjId,
    pub inst: Option<Instance>,
    /// State bits of named.go. There is no lazy loading from export data.
    pub unpacked: bool,
    pub has_methods: bool,
    pub has_under: bool,
    pub has_var_size: bool,
    pub var_size: bool,
    pub allow_nil_rhs: bool,
    pub from_rhs: Ty,
    pub tparams: TyList,
    pub underlying: Ty,
    /// For an instance, lazily expanded; NIL entries are not expanded yet.
    pub methods: Vec<ObjId>,
}

#[derive(Clone, Debug)]
pub struct TypeParam {
    pub id: u64,
    pub obj: ObjId,
    /// Position in its list, or -1 before it is bound to one.
    pub index: i32,
    pub bound: Ty,
}

#[derive(Clone, Debug)]
pub struct Alias {
    pub obj: ObjId,
    pub orig: Ty,
    pub tparams: TyList,
    pub targs: TyList,
    pub from_rhs: Ty,
    /// The actual type, or NIL while unknown. Never an alias.
    pub actual: Ty,
}

// ---- objects, scopes, packages

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarKind { PackageVar, LocalVar, RecvVar, ParamVar, ResultVar, FieldVar }

#[derive(Clone, Debug)]
pub enum ObjKind {
    PkgName { imported: PkgId },
    Const { val: Option<Const> },
    TypeName,
    Var { kind: VarKind, embedded: bool, origin: ObjId },
    Func { origin: ObjId, has_ptr_recv: bool },
    Label { used: bool },
    Builtin(BuiltinId),
    Nil,
}

#[derive(Clone, Debug)]
pub struct Object {
    pub kind: ObjKind,
    pub parent: ScopeId,
    /// 0 is unknown.
    pub pos: Pos,
    pub pkg: PkgId,
    pub name: Rc<str>,
    pub typ: Ty,
    pub order: u32,
    pub scope_pos: Pos,
}

#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub parent: ScopeId,
    pub children: Vec<ScopeId>,
    /// Sorted iteration (`Names`) needs an ordered map.
    pub elems: std::collections::BTreeMap<Rc<str>, ObjId>,
    pub pos: Pos,
    pub end: Pos,
    pub is_func: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Package {
    pub path: String,
    pub name: String,
    pub scope: ScopeId,
    pub imports: Vec<PkgId>,
    pub complete: bool,
    /// Scope lookup errors are silently dropped.
    pub fake: bool,
    pub go_version: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum BuiltinId {
    Append, Cap, Clear, Close, Complex, Copy, Delete, Imag, Len, Make, Max, Min, New, Panic, Print, Println, Real, Recover,
    // package unsafe
    Add, Alignof, Offsetof, Sizeof, Slice, SliceData, String, StringData,
    // testing support
    Assert, Trace,
}

// ---- operands

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Invalid,
    NoValue,
    Builtin,
    TypExpr,
    Constant,
    /// Addressable variable.
    Variable,
    MapIndex,
    Value,
    NilValue,
    CommaOk,
    CommaErr,
    CgoFunc,
}

#[derive(Clone, Debug)]
pub struct Operand {
    pub mode: Mode,
    pub expr: Option<E>,
    pub typ: Ty,
    pub val: Option<Const>,
    /// Valid if `mode` is `Builtin`.
    pub id: BuiltinId,
}
impl Default for Operand {
    fn default() -> Operand {
        Operand { mode: Mode::Invalid, expr: None, typ: Ty::NIL, val: None, id: BuiltinId::Append }
    }
}
impl Operand {
    pub fn is_valid(&self) -> bool {
        self.mode != Mode::Invalid
    }
    pub fn invalidate(&mut self) {
        self.mode = Mode::Invalid;
    }
    /// The position errors about this operand are reported at.
    pub fn pos(&self) -> Pos {
        self.expr.map_or(0, |e| e.start())
    }
}

/// Result of `raw_expr` and friends (exprKind).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExprClass { Conversion, Expression, Statement }

/// The target of an assignment, for inference of generic function values (`target`).
#[derive(Clone, Debug)]
pub struct Target {
    /// A signature.
    pub sig: Ty,
    pub desc: String,
}

// ---- results

#[derive(Clone, Debug)]
pub struct TypeAndValue {
    pub mode: Mode,
    pub typ: Ty,
    pub val: Option<Const>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectionKind { FieldVal, MethodVal, MethodExpr }

#[derive(Clone, Debug)]
pub struct Selection {
    pub kind: SelectionKind,
    pub recv: Ty,
    pub obj: ObjId,
    /// Path from `recv`; the last index is of the field or method itself.
    pub index: Vec<usize>,
    /// Pointers were dereferenced along the path.
    pub indirect: bool,
}

#[derive(Clone, Debug)]
pub struct Initializer {
    pub lhs: Vec<ObjId>,
    pub rhs: E,
}

/// Recorded facts about all packages checked so far. Identifiers are keyed by
/// position, which is unique across files.
#[derive(Default)]
pub struct Info {
    pub types: HashMap<ExprId, TypeAndValue>,
    /// Instantiated functions and types: type arguments and resulting type.
    pub instances: HashMap<Pos, (TyList, Ty)>,
    /// NIL for symbolic variables in type switches and for package clauses.
    pub defs: HashMap<Pos, ObjId>,
    pub uses: HashMap<Pos, ObjId>,
    /// By position: imports without name, type switch clauses, unnamed parameters.
    pub implicits: HashMap<Pos, ObjId>,
    pub selections: HashMap<ExprId, Selection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckError {
    pub pos: Pos,
    pub msg: String,
    /// Does not prevent compilation from continuing, e.g. an unused variable.
    pub soft: bool,
}

// ---- checker

#[derive(Clone, Debug, Default)]
pub struct DeclInfo {
    /// Scope of the file containing the declaration.
    pub file: ScopeId,
    pub version: GoVersion,
    /// Left side of an n:1 variable declaration, or empty.
    pub lhs: Vec<ObjId>,
    pub vtyp: Option<E>,
    pub init: Option<E>,
    /// The init expression is inherited from a previous constant declaration.
    pub inherited: bool,
    pub tdecl: Option<&'static TypeSpec>,
    pub fdecl: Option<&'static FuncDecl>,
    pub deps: HashSet<ObjId>,
}

/// (major, minor); (0, 0) is invalid or unspecified and permits everything.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct GoVersion(pub u32, pub u32);

/// The environment of the current declaration (`environment`).
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// Package-level declaration whose init expression or body is checked.
    pub decl: ObjId,
    pub scope: ScopeId,
    pub version: GoVersion,
    pub iota: Option<Const>,
    /// If set, identifier position of a constant with inherited initializer.
    pub errpos: Option<Pos>,
    pub in_tparam_list: bool,
    /// Function signature, if inside a function.
    pub sig: Ty,
    /// Calls of the predeclared panic (for `return.go`).
    pub is_panic: HashSet<ExprId>,
    pub has_label: bool,
    pub has_call_or_recv: bool,
}

pub struct ExprInfo {
    pub is_lhs: bool,
    pub mode: Mode,
    /// Always an untyped basic type.
    pub typ: Ty,
    pub val: Option<Const>,
    pub expr: E,
}

pub type Action = Box<dyn FnOnce(&mut Checker)>;

#[derive(Clone, Debug)]
pub struct Config {
    /// E.g. "go1.27"; empty permits everything.
    pub go_version: String,
    pub ignore_func_bodies: bool,
    pub ignore_branch_errors: bool,
    pub disable_unused_import_check: bool,
    /// Declares `assert` and `trace` (DefPredeclaredTestFuncs).
    pub test_funcs: bool,
    pub fake_import_c: bool,
}
impl Default for Config {
    fn default() -> Config {
        Config {
            go_version: String::new(), ignore_func_bodies: false, ignore_branch_errors: false,
            disable_unused_import_check: false, test_funcs: false, fake_import_c: false,
        }
    }
}

/// Holds all packages of a program. Packages are checked one at a time, in
/// dependency order, by `check_package`.
pub struct Checker {
    pub conf: Config,
    pub info: Info,
    pub errors: Vec<CheckError>,
    /// For positions inside messages ("other declaration of x" at file:line).
    pub source: Rc<std::cell::RefCell<dyigo_syntax::SourceMap>>,

    pub types: Vec<Type>,
    pub objs: Vec<Object>,
    pub scopes: Vec<Scope>,
    pub pkgs: Vec<Package>,
    /// Completed packages by import path.
    pub pkg_map: HashMap<String, PkgId>,
    /// For the package to be checked next: import paths that denote a package of
    /// another path (vendored or relative imports).
    pub import_map: HashMap<String, String>,
    /// For the package to be checked next: why import paths cannot be imported.
    pub import_errors: HashMap<String, String>,

    pub universe: ScopeId,
    pub unsafe_pkg: PkgId,
    /// Types of the predeclared identifiers any (an alias), error, comparable.
    pub any_type: Ty,
    pub error_type: Ty,
    pub comparable_type: Ty,
    pub empty_interface: Ty,

    // State of the package being checked.
    pub pkg: PkgId,
    pub next_id: u64,
    pub obj_map: HashMap<ObjId, DeclInfo>,
    /// Keys of `obj_map` in source order.
    pub obj_list: Vec<ObjId>,
    pub files: Vec<&'static File>,
    /// Version of each file, by the position of its start.
    pub versions: HashMap<Pos, GoVersion>,
    pub imports: Vec<ObjId>,
    pub dot_import_map: HashMap<(ScopeId, Rc<str>), ObjId>,
    pub broken_aliases: HashSet<ObjId>,
    pub union_type_sets: HashMap<Ty, Rc<TypeSet>>,
    pub used_vars: HashSet<ObjId>,
    pub used_pkg_names: HashSet<ObjId>,
    pub mono: crate::mono::MonoGraph,
    /// An error was reported for the current package.
    pub had_error: bool,
    /// Methods by receiver base type name, until associated.
    pub methods: HashMap<ObjId, Vec<ObjId>>,
    pub untyped: HashMap<ExprId, ExprInfo>,
    pub delayed: Vec<(GoVersion, Action)>,
    pub obj_path: Vec<ObjId>,
    pub obj_path_idx: HashMap<ObjId, usize>,
    /// Named, TypeParam, Interface and Alias types to finish (`cleaners`).
    pub cleaners: Vec<Ty>,
    pub env: Env,
    /// Initialization order of the package being checked.
    pub init_order: Vec<Initializer>,
    /// Deduplicates instances (context.go). One context serves all packages.
    pub ctxt: crate::context::Context,
}

/// What `check_package` returns besides the facts in `Info`.
pub struct Checked {
    pub pkg: PkgId,
    pub init_order: Vec<Initializer>,
}
