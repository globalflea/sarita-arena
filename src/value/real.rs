// Copyright (c) 2026 the Sarita project authors

//! Reals as text, the way Swift's `Double.description` writes them.

/// Above 2^53 Swift switches to exponent form.
const DECIMAL_LIMIT: f64 = 9_007_199_254_740_992.0;
/// Below 10^-4 (in magnitude) Swift switches to exponent form.
const SMALL_LIMIT: f64 = 1e-4;

/// `value` as Swift's `"\(value)"` prints it: the shortest digits that read back as the same number, with `.0` on
/// whole numbers (`1.0`, `0.1`, `123456789.125`), and exponent form outside 10^-4 ... 2^53 (`1e+16`, `1e-05`,
/// `1.5e-05`, `5e-324`). Non-finite values print as `inf`, `-inf` and `nan`.
///
/// ```
/// use sarita_arena::value::real_text;
/// assert_eq!(real_text(1.0), "1.0");
/// assert_eq!(real_text(1e16), "1e+16");
/// assert_eq!(real_text(0.00001), "1e-05");
/// assert_eq!(real_text(-0.0), "-0.0");
/// ```
pub fn real_text(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    let magnitude = value.abs();
    if magnitude != 0.0 && !(SMALL_LIMIT..=DECIMAL_LIMIT).contains(&magnitude) {
        return exponent_text(value);
    }
    let mut text = format!("{value}");
    if !text.contains('.') {
        text.push_str(".0");
    }
    text
}

/// `1.5e-05`: Rust's shortest exponent form with Swift's sign and two-digit minimum exponent.
fn exponent_text(value: f64) -> String {
    let text = format!("{value:e}");
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text;
    };
    let (sign, digits) = match exponent.strip_prefix('-') {
        Some(digits) => ('-', digits),
        None => ('+', exponent),
    };
    let padding = if digits.len() < 2 { "0" } else { "" };
    format!("{mantissa}e{sign}{padding}{digits}")
}

/// A real in `.arena` syntax: plain decimal digits (the lexer has no exponent form) that read back as the same
/// number, with `.0` on whole numbers. Non-finite values cannot be written and print as `0.0`, as in Swift.
pub(crate) fn literal_real_text(value: f64) -> String {
    if !value.is_finite() {
        return "0.0".to_owned();
    }
    let mut text = format!("{value}");
    if !text.contains('.') {
        text.push_str(".0");
    }
    text
}
