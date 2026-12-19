//! Primitive-only handlers. No object coercion or inline-cache updates.
use super::{
    Error,
    Primitive::{self, *},
};
use std::cmp::Ordering;

fn truthy(value: Primitive<'_>) -> bool {
    match value {
        Null | Undefined => false,
        Number(n) => n != 0.0 && !n.is_nan(),
        Boolean(b) => b,
        Latin1(bytes) => !bytes.is_empty(),
    }
}

fn boolean(value: Primitive<'_>) -> Result<bool, Error> {
    if let Boolean(b) = value {
        Ok(b)
    } else {
        Err(Error::ExpectedBoolean)
    }
}

// For each power-of-two radix keep the first 53 significant bits, the
// rounding bit and a sticky bit. Avoid double rounding long literals.
fn radix_number(digits: &[u8], width: u32) -> f64 {
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut leading = 0u64;
    let mut bits = 0usize;
    let mut sticky = false;
    for &byte in digits {
        let Some(digit) = char::from(byte).to_digit(1 << width) else {
            return f64::NAN;
        };
        for shift in (0..width).rev() {
            let bit = (digit >> shift) & 1;
            if bits == 0 && bit == 0 {
                continue;
            }
            if bits < 54 {
                leading = leading * 2 + u64::from(bit)
            } else {
                sticky |= bit != 0
            }
            bits += 1;
        }
    }
    if bits < 54 {
        return leading as f64;
    }
    if bits > 1024 {
        return f64::INFINITY;
    }
    let mantissa = leading >> 1;
    let round = leading & 1 != 0 && (sticky || mantissa & 1 != 0);
    (mantissa + u64::from(round)) as f64 * 2f64.powi((bits - 53) as i32)
}

fn parse_number(mut s: &[u8]) -> f64 {
    let whitespace = |b: &u8| matches!(b, 9..=13 | 32 | 160);
    while s.first().is_some_and(whitespace) {
        s = &s[1..];
    }
    while s.last().is_some_and(whitespace) {
        s = &s[..s.len() - 1];
    }
    match s {
        b"" => 0.0,
        b"Infinity" | b"+Infinity" => f64::INFINITY,
        b"-Infinity" => f64::NEG_INFINITY,
        [b'0', b'x' | b'X', digits @ ..] => radix_number(digits, 4),
        [b'0', b'b' | b'B', digits @ ..] => radix_number(digits, 1),
        [b'0', b'o' | b'O', digits @ ..] => radix_number(digits, 3),
        _ if s
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'e' | b'E' | b'+' | b'-' | b'.')) =>
        {
            std::str::from_utf8(s)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}

fn number(value: Primitive<'_>) -> f64 {
    match value {
        Null => 0.0,
        Undefined => f64::NAN,
        Boolean(b) => u8::from(b) as f64,
        Number(n) => n,
        Latin1(bytes) => parse_number(bytes),
    }
}

fn int32(n: f64) -> i32 {
    // The Rust float-to-integer cast saturates. Reduce first, then wrap.
    (n.trunc() % 4294967296.0) as i64 as i32
}

pub(super) fn binary<'a>(
    op: u8,
    l: Primitive<'a>,
    r: Primitive<'a>,
) -> Result<Primitive<'a>, Error> {
    if op == 0x42 && (matches!(l, Latin1(_)) || matches!(r, Latin1(_))) {
        return Err(Error::StringConversion);
    }
    let (a, b) = (number(l), number(r));
    Ok(Number(match op {
        0x42 => a + b,
        0x43 => a - b,
        0x44 => a * b,
        0x45 => a / b,
        0x46 => a % b,
        0x47 if b == 0.0 => 1.0,
        0x47 if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) => f64::NAN,
        0x47 => a.powf(b),
        0x48 => f64::from(int32(a) | int32(b)),
        0x49 => f64::from(int32(a) ^ int32(b)),
        0x4a => f64::from(int32(a) & int32(b)),
        0x4b => f64::from(int32(a) << (int32(b) & 31)),
        0x4c => f64::from(int32(a) >> (int32(b) & 31)),
        0x4d => f64::from((int32(a) as u32) >> (int32(b) & 31)),
        _ => unreachable!(),
    }))
}

pub(super) fn unary(op: u8, v: Primitive<'_>) -> Result<Primitive<'_>, Error> {
    Ok(match op {
        0x5b => Number(number(v) + 1.0),
        0x5c => Number(number(v) - 1.0),
        0x5d => Number(-number(v)),
        0x5e => Number(f64::from(!int32(number(v)))),
        0x5f => Boolean(!truthy(v)),
        0x60 => Boolean(!boolean(v)?),
        0x61 => Latin1(match v {
            Undefined => b"undefined",
            Null => b"object",
            Boolean(_) => b"boolean",
            Number(_) => b"number",
            Latin1(_) => b"string",
        }),
        0x80 | 0x81 => Number(number(v)),
        0x84 => Boolean(truthy(v)),
        _ => unreachable!(),
    })
}

pub(super) fn compare(op: u8, l: Primitive<'_>, r: Primitive<'_>) -> bool {
    if op == 0x78 {
        return l == r;
    }
    if op == 0x77 {
        return match (l, r) {
            (Null | Undefined, Null | Undefined) => true,
            (Null | Undefined, _) | (_, Null | Undefined) => false,
            (Latin1(a), Latin1(b)) => a == b,
            _ => number(l) == number(r),
        };
    }
    let ordering = match (l, r) {
        (Latin1(a), Latin1(b)) => Some(a.cmp(b)),
        _ => number(l).partial_cmp(&number(r)),
    };
    match op {
        0x79 => ordering == Some(Ordering::Less),
        0x7a => ordering == Some(Ordering::Greater),
        0x7b => matches!(ordering, Some(Ordering::Less | Ordering::Equal)),
        0x7c => matches!(ordering, Some(Ordering::Greater | Ordering::Equal)),
        _ => unreachable!(),
    }
}

pub(super) fn branch(op: u8, v: Primitive<'_>) -> Result<bool, Error> {
    Ok(match op {
        0x98 | 0x99 => true,
        0x9a | 0xa9 => v == Null,
        0x9b | 0xaa => v != Null,
        0x9c | 0xab => v == Undefined,
        0x9d | 0xac => v != Undefined,
        0x9e | 0xad => matches!(v, Undefined | Null),
        0x9f | 0xa7 => boolean(v)?,
        0xa0 | 0xa8 => !boolean(v)?,
        0xa1 | 0xae => false, // No JSReceivers in Primitive.
        0xa3 | 0xa5 => truthy(v),
        0xa4 | 0xa6 => !truthy(v),
        _ => unreachable!(),
    })
}
