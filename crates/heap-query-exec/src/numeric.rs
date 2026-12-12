use crate::{ExecutionError, ExecutionErrorKind as K, Scalar};
use heap_query::BinaryOp;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;

const MAX_DIGITS: usize = 4096;

pub(crate) fn null(value: &Scalar) -> bool {
    matches!(value, Scalar::Null | Scalar::Reference(0))
}

pub(crate) fn rational(value: &Scalar) -> Result<BigRational, ExecutionError> {
    let integer = match value {
        Scalar::Signed(n) => BigInt::from(*n),
        Scalar::Unsigned(n) | Scalar::Reference(n) => BigInt::from(*n),
        Scalar::Integer(n) => {
            bounded(n)?;
            n.clone()
        }
        Scalar::Decimal(text) => return decimal(text),
        _ => {
            return Err(ExecutionError::new(
                K::Type,
                "expected an exact numeric value",
            ));
        }
    };
    Ok(BigRational::from_integer(integer))
}

pub(crate) fn decimal(text: &str) -> Result<BigRational, ExecutionError> {
    if text.len() > MAX_DIGITS {
        return Err(ExecutionError::budget("numeric literal exceeds 4096 bytes"));
    }
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(i) => (
            &text[..i],
            text[i + 1..]
                .parse::<i32>()
                .map_err(|_| ExecutionError::new(K::InvalidQuery, "invalid decimal exponent"))?,
        ),
        None => (text, 0),
    };
    let (negative, magnitude) = if let Some(s) = mantissa.strip_prefix('-') {
        (true, s)
    } else {
        (false, mantissa.strip_prefix('+').unwrap_or(mantissa))
    };
    let mut digits = String::new();
    let mut scale = 0i32;
    let mut dot = false;
    for ch in magnitude.chars() {
        if ch == '.' && !dot {
            dot = true;
        } else if ch.is_ascii_digit() {
            digits.push(ch);
            if dot {
                scale += 1;
            }
        } else {
            return Err(ExecutionError::new(
                K::InvalidQuery,
                "invalid exact decimal",
            ));
        }
    }
    if digits.is_empty() {
        return Err(ExecutionError::new(
            K::InvalidQuery,
            "decimal has no digits",
        ));
    }
    let scale = scale
        .checked_sub(exponent)
        .ok_or_else(|| ExecutionError::budget("decimal exponent overflow"))?;
    if scale.unsigned_abs() as usize > MAX_DIGITS {
        return Err(ExecutionError::budget("decimal scale exceeds 4096"));
    }
    let mut numerator = digits
        .parse::<BigInt>()
        .map_err(|_| ExecutionError::new(K::InvalidQuery, "invalid decimal digits"))?;
    if negative {
        numerator = -numerator;
    }
    let power = BigInt::from(10u8).pow(scale.unsigned_abs());
    Ok(if scale >= 0 {
        BigRational::new(numerator, power)
    } else {
        BigRational::from_integer(numerator * power)
    })
}

