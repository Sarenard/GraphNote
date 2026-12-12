use std::{
    cmp::Ordering,
    ops::{Add, Mul, Sub},
};

use egui::Vec2;
use num_bigint::{BigInt, Sign};
use num_rational::BigRational;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

/// Exact binary fraction: significand × 2^exponent.
/// The exponent keeps small distances compact even far below f64 resolution.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coordinate {
    significand: BigInt,
    exponent: i32,
}

impl Coordinate {
    pub const ZERO: Self = Self {
        significand: BigInt::ZERO,
        exponent: 0,
    };

    fn normalized(significand: BigInt, exponent: i32) -> Self {
        match significand.trailing_zeros() {
            Some(shift) => Self {
                significand: significand >> shift,
                exponent: exponent + shift as i32,
            },
            None => Self::ZERO,
        }
    }

    pub fn from_float(value: f64) -> Self {
        debug_assert!(value.is_finite());
        let bits = value.to_bits();
        let biased = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & ((1_u64 << 52) - 1);
        let unsigned = if biased == 0 {
            fraction
        } else {
            fraction | (1 << 52)
        };
        let signed = if value.is_sign_negative() {
            -(unsigned as i64)
        } else {
            unsigned as i64
        };
        Self::normalized(BigInt::from(signed), biased.max(1) - 1023 - 52)
    }

    pub fn shift(mut self, powers_of_two: i32) -> Self {
        if self.significand != BigInt::ZERO {
            self.exponent += powers_of_two;
        }
        self
    }

    pub(super) fn magnitude_exponent(&self) -> i32 {
        self.exponent + self.significand.bits() as i32 - 1
    }

    pub fn scaled(&self, powers_of_two: i32) -> f64 {
        let bits = self.significand.bits();
        if bits == 0 {
            return 0.0;
        }
        let digits = self.significand.iter_u64_digits();
        let mut digits = digits.rev();
        let top = digits.next().expect("coordonnée non nulle");
        let leading = if bits <= 53 {
            top
        } else {
            let top_bits = 64 - top.leading_zeros();
            if top_bits >= 53 {
                top >> (top_bits - 53)
            } else {
                let shift = 53 - top_bits;
                (top << shift) | (digits.next().unwrap_or_default() >> (64 - shift))
            }
        };
        let exponent = self.exponent + powers_of_two + bits as i32 - 1;
        let unit = 1_u64 << (bits.min(53) - 1);
        let unsigned = leading as f64 / unit as f64;
        let signed = if self.significand.sign() == Sign::Minus {
            -unsigned
        } else {
            unsigned
        };
        if (-1022..=1023).contains(&exponent) {
            signed * f64::from_bits(((exponent + 1023) as u64) << 52)
        } else if exponent < -1022 {
            signed * 2.0_f64.powi(exponent + 1022) * f64::MIN_POSITIVE
        } else {
            f64::INFINITY.copysign(signed)
        }
    }

    pub fn remainder(&self, power: i32) -> Self {
        let bits = i64::from(power) - i64::from(self.exponent);
        if bits <= 0 {
            Self::ZERO
        } else if bits as u64 >= self.significand.bits() {
            self.clone()
        } else {
            let divisor = BigInt::from(1) << bits;
            Self::normalized(&self.significand % divisor, self.exponent)
        }
    }

    pub fn rational(&self) -> BigRational {
        if self.exponent >= 0 {
            BigRational::from_integer(&self.significand << self.exponent)
        } else {
            // Normalization has already removed common factors of two.
            BigRational::new_raw(self.significand.clone(), BigInt::from(1) << -self.exponent)
        }
    }

    pub fn positive(&self) -> bool {
        self.significand.sign() == Sign::Plus
    }

    pub(super) fn divided_at(&self, divisor: &Self, exponent: i32) -> Self {
        let shift = self.exponent - divisor.exponent - exponent;
        let quotient = if shift >= 0 {
            (&self.significand << shift) / &divisor.significand
        } else {
            &self.significand / (&divisor.significand << -shift)
        };
        Self::normalized(quotient, exponent)
    }

