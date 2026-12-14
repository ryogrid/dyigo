//! The syntax tree. Types are expressions, as in the oracle. Every expression
//! has an id, unique within a program, by which later phases record facts.

use crate::Pos;

pub type ExprId = u32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ident {
    pub pos: Pos,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem, And, Or, Xor, AndNot, Shl, Shr,
    LAnd, LOr, Eq, Ne, Lt, Le, Gt, Ge,
}

impl BinOp {
    pub fn is_comparison(self) -> bool {
        matches!(self, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
    pub fn is_shift(self) -> bool {
        matches!(self, BinOp::Shl | BinOp::Shr)
    }
    pub fn text(self) -> &'static str {
        use BinOp::*;
        match self {
            Add => "+", Sub => "-", Mul => "*", Div => "/", Rem => "%", And => "&", Or => "|", Xor => "^",
            AndNot => "&^", Shl => "<<", Shr => ">>", LAnd => "&&", LOr => "||", Eq => "==", Ne => "!=",
            Lt => "<", Le => "<=", Gt => ">", Ge => ">=",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp { Neg, Plus, Not, Compl, Addr, Recv, Tilde }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChanDir { Both, Send, Recv }

#[derive(Clone, Debug)]
pub struct Expr {
    pub id: ExprId,
    /// As in the oracle for binary expressions (the operator), slice expressions (`[`)
    /// and function types (the parameters); otherwise the start.
    pub pos: Pos,
    /// The position gc gives to the operation: that of the dot, bracket or parenthesis
    /// after the operand of primary expressions, otherwise `pos`.
    pub op: Pos,
    /// Position of the last token, e.g. the closing parenthesis of a call.
    pub end: Pos,
    pub kind: ExprKind,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Stands for an expression with a syntax error.
    Bad,
    Ident(String),
    Int(String),
    Float(String),
    Imag(String),
    Char(u32),
    Str(Vec<u8>),
    CompositeLit { ty: Option<Box<Expr>>, elems: Vec<Element> },
    FuncLit { sig: FuncType, body: Block },
    Paren(Box<Expr>),
    Selector(Box<Expr>, Ident),
    Index(Box<Expr>, Vec<Expr>),
    Slice(Box<Expr>, [Option<Box<Expr>>; 3]),
    /// `x.(T)`; `None` is `x.(type)`.
    TypeAssert(Box<Expr>, Option<Box<Expr>>),
    Call { fun: Box<Expr>, args: Vec<Expr>, spread: bool },
    Star(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    ArrayType(ArrayLen, Box<Expr>),
    SliceType(Box<Expr>),
    StructType(Vec<Field>),
    FuncType(FuncType),
    InterfaceType(Vec<InterfaceElem>),
    MapType(Box<Expr>, Box<Expr>),
    ChanType(ChanDir, Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Element {
    pub key: Option<Expr>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub enum ArrayLen {
    Expr(Box<Expr>),
    /// `[...]T`
    Auto,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// For an embedded field this is the type's base name.
    pub name: Ident,
    pub ty: Expr,
    pub embedded: bool,
    pub tag: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Option<Ident>,
    pub ty: Expr,
}

#[derive(Clone, Debug)]
pub struct FuncType {
    pub pos: Pos,
    pub params: Vec<Param>,
    pub results: Vec<Param>,
    /// The last parameter's `ty` is the element type.
    pub variadic: bool,
}

#[derive(Clone, Debug)]
pub enum InterfaceElem {
    Method(Ident, FuncType),
    /// An embedded interface, type or union.
    Embedded(Expr),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub pos: Pos,
    pub stmts: Vec<Stmt>,
    pub end: Pos,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: StmtKind,
}

#[derive(Clone, Debug)]
pub struct CaseClause {
    pub pos: Pos,
    /// `None` is `default`.
    pub exprs: Option<Vec<Expr>>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct CommClause {
    pub pos: Pos,
    pub comm: Option<Box<Stmt>>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Empty,
    Expr(Expr),
    Send(Expr, Expr),
    IncDec(Expr, bool),
    Assign { op: Option<BinOp>, lhs: Vec<Expr>, rhs: Vec<Expr> },
    Define { lhs: Vec<Expr>, rhs: Vec<Expr> },
    Go(Expr),
    Defer(Expr),
    Return(Vec<Expr>),
    Break(Option<Ident>),
    Continue(Option<Ident>),
    Goto(Ident),
    Fallthrough,
    Block(Block),
    If { init: Option<Box<Stmt>>, cond: Expr, then: Block, els: Option<Box<Stmt>> },
    Switch { init: Option<Box<Stmt>>, tag: Option<Expr>, cases: Vec<CaseClause> },
    TypeSwitch { init: Option<Box<Stmt>>, bind: Option<Ident>, x: Expr, cases: Vec<CaseClause> },
    Select(Vec<CommClause>),
    For { init: Option<Box<Stmt>>, cond: Option<Expr>, post: Option<Box<Stmt>>, body: Block },
    /// `extra` is a third variable, which is an error.
    Range { key: Option<Expr>, value: Option<Expr>, extra: Option<Expr>, define: bool, x: Expr, body: Block },
    Labeled(Ident, Box<Stmt>),
    Decl(Vec<Decl>),
}

#[derive(Clone, Debug)]
pub struct TypeParam {
    pub name: Ident,
    pub constraint: Expr,
}

#[derive(Clone, Debug)]
pub struct ValueSpec {
    pub pos: Pos,
    pub names: Vec<Ident>,
    pub ty: Option<Expr>,
    pub values: Vec<Expr>,
    /// Position within a const group.
    pub iota: u32,
    /// `ty` and `values` are implicitly repeated from an earlier spec.
    pub inherited: bool,
}

#[derive(Clone, Debug)]
pub struct TypeSpec {
    pub name: Ident,
    pub tparams: Vec<TypeParam>,
    pub alias: bool,
    pub ty: Expr,
}

#[derive(Clone, Debug)]
pub struct FuncDecl {
    pub pos: Pos,
    pub recv: Option<Param>,
    pub name: Ident,
    /// Non-empty with `recv` set for the generic methods of Go 1.27.
    pub tparams: Vec<TypeParam>,
    pub sig: FuncType,
    pub body: Option<Block>,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Const(ValueSpec),
    Var(ValueSpec),
    Type(TypeSpec),
    Func(Box<FuncDecl>),
}

#[derive(Clone, Debug)]
pub struct Import {
    pub pos: Pos,
    pub name: Option<Ident>,
    pub path: String,
}

/// A `//go:` or `//line` style directive; attached to declarations by position.
#[derive(Clone, Debug)]
pub struct Directive {
    pub pos: Pos,
    pub text: String,
}

/// A `//go:` comment together with what it applies to.
#[derive(Clone, Debug)]
pub struct Pragma {
    /// Position after the `//`, as the oracle reports it.
    pub pos: Pos,
    /// From "go:" on.
    pub text: String,
    /// Only white space precedes the comment on its line.
    pub blank: bool,
    /// Position of the package name or declaration that accepts the pragma;
    /// `None` if it is misplaced.
    pub owner: Option<Pos>,
}

#[derive(Clone, Debug, Default)]
pub struct File {
    pub pos: Pos,
    /// The name is empty if the package clause has errors; the file is then empty.
    pub package: Ident,
    pub imports: Vec<Import>,
    /// The position of the path of each import.
    pub import_paths: Vec<Pos>,
    pub decls: Vec<Decl>,
    pub directives: Vec<Directive>,
    pub pragmas: Vec<Pragma>,
    /// Minimum version implied by a `//go:build` line before the package clause,
    /// e.g. "go1.22", or empty.
    pub go_version: String,
    pub eof: Pos,
    /// Errors that the oracle's type checker reports about constructs this tree
    /// cannot express: struct tags that are not strings.
    pub check_errors: Vec<crate::Error>,
    /// The positions of function bodies with syntax errors, whose labels and
    /// branches are not checked.
    pub broken_bodies: Vec<Pos>,
}

impl Expr {
    /// syntax.StartPos: the position of the first token, except that slice
    /// expressions and function types start at `pos`.
    pub fn start(&self) -> Pos {
        match &self.kind {
            ExprKind::Binary(_, x, _) => x.start(),
            ExprKind::CompositeLit { ty: Some(t), .. } => t.start(),
            ExprKind::Selector(x, _) | ExprKind::Index(x, _) | ExprKind::TypeAssert(x, _) => x.start(),
            ExprKind::Call { fun, .. } => fun.start(),
            _ => self.pos,
        }
    }
    pub fn is_blank(&self) -> bool {
        matches!(&self.kind, ExprKind::Ident(n) if n == "_")
    }
}

impl Expr {
    /// Calls `f` for the direct operands. Types other than literals' are skipped.
    pub fn children(&self, f: &mut dyn FnMut(&Expr)) {
        match &self.kind {
            ExprKind::CompositeLit { elems, .. } => {
                for e in elems {
                    e.key.iter().for_each(&mut *f);
                    f(&e.value);
                }
            }
            ExprKind::Paren(x) | ExprKind::Selector(x, _) | ExprKind::TypeAssert(x, _) | ExprKind::Star(x) | ExprKind::Unary(_, x) => f(x),
            ExprKind::Index(x, v) => {
                f(x);
                v.iter().for_each(&mut *f);
            }
            ExprKind::Slice(x, p) => {
                f(x);
                p.iter().flatten().for_each(|e| f(e));
            }
            ExprKind::Call { fun, args, .. } => {
                f(fun);
                args.iter().for_each(&mut *f);
            }
            ExprKind::Binary(_, x, y) => {
                f(x);
                f(y);
            }
            _ => {}
        }
    }
}