fn bounded(value: &BigInt) -> Result<(), ExecutionError> {
    // A conservative bit bound avoids constructing unbounded decimal output.
    if value.bits() > (MAX_DIGITS * 3) as u64 {
        Err(ExecutionError::budget(
            "numeric result exceeds digit budget",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn exact(value: BigRational, force_decimal: bool) -> Result<Scalar, ExecutionError> {
    bounded(value.numer())?;
    bounded(value.denom())?;
    if value.is_integer() && !force_decimal {
        let n = value.to_integer();
        return Ok(if let Some(n) = n.to_i64() {
            Scalar::Signed(n)
        } else if let Some(n) = n.to_u64() {
            Scalar::Unsigned(n)
        } else {
            Scalar::Integer(n)
        });
    }
    let mut denominator = value.denom().clone();
    let mut twos = 0u32;
    let mut fives = 0u32;
    while (&denominator % 2u8).is_zero() {
        denominator /= 2u8;
        twos += 1;
    }
    while (&denominator % 5u8).is_zero() {
        denominator /= 5u8;
        fives += 1;
    }
    if denominator != BigInt::one() {
        return Err(ExecutionError::unsupported(
            "nonterminating exact division/AVG requires a precision policy; no rounding performed",
        ));
    }
    let scale = twos.max(fives);
    if scale as usize > MAX_DIGITS {
        return Err(ExecutionError::budget(
            "decimal result scale exceeds budget",
        ));
    }
    let integer =
        value.numer() * BigInt::from(2u8).pow(scale - twos) * BigInt::from(5u8).pow(scale - fives);
    bounded(&integer)?;
    let mut text = integer.abs().to_string();
    if scale > 0 {
        let scale = scale as usize;
        if text.len() <= scale {
            text = format!("{}{}", "0".repeat(scale + 1 - text.len()), text);
        }
        text.insert(text.len() - scale, '.');
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if integer.is_negative() {
        text.insert(0, '-');
    }
    Ok(Scalar::Decimal(text))
}

pub(crate) fn compare(a: &Scalar, b: &Scalar) -> Result<Option<Ordering>, ExecutionError> {
    if null(a) || null(b) {
        return Ok(None);
    }
    Ok(match (a, b) {
        (Scalar::Text(a), Scalar::Text(b)) => Some(a.cmp(b)),
        (Scalar::Boolean(a), Scalar::Boolean(b)) => Some(a.cmp(b)),
        (Scalar::Float32(a), Scalar::Float32(b)) => a.partial_cmp(b),
        (Scalar::Float64(a), Scalar::Float64(b)) => a.partial_cmp(b),
        (Scalar::Float32(a), Scalar::Float64(b)) => f64::from(*a).partial_cmp(b),
        (Scalar::Float64(a), Scalar::Float32(b)) => a.partial_cmp(&f64::from(*b)),
        (Scalar::Float32(_) | Scalar::Float64(_), _)
        | (_, Scalar::Float32(_) | Scalar::Float64(_)) => {
            return Err(ExecutionError::unsupported(
                "mixed exact/IEEE comparison needs an explicit typed coercion policy",
            ));
        }
        (
            Scalar::Signed(_) | Scalar::Unsigned(_) | Scalar::Reference(_) | Scalar::Integer(_),
            Scalar::Signed(_) | Scalar::Unsigned(_) | Scalar::Reference(_) | Scalar::Integer(_),
        ) => Some(compare_integers(a, b)?),
        _ => Some(rational(a)?.cmp(&rational(b)?)),
    })
}

enum ExactInteger<'a> {
    Small(i128),
    Large(&'a BigInt),
}
fn integer(value: &Scalar) -> Result<ExactInteger<'_>, ExecutionError> {
    Ok(match value {
        Scalar::Signed(value) => ExactInteger::Small(i128::from(*value)),
        Scalar::Unsigned(value) | Scalar::Reference(value) => {
            ExactInteger::Small(i128::from(*value))
        }
        Scalar::Integer(value) => {
            // Preserve the old rational path's validation even if comparing two
            // enormous integers could determine their order without allocating.
            bounded(value)?;
            value
                .to_i128()
                .map_or(ExactInteger::Large(value), ExactInteger::Small)
        }
        _ => {
            return Err(ExecutionError::new(
                K::Type,
                "expected an exact integer value",
            ));
        }
    })
}
fn compare_integers(a: &Scalar, b: &Scalar) -> Result<Ordering, ExecutionError> {
    // i128 contains every i64/u64/reference value. BigInts outside this range
    // compare to a small value by sign; two large values use borrowed BigInt cmp.
    Ok(match (integer(a)?, integer(b)?) {
        (ExactInteger::Small(a), ExactInteger::Small(b)) => a.cmp(&b),
        (ExactInteger::Large(a), ExactInteger::Large(b)) => a.cmp(b),
        (ExactInteger::Large(a), ExactInteger::Small(_)) => {
            if a.is_negative() {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        }
        (ExactInteger::Small(_), ExactInteger::Large(b)) => {
            if b.is_negative() {
                Ordering::Greater
            } else {
                Ordering::Less
            }
        }
    })
}

pub(crate) fn arithmetic(a: &Scalar, op: BinaryOp, b: &Scalar) -> Result<Scalar, ExecutionError> {
    if null(a) || null(b) {
        return Ok(Scalar::Null);
    }
    if matches!(a, Scalar::Reference(_)) || matches!(b, Scalar::Reference(_)) {
        return Err(ExecutionError::new(
            K::Type,
            "reference arithmetic is unsupported",
        ));
    }
    match (a, b) {
        (Scalar::Float32(a), Scalar::Float32(b)) => {
            return Ok(Scalar::Float32(match op {
                BinaryOp::Add => a + b,
                BinaryOp::Subtract => a - b,
                BinaryOp::Multiply => a * b,
                BinaryOp::Divide => a / b,
                BinaryOp::Modulo => a % b,
                _ => return Err(ExecutionError::unsupported("invalid arithmetic operator")),
            }));
        }
        (Scalar::Float64(a), Scalar::Float64(b)) => {
            return Ok(Scalar::Float64(match op {
                BinaryOp::Add => a + b,
                BinaryOp::Subtract => a - b,
                BinaryOp::Multiply => a * b,
                BinaryOp::Divide => a / b,
                BinaryOp::Modulo => a % b,
                _ => return Err(ExecutionError::unsupported("invalid arithmetic operator")),
            }));
        }
        (Scalar::Float32(a), Scalar::Float64(_)) => {
            return arithmetic(&Scalar::Float64(f64::from(*a)), op, b);
        }
        (Scalar::Float64(_), Scalar::Float32(b)) => {
            return arithmetic(a, op, &Scalar::Float64(f64::from(*b)));
        }
        (Scalar::Float32(_) | Scalar::Float64(_), _)
        | (_, Scalar::Float32(_) | Scalar::Float64(_)) => {
            return Err(ExecutionError::unsupported(
                "mixed exact/IEEE arithmetic needs an explicit typed coercion policy",
            ));
        }
        _ => {}
    }
    let a_value = rational(a)?;
    let b_value = rational(b)?;
    let value = match op {
        BinaryOp::Add => a_value + b_value,
        BinaryOp::Subtract => a_value - b_value,
        BinaryOp::Multiply => a_value * b_value,
        BinaryOp::Divide | BinaryOp::Modulo if b_value.is_zero() => {
            return Err(ExecutionError::new(K::Arithmetic, "division by zero"));
        }
        BinaryOp::Divide => a_value / b_value,
        BinaryOp::Modulo => {
            let quotient = (&a_value / &b_value).to_integer();
            a_value - BigRational::from_integer(quotient) * b_value
        }
        _ => return Err(ExecutionError::unsupported("invalid arithmetic operator")),
    };
    exact(
        value,
        matches!(a, Scalar::Decimal(_)) || matches!(b, Scalar::Decimal(_)),
    )
}

pub(crate) fn negate(value: Scalar) -> Result<Scalar, ExecutionError> {
    Ok(match value {
        Scalar::Null | Scalar::Reference(0) => Scalar::Null,
        Scalar::Float32(n) => Scalar::Float32(-n),
        Scalar::Float64(n) => Scalar::Float64(-n),
        Scalar::Reference(_) => {
            return Err(ExecutionError::new(
                K::Type,
                "cannot negate an object reference",
            ));
        }
        value => return exact(-rational(&value)?, matches!(value, Scalar::Decimal(_))),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod comparison_tests {
    use super::*;

    fn rational_order(a: &Scalar, b: &Scalar) -> Result<Option<Ordering>, ExecutionError> {
        if null(a) || null(b) {
            Ok(None)
        } else {
            Ok(Some(rational(a)?.cmp(&rational(b)?)))
        }
    }

    #[test]
    fn integer_pairs_match_rational_oracle_across_full_width_and_bigint_boundaries() {
        let mut values = vec![Scalar::Null, Scalar::Reference(0)];
        for value in [i64::MIN, -1, 0, 1, i64::MAX] {
            values.push(Scalar::Signed(value));
            values.push(Scalar::Integer(BigInt::from(value)));
        }
        for value in [0, 1, 9007199254740993, i64::MAX as u64, u64::MAX] {
            values.push(Scalar::Unsigned(value));
            values.push(Scalar::Reference(value));
            values.push(Scalar::Integer(BigInt::from(value)));
        }
        for shift in [64usize, 127, 128, 255, 4096, MAX_DIGITS * 3 - 1] {
            let n = BigInt::from(1) << shift;
            values.extend([
                Scalar::Integer(&n - 1),
                Scalar::Integer(n.clone()),
                Scalar::Integer(&n + 1),
                Scalar::Integer(-&n - 1),
                Scalar::Integer(-&n),
                Scalar::Integer(-&n + 1),
            ]);
        }
        let mut state = 0x8e65_9fd2_7a13_ae45u64;
        for _ in 0..48 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            values.extend([
                Scalar::Signed(state as i64),
                Scalar::Unsigned(state),
                Scalar::Reference(state),
                Scalar::Integer(BigInt::from(state)),
            ]);
        }
        for a in &values {
            for b in &values {
                assert_eq!(compare(a, b), rational_order(a, b), "a={a:?} b={b:?}");
            }
        }
    }

    #[test]
    fn integer_fast_path_keeps_null_budget_and_mixed_type_errors() {
        let oversized = Scalar::Integer(BigInt::from(1) << (MAX_DIGITS * 3));
        for value in [
            Scalar::Signed(1),
            Scalar::Unsigned(u64::MAX),
            Scalar::Reference(1),
        ] {
            assert_eq!(
                compare(&oversized, &value),
                rational_order(&oversized, &value)
            );
            assert_eq!(
                compare(&value, &oversized),
                rational_order(&value, &oversized)
            );
        }
        for null in [Scalar::Null, Scalar::Reference(0)] {
            assert_eq!(compare(&null, &oversized).unwrap(), None);
            assert_eq!(compare(&oversized, &null).unwrap(), None);
        }
        for float in [Scalar::Float32(f32::NAN), Scalar::Float64(f64::INFINITY)] {
            assert_eq!(
                compare(&float, &oversized).unwrap_err().kind,
                K::Unsupported
            );
            assert_eq!(
                compare(&oversized, &float).unwrap_err().kind,
                K::Unsupported
            );
        }
        for value in [Scalar::Text("1".into()), Scalar::Boolean(true)] {
            assert_eq!(
                compare(&value, &Scalar::Signed(1)).unwrap_err().kind,
                K::Type
            );
            assert_eq!(compare(&value, &oversized).unwrap_err().kind, K::Type);
            assert_eq!(compare(&oversized, &value).unwrap_err().kind, K::Budget);
        }
    }

    #[test]
    fn decimal_and_ieee_comparisons_keep_existing_exact_policies() {
        for decimal in [
            "0",
            "-1.25",
            "9007199254740993.000",
            "18446744073709551615",
            "1e30",
        ] {
            let decimal = Scalar::Decimal(decimal.into());
            for value in [
                Scalar::Signed(i64::MIN),
                Scalar::Unsigned(u64::MAX),
                Scalar::Integer(BigInt::from(1) << 128),
            ] {
                assert_eq!(compare(&value, &decimal), rational_order(&value, &decimal));
                assert_eq!(compare(&decimal, &value), rational_order(&decimal, &value));
            }
        }
        assert_eq!(
            compare(&Scalar::Float64(f64::NAN), &Scalar::Float64(1.0)).unwrap(),
            None
        );
        assert_eq!(
            compare(&Scalar::Float32(-0.0), &Scalar::Float64(0.0)).unwrap(),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare(
                &Scalar::Unsigned(u64::MAX),
                &Scalar::Float64(u64::MAX as f64)
            )
            .unwrap_err()
            .kind,
            K::Unsupported
        );
    }
}