    fn combine(&self, other: &Self, subtract: bool) -> Self {
        if other.significand == BigInt::ZERO {
            return self.clone();
        }
        if self.significand == BigInt::ZERO {
            let significand = if subtract {
                -&other.significand
            } else {
                other.significand.clone()
            };
            return Self {
                significand,
                exponent: other.exponent,
            };
        }
        let exponent = self.exponent.min(other.exponent);
        let first = &self.significand << (self.exponent - exponent);
        let second = &other.significand << (other.exponent - exponent);
        Self::normalized(
            if subtract {
                first - second
            } else {
                first + second
            },
            exponent,
        )
    }
}

impl Add for &Coordinate {
    type Output = Coordinate;

    fn add(self, other: Self) -> Coordinate {
        self.combine(other, false)
    }
}

impl Sub for &Coordinate {
    type Output = Coordinate;

    fn sub(self, other: Self) -> Coordinate {
        self.combine(other, true)
    }
}

impl Mul for &Coordinate {
    type Output = Coordinate;

    fn mul(self, other: Self) -> Coordinate {
        Coordinate::normalized(
            &self.significand * &other.significand,
            self.exponent + other.exponent,
        )
    }
}

impl Ord for Coordinate {
    fn cmp(&self, other: &Self) -> Ordering {
        let sign = self.significand.sign();
        let other_sign = other.significand.sign();
        if sign != other_sign {
            return sign.cmp(&other_sign);
        }
        if self.exponent == other.exponent {
            return self.significand.cmp(&other.significand);
        }

        let magnitude = |coordinate: &Self| {
            i64::from(coordinate.exponent) + coordinate.significand.bits() as i64
        };
        let aligned_cmp = |first: &Self, second: &Self| {
            let shifted = first.significand.magnitude() << (first.exponent - second.exponent);
            shifted.cmp(second.significand.magnitude())
        };
        let order = magnitude(self).cmp(&magnitude(other)).then_with(|| {
            if self.exponent > other.exponent {
                aligned_cmp(self, other)
            } else {
                aligned_cmp(other, self).reverse()
            }
        });
        if sign == Sign::Minus {
            order.reverse()
        } else {
            order
        }
    }
}

impl PartialOrd for Coordinate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Serialize for Coordinate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = self.scaled(0);
        if self.significand.bits() <= 53 && value.is_finite() && Self::from_float(value) == *self {
            serializer.serialize_f64(value)
        } else {
            (self.significand.to_str_radix(16), self.exponent).serialize(serializer)
        }
    }
}

