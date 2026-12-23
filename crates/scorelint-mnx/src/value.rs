use num_traits::{CheckedAdd, CheckedDiv, CheckedMul};
use scorelint_core::Time;
use serde_json::{Map, Value};

use crate::{MnxError, Result};

pub fn invalid(path: &str, message: impl Into<String>) -> MnxError {
    MnxError::Invalid {
        pointer: path.to_owned(),
        message: message.into(),
    }
}

pub fn object<'a>(value: &'a Value, path: &str) -> Result<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid(path, "expected an object"))
}

pub fn array<'a>(value: &'a Value, path: &str) -> Result<&'a [Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid(path, "expected an array"))
}

pub fn required<'a>(value: &'a Value, key: &str, path: &str) -> Result<&'a Value> {
    object(value, path)?
        .get(key)
        .ok_or_else(|| invalid(&format!("{path}/{key}"), "required field is missing"))
}

pub fn string<'a>(value: &'a Value, path: &str) -> Result<&'a str> {
    value
        .as_str()
        .ok_or_else(|| invalid(path, "expected a string"))
}

pub fn optional_string<'a>(value: &'a Value, key: &str, path: &str) -> Result<Option<&'a str>> {
    object(value, path)?
        .get(key)
        .map(|v| string(v, &format!("{path}/{key}")))
        .transpose()
}

pub fn integer(value: &Value, path: &str) -> Result<i64> {
    value
        .as_i64()
        .ok_or_else(|| invalid(path, "expected an integer"))
}

pub fn optional_integer(value: &Value, key: &str, path: &str) -> Result<Option<i64>> {
    object(value, path)?
        .get(key)
        .map(|v| integer(v, &format!("{path}/{key}")))
        .transpose()
}

pub fn bounded_integer(value: &Value, path: &str, min: i64, max: i64) -> Result<i64> {
    let number = integer(value, path)?;
    if !(min..=max).contains(&number) {
        return Err(invalid(
            path,
            format!("expected an integer between {min} and {max}"),
        ));
    }
    Ok(number)
}

pub fn staff(value: &Value, path: &str, fallback: u32) -> Result<u32> {
    match object(value, path)?.get("staff") {
        Some(staff) => Ok(bounded_integer(staff, &format!("{path}/staff"), 1, 128)? as u32),
        None => Ok(fallback),
    }
}

pub fn fraction(value: &Value, path: &str) -> Result<Time> {
    let components = array(value, path)?;
    if components.len() != 2 {
        return Err(invalid(path, "expected [numerator, denominator]"));
    }
    let numerator = bounded_integer(&components[0], path, 0, 1_000_000)?;
    let denominator = bounded_integer(&components[1], path, 1, 1_000_000)?;
    Ok(Time::new(numerator, denominator))
}

pub fn add(a: Time, b: Time, path: &str) -> Result<Time> {
    a.checked_add(&b)
        .ok_or_else(|| invalid(path, "musical time exceeds the supported precision"))
}

pub fn multiply(a: Time, b: Time, path: &str) -> Result<Time> {
    a.checked_mul(&b)
        .ok_or_else(|| invalid(path, "musical time exceeds the supported precision"))
}

pub fn divide(a: Time, b: Time, path: &str) -> Result<Time> {
    a.checked_div(&b)
        .ok_or_else(|| invalid(path, "invalid or excessively precise tuplet ratio"))
}

const BASES: [(&str, i64, i64); 17] = [
    ("duplexMaxima", 16, 1),
    ("maxima", 8, 1),
    ("longa", 4, 1),
    ("breve", 2, 1),
    ("whole", 1, 1),
    ("half", 1, 2),
    ("quarter", 1, 4),
    ("eighth", 1, 8),
    ("16th", 1, 16),
    ("32nd", 1, 32),
    ("64th", 1, 64),
    ("128th", 1, 128),
    ("256th", 1, 256),
    ("512th", 1, 512),
    ("1024th", 1, 1024),
    ("2048th", 1, 2048),
    ("4096th", 1, 4096),
];

/// The MNX name of an undotted note value, such as `quarter`.
pub fn base_name(base: Time) -> Option<&'static str> {
    BASES
        .iter()
        .find(|(_, numerator, denominator)| Time::new(*numerator, *denominator) == base)
        .map(|(name, _, _)| *name)
}

pub fn note_value(value: &Value, path: &str) -> Result<Time> {
    let base = string(required(value, "base", path)?, &format!("{path}/base"))?;
    let duration = match BASES.iter().find(|(name, _, _)| *name == base) {
        Some((_, numerator, denominator)) => Time::new(*numerator, *denominator),
        None => {
            return Err(invalid(
                &format!("{path}/base"),
                format!("unknown note value {base:?}"),
            ))
        }
    };
    let dots = optional_integer(value, "dots", path)?.unwrap_or(0);
    if !(0..=5).contains(&dots) {
        return Err(invalid(
            &format!("{path}/dots"),
            "only 0 to 5 dots are supported",
        ));
    }
    let denominator = 1_i64 << dots;
    multiply(duration, Time::new(denominator * 2 - 1, denominator), path)
}

pub fn quantity(value: &Value, path: &str) -> Result<Time> {
    let multiple = bounded_integer(
        required(value, "multiple", path)?,
        &format!("{path}/multiple"),
        1,
        1024,
    )?;
    let duration = note_value(
        required(value, "duration", path)?,
        &format!("{path}/duration"),
    )?;
    multiply(Time::from_integer(multiple), duration, path)
}
