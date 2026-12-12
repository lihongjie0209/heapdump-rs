use crate::*;
use sqlparser::{
    ast as a,
    dialect::GenericDialect,
    parser::{Parser, ParserError},
    tokenizer::{Location, Token, Tokenizer},
};

/// Parse a single, read-only SELECT over a documented logical table.
pub fn parse_sql(input: &str) -> Result<Query, QueryError> {
    let mapper = Mapper { len: input.len() };
    if input.len() > 65536 {
        return Err(mapper.err(QueryErrorKind::ResourceLimit, "query exceeds 64 KiB"));
    }
    let dialect = GenericDialect {};
    let tokens = Tokenizer::new(&dialect, input)
        .tokenize_with_location()
        .map_err(|e| {
            QueryError::new(
                QueryErrorKind::Syntax,
                location_span(input, e.location),
                e.message,
            )
        })?;
    if tokens
        .iter()
        .filter(|t| !matches!(t.token, Token::Whitespace(_)))
        .count()
        > 512
    {
        return Err(mapper.err(QueryErrorKind::ResourceLimit, "query exceeds 512 tokens"));
    }
    let mut parser = Parser::new(&dialect)
        .with_recursion_limit(64)
        .with_tokens_with_locations(tokens);
    let statements = parser.parse_statements().map_err(|e| {
        let kind = if e == ParserError::RecursionLimitExceeded {
            QueryErrorKind::ResourceLimit
        } else {
            QueryErrorKind::Syntax
        };
        QueryError::new(
            kind,
            location_span(input, parser.peek_token().location),
            e.to_string(),
        )
    })?;
    if statements.len() != 1 {
        return Err(mapper.unsupported("expected exactly one SELECT statement"));
    }
    let a::Statement::Query(q) = &statements[0] else {
        return Err(mapper.unsupported("only read-only SELECT is supported"));
    };
    if q.with.is_some()
        || !q.limit_by.is_empty()
        || q.fetch.is_some()
        || !q.locks.is_empty()
        || q.for_clause.is_some()
    {
        return Err(
            mapper.unsupported("WITH, FETCH, locks and extended query clauses are unsupported")
        );
    }
    let a::SetExpr::Select(s) = q.body.as_ref() else {
        return Err(mapper.unsupported("set operations and subqueries are unsupported"));
    };
    if s.top.is_some()
        || s.into.is_some()
        || !s.lateral_views.is_empty()
        || !s.cluster_by.is_empty()
        || !s.distribute_by.is_empty()
        || !s.sort_by.is_empty()
        || s.having.is_some()
        || !s.named_window.is_empty()
        || s.qualify.is_some()
        || s.value_table_mode.is_some()
        || s.connect_by.is_some()
    {
        return Err(mapper.unsupported("unsupported SELECT clause"));
    }
    if s.from.len() != 1 || !s.from[0].joins.is_empty() {
        return Err(mapper.unsupported("one source without joins is required"));
    }
    let a::TableFactor::Table {
        name,
        alias,
        args,
        with_hints,
        version,
        partitions,
    } = &s.from[0].relation
    else {
        return Err(mapper.unsupported("table functions and derived sources are unsupported"));
    };
    if name.0.len() != 1
        || args.is_some()
        || !with_hints.is_empty()
        || version.is_some()
        || !partitions.is_empty()
        || alias.as_ref().is_some_and(|a| !a.columns.is_empty())
    {
        return Err(mapper.unsupported(
            "qualified sources, table arguments and source modifiers are unsupported",
        ));
    }
    let table = name.0[0].value.to_ascii_lowercase();
    if ![
        "objects",
        "classes",
        "refs",
        "roots",
        "histogram",
        "dominators",
    ]
    .contains(&table.as_str())
    {
        return Err(mapper.unsupported("unknown logical table"));
    }
    let alias = alias
        .as_ref()
        .map(|a| a.name.value.as_str())
        .unwrap_or(&name.0[0].value);
    let mut projections = Vec::new();
    for item in &s.projection {
        let (expression, alias) = match item {
            a::SelectItem::UnnamedExpr(e) => (mapper.expr(e)?, None),
            a::SelectItem::ExprWithAlias { expr, alias } => {
                (mapper.expr(expr)?, Some(alias.value.clone()))
            }
            a::SelectItem::Wildcard(options)
                if options == &a::WildcardAdditionalOptions::default() =>
            {
                (Expr::Wildcard, None)
            }
            a::SelectItem::QualifiedWildcard(n, options)
                if n.0.len() == 1
                    && n.0[0].value == alias
                    && options == &a::WildcardAdditionalOptions::default() =>
            {
                (Expr::Wildcard, None)
            }
            _ => return Err(mapper.unsupported("unsupported wildcard projection")),
        };
        projections.push(Projection { expression, alias });
    }
    let distinct = match &s.distinct {
        None => false,
        Some(a::Distinct::Distinct) => true,
        _ => return Err(mapper.unsupported("DISTINCT ON is unsupported")),
    };
    let group_by = match &s.group_by {
        a::GroupByExpr::Expressions(es) => es
            .iter()
            .map(|e| mapper.expr(e))
            .collect::<Result<_, _>>()?,
        _ => return Err(mapper.unsupported("GROUP BY ALL is unsupported")),
    };
    let order_by = q
        .order_by
        .iter()
        .map(|o| {
            if o.nulls_first.is_some() {
                return Err(mapper.unsupported("explicit NULL ordering is unsupported"));
            }
            Ok(OrderBy {
                expression: mapper.expr(&o.expr)?,
                descending: o.asc == Some(false),
            })
        })
        .collect::<Result<_, _>>()?;
    let mut result = Query {
        source: Source::Table { name: table },
        projections,
        filter: s.selection.as_ref().map(|e| mapper.expr(e)).transpose()?,
        group_by,
        order_by,
        distinct,
        limit: q.limit.as_ref().map(|e| mapper.uint(e)).transpose()?,
        offset: q
            .offset
            .as_ref()
            .map(|o| mapper.uint(&o.value))
            .transpose()?
            .unwrap_or(0),
    };
    crate::lower::validate_query(&result, input.len())?;
    crate::oql::resolve(&mut result, Some(alias), false, input.len())?;
    // Any remaining qualification cannot refer to the sole logical source.
    for p in &result.projections {
        mapper.validate_path(&p.expression)?;
    }
    if let Some(e) = &result.filter {
        mapper.validate_path(e)?;
    }
    for e in &result.group_by {
        mapper.validate_path(e)?;
    }
    for e in &result.order_by {
        mapper.validate_path(&e.expression)?;
    }
    Ok(result)
}
struct Mapper {
    len: usize,
}
impl Mapper {
    fn err(&self, kind: QueryErrorKind, message: impl Into<String>) -> QueryError {
        QueryError::new(kind, 0..self.len, message)
    }
    fn unsupported(&self, message: &str) -> QueryError {
        self.err(QueryErrorKind::Unsupported, message)
    }
    fn uint(&self, e: &a::Expr) -> Result<u64, QueryError> {
        if let a::Expr::Value(a::Value::Number(n, false)) = e {
            return n.parse().map_err(|_| {
                self.err(
                    QueryErrorKind::InvalidLiteral,
                    "pagination requires an unsigned u64 integer",
                )
            });
        }
        Err(self.err(
            QueryErrorKind::InvalidLiteral,
            "pagination requires an unsigned u64 integer",
        ))
    }
    fn validate_path(&self, e: &Expr) -> Result<(), QueryError> {
        match e {
            Expr::Property { path } if path.len() > 1 => {
                return Err(self.unsupported("unresolved qualifier or complex dereference"));
            }
            Expr::Binary { left, right, .. } => {
                self.validate_path(left)?;
                self.validate_path(right)?;
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                self.validate_path(expression)?
            }
            Expr::Function { arguments, .. } => {
                for a in arguments {
                    self.validate_path(a)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn expr(&self, e: &a::Expr) -> Result<Expr, QueryError> {
        Ok(match e {
            a::Expr::Identifier(i) => Expr::Property {
                path: vec![i.value.clone()],
            },
            a::Expr::CompoundIdentifier(is) => Expr::Property {
                path: is.iter().map(|i| i.value.clone()).collect(),
            },
            a::Expr::Nested(e) => return self.expr(e),
            a::Expr::Value(v) => Expr::Literal {
                value: match v {
                    a::Value::Number(n, false) => {
                        if n.contains(['.', 'e', 'E']) {
                            Literal::Decimal(n.clone())
                        } else {
                            Literal::Integer(n.clone())
                        }
                    }
                    a::Value::SingleQuotedString(s) => Literal::String(s.clone()),
                    a::Value::Boolean(b) => Literal::Boolean(*b),
                    a::Value::Null => Literal::Null,
                    _ => return Err(self.unsupported("unsupported literal")),
                },
            },
            a::Expr::BinaryOp { left, op, right } => Expr::Binary {
                left: Box::new(self.expr(left)?),
                op: match op {
                    a::BinaryOperator::Eq => BinaryOp::Eq,
                    a::BinaryOperator::NotEq => BinaryOp::NotEq,
                    a::BinaryOperator::Lt => BinaryOp::Less,
                    a::BinaryOperator::LtEq => BinaryOp::LessEq,
                    a::BinaryOperator::Gt => BinaryOp::Greater,
                    a::BinaryOperator::GtEq => BinaryOp::GreaterEq,
                    a::BinaryOperator::And => BinaryOp::And,
                    a::BinaryOperator::Or => BinaryOp::Or,
                    a::BinaryOperator::Plus => BinaryOp::Add,
                    a::BinaryOperator::Minus => BinaryOp::Subtract,
                    a::BinaryOperator::Multiply => BinaryOp::Multiply,
                    a::BinaryOperator::Divide => BinaryOp::Divide,
                    a::BinaryOperator::Modulo => BinaryOp::Modulo,
                    _ => return Err(self.unsupported("unsupported binary operator")),
                },
                right: Box::new(self.expr(right)?),
            },
            a::Expr::InList {
                expr,
                list,
                negated,
            } => {
                let expression = self.expr(expr)?;
                let values = list
                    .iter()
                    .map(|e| self.expr(e))
                    .collect::<Result<_, _>>()?;
                return crate::lower::in_list(expression, values, *negated, self.len);
            }
            a::Expr::Between {
                expr,
                negated,
                low,
                high,
            } => {
                return crate::lower::between(
                    self.expr(expr)?,
                    self.expr(low)?,
                    self.expr(high)?,
                    *negated,
                    self.len,
                );
            }
            a::Expr::UnaryOp { op, expr } => Expr::Unary {
                op: match op {
                    a::UnaryOperator::Not => UnaryOp::Not,
                    a::UnaryOperator::Minus => UnaryOp::Negate,
                    a::UnaryOperator::Plus => UnaryOp::Positive,
                    _ => return Err(self.unsupported("unsupported unary operator")),
                },
                expression: Box::new(self.expr(expr)?),
            },
            a::Expr::IsNull(inner) | a::Expr::IsNotNull(inner) => Expr::IsNull {
                expression: Box::new(self.expr(inner)?),
                negated: matches!(e, a::Expr::IsNotNull(_)),
            },
            a::Expr::Like {
                negated,
                expr,
                pattern,
                escape_char,
            } if escape_char.is_none() => {
                let e = Expr::Binary {
                    left: Box::new(self.expr(expr)?),
                    op: BinaryOp::Like,
                    right: Box::new(self.expr(pattern)?),
                };
                if *negated {
                    Expr::Unary {
                        op: UnaryOp::Not,
                        expression: Box::new(e),
                    }
                } else {
                    e
                }
            }
            a::Expr::Function(f) => {
                if f.name.0.len() != 1
                    || f.filter.is_some()
                    || f.over.is_some()
                    || f.null_treatment.is_some()
                    || !f.within_group.is_empty()
                {
                    return Err(self.unsupported("function modifiers are unsupported"));
                }
                let name = crate::oql::function(&f.name.0[0].value)
                    .ok_or_else(|| self.unsupported("unsupported function"))?;
                let a::FunctionArguments::List(list) = &f.args else {
                    return Err(self.unsupported("function argument list required"));
                };
                if list.duplicate_treatment.is_some() || !list.clauses.is_empty() {
                    return Err(self.unsupported("function argument modifiers are unsupported"));
                }
                let arguments = list
                    .args
                    .iter()
                    .map(|a| match a {
                        a::FunctionArg::Unnamed(a::FunctionArgExpr::Expr(e)) => self.expr(e),
                        a::FunctionArg::Unnamed(a::FunctionArgExpr::Wildcard) => Ok(Expr::Wildcard),
                        _ => Err(self
                            .unsupported("named and qualified function arguments are unsupported")),
                    })
                    .collect::<Result<_, _>>()?;
                Expr::Function { name, arguments }
            }
            _ => return Err(self.unsupported("unsupported expression node")),
        })
    }
}

fn location_span(input: &str, location: Location) -> std::ops::Range<usize> {
    let mut line = 1;
    let mut column = 1;
    for (offset, ch) in input.char_indices() {
        if line == location.line && column == location.column {
            return offset..offset + ch.len_utf8();
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    input.len()..input.len()
}