impl<'de> Deserialize<'de> for Coordinate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Legacy(f64),
            Exact(String, i32),
        }

        // Bound the allocation a malformed file can induce when combining two exponents.
        const MAX_EXPONENT: u32 = 4_000_000;
        match Saved::deserialize(deserializer)? {
            Saved::Legacy(value) if value.is_finite() => Ok(Self::from_float(value)),
            Saved::Exact(hex, exponent)
                if exponent.unsigned_abs() <= MAX_EXPONENT
                    && hex.len() <= MAX_EXPONENT as usize =>
            {
                let significand = BigInt::parse_bytes(hex.as_bytes(), 16)
                    .ok_or_else(|| D::Error::custom("coordonnée hexadécimale invalide"))?;
                Ok(Self::normalized(significand, exponent))
            }
            _ => Err(D::Error::custom("coordonnée hors limites")),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct WorldPoint {
    pub x: Coordinate,
    pub y: Coordinate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldBounds {
    pub min: WorldPoint,
    pub max: WorldPoint,
}

impl WorldBounds {
    pub(super) fn corners(&self) -> [WorldPoint; 4] {
        [
            self.min.clone(),
            WorldPoint {
                x: self.max.x.clone(),
                y: self.min.y.clone(),
            },
            self.max.clone(),
            WorldPoint {
                x: self.min.x.clone(),
                y: self.max.y.clone(),
            },
        ]
    }

    pub(super) fn enclosing(mut points: impl Iterator<Item = WorldPoint>) -> Option<Self> {
        let first = points.next()?;
        let mut bounds = Self {
            min: first.clone(),
            max: first,
        };
        for point in points {
            if point.x < bounds.min.x {
                bounds.min.x = point.x;
            } else if point.x > bounds.max.x {
                bounds.max.x = point.x;
            }
            if point.y < bounds.min.y {
                bounds.min.y = point.y;
            } else if point.y > bounds.max.y {
                bounds.max.y = point.y;
            }
        }
        Some(bounds)
    }

    pub fn from_points<'a>(mut points: impl Iterator<Item = &'a WorldPoint>) -> Option<Self> {
        let first = points.next()?;
        let bounds = points.fold(WorldBoundsRef::point(first), |bounds, point| {
            bounds.union(WorldBoundsRef::point(point))
        });
        Some(Self {
            min: WorldPoint {
                x: bounds.min_x.clone(),
                y: bounds.min_y.clone(),
            },
            max: WorldPoint {
                x: bounds.max_x.clone(),
                y: bounds.max_y.clone(),
            },
        })
    }

    pub fn expand(&mut self, radius: &Coordinate) {
        self.min.x = &self.min.x - radius;
        self.min.y = &self.min.y - radius;
        self.max.x = &self.max.x + radius;
        self.max.y = &self.max.y + radius;
    }

    pub fn include(&mut self, other: &Self) {
        self.min.x = (&self.min.x).min(&other.min.x).clone();
        self.min.y = (&self.min.y).min(&other.min.y).clone();
        self.max.x = (&self.max.x).max(&other.max.x).clone();
        self.max.y = (&self.max.y).max(&other.max.y).clone();
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
    }

    pub(crate) fn contains(&self, other: &Self) -> bool {
        self.min.x <= other.min.x
            && self.min.y <= other.min.y
            && self.max.x >= other.max.x
            && self.max.y >= other.max.y
    }

    pub fn extent(&self) -> Coordinate {
        (&self.max.x - &self.min.x).max(&self.max.y - &self.min.y)
    }
}

struct WorldBoundsRef<'a> {
    min_x: &'a Coordinate,
    min_y: &'a Coordinate,
    max_x: &'a Coordinate,
    max_y: &'a Coordinate,
}

impl<'a> WorldBoundsRef<'a> {
    fn point(point: &'a WorldPoint) -> Self {
        Self {
            min_x: &point.x,
            min_y: &point.y,
            max_x: &point.x,
            max_y: &point.y,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }
}

impl WorldPoint {
    pub(crate) fn snapped_to_grid(&self, level: i32) -> Self {
        let half = Coordinate::from_float(1.0).shift(level - 1);
        let step = half.clone().shift(1);
        let negative_half = &Coordinate::ZERO - &half;
        let snap = |value: &Coordinate| {
            let remainder = value.remainder(level);
            let base = value - &remainder;
            if remainder >= half {
                &base + &step
            } else if remainder <= negative_half {
                &base - &step
            } else {
                base
            }
        };
        Self {
            x: snap(&self.x),
            y: snap(&self.y),
        }
    }

    pub const ZERO: Self = Self {
        x: Coordinate::ZERO,
        y: Coordinate::ZERO,
    };

    pub fn from_units(x: f64, y: f64) -> Self {
        Self {
            x: Coordinate::from_float(x),
            y: Coordinate::from_float(y),
        }
    }

    pub fn offset(&self, delta: &Self) -> Self {
        Self {
            x: &self.x + &delta.x,
            y: &self.y + &delta.y,
        }
    }

    pub fn difference(&self, other: &Self) -> Self {
        Self {
            x: &self.x - &other.x,
            y: &self.y - &other.y,
        }
    }

    pub fn direction(&self) -> Vec2 {
        let exponent = [&self.x, &self.y]
            .into_iter()
            .filter(|coordinate| coordinate.significand.sign() != Sign::NoSign)
            .map(|coordinate| coordinate.exponent + coordinate.significand.bits() as i32 - 1)
            .max()
            .unwrap_or_default();
        Vec2::new(
            self.x.scaled(-exponent) as f32,
            self.y.scaled(-exponent) as f32,
        )
        .normalized()
    }
}
