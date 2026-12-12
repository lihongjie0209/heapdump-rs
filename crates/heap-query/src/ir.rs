//! Validated query representation shared by SQL/OQL parsers and backend planners.
use serde::{Deserialize, Serialize};

/// A read-only relational heap query. No raw SQL escape hatch is represented.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub source: Source,
    pub projections: Vec<Projection>,
    pub filter: Option<Expr>,
    pub group_by: Vec<Expr>,
    pub order_by: Vec<OrderBy>,
    pub distinct: bool,
    pub limit: Option<u64>,
    pub offset: u64,
}

/// Logical sources, independent of the database's physical tables and snapshot keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Table {
        name: String,
    },
    Class {
        pattern: String,
        regex: bool,
        include_subclasses: bool,
    },
    Objects {
        ids: Vec<String>,
    },
}

/// A projected expression with an optional result-column alias.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Projection {
    pub expression: Expr,
    pub alias: Option<String>,
}

/// Ordering direction. Backends must add deterministic ties for paged object results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderBy {
    pub expression: Expr,
    pub descending: bool,
}

/// Algebraic scalar/predicate expressions; source aliases are resolved by the frontend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Expr {
    Wildcard,
    Property {
        path: Vec<String>,
    },
    Literal {
        value: Literal,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        expression: Box<Expr>,
    },
    IsNull {
        expression: Box<Expr>,
        negated: bool,
    },
    Function {
        name: Function,
        arguments: Vec<Expr>,
    },
}

/// Exact numeric text avoids conversion of long/object-address literals through f64.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Literal {
    Integer(String),
    Decimal(String),
    String(String),
    Boolean(bool),
    Null,
}

/// Operators intentionally exclude mutations, external-file access and arbitrary methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryOp {
    Eq,
    NotEq,
    Less,
    LessEq,
    Greater,
    GreaterEq,
    And,
    Or,
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Like,
    /// MAT OQL LIKE uses regular-expression matching, unlike SQL LIKE wildcards.
    RegexMatch,
}

/// Unary expression operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnaryOp {
    Not,
    Negate,
    Positive,
}

/// Explicitly supported logical functions, not arbitrary SQL/UDF invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Function {
    Count,
    Sum,
    Min,
    Max,
    Avg,
    ToString,
    ClassOf,
    ShallowSize,
    RetainedSize,
}
