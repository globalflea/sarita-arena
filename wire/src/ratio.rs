// Copyright (c) 2026 the Sarita project authors

//! Exact numbers: a numerator over a denominator. Every operation says when its result cannot be held.

use std::fmt;

/// An exact rational number in lowest terms, with a positive denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ratio {
    numerator: i128,
    denominator: i128,
}

/// The largest power accepted.
const MOST_POWER: i128 = 127;

impl Ratio {
    /// `numerator / denominator` in lowest terms; `None` when the denominator is 0 or a part cannot be held.
    pub fn new(numerator: i128, denominator: i128) -> Option<Ratio> {
        let common =
            i128::try_from(common(numerator.unsigned_abs(), denominator.unsigned_abs())).ok()?;
        let sign = if denominator < 0 { -1 } else { 1 };
        if denominator == 0 || common == 0 {
            return None;
        }
        Some(Ratio {
            numerator: numerator.checked_div(common)?.checked_mul(sign)?,
            denominator: denominator.checked_div(common)?.checked_mul(sign)?,
        })
    }

    /// A whole number.
    pub fn whole(value: i128) -> Ratio {
        Ratio {
            numerator: value,
            denominator: 1,
        }
    }

    /// The numerator, in lowest terms; it carries the sign.
    pub fn numerator(self) -> i128 {
        self.numerator
    }

    /// The denominator, in lowest terms; always positive.
    pub fn denominator(self) -> i128 {
        self.denominator
    }

    /// The value when it is a whole number.
    pub fn as_whole(self) -> Option<i128> {
        (self.denominator == 1).then_some(self.numerator)
    }

    /// The floating-point number nearest to it, rounded once.
    #[allow(clippy::cast_precision_loss)] // the nearest number is what is wanted
    pub(crate) fn nearest(self) -> f64 {
        const EXACT: u128 = 1 << 53;
        let (above, below) = (
            self.numerator.unsigned_abs(),
            self.denominator.unsigned_abs(),
        );
        let size = if above <= EXACT && below <= EXACT {
            above as f64 / below as f64
        } else {
            // Long division to more bits than are kept; whether anything is left goes into the last of them.
            let (mut quotient, mut rest) = (above / below, above % below);
            let mut places = 0;
            while quotient < EXACT << 2 {
                let twice = rest << 1; // both parts have 127 bits at most
                quotient = (quotient << 1) | u128::from(twice >= below);
                rest = twice % below;
                places += 1;
            }
            (quotient | u128::from(rest != 0)) as f64 * 0.5f64.powi(places)
        };
        if self.numerator < 0 { -size } else { size }
    }

    pub(crate) fn plus(self, other: Ratio) -> Option<Ratio> {
        let left = self.numerator.checked_mul(other.denominator)?;
        let right = other.numerator.checked_mul(self.denominator)?;
        Ratio::new(
            left.checked_add(right)?,
            self.denominator.checked_mul(other.denominator)?,
        )
    }

    pub(crate) fn negated(self) -> Option<Ratio> {
        Some(Ratio {
            numerator: self.numerator.checked_neg()?,
            ..self
        })
    }

    pub(crate) fn minus(self, other: Ratio) -> Option<Ratio> {
        self.plus(other.negated()?)
    }

    pub(crate) fn times(self, other: Ratio) -> Option<Ratio> {
        // Across first, so that large parts that cancel do not overflow.
        let left = Ratio::new(self.numerator, other.denominator)?;
        let right = Ratio::new(other.numerator, self.denominator)?;
        Ratio::new(
            left.numerator.checked_mul(right.numerator)?,
            left.denominator.checked_mul(right.denominator)?,
        )
    }

    pub(crate) fn inverse(self) -> Option<Ratio> {
        Ratio::new(self.denominator, self.numerator)
    }

    pub(crate) fn power(self, exponent: Ratio) -> Option<Ratio> {
        let exponent = exponent
            .as_whole()
            .filter(|e| (-MOST_POWER..=MOST_POWER).contains(e))?;
        let base = if exponent < 0 { self.inverse()? } else { self };
        (0..exponent.unsigned_abs()).try_fold(Ratio::whole(1), |result, _| result.times(base))
    }
}

impl fmt::Display for Ratio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.as_whole() {
            Some(whole) => write!(f, "{whole}"),
            None => write!(f, "{} / {}", self.numerator, self.denominator),
        }
    }
}

fn common(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a.checked_rem(b).unwrap_or(0));
    }
    a
}

#[cfg(test)]
mod tests {
    use super::Ratio;

    #[test]
    fn the_nearest_number_is_rounded_once() {
        let nearest = |a, b| Ratio::new(a, b).expect("a ratio").nearest();
        let ten18 = 10i128.pow(18);
        // As the compiler reads the same decimals.
        assert_eq!(
            nearest(693_147_180_559_945_309, ten18),
            std::f64::consts::LN_2
        );
        assert_eq!(
            nearest(-3_141_592_653_589_793_238, ten18),
            -std::f64::consts::PI
        );
        assert_eq!(
            nearest(1_732_050_807_568_877_294, ten18),
            1.732_050_807_568_877_2
        );
        assert_eq!(nearest(1, 10), 0.1);
        assert_eq!(nearest(0, 1), 0.0);
        assert_eq!(nearest(1, 1 << 100), 0.5f64.powi(100));
        assert_eq!(
            nearest((1 << 53) + 1, 1),
            9_007_199_254_740_992.0,
            "half, to even"
        );
        assert_eq!(nearest(i128::MAX, 1), 2f64.powi(127));
        assert_eq!(nearest(1, i128::MAX), 0.5f64.powi(127));
    }
}
