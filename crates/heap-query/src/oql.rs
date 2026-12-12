use crate::*;
use QueryErrorKind::{InvalidLiteral, ResourceLimit, Syntax, Unsupported};

#[derive(Debug, Clone)]
struct Token {
    text: String,
    span: std::ops::Range<usize>,
    quote: Option<char>,
}

/// Parse the documented MAT-style OQL subset into storage-independent IR.
pub fn parse_oql(input: &str) -> Result<Query, QueryError> {
    let tokens = lex(input)?;
    let mut p = Parser {
        tokens,
        pos: 0,
        end: input.len(),
        depth: 0,
    };
    p.keyword("SELECT")?;
    let distinct = p.eat("DISTINCT");
    let mut projections = Vec::new();
    loop {
        let expression = p.expr(0)?;
        let alias = if p.eat("AS") { Some(p.ident()?) } else { None };
        projections.push(Projection { expression, alias });
        if !p.eat(",") {
            break;
        }
    }
    p.keyword("FROM")?;
    let source = if p.eat("OBJECTS") {
        let mut ids = Vec::new();
        loop {
            let t = p.take()?;
            if t.quote.is_some() {
                return Err(QueryError::new(
                    InvalidLiteral,
                    t.span,
                    "expected object address",
                ));
            }
            let Some(hex) = t
                .text
                .strip_prefix("0x")
                .or_else(|| t.text.strip_prefix("0X"))
            else {
                return Err(QueryError::new(
                    Unsupported,
                    t.span,
                    "MAT decimal OBJECTS values are internal IDs; use a 0x HPROF address",
                ));
            };
            let id = u64::from_str_radix(hex, 16).map_err(|_| {
                QueryError::new(InvalidLiteral, t.span, "object address must fit u64")
            })?;
            ids.push(id.to_string());
            if !p.eat(",") {
                break;
            }
        }
        Source::Objects { ids }
    } else {
        let include_subclasses = p.eat("INSTANCEOF");
        let t = p.take()?;
        let regex = t.quote == Some('"');
        if t.quote == Some('\'') {
            return Err(QueryError::new(
                Syntax,
                t.span,
                "class patterns use double quotes",
            ));
        }
        if !regex
            && !t
                .text
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '$'))
        {
            return Err(QueryError::new(
                Unsupported,
                t.span,
                "expected class name; object addresses require FROM OBJECTS",
            ));
        }
        let mut pattern = t.text;
        if !regex {
            while p.eat(".") {
                pattern.push('.');
                pattern.push_str(&p.ident()?);
            }
            while p.eat("[") {
                p.keyword("]")?;
                pattern.push_str("[]");
            }
        }
        Source::Class {
            pattern,
            regex,
            include_subclasses,
        }
    };
    let alias = if p.eat("AS")
        || p.peek().is_some_and(|t| {
            t.quote.is_none()
                && ![
                    "WHERE",
                    "GROUP",
                    "ORDER",
                    "LIMIT",
                    "OFFSET",
                    "UNION",
                    "INTERSECT",
                    "EXCEPT",
                    "HAVING",
                    ";",
                ]
                .iter()
                .any(|k| t.text.eq_ignore_ascii_case(k))
        }) {
        Some(p.ident()?)
    } else {
        None
    };
    let filter = if p.eat("WHERE") {
        Some(p.expr(0)?)
    } else {
        None
    };
    let mut group_by = Vec::new();
    if p.eat("GROUP") {
        p.keyword("BY")?;
        loop {
            group_by.push(p.expr(0)?);
            if !p.eat(",") {
                break;
            }
        }
    }
    let mut order_by = Vec::new();
    if p.eat("ORDER") {
        p.keyword("BY")?;
        loop {
            let expression = p.expr(0)?;
            let descending = p.eat("DESC");
            if !descending {
                p.eat("ASC");
            }
            order_by.push(OrderBy {
                expression,
                descending,
            });
            if !p.eat(",") {
                break;
            }
        }
    }
    let limit = if p.eat("LIMIT") {
        Some(p.uint()?)
    } else {
        None
    };
    let offset = if p.eat("OFFSET") { p.uint()? } else { 0 };
    p.eat(";");
    if p.peek().is_some() {
        return Err(p.error(Unsupported, "unsupported clause or multiple statements"));
    }
    let mut q = Query {
        source,
        projections,
        filter,
        group_by,
        order_by,
        distinct,
        limit,
        offset,
    };
    resolve(&mut q, alias.as_deref(), true, input.len())?;
    Ok(q)
}

