//! Bounded desugaring into the frozen scalar algebra.
use crate::*;

const MAX_NODES: usize = 4096;

pub(crate) fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

pub(crate) fn negate(expression: Expr, negated: bool) -> Expr {
    if negated {
        Expr::Unary {
            op: UnaryOp::Not,
            expression: Box::new(expression),
        }
    } else {
        expression
    }
}

fn nodes(expression: &Expr) -> usize {
    let mut pending = vec![expression];
    let mut count = 0;
    while let Some(e) = pending.pop() {
        count += 1;
        match e {
            Expr::Binary { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                pending.push(expression)
            }
            Expr::Function { arguments, .. } => pending.extend(arguments),
            _ => {}
        }
    }
    count
}

fn budget(count: usize, len: usize) -> Result<(), QueryError> {
    if count > MAX_NODES {
        Err(QueryError::new(
            QueryErrorKind::ResourceLimit,
            0..len,
            "expanded expression exceeds 4096 IR nodes",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn in_list(
    expression: Expr,
    values: Vec<Expr>,
    negated: bool,
    len: usize,
) -> Result<Expr, QueryError> {
    if values.is_empty() {
        return Err(QueryError::new(
            QueryErrorKind::Syntax,
            0..len,
            "IN requires a nonempty list",
        ));
    }
    let count = (nodes(&expression) + 1) * values.len()
        + values.iter().map(nodes).sum::<usize>()
        + values.len()
        - 1
        + usize::from(negated);
    budget(count, len)?;
    // SQL equality and OR preserve UNKNOWN, including NULL in a NOT IN list.
    // A balanced OR tree avoids deep recursion for long value lists.
    let mut predicates: Vec<_> = values
        .into_iter()
        .map(|value| binary(expression.clone(), BinaryOp::Eq, value))
        .collect();
    while predicates.len() > 1 {
        let mut next = Vec::with_capacity(predicates.len().div_ceil(2));
        let mut iter = predicates.into_iter();
        while let Some(left) = iter.next() {
            next.push(if let Some(right) = iter.next() {
                binary(left, BinaryOp::Or, right)
            } else {
                left
            });
        }
        predicates = next;
    }
    let result = predicates
        .pop()
        .ok_or_else(|| QueryError::new(QueryErrorKind::Syntax, 0..len, "empty IN predicate"))?;
    Ok(negate(result, negated))
}

pub(crate) fn between(
    expression: Expr,
    low: Expr,
    high: Expr,
    negated: bool,
    len: usize,
) -> Result<Expr, QueryError> {
    budget(
        2 * nodes(&expression) + nodes(&low) + nodes(&high) + 3 + usize::from(negated),
        len,
    )?;
    Ok(negate(
        binary(
            binary(expression.clone(), BinaryOp::GreaterEq, low),
            BinaryOp::And,
            binary(expression, BinaryOp::LessEq, high),
        ),
        negated,
    ))
}

pub(crate) fn validate_query(query: &Query, len: usize) -> Result<(), QueryError> {
    let total = query
        .projections
        .iter()
        .map(|p| nodes(&p.expression))
        .sum::<usize>()
        + query.filter.as_ref().map_or(0, nodes)
        + query.group_by.iter().map(nodes).sum::<usize>()
        + query
            .order_by
            .iter()
            .map(|o| nodes(&o.expression))
            .sum::<usize>();
    budget(total, len)
}
