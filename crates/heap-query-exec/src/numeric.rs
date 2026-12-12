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
        _ => Some(rational(a)?.cmp(&rational(b)?)),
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