pub(crate) fn function(name: &str) -> Option<Function> {
    Some(match name.to_ascii_lowercase().as_str() {
        "count" => Function::Count,
        "sum" => Function::Sum,
        "min" => Function::Min,
        "max" => Function::Max,
        "avg" => Function::Avg,
        "tostring" => Function::ToString,
        "shallowsize" => Function::ShallowSize,
        "retainedsize" => Function::RetainedSize,
        _ => return None,
    })
}
pub(crate) fn resolve(
    q: &mut Query,
    alias: Option<&str>,
    oql: bool,
    len: usize,
) -> Result<(), QueryError> {
    fn visit(e: &mut Expr, alias: Option<&str>, oql: bool, len: usize) -> Result<(), QueryError> {
        match e {
            Expr::Property { path } => {
                if alias.is_some_and(|a| path.first().is_some_and(|p| p == a)) {
                    path.remove(0);
                }
                if oql && path.first().is_some_and(|p| p == "@objectId") {
                    return Err(QueryError::new(
                        Unsupported,
                        0..len,
                        "@objectId is a MAT internal ID, not an HPROF address; use @objectAddress",
                    ));
                }
                if path.first().is_some_and(|p| {
                    p.starts_with('@')
                        && ![
                            "@objectAddress",
                            "@usedHeapSize",
                            "@retainedHeapSize",
                            "@class",
                            "@clazz",
                        ]
                        .contains(&p.as_str())
                }) {
                    return Err(QueryError::new(
                        Unsupported,
                        0..len,
                        "unsupported special attribute",
                    ));
                }
                if oql && path == &["@clazz", "name"] {
                    path[0] = "@class".into();
                }
                if path.is_empty() {
                    *e = Expr::Wildcard;
                } else if oql && path != &["@class", "name"] {
                    if path.first().is_some_and(|p| p.starts_with('@')) {
                        if path.len() != 1 || matches!(path[0].as_str(), "@class" | "@clazz") {
                            return Err(QueryError::new(
                                Unsupported,
                                0..len,
                                "metadata traversal supports only @class.name / @clazz.name",
                            ));
                        }
                    } else {
                        if path.len() > 16 {
                            return Err(QueryError::new(
                                Unsupported,
                                0..len,
                                "ordinary field chains support at most 16 segments after alias resolution",
                            ));
                        }
                        if path.iter().any(|p| p.starts_with('@')) {
                            return Err(QueryError::new(
                                Unsupported,
                                0..len,
                                "metadata properties are supported only at the source object",
                            ));
                        }
                    }
                }
            }
            Expr::Binary { left, right, .. } => {
                visit(left, alias, oql, len)?;
                visit(right, alias, oql, len)?;
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                visit(expression, alias, oql, len)?
            }
            Expr::Function { name, arguments } => {
                for a in arguments.iter_mut() {
                    visit(a, alias, oql, len)?;
                }
                if arguments.len() != 1
                    || (arguments[0] == Expr::Wildcard
                        && *name != Function::Count
                        && !matches!(
                            name,
                            Function::ToString
                                | Function::ClassOf
                                | Function::ShallowSize
                                | Function::RetainedSize
                        ))
                {
                    return Err(QueryError::new(
                        Unsupported,
                        0..len,
                        "function requires one supported argument",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn scalar(e: &Expr, wildcard: bool, len: usize) -> Result<(), QueryError> {
        match e {
            Expr::Wildcard if !wildcard => {
                return Err(QueryError::new(
                    Unsupported,
                    0..len,
                    "wildcard is not a scalar expression",
                ));
            }
            Expr::Binary { left, right, .. } => {
                scalar(left, false, len)?;
                scalar(right, false, len)?;
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                scalar(expression, false, len)?
            }
            Expr::Function { arguments, .. } => {
                for a in arguments {
                    scalar(a, true, len)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    for p in &mut q.projections {
        visit(&mut p.expression, alias, oql, len)?;
        scalar(&p.expression, true, len)?;
    }
    if let Some(e) = &mut q.filter {
        visit(e, alias, oql, len)?;
        scalar(e, false, len)?;
    }
    for e in &mut q.group_by {
        visit(e, alias, oql, len)?;
        scalar(e, false, len)?;
    }
    for e in &mut q.order_by {
        visit(&mut e.expression, alias, oql, len)?;
        scalar(&e.expression, false, len)?;
    }
    Ok(())
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    end: usize,
    depth: usize,
}
impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }
    fn error(&self, kind: QueryErrorKind, message: &str) -> QueryError {
        QueryError::new(
            kind,
            self.peek().map_or(self.end..self.end, |t| t.span.clone()),
            message,
        )
    }
    fn eat(&mut self, text: &str) -> bool {
        if self
            .peek()
            .is_some_and(|t| t.quote.is_none() && t.text.eq_ignore_ascii_case(text))
        {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn keyword(&mut self, text: &str) -> Result<(), QueryError> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.error(Syntax, &format!("expected {text}")))
        }
    }
    fn take(&mut self) -> Result<Token, QueryError> {
        let t = self
            .peek()
            .cloned()
            .ok_or_else(|| self.error(Syntax, "unexpected end of query"))?;
        self.pos += 1;
        Ok(t)
    }
    fn ident(&mut self) -> Result<String, QueryError> {
        let t = self.take()?;
        if t.quote.is_none()
            && t.text
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '@' || c == '$')
        {
            Ok(t.text)
        } else {
            Err(QueryError::new(Syntax, t.span, "expected identifier"))
        }
    }
    fn uint(&mut self) -> Result<u64, QueryError> {
        let t = self.take()?;
        if t.quote.is_some() {
            return Err(QueryError::new(
                InvalidLiteral,
                t.span,
                "expected unsigned integer",
            ));
        }
        t.text
            .parse()
            .map_err(|_| QueryError::new(InvalidLiteral, t.span, "expected unsigned u64 integer"))
    }
    fn expr(&mut self, min: u8) -> Result<Expr, QueryError> {
        self.depth += 1;
        if self.depth > 64 {
            return Err(self.error(ResourceLimit, "expression nesting exceeds 64"));
        }
        let result = self.expr_inner(min);
        self.depth -= 1;
        result
    }
    fn expr_inner(&mut self, min: u8) -> Result<Expr, QueryError> {
        let mut left = if self.eat("NOT") || self.eat("!") {
            Expr::Unary {
                op: UnaryOp::Not,
                expression: Box::new(self.expr(3)?),
            }
        } else if self.eat("-") {
            let negative_long = self.peek().filter(|t| t.quote.is_none()).and_then(|t| {
                t.text
                    .strip_suffix(['l', 'L'])
                    .filter(|n| n.bytes().all(|c| c.is_ascii_digit()))
                    .map(|n| format!("-{n}"))
            });
            if let Some(text) = negative_long {
                let token = self.take()?;
                let value = text.parse::<i64>().map_err(|_| {
                    QueryError::new(
                        InvalidLiteral,
                        token.span,
                        "decimal Long literal must fit i64",
                    )
                })?;
                Expr::Literal {
                    value: Literal::Integer(value.to_string()),
                }
            } else {
                Expr::Unary {
                    op: UnaryOp::Negate,
                    expression: Box::new(self.expr(7)?),
                }
            }
        } else if self.eat("+") {
            Expr::Unary {
                op: UnaryOp::Positive,
                expression: Box::new(self.expr(7)?),
            }
        } else if self.eat("(") {
            let e = self.expr(0)?;
            self.keyword(")")?;
            e
        } else if self.eat("*") {
            Expr::Wildcard
        } else {
            let t = self.take()?;
            if t.quote.is_some() {
                Expr::Literal {
                    value: Literal::String(t.text),
                }
            } else if t.text.eq_ignore_ascii_case("NULL") {
                Expr::Literal {
                    value: Literal::Null,
                }
            } else if t.text.eq_ignore_ascii_case("TRUE") || t.text.eq_ignore_ascii_case("FALSE") {
                Expr::Literal {
                    value: Literal::Boolean(t.text.eq_ignore_ascii_case("TRUE")),
                }
            } else if t.text.starts_with("0x") || t.text.starts_with("0X") {
                if t.text.ends_with(['l', 'L']) {
                    return Err(QueryError::new(
                        Unsupported,
                        t.span,
                        "hex Long suffix is not supported; use an unsuffixed address",
                    ));
                }
                let n = u64::from_str_radix(&t.text[2..], 16).map_err(|_| {
                    QueryError::new(InvalidLiteral, t.span, "hex literal must fit u64")
                })?;
                Expr::Literal {
                    value: Literal::Integer(n.to_string()),
                }
            } else if t.text.starts_with(|c: char| c.is_ascii_digit()) {
                let value = if let Some(integer) = t.text.strip_suffix(['l', 'L']) {
                    let n = integer.parse::<i64>().map_err(|_| {
                        QueryError::new(InvalidLiteral, t.span, "decimal Long literal must fit i64")
                    })?;
                    Literal::Integer(n.to_string())
                } else if t.text.ends_with(['f', 'F', 'd', 'D']) {
                    return Err(QueryError::new(
                        Unsupported,
                        t.span,
                        "Float/Double suffixes require typed floating-point IR semantics",
                    ));
                } else if t.text.contains(['.', 'e', 'E']) {
                    Literal::Decimal(t.text)
                } else {
                    Literal::Integer(t.text)
                };
                Expr::Literal { value }
            } else if self.eat("(") {
                let name = function(&t.text)
                    .ok_or_else(|| QueryError::new(Unsupported, t.span, "unsupported function"))?;
                let mut arguments = Vec::new();
                if !self.eat(")") {
                    loop {
                        arguments.push(self.expr(0)?);
                        if self.eat(")") {
                            break;
                        }
                        self.keyword(",")?;
                    }
                }
                Expr::Function { name, arguments }
            } else {
                if !t
                    .text
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '@' | '$'))
                {
                    return Err(QueryError::new(Syntax, t.span, "expected expression"));
                }
                let mut path = vec![t.text];
                while self.eat(".") {
                    path.push(self.ident()?);
                }
                Expr::Property { path }
            }
        };
        loop {
            if min <= 3 && self.eat("IS") {
                let negated = self.eat("NOT");
                self.keyword("NULL")?;
                left = Expr::IsNull {
                    expression: Box::new(left),
                    negated,
                };
                continue;
            }
            let Some(t) = self.peek() else {
                break;
            };
            let (prec, op) = match t.text.to_ascii_uppercase().as_str() {
                "OR" | "||" => (1, BinaryOp::Or),
                "AND" | "&&" => (2, BinaryOp::And),
                "=" | "==" => (3, BinaryOp::Eq),
                "!=" | "<>" => (3, BinaryOp::NotEq),
                "<" => (4, BinaryOp::Less),
                "<=" => (4, BinaryOp::LessEq),
                ">" => (4, BinaryOp::Greater),
                ">=" => (4, BinaryOp::GreaterEq),
                "LIKE" => (4, BinaryOp::RegexMatch),
                "NOT"
                    if self.tokens.get(self.pos + 1).is_some_and(|next| {
                        next.quote.is_none() && next.text.eq_ignore_ascii_case("LIKE")
                    }) =>
                {
                    (4, BinaryOp::RegexMatch)
                }
                "+" => (5, BinaryOp::Add),
                "-" => (5, BinaryOp::Subtract),
                "*" => (6, BinaryOp::Multiply),
                "/" => (6, BinaryOp::Divide),
                "%" => (6, BinaryOp::Modulo),
                _ => break,
            };
            if t.quote.is_some() || prec < min {
                break;
            }
            let negated = t.text.eq_ignore_ascii_case("NOT");
            self.pos += if negated { 2 } else { 1 };
            let right = self.expr(prec + 1)?;
            // MAT equality with null is a null test; SQL keeps three-valued equality.
            left = if matches!(op, BinaryOp::Eq | BinaryOp::NotEq)
                && matches!(
                    right,
                    Expr::Literal {
                        value: Literal::Null
                    }
                ) {
                Expr::IsNull {
                    expression: Box::new(left),
                    negated: op == BinaryOp::NotEq,
                }
            } else if matches!(op, BinaryOp::Eq | BinaryOp::NotEq)
                && matches!(
                    left,
                    Expr::Literal {
                        value: Literal::Null
                    }
                )
            {
                Expr::IsNull {
                    expression: Box::new(right),
                    negated: op == BinaryOp::NotEq,
                }
            } else {
                Expr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                }
            };
            if negated {
                left = Expr::Unary {
                    op: UnaryOp::Not,
                    expression: Box::new(left),
                };
            }
        }
        Ok(left)
    }
}

fn lex(input: &str) -> Result<Vec<Token>, QueryError> {
    if input.len() > 65536 {
        return Err(QueryError::new(
            ResourceLimit,
            0..input.len(),
            "query exceeds 64 KiB",
        ));
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let start = i;
        let c = input[i..]
            .chars()
            .next()
            .ok_or_else(|| QueryError::new(Syntax, i..i, "invalid character"))?;
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if input[i..].starts_with("--") || input[i..].starts_with("//") {
            i = input[i..].find('\n').map_or(input.len(), |n| i + n);
            continue;
        }
        if input[i..].starts_with("/*") {
            i = input[i + 2..]
                .find("*/")
                .map(|n| i + 4 + n)
                .ok_or_else(|| {
                    QueryError::new(Syntax, start..input.len(), "unterminated comment")
                })?;
            continue;
        }
        let mut quote = None;
        let text = if c == '\'' || c == '"' {
            quote = Some(c);
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < input.len() {
                let ch = input[i..]
                    .chars()
                    .next()
                    .ok_or_else(|| QueryError::new(Syntax, i..i, "invalid string"))?;
                i += ch.len_utf8();
                if ch == c {
                    if input[i..].starts_with(c) {
                        s.push(c);
                        i += 1;
                    } else {
                        closed = true;
                        break;
                    }
                } else if ch == '\\' {
                    let esc = input[i..]
                        .chars()
                        .next()
                        .ok_or_else(|| QueryError::new(Syntax, start..i, "unterminated escape"))?;
                    i += esc.len_utf8();
                    s.push(match esc {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '\\' => '\\',
                        '\'' => '\'',
                        '"' => '"',
                        _ => {
                            return Err(QueryError::new(
                                Syntax,
                                i - esc.len_utf8() - 1..i,
                                "unsupported escape; escape a literal backslash twice",
                            ));
                        }
                    });
                } else {
                    s.push(ch);
                }
            }
            if !closed {
                return Err(QueryError::new(Syntax, start..i, "unterminated string"));
            }
            s
        } else if c.is_ascii_digit() {
            i += 1;
            if c == '0' && input[i..].starts_with(['x', 'X']) {
                i += 1;
                while i < input.len() && input.as_bytes()[i].is_ascii_hexdigit() {
                    i += 1;
                }
            } else {
                while i < input.len() && input.as_bytes()[i].is_ascii_digit() {
                    i += 1;
                }
                if input[i..].starts_with('.') {
                    i += 1;
                    while i < input.len() && input.as_bytes()[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if input[i..].starts_with(['e', 'E']) {
                    i += 1;
                    if input[i..].starts_with(['+', '-']) {
                        i += 1;
                    }
                    let exp = i;
                    while i < input.len() && input.as_bytes()[i].is_ascii_digit() {
                        i += 1;
                    }
                    if exp == i {
                        return Err(QueryError::new(
                            InvalidLiteral,
                            start..i,
                            "missing exponent digits",
                        ));
                    }
                }
            }
            if input[i..].starts_with(['l', 'L', 'f', 'F', 'd', 'D']) {
                i += 1;
            }
            input[start..i].to_owned()
        } else if c.is_alphabetic() || matches!(c, '_' | '@' | '$') {
            i += c.len_utf8();
            while i < input.len() {
                let ch = input[i..]
                    .chars()
                    .next()
                    .ok_or_else(|| QueryError::new(Syntax, i..i, "invalid identifier"))?;
                if ch.is_alphanumeric() || matches!(ch, '_' | '$') {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            input[start..i].to_owned()
        } else {
            i += c.len_utf8();
            if ["<=", ">=", "!=", "==", "<>", "&&", "||"]
                .iter()
                .any(|s| input[start..].starts_with(s))
            {
                i += 1;
            }
            input[start..i].to_owned()
        };
        out.push(Token {
            text,
            span: start..i,
            quote,
        });
        // Also bounds the depth of left-associative IR trees and their destructor.
        if out.len() > 512 {
            return Err(QueryError::new(
                ResourceLimit,
                start..i,
                "query exceeds 512 tokens",
            ));
        }
    }
    Ok(out)
}
