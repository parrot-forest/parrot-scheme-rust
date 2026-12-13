// Multiplication, division, exponential special cases, logarithm, square root and inverse trigonometric kernels adapted from Apache
// Commons Numbers Complex 1.2. See docs/COMPLEX-NUMERICS.md and NOTICE.
// The Hull asin/acos kernels retain John Maddock's Boost Software License.
// Licensed to the Apache Software Foundation (ASF) under one or more
// contributor license agreements: http://www.apache.org/licenses/LICENSE-2.0
// (C) Copyright John Maddock 2005.
// Distributed under the Boost Software License, Version 1.0.
use crate::{Error, ErrorKind, Number, Result, heap::Value, primitives::Action, vm::Vm};
#[cfg(test)]
use alloc::vec::Vec;
use core::cmp::Ordering;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

pub(crate) const NAMES: &[&str] = &[
    "make-rectangular",
    "make-polar",
    "real-part",
    "imag-part",
    "magnitude",
    "angle",
    "real-valued?",
    "rational-valued?",
    "integer-valued?",
];
#[derive(Clone, Copy)]
struct Approx {
    re: f64,
    im: f64,
}
impl Approx {
    fn from(n: &Number) -> Self {
        let (re, im) = n.parts();
        Self {
            re: re.as_f64(),
            im: im.as_f64(),
        }
    }
    fn number(self) -> Result<Number> {
        Number::rectangular(Number::Inexact(self.re), Number::Inexact(self.im))
    }
    fn mul(self, b: Self) -> Self {
        let (mut x, mut y, mut u, mut v) = (self.re, self.im, b.re, b.im);
        let (xu, yv, xv, yu) = (x * u, y * v, x * v, y * u);
        let result = Self {
            re: xu - yv,
            im: xv + yu,
        };
        if !(result.re.is_nan() && result.im.is_nan()) {
            return result;
        }
        // Recover infinite components when one of the four IEEE products is indeterminate.
        let boxed = |n: f64| libm::copysign(if n.is_infinite() { 1.0 } else { 0.0 }, n);
        let nan_to_zero = |n: f64| {
            if n.is_nan() {
                libm::copysign(0.0, n)
            } else {
                n
            }
        };
        let left_infinite = (x.is_infinite() || y.is_infinite()) && (u != 0.0 || v != 0.0);
        if left_infinite {
            (x, y) = (boxed(x), boxed(y));
            (u, v) = (nan_to_zero(u), nan_to_zero(v));
        }
        let right_infinite = (u.is_infinite() || v.is_infinite()) && (x != 0.0 || y != 0.0);
        if right_infinite {
            (u, v) = (boxed(u), boxed(v));
            (x, y) = (nan_to_zero(x), nan_to_zero(y));
        }
        if !left_infinite && !right_infinite {
            if ![xu, yv, xv, yu].iter().any(|n| n.is_infinite()) {
                return result;
            }
            (x, y, u, v) = (
                nan_to_zero(x),
                nan_to_zero(y),
                nan_to_zero(u),
                nan_to_zero(v),
            );
        }
        Self {
            re: f64::INFINITY * (x * u - y * v),
            im: f64::INFINITY * (x * v + y * u),
        }
    }
    fn div(self, b: Self) -> Self {
        let (mut a, mut b, mut c, mut d) = (self.re, self.im, b.re, b.im);
        let bits = (c.to_bits() & 0x7fff_ffff_ffff_ffff).max(d.to_bits() & 0x7fff_ffff_ffff_ffff);
        let mut exponent = (bits >> 52) as i32 - 1023;
        if exponent == -1023 {
            exponent = if bits == 0 {
                1024
            } else {
                exponent - (bits << 12).leading_zeros() as i32
            };
        }
        let mut scale = 0;
        if exponent <= 1023 {
            scale = exponent;
            c = libm::scalbn(c, -scale);
            d = libm::scalbn(d, -scale);
        }
        let denominator = c * c + d * d;
        let max_exponent =
            ((a.to_bits() >> 52) & 0x7ff).max((b.to_bits() >> 52) & 0x7ff) as i32 - 1023;
        if max_exponent > 1021 {
            scale -= 2;
            a /= 4.0;
            b /= 4.0;
        }
        let mut re = libm::scalbn((a * c + b * d) / denominator, -scale);
        let mut im = libm::scalbn((b * c - a * d) / denominator, -scale);
        if re.is_nan() && im.is_nan() {
            let boxed = |x: f64| libm::copysign(if x.is_infinite() { 1.0 } else { 0.0 }, x);
            if denominator == 0.0 && (!a.is_nan() || !b.is_nan()) {
                let infinity = libm::copysign(f64::INFINITY, c);
                re = infinity * a;
                im = infinity * b;
            } else if (a.is_infinite() || b.is_infinite()) && c.is_finite() && d.is_finite() {
                a = boxed(a);
                b = boxed(b);
                re = f64::INFINITY * (a * c + b * d);
                im = f64::INFINITY * (b * c - a * d);
            } else if (c.is_infinite() || d.is_infinite()) && a.is_finite() && b.is_finite() {
                c = boxed(c);
                d = boxed(d);
                re = 0.0 * (a * c + b * d);
                im = 0.0 * (b * c - a * d);
            }
        }
        Self { re, im }
    }
    fn exp(self) -> Self {
        let r = libm::exp(self.re);
        Self {
            re: r * crate::strict_math::cos(self.im),
            im: r * crate::strict_math::sin(self.im),
        }
    }
    fn public_exp(self) -> Self {
        if self.re.is_infinite() {
            if self.re.is_sign_negative() && !self.im.is_finite() {
                return Self {
                    re: 0.0,
                    im: libm::copysign(0.0, self.im),
                };
            }
            if self.re.is_sign_positive() && (self.im == 0.0 || !self.im.is_finite()) {
                return Self {
                    re: self.re,
                    im: if self.im == 0.0 { self.im } else { f64::NAN },
                };
            }
        } else if self.re.is_nan() {
            return if self.im == 0.0 {
                self
            } else {
                Self {
                    re: f64::NAN,
                    im: f64::NAN,
                }
            };
        } else if !self.im.is_finite() {
            return Self {
                re: f64::NAN,
                im: f64::NAN,
            };
        }
        // Preserve the imaginary zero even when the real exponential overflows.
        if self.im == 0.0 {
            return Self {
                re: libm::exp(self.re),
                im: self.im,
            };
        }
        self.exp()
    }
    fn scaled_exp(self) -> Self {
        if !self.re.is_finite() || !self.im.is_finite() || self.re <= 709.782712893384 {
            return self.public_exp();
        }
        let component = |factor: f64| {
            if factor == 0.0 {
                return factor;
            }
            if self.re >= 1500.0 {
                return libm::copysign(f64::INFINITY, factor);
            }
            // Split the exponent before multiplication so a finite component survives.
            let scale = libm::floor(self.re / core::f64::consts::LN_2) as i32;
            let remainder = (self.re - f64::from(scale) * 0.693_147_180_369_123_8)
                - f64::from(scale) * 1.908_214_929_270_587_7e-10;
            let (fraction, exponent) = libm::frexp(factor);
            libm::scalbn(libm::exp(remainder) * fraction, scale + exponent)
        };
        Self {
            re: component(crate::strict_math::cos(self.im)),
            im: component(crate::strict_math::sin(self.im)),
        }
    }
    fn log(self) -> Self {
        if self.re.is_nan() || self.im.is_nan() {
            return Self {
                re: if self.re.is_infinite() || self.im.is_infinite() {
                    f64::INFINITY
                } else {
                    f64::NAN
                },
                im: f64::NAN,
            };
        }
        let (mut x, mut y) = (self.re.abs(), self.im.abs());
        if x < y {
            core::mem::swap(&mut x, &mut y);
        }
        let im = libm::atan2(self.im, self.re);
        if x == 0.0 {
            return Self {
                re: f64::NEG_INFINITY,
                im,
            };
        }
        let re = if x > 0.5 && x < core::f64::consts::SQRT_2 {
            libm::log1p(square_sum_minus_one(x, y)) * 0.5
        } else if x > f64::MAX / 2.0 {
            if x.is_infinite() {
                x
            } else {
                libm::log(libm::hypot(x / 2.0, y / 2.0)) + core::f64::consts::LN_2
            }
        } else if y < f64::MIN_POSITIVE {
            if y == 0.0 {
                libm::log(x)
            } else {
                x *= 18014398509481984.0;
                y *= 18014398509481984.0;
                -54.0 * core::f64::consts::LN_2 + libm::log(libm::hypot(x, y))
            }
        } else {
            libm::log(libm::hypot(x, y))
        };
        Self { re, im }
    }
    fn sqrt(self) -> Self {
        let x = self.re.abs();
        let y = self.im.abs();
        if self.im.is_infinite() {
            return Self {
                re: f64::INFINITY,
                im: self.im,
            };
        }
        if self.re.is_nan() || self.im.is_nan() {
            return Self {
                re: if self.re == f64::INFINITY {
                    f64::INFINITY
                } else {
                    f64::NAN
                },
                im: if self.re == f64::NEG_INFINITY {
                    libm::copysign(f64::INFINITY, self.im)
                } else {
                    f64::NAN
                },
            };
        }
        if self.re.is_infinite() {
            return if self.re.is_sign_negative() {
                Self {
                    re: 0.0,
                    im: libm::copysign(f64::INFINITY, self.im),
                }
            } else {
                Self {
                    re: f64::INFINITY,
                    im: libm::copysign(0.0, self.im),
                }
            };
        }
        if y == 0.0 {
            let root = libm::sqrt(x);
            return if self.re < 0.0 {
                Self {
                    re: 0.0,
                    im: libm::copysign(root, self.im),
                }
            } else {
                Self {
                    re: root,
                    im: self.im,
                }
            };
        }
        if x == 0.0 {
            let root = libm::sqrt(y) * core::f64::consts::FRAC_1_SQRT_2;
            return Self {
                re: root,
                im: libm::copysign(root, self.im),
            };
        }
        // Scale by even powers of two. Both roots use the operation order of the JVM kernel.
        let safe_upper = f64::MAX / 8.0;
        let (sx, sy, rescale) = if x.max(y) > safe_upper {
            (x / 16.0, y / 16.0, 4.0)
        } else if x.min(y) <= f64::MIN_POSITIVE || x.max(y) == safe_upper {
            (
                x * 18014398509481984.0,
                y * 18014398509481984.0,
                1.0 / 134217728.0,
            )
        } else {
            (x, y, 1.0)
        };
        let t = rescale * libm::sqrt(2.0 * (root_hypot(sx, sy) + sx));
        if self.re >= 0.0 {
            Self {
                re: t / 2.0,
                im: self.im / t,
            }
        } else {
            Self {
                re: y / t,
                im: libm::copysign(t / 2.0, self.im),
            }
        }
    }
    fn sin(self) -> Self {
        Self {
            re: crate::strict_math::sin(self.re) * libm::cosh(self.im),
            im: crate::strict_math::cos(self.re) * libm::sinh(self.im),
        }
    }
    fn cos(self) -> Self {
        Self {
            re: crate::strict_math::cos(self.re) * libm::cosh(self.im),
            im: -crate::strict_math::sin(self.re) * libm::sinh(self.im),
        }
    }
    fn asin(self) -> Self {
        self.inverse_sine_cosine(false)
    }
    fn acos(self) -> Self {
        self.inverse_sine_cosine(true)
    }
    fn atan(self) -> Self {
        let a = Self {
            re: -self.im,
            im: self.re,
        }
        .atanh();
        Self {
            re: a.im,
            im: -a.re,
        }
    }

    fn inverse_sine_cosine(self, cosine: bool) -> Self {
        use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, LN_2, PI};
        let (x, y) = (self.re.abs(), self.im.abs());
        let (re, im);
        if cosine && x.is_infinite() {
            if y.is_nan() {
                return Self {
                    re: self.im,
                    im: self.re,
                };
            }
            re = if y.is_infinite() { FRAC_PI_4 } else { 0.0 };
            im = f64::INFINITY;
        } else if x.is_nan() {
            return if y.is_infinite() {
                Self {
                    re: x,
                    im: if cosine { -self.im } else { self.im },
                }
            } else {
                Self {
                    re: f64::NAN,
                    im: f64::NAN,
                }
            };
        } else if y.is_nan() {
            return if cosine {
                Self {
                    re: if x == 0.0 { FRAC_PI_2 } else { y },
                    im: y,
                }
            } else if x == 0.0 {
                Self { re: self.re, im: y }
            } else if x.is_infinite() {
                Self {
                    re: y,
                    im: libm::copysign(x, self.im),
                }
            } else {
                Self {
                    re: f64::NAN,
                    im: f64::NAN,
                }
            };
        } else if x.is_infinite() {
            re = if y.is_infinite() {
                FRAC_PI_4
            } else {
                FRAC_PI_2
            };
            im = x;
        } else if y.is_infinite() {
            re = if cosine { FRAC_PI_2 } else { 0.0 };
            im = y;
        } else if y == 0.0 && x <= 1.0 {
            return Self {
                re: if cosine {
                    libm::acos(self.re)
                } else {
                    libm::asin(self.re)
                },
                im: if cosine { -self.im } else { self.im },
            };
        } else {
            let safe_min = libm::sqrt(f64::MIN_POSITIVE) * 4.0;
            let safe_max = libm::sqrt(f64::MAX) / 8.0;
            let epsilon = f64::EPSILON / 2.0;
            let xp1 = x + 1.0;
            let xm1 = x - 1.0;
            if x > safe_min && x < safe_max && y > safe_min && y < safe_max {
                let yy = y * y;
                let r = libm::sqrt(xp1 * xp1 + yy);
                let s = libm::sqrt(xm1 * xm1 + yy);
                let a = 0.5 * (r + s);
                let b = x / a;
                re = if b <= 0.6471 {
                    if cosine { libm::acos(b) } else { libm::asin(b) }
                } else {
                    let apx = a + x;
                    let denominator = if x <= 1.0 {
                        libm::sqrt(0.5 * apx * (yy / (r + xp1) + (s - xm1)))
                    } else {
                        y * libm::sqrt(0.5 * (apx / (r + xp1) + apx / (s + xm1)))
                    };
                    libm::atan(if cosine {
                        denominator / x
                    } else {
                        x / denominator
                    })
                };
                im = if a <= 10.0 {
                    let am1 =
                        0.5 * (yy / (r + xp1) + if x < 1.0 { yy / (s - xm1) } else { s + xm1 });
                    libm::log1p(am1 + libm::sqrt(am1 * (a + 1.0)))
                } else {
                    libm::log(a + libm::sqrt(a * a - 1.0))
                };
            } else if y <= epsilon * xm1.abs() {
                if x < 1.0 {
                    re = if cosine { libm::acos(x) } else { libm::asin(x) };
                    im = y / libm::sqrt(xp1 * (1.0 - x));
                } else if f64::MAX / xp1 > xm1 {
                    re = if cosine {
                        y / libm::sqrt(xm1 * xp1)
                    } else {
                        FRAC_PI_2
                    };
                    im = libm::log1p(xm1 + libm::sqrt(xp1 * xm1));
                } else {
                    re = if cosine { y / x } else { FRAC_PI_2 };
                    im = LN_2 + libm::log(x);
                }
            } else if y <= safe_min {
                re = if cosine {
                    libm::sqrt(y)
                } else {
                    FRAC_PI_2 - libm::sqrt(y)
                };
                im = libm::sqrt(y);
            } else if epsilon * y - 1.0 >= x {
                re = if cosine { FRAC_PI_2 } else { x / y };
                im = LN_2 + libm::log(y);
            } else if x > 1.0 {
                re = libm::atan(if cosine { y / x } else { x / y });
                let ratio = x / y;
                im = LN_2 + libm::log(y) + 0.5 * libm::log1p(ratio * ratio);
            } else {
                let a = libm::sqrt(1.0 + y * y);
                re = if cosine { FRAC_PI_2 } else { x / a };
                im = 0.5 * libm::log1p(2.0 * y * (y + a));
            }
        }
        Self {
            re: if cosine {
                if self.re.is_sign_negative() {
                    PI - re
                } else {
                    re
                }
            } else {
                libm::copysign(re, self.re)
            },
            im: libm::copysign(im, if cosine { -self.im } else { self.im }),
        }
    }

    fn atanh(self) -> Self {
        use core::f64::consts::{FRAC_PI_2, LN_2, PI};
        let (mut x, mut y) = (self.re.abs(), self.im.abs());
        if x.is_nan() {
            return if y.is_infinite() {
                Self {
                    re: 0.0,
                    im: libm::copysign(FRAC_PI_2, self.im),
                }
            } else {
                Self {
                    re: f64::NAN,
                    im: f64::NAN,
                }
            };
        }
        if y.is_nan() {
            return Self {
                re: if x.is_infinite() {
                    libm::copysign(0.0, self.re)
                } else if x == 0.0 {
                    self.re
                } else {
                    f64::NAN
                },
                im: f64::NAN,
            };
        }
        let lower = libm::sqrt(f64::MIN_POSITIVE) * 2.0;
        let upper = libm::sqrt(f64::MAX) / 2.0;
        let (re, im);
        if x > lower && x < upper && y > lower && y < upper {
            let mxp1 = 1.0 - x;
            re = libm::log1p(4.0 * x / (mxp1 * mxp1 + y * y));
            let numerator = 2.0 * y;
            if x < y {
                core::mem::swap(&mut x, &mut y);
            }
            let denominator = if x >= 1.0 {
                (1.0 - x) * (1.0 + x) - y * y
            } else {
                -square_sum_minus_one(x, y)
            };
            im = libm::atan2(numerator, denominator);
        } else {
            if x == 0.0 {
                return Self {
                    re: self.re,
                    im: libm::atan(self.im),
                };
            }
            re = if x >= upper {
                if x.is_infinite() || y.is_infinite() {
                    0.0
                } else if y >= upper {
                    libm::log1p((4.0 / y) / (x / y + y / x))
                } else if y > 1.0 {
                    libm::log1p(4.0 / (x + y * y / x))
                } else {
                    libm::log1p(4.0 / x)
                }
            } else if y >= upper {
                if x > 1.0 {
                    let mxp1 = 1.0 - x;
                    libm::log1p((4.0 * x / y) / (mxp1 * mxp1 / y + y))
                } else {
                    4.0 * x / y / y
                }
            } else if x == 1.0 {
                2.0 * (LN_2 - libm::log(y))
            } else {
                let mxp1 = 1.0 - x;
                libm::log1p(4.0 * x / (mxp1 * mxp1 + y * y))
            };
            im = if x >= upper || y >= upper {
                PI
            } else if x <= lower {
                libm::atan2(2.0 * y, if y <= lower { 1.0 } else { 1.0 - y * y })
            } else {
                libm::atan2(2.0 * y, (1.0 - x) * (1.0 + x))
            };
        }
        Self {
            re: libm::copysign(re / 4.0, self.re),
            im: libm::copysign(im / 2.0, self.im),
        }
    }
}

fn low_square(a: f64, square: f64) -> f64 {
    let c = 134217729.0 * a;
    let high = c - (c - a);
    let low = a - high;
    let lh = low * high;
    low * low - (((square - high * high) - lh) - lh)
}

// Compensated magnitude for the positive components used by the square root.
fn root_hypot(x: f64, y: f64) -> f64 {
    let (mut a, mut b) = if x >= y { (x, y) } else { (y, x) };
    let hi = (a.to_bits() >> 32) as u32;
    let lo = (b.to_bits() >> 32) as u32;
    if hi - lo > (54 << 20) || b == 0.0 || a.is_infinite() {
        return a;
    }
    let up = f64::from_bits((1023_u64 + 600) << 52);
    let down = f64::from_bits((1023_u64 - 600) << 52);
    let rescale = if hi > ((1023 + 500) << 20) {
        a *= down;
        b *= down;
        up
    } else if lo < ((1023 - 500) << 20) {
        a *= up;
        b *= up;
        down
    } else {
        1.0
    };
    let aa = a * a;
    let bb = b * b;
    let sum = aa + bb;
    let correction = aa - sum + bb + low_square(b, bb) + low_square(a, aa);
    libm::sqrt(correction + sum) * rescale
}

fn square_sum_minus_one(x: f64, y: f64) -> f64 {
    let xx = x * x;
    let yy = y * y;
    if x >= 1.0 || xx + yy <= 0.5 {
        return (x - 1.0) * (x + 1.0) + yy;
    }
    let sum_low = |a: f64, b: f64, sum: f64| {
        let virtual_b = sum - a;
        (a - (sum - virtual_b)) + (b - virtual_b)
    };
    let xl = low_square(x, xx);
    let yl = low_square(y, yy);
    let mut q = xl - 1.0;
    let mut e1 = xl - (q + 1.0);
    let mut e3 = q + xx;
    let mut e2 = sum_low(q, xx, e3);
    q = yl + e1;
    e1 = sum_low(yl, e1, q);
    let mut p = q + e2;
    e2 = sum_low(q, e2, p);
    let mut e4 = p + e3;
    e3 = sum_low(p, e3, e4);
    q = yy + e2;
    e2 = sum_low(yy, e2, q);
    p = q + e3;
    e3 = sum_low(q, e3, p);
    let e5 = p + e4;
    e4 = sum_low(p, e4, e5);
    e1 + e2 + e3 + e4 + e5
}
pub(crate) fn polar(
    radius: Number,
    angle: Number,
    budget: Option<&crate::resources::ResourceBudget>,
    cancel: Option<&crate::Cancellation>,
) -> Result<Number> {
    radius.real()?;
    angle.real()?;
    if angle.is_exact() && angle.is_zero() {
        return Ok(radius);
    }
    let reduced = crate::reduced_angle::ReducedAngle::new(&angle, budget, cancel)?;
    project_polar(&radius, &reduced, cancel)
}

pub(crate) fn project_polar(
    radius: &Number,
    reduced: &crate::reduced_angle::ReducedAngle,
    cancel: Option<&crate::Cancellation>,
) -> Result<Number> {
    let r = radius.as_f64();
    let component = |cosine| -> Result<f64> {
        let direction = reduced.component(cosine);
        if let Some((tiny, negative)) = reduced.tiny_component(cosine) {
            if !radius.is_zero() && (radius.is_exact() || r.is_finite()) {
                let product = match radius {
                    Number::Exact(exact_radius)
                        if exact_radius.is_integer()
                            && exact_radius.numer().magnitude().is_one() =>
                    {
                        let rounded = crate::binary_float::binary64(tiny);
                        if exact_radius.is_negative() {
                            -rounded
                        } else {
                            rounded
                        }
                    }
                    Number::Exact(exact_radius)
                        if exact_radius.numer().magnitude() == tiny.denom().magnitude()
                            && exact_radius.denom().magnitude() == tiny.numer().magnitude() =>
                    {
                        if exact_radius.is_negative() == tiny.is_negative() {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    Number::Exact(radius) => {
                        let numerator = crate::checked_magnitude::product(
                            radius.numer().magnitude(),
                            tiny.numer().magnitude(),
                            cancel,
                        )?;
                        let denominator = crate::checked_magnitude::product(
                            radius.denom().magnitude(),
                            tiny.denom().magnitude(),
                            cancel,
                        )?;
                        let sign = if radius.is_negative() ^ tiny.is_negative() {
                            num_bigint::Sign::Minus
                        } else {
                            num_bigint::Sign::Plus
                        };
                        let ratio = BigRational::new_raw(
                            num_bigint::BigInt::from_biguint(sign, numerator),
                            denominator.into(),
                        );
                        crate::binary_float::binary64(&ratio)
                    }
                    _ => approximation_product(r, tiny),
                };
                return Ok(if negative { -product } else { product });
            }
        }
        Ok(match radius {
            Number::Exact(exact_radius) if r.is_infinite() && direction.is_finite() => {
                if direction == 0.0 {
                    return Ok(if r.is_sign_negative() {
                        -direction
                    } else {
                        direction
                    });
                }
                approximation_product(direction, exact_radius)
            }
            // JVM polar multiplication selects the direction's quiet NaN
            // first. Spell out invalid products to keep ARM and x86 bits equal.
            _ if direction.is_nan() => direction,
            _ if r.is_nan() || (r.is_infinite() && direction == 0.0) => {
                crate::strict_math::nonfinite_nan(r)
            }
            _ => r * direction,
        })
    };
    Approx {
        re: component(true)?,
        im: component(false)?,
    }
    .number()
}
fn loses_component(n: &Number) -> bool {
    let (a, b) = n.parts();
    [a, b].iter().any(|v| {
        let f = v.as_f64();
        !f.is_finite() || !v.numeric_equal(&Number::Inexact(f))
    })
}
pub(crate) fn calculate(x: &Number, y: &Number, op: char, bits: u64) -> Result<Number> {
    let finite = |n: &Number| {
        let (a, b) = n.parts();
        [a, b]
            .iter()
            .all(|v| v.is_exact() || v.as_f64().is_finite())
    };
    if matches!(op, '*' | '/') && (!x.is_exact() || !y.is_exact()) {
        let (left, right) = (Approx::from(x), Approx::from(y));
        let at_limit = |a: f64, b: f64| {
            let magnitude = (a * b).abs();
            a != 0.0 && b != 0.0 && (magnitude <= f64::MIN_POSITIVE || magnitude >= f64::MAX)
        };
        let (a, b, c, d) = (left.re, left.im, right.re, right.im);
        let boundary = if op == '*' {
            at_limit(a, c) || at_limit(b, d) || at_limit(a, d) || at_limit(b, c)
        } else {
            // Scaling both divisor components can erase a representable cross term.
            [a, b, c, d].into_iter().any(|component| {
                let exponent = ((component.to_bits() >> 52) & 0x7ff) as i32 - 1023;
                component != 0.0 && exponent.abs() > 255
            })
        };
        let mixed = x.is_exact() != y.is_exact();
        if (boundary || mixed)
            && finite(x)
            && finite(y)
            && (boundary || loses_component(if x.is_exact() { x } else { y }))
            && (op == '*' || !y.is_zero())
        {
            let exact = calculate(&x.converted(true)?, &y.converted(true)?, op, u64::MAX)?;
            // Only an exact zero takes its sign from the signed zero products.
            let zero = |a, b| libm::copysign(0.0, a) * libm::copysign(1.0, b);
            let round = |n: Number, z| if n.is_zero() { z } else { n.as_f64() };
            let (real, imag) = exact.into_parts();
            let (real_zero, imag_zero) = if op == '*' {
                (zero(a, c) - zero(b, d), zero(a, d) + zero(b, c))
            } else {
                (zero(a, c) + zero(b, d), zero(b, c) - zero(a, d))
            };
            return Approx {
                re: round(real, real_zero),
                im: round(imag, imag_zero),
            }
            .number();
        }
        return if op == '*' {
            left.mul(right)
        } else {
            left.div(right)
        }
        .number();
    }
    let (a, b) = x.parts();
    let (c, d) = y.parts();
    let calc = |a: &Number, b: &Number, op| a.calculate(b, op, u64::MAX);
    let value = match op {
        '+' | '-' => Number::rectangular(calc(a, c, op)?, calc(b, d, op)?)?,
        '*' => Number::rectangular(
            calc(&calc(a, c, '*')?, &calc(b, d, '*')?, '-')?,
            calc(&calc(a, d, '*')?, &calc(b, c, '*')?, '+')?,
        )?,
        '/' => {
            let norm = calc(&calc(c, c, '*')?, &calc(d, d, '*')?, '+')?;
            Number::rectangular(
                calc(
                    &calc(&calc(a, c, '*')?, &calc(b, d, '*')?, '+')?,
                    &norm,
                    '/',
                )?,
                calc(
                    &calc(&calc(b, c, '*')?, &calc(a, d, '*')?, '-')?,
                    &norm,
                    '/',
                )?,
            )?
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid complex arithmetic operation",
            ));
        }
    };
    value.bounded(bits)
}
pub(crate) fn sqrt_real(n: &Number) -> Result<Number> {
    if let Number::Exact(n) = n {
        if n.is_negative() {
            return Number::rectangular(Number::integer(0), sqrt_real(&Number::Exact(-n))?);
        }
        let a = n.numer().sqrt();
        let b = n.denom().sqrt();
        if &a * &a == *n.numer() && &b * &b == *n.denom() {
            Ok(Number::Exact(BigRational::new(a, b)))
        } else {
            let shift = (n.numer().bits() as i64 - n.denom().bits() as i64) & !1;
            Ok(Number::Inexact(libm::scalbn(
                libm::sqrt(Number::Exact(crate::numeric::scale(n, -shift)).as_f64()),
                (shift / 2) as i32,
            )))
        }
    } else {
        Ok(Number::Inexact(libm::sqrt(n.as_f64())))
    }
}
fn norm(n: &Number) -> Result<Number> {
    let (a, b) = n.parts();
    a.calculate(a, '*', u64::MAX)?
        .calculate(&b.calculate(b, '*', u64::MAX)?, '+', u64::MAX)
}
fn angle(n: &Number) -> f64 {
    let (re, im) = n.parts();
    crate::numeric::atan2(im, re)
}
fn unrounded_product(approximation: f64, exact: &BigRational) -> BigRational {
    BigRational::from_float(approximation).expect("finite approximation") * exact
}
fn approximation_product(approximation: f64, exact: &BigRational) -> f64 {
    crate::binary_float::finite_product(exact, approximation)
}
fn unrounded_log_product(positive: &BigRational, multiplier: &BigRational) -> BigRational {
    if positive.numer() << 1usize >= *positive.denom()
        && *positive.numer() <= positive.denom() << 1usize
    {
        let offset = positive - BigRational::one();
        let x = Number::Exact(offset.clone()).as_f64();
        unrounded_product(
            if x == 0.0 { 1.0 } else { libm::log1p(x) / x },
            &(offset * multiplier),
        )
    } else {
        let shift = positive.numer().bits() as i64 - positive.denom().bits() as i64;
        let offset = crate::numeric::scale(positive, -shift) - BigRational::one();
        let mantissa = libm::log1p(crate::binary_float::binary64(&offset));
        let logarithm = crate::exact_complex_trig::fixed_ln2() * num_bigint::BigInt::from(shift)
            + BigRational::from_float(mantissa).expect("finite normalized logarithm");
        logarithm * multiplier
    }
}
fn log_product(positive: &BigRational, multiplier: &BigRational) -> f64 {
    Number::Exact(unrounded_log_product(positive, multiplier)).as_f64()
}
fn unrounded_angle_product(
    y: &Number,
    x: &Number,
    multiplier: &BigRational,
) -> Result<BigRational> {
    let (a, b) = (crate::numeric::exact(y)?, crate::numeric::exact(x)?);
    if b.is_positive() && a.abs() <= b {
        let ratio = a / b;
        let t = Number::Exact(ratio.clone()).as_f64();
        if t.abs() >= 0.25 {
            // Reduce about atan(1/2), retaining the fixed-point term through multiplication.
            let n = ratio.numer().abs();
            let d = ratio.denom();
            let residual = BigRational::new((&n << 1) - d, (d << 1) + &n);
            let half_angle = BigRational::new(
                num_bigint::BigInt::from(0x76b19c1586ed3da2b7f222f65e1d4681_u128),
                num_bigint::BigInt::one() << 128,
            );
            let correction = libm::atan(crate::binary_float::binary64(&residual));
            let angle =
                half_angle + BigRational::from_float(correction).expect("finite reduced angle");
            return Ok(if ratio.is_negative() { -angle } else { angle } * multiplier);
        }
        Ok(unrounded_product(
            if t == 0.0 { 1.0 } else { libm::atan(t) / t },
            &(ratio * multiplier),
        ))
    } else {
        Ok(unrounded_product(crate::numeric::atan2(y, x), multiplier))
    }
}
fn angle_product(y: &Number, x: &Number, multiplier: &BigRational) -> Result<f64> {
    Ok(Number::Exact(unrounded_angle_product(y, x, multiplier)?).as_f64())
}
/// Square-root component magnitudes, with the common binary exponent restored
/// before either component is rounded to binary64. The imaginary input is positive.
struct RootMagnitudes {
    real: BigRational,
    imaginary: BigRational,
}

impl RootMagnitudes {
    fn new(x: &BigRational, abs_y: &BigRational) -> Result<Self> {
        let shift = [x, abs_y]
            .into_iter()
            .filter(|n| !n.is_zero())
            .map(|n| n.numer().bits() as i64 - n.denom().bits() as i64)
            .max()
            .unwrap_or(0)
            & !1;
        let root = Approx {
            re: Number::Exact(crate::numeric::scale(x, -shift)).as_f64(),
            im: Number::Exact(crate::numeric::scale(abs_y, -shift)).as_f64(),
        }
        .sqrt();
        let right = !x.is_negative();
        let main = if right { root.re } else { root.im };
        let large = crate::numeric::scale(
            &BigRational::from_float(main)
                .ok_or_else(|| Error::try_message(ErrorKind::Numeric, "Invalid complex root"))?,
            shift / 2,
        );
        let small = abs_y / crate::numeric::scale(&large, 1);
        Ok(if right {
            Self {
                real: large,
                imaginary: small,
            }
        } else {
            Self {
                real: small,
                imaginary: large,
            }
        })
    }
}

fn exact_inverse_circular(
    x: &Number,
    re: &BigRational,
    im: &BigRational,
    cosine: bool,
) -> Result<Approx> {
    let one = BigRational::one();
    let abs_y = im.abs();
    let p = RootMagnitudes::new(&(&one + re), &abs_y)?;
    let q = RootMagnitudes::new(&(&one - re), &abs_y)?;
    // These sums have nonnegative terms on both sides of the branch cut.
    let horizontal = Number::Exact(&p.real * &q.real + &p.imaginary * &q.imaginary);
    let sinh = Number::Exact(p.real * q.imaginary + p.imaginary * q.real);
    let re = if cosine {
        angle_product(&horizontal, x, &one)?
    } else {
        angle_product(x, &horizontal, &one)?
    };
    let t = sinh.as_f64();
    let height = if t >= 268_435_456.0 {
        crate::numeric::log_positive(&sinh) + core::f64::consts::LN_2
    } else {
        libm::log1p(t + t * t / (1.0 + libm::hypot(1.0, t)))
    };
    Ok(Approx {
        re,
        im: if im.is_negative() ^ cosine {
            -height
        } else {
            height
        },
    })
}
fn exact_complex_atan(x: &BigRational, y: &BigRational) -> Result<Approx> {
    let one = BigRational::one();
    let abs_y = y.abs();
    let offset = &abs_y - &one;
    let x2 = x * x;
    // Keep the distance to the nearer pole exact even when y rounds to +/-1.
    let near = &x2 + &offset * &offset;
    let sign = if y.is_negative() { -1.0 } else { 1.0 };
    if near.is_zero() {
        return Ok(Approx { re: 0.0, im: sign }.atan());
    }
    let real = if x.is_zero() {
        if offset.is_positive() {
            sign * core::f64::consts::FRAC_PI_2
        } else {
            0.0
        }
    } else {
        angle_product(
            &Number::Exact(crate::numeric::scale(x, 1)),
            &Number::Exact(&one - (x2 + y * y)),
            &crate::numeric::scale(&one, -1),
        )?
    };
    let ratio = &one + crate::numeric::scale(&abs_y, 2) / near;
    Ok(Approx {
        re: real,
        im: libm::copysign(log_product(&ratio, &crate::numeric::scale(&one, -2)), sign),
    })
}
fn pi_multiple(turn: &BigRational) -> BigRational {
    let period = turn.denom() << 1usize;
    let mut n = turn.numer() % &period;
    if n.is_negative() {
        n += period;
    }
    BigRational::new(n, turn.denom().clone())
}
fn phase_component(log_magnitude: f64, factor: f64, log_factor: f64) -> f64 {
    let magnitude = libm::exp(log_magnitude);
    if magnitude.is_finite() && magnitude >= f64::MIN_POSITIVE && factor.abs() >= f64::MIN_POSITIVE
    {
        magnitude * factor
    } else {
        libm::copysign(libm::exp(log_magnitude + log_factor), factor)
    }
}
fn pi_phase_power(log_magnitude: f64, turn: &BigRational) -> Result<Number> {
    let turn = pi_multiple(turn);
    let (n, d) = (turn.numer(), turn.denom());
    let quadrant = (((n << 2usize) + d) / (d << 1usize))
        .to_u32()
        .expect("reduced quadrant");
    let residual = BigRational::new((n << 1usize) - d * quadrant, d << 1usize);
    if residual.is_zero() {
        let magnitude = libm::exp(log_magnitude);
        return match quadrant & 3 {
            0 => Ok(Number::Inexact(magnitude)),
            1 => Approx {
                re: 0.0,
                im: magnitude,
            }
            .number(),
            2 => Ok(Number::Inexact(-magnitude)),
            _ => Approx {
                re: 0.0,
                im: -magnitude,
            }
            .number(),
        };
    }
    let distance = Number::Exact(residual.abs());
    let theta = core::f64::consts::PI * distance.as_f64();
    let (sin, cos) = (
        crate::strict_math::sin(theta),
        crate::strict_math::cos(theta),
    );
    let log_sin = crate::numeric::log_positive(&distance)
        + libm::log(core::f64::consts::PI)
        + if theta == 0.0 {
            0.0
        } else {
            libm::log(sin / theta)
        };
    let cosine = phase_component(log_magnitude, cos, libm::log(cos));
    let sine = libm::copysign(
        phase_component(log_magnitude, sin, log_sin),
        if residual.is_negative() { -1.0 } else { 1.0 },
    );
    match quadrant & 3 {
        0 => Approx {
            re: cosine,
            im: sine,
        },
        1 => Approx {
            re: -sine,
            im: cosine,
        },
        2 => Approx {
            re: -cosine,
            im: -sine,
        },
        _ => Approx {
            re: sine,
            im: -cosine,
        },
    }
    .number()
}
fn exact_axis_power(
    magnitude: &BigRational,
    phase: &BigRational,
    p: &BigRational,
    q: &BigRational,
) -> Result<Number> {
    let real =
        log_product(magnitude, p) - approximation_product(core::f64::consts::PI, &(phase * q));
    let turn = phase * p;
    if q.is_zero() || magnitude.is_one() {
        return pi_phase_power(real, &turn);
    }
    let rotation = unrounded_log_product(magnitude, q);
    let radians = Number::Exact(rotation.clone()).as_f64();
    if radians.abs() <= core::f64::consts::PI {
        // A rotation smaller than binary64 can still have a finite scaled projection.
        let pi = BigRational::from_float(core::f64::consts::PI).expect("finite pi");
        return pi_phase_power(real, &(turn + rotation / pi));
    }
    Approx {
        re: real,
        im: radians + core::f64::consts::PI * Number::Exact(pi_multiple(&turn)).as_f64(),
    }
    .exp()
    .number()
}
pub(crate) fn power(vm: &Vm, base: &Number, exponent: &Number) -> Result<Number> {
    if let (Number::Complex(parts), Number::Exact(q)) = (base, exponent) {
        let (x, y) = (parts.0.as_f64(), parts.1.as_f64());
        if !base.is_exact() && q.is_integer() && x.is_finite() && x > 0.0 && y == 0.0 {
            let real = power(vm, &Number::Inexact(x), exponent)?;
            let imaginary = if q.is_zero() {
                0.0
            } else if q.is_negative() {
                -y
            } else {
                y
            };
            return Number::rectangular(real, Number::Inexact(imaginary));
        }
    }
    if let (Number::Inexact(x), Number::Exact(q)) = (base, exponent) {
        if q.is_integer() {
            let magnitude = if x.abs() == 1.0 {
                1.0
            } else {
                libm::pow(x.abs(), exponent.as_f64())
            };
            // Conversion to binary64 can erase the low bit of an exact integer.
            return Ok(Number::Inexact(if *x < 0.0 && q.numer().bit(0) {
                -magnitude
            } else {
                magnitude
            }));
        }
    }
    if !base.is_exact() && exponent.is_exact() {
        let z = Approx::from(base);
        // Keep the signed side of the branch cut and reduce the exact turn before rounding.
        if z.re.is_finite() && z.im.is_finite() && (z.re == 0.0 || z.im == 0.0 && z.re < 0.0) {
            let (radius, phase) = if z.re == 0.0 {
                (
                    z.im.abs(),
                    BigRational::new(if z.im < 0.0 { -1 } else { 1 }.into(), 2.into()),
                )
            } else {
                (
                    z.re.abs(),
                    BigRational::from_integer(if z.im.is_sign_negative() { -1 } else { 1 }.into()),
                )
            };
            let (p, q) = exponent.parts();
            return exact_axis_power(
                &crate::numeric::exact(&Number::Inexact(radius))?,
                &phase,
                &crate::numeric::exact(p)?,
                &crate::numeric::exact(q)?,
            );
        }
    }
    if !base.is_exact() {
        let z = Approx::from(base);
        let w = Approx::from(exponent);
        if z.re.is_finite() && z.im.is_finite() {
            let complex_exponent = matches!(exponent, Number::Complex(_));
            if exponent.is_exact()
                && (z.im != 0.0 || exponent.as_integer().is_err())
                && (complex_exponent || loses_component(exponent))
            {
                return exact_base_power(vm, &base.converted(true)?, exponent);
            }
            if complex_exponent
                && !exponent.is_exact()
                && w.re.is_finite()
                && w.im.is_finite()
                && w.im != 0.0
            {
                if z.re != 0.0 && z.im != 0.0 {
                    return exact_base_power(vm, &base.converted(true)?, exponent);
                }
                if w.re == 0.0 && z.re.abs().max(z.im.abs()) == 1.0 {
                    let angle = libm::atan2(z.im, z.re);
                    return Approx {
                        re: libm::exp(-angle * w.im),
                        im: w.re * angle,
                    }
                    .number();
                }
            }
        }
    }
    if base.real().is_ok() && exponent.real().is_ok() {
        let (a, b) = (base.as_f64(), exponent.as_f64());
        if !base.is_exact()
            || a.is_finite()
                && crate::numeric::exact(base)? == BigRational::from_float(a).unwrap()
                && matches!(exponent, Number::Inexact(_))
        {
            let result = libm::pow(a, b);
            if !(a < 0.0 && b.is_finite() && b % 1.0 != 0.0) {
                return Ok(Number::Inexact(result));
            }
        }
    }
    let (p, q) = exponent.parts();
    if base.is_exact()
        && [p, q]
            .iter()
            .all(|n| n.is_exact() || n.as_f64().is_finite())
    {
        return exact_base_power(vm, base, exponent);
    }
    logarithm(base)?.mul(Approx::from(exponent)).exp().number()
}

fn exact_base_power(vm: &Vm, base: &Number, exponent: &Number) -> Result<Number> {
    let (p, q) = exponent.parts();
    let (p, q) = (crate::numeric::exact(p)?, crate::numeric::exact(q)?);
    let (a, b) = base.parts();
    if a.is_zero() || b.is_zero() {
        let axis = if b.is_zero() { a } else { b };
        let magnitude = crate::numeric::exact(axis)?.abs();
        let phase = if b.is_zero() {
            if a.compare(&Number::integer(0)) == Some(Ordering::Less) {
                BigRational::one()
            } else {
                BigRational::zero()
            }
        } else {
            BigRational::new(
                if b.compare(&Number::integer(0)) == Some(Ordering::Less) {
                    (-1).into()
                } else {
                    1.into()
                },
                2.into(),
            )
        };
        return exact_axis_power(&magnitude, &phase, &p, &q);
    }
    let norm = crate::numeric::exact(&norm(base)?)?;
    let half_p = crate::numeric::scale(&p, -1);
    let half_q = crate::numeric::scale(&q, -1);
    let growth = unrounded_log_product(&norm, &half_p) - unrounded_angle_product(b, a, &q)?;
    let phase = unrounded_log_product(&norm, &half_q) + unrounded_angle_product(b, a, &p)?;
    let angle = crate::binary_float::binary64(&phase);
    if angle.abs() <= core::f64::consts::TAU && !phase.is_zero() {
        let reduced = crate::reduced_angle::ReducedAngle::new(
            &Number::Exact(phase),
            vm.heap.budget.as_ref(),
            Some(&vm.cancellation),
        )?;
        return crate::exact_complex_trig::project(vm, "exp", &Number::Exact(growth), &reduced);
    }
    Approx {
        re: crate::binary_float::binary64(&growth),
        im: angle,
    }
    .exp()
    .number()
}
fn logarithm(n: &Number) -> Result<Approx> {
    if n.is_exact() && !n.is_zero() {
        let re = if matches!(n, Number::Complex(_)) {
            crate::numeric::log_positive(&norm(n)?) / 2.0
        } else {
            crate::numeric::log_positive(&if n.compare(&Number::integer(0)) == Some(Ordering::Less)
            {
                n.clone().negated()
            } else {
                n.clone()
            })
        };
        Ok(Approx { re, im: angle(n) })
    } else {
        Ok(Approx::from(n).log())
    }
}
fn near_log_origin(log: Approx) -> bool {
    log.re.abs().max(log.im.abs()) <= libm::sqrt(f64::MIN_POSITIVE)
}

fn log_arithmetic(vm: &Vm, left: &Number, right: &Number, op: char) -> Result<Number> {
    crate::runtime_costs::integers(vm, &[left, right], || left.calculate(right, op, u64::MAX))
}

fn log_for_complex_division(vm: &Vm, input: &Number, rounded: Approx) -> Result<Number> {
    if near_log_origin(rounded) {
        // 在换底除法之前保留 w - w²/2 + w³/3，避免很小的实部或虚部提前舍入为零。
        let offset = log_arithmetic(vm, &input.converted(true)?, &Number::one(), '-')?;
        let square = log_arithmetic(vm, &offset, &offset, '*')?;
        let cube = log_arithmetic(vm, &offset, &square, '*')?;
        let half_square = log_arithmetic(vm, &square, &Number::integer(2), '/')?;
        let third_cube = log_arithmetic(vm, &cube, &Number::integer(3), '/')?;
        let quadratic = log_arithmetic(vm, &offset, &half_square, '-')?;
        return log_arithmetic(vm, &quadratic, &third_cube, '+');
    }
    let (x, y) = input.parts();
    let (real, imaginary) = (crate::numeric::exact(x)?, crate::numeric::exact(y)?);
    let radial = crate::runtime_costs::rationals(vm, &[&real, &imaginary], || {
        let squared = &real * &real + &imaginary * &imaginary;
        Ok(unrounded_log_product(
            &squared,
            &BigRational::new(1.into(), 2.into()),
        ))
    })?;
    // 保留负实轴两侧的主辐角，虚部的有符号零只存在于浮点输入。
    let argument = if imaginary.is_zero() {
        crate::numeric::exact(&Number::Inexact(rounded.im))?
    } else {
        unrounded_angle_product(y, x, &BigRational::one())?
    };
    Number::rectangular(Number::Exact(radial), Number::Exact(argument))
}

fn change_log_base(vm: &Vm, input: &Number, base: &Number, top: Approx) -> Result<Approx> {
    let bottom = logarithm(base)?;
    let quotient = top.div(bottom);
    if ![top.re, top.im, bottom.re, bottom.im]
        .iter()
        .all(|x| x.is_finite())
        || !(near_log_origin(top) || near_log_origin(bottom))
    {
        return Ok(quotient);
    }
    let denominator = log_for_complex_division(vm, base, bottom)?;
    if denominator.is_zero() {
        return Ok(quotient);
    }
    let numerator = log_for_complex_division(vm, input, top)?;
    let ratio = log_arithmetic(vm, &numerator, &denominator, '/')?;
    let (real, imaginary) = ratio.parts();
    let round = |part: &Number, approx: f64| {
        if part.is_zero() {
            if approx.is_nan() {
                0.0
            } else {
                libm::copysign(0.0, approx)
            }
        } else {
            part.as_f64()
        }
    };
    Ok(Approx {
        re: round(real, quotient.re),
        im: round(imaginary, quotient.im),
    })
}

pub(crate) fn transcendental(vm: &Vm, name: &str, ns: &[Number]) -> Result<Number> {
    let n = &ns[0];
    if let Number::Complex(parts) = n {
        if let (Number::Exact(x), Number::Exact(y)) = (&parts.0, &parts.1) {
            match name {
                "atan" if ns.len() == 1 => return exact_complex_atan(x, y)?.number(),
                "asin" | "acos" if loses_component(n) => {
                    return exact_inverse_circular(&parts.0, x, y, name == "acos")?.number();
                }
                _ => {}
            }
        }
    }
    let z = Approx::from(n);
    if name == "sqrt" && n.is_exact() {
        if !matches!(n, Number::Complex(_)) {
            return sqrt_real(n);
        }
        let (a, b) = n.parts();
        if b.is_zero() && a.compare(&Number::integer(0)) == Some(Ordering::Less) {
            return Number::rectangular(Number::integer(0), sqrt_real(&a.try_copy()?.negated())?);
        }
        if let (Number::Exact(a), Number::Exact(b)) = (a, b) {
            let root = RootMagnitudes::new(a, &b.abs())?;
            let im = Number::Exact(root.imaginary).as_f64();
            return Approx {
                re: Number::Exact(root.real).as_f64(),
                im: if b.is_negative() { -im } else { im },
            }
            .number();
        }
    }
    let value = match name {
        "exp" => z.scaled_exp(),
        "log" => {
            let value = logarithm(n)?;
            if ns.len() == 2 {
                change_log_base(vm, n, &ns[1], value)?
            } else {
                value
            }
        }
        "sin" => z.sin(),
        "cos" => z.cos(),
        "tan" => z.sin().div(z.cos()),
        "asin" => z.asin(),
        "acos" => z.acos(),
        "atan" => z.atan(),
        "sqrt" => z.sqrt(),
        "expt" => {
            let log = logarithm(n)?;
            let exponent = Approx::from(&ns[1]);
            if n.is_exact()
                && n.real().is_ok()
                && n.compare(&Number::integer(0)) == Some(Ordering::Less)
                && ns[1].real().is_ok()
            {
                if let Number::Exact(p) = &ns[1] {
                    let twice = p * BigRational::from_integer(2.into());
                    if twice.is_integer() {
                        let turns = twice.to_integer();
                        let q = ((&turns % 4u32) + 4u32).to_u32().unwrap() % 4;
                        let r = libm::exp(log.re * exponent.re);
                        return if q % 2 == 0 {
                            Ok(Number::Inexact(if q == 0 { r } else { -r }))
                        } else {
                            Approx {
                                re: 0.0,
                                im: if q == 1 { r } else { -r },
                            }
                            .number()
                        };
                    }
                }
            }
            log.mul(exponent).exp()
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::Unsupported,
                "Unknown complex function",
            ));
        }
    };
    value.number()
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
    let count = if matches!(name, "make-rectangular" | "make-polar") {
        2
    } else {
        1
    };
    if args.len() != count {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Complex operation argument count mismatch",
        ));
    }
    if matches!(
        name,
        "real-valued?" | "rational-valued?" | "integer-valued?"
    ) {
        let yes = vm.number_optional(&args[0]).is_some_and(|n| {
            let (a, imaginary_zero) = match n {
                Number::Complex(parts) => (&parts.0, parts.1.is_zero()),
                n => (n, true),
            };
            imaginary_zero
                && match name {
                    "real-valued?" => true,
                    "rational-valued?" => a.is_exact() || a.as_f64().is_finite(),
                    _ => match a {
                        Number::Exact(n) => n.is_integer(),
                        Number::Inexact(n) => n.is_finite() && *n % 1.0 == 0.0,
                        Number::Complex(_) => false,
                    },
                }
        });
        return Action::return_values([Value::Boolean(yes)]);
    }
    let first = vm.number(&args[0])?;
    let n = match name {
        "make-rectangular" => Number::rectangular(first, vm.number(&args[1])?)?,
        "make-polar" => {
            let angle = vm.number(&args[1])?;
            first.real()?;
            angle.real()?;
            if angle.is_exact() && angle.is_zero() {
                first
            } else {
                return crate::angle_work::Projection::Polar(first).start(vm, angle);
            }
        }
        "real-part" => first.into_parts().0,
        "imag-part" => first.into_parts().1,
        "magnitude" => {
            if first.is_exact() {
                sqrt_real(&norm(&first)?)?
            } else {
                let z = Approx::from(&first);
                Number::Inexact(libm::hypot(z.re, z.im))
            }
        }
        "angle" => Number::Inexact(angle(&first)),
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown complex operation",
            ));
        }
    };
    Action::return_values([vm.num(n)?])
}

#[cfg(test)]
mod polar_nonfinite_tests {
    use super::*;

    #[test]
    fn polar_products_preserve_reference_nan_selection_across_targets() {
        let invalid = 0xfff8_0000_0000_0000;
        for (radius, angle, expected_real, expected_imag) in [
            (f64::INFINITY.to_bits(), 0, f64::INFINITY.to_bits(), invalid),
            (
                f64::NEG_INFINITY.to_bits(),
                (-0.0f64).to_bits(),
                f64::NEG_INFINITY.to_bits(),
                invalid,
            ),
            (
                0x7ff0_0000_0000_0007,
                f64::INFINITY.to_bits(),
                invalid,
                invalid,
            ),
            (
                0xfff0_0000_0000_0009,
                0x7ff8_0000_0000_0015,
                0x7ff8_0000_0000_0015,
                0x7ff8_0000_0000_0015,
            ),
        ] {
            let z = polar(
                Number::Inexact(f64::from_bits(radius)),
                Number::Inexact(f64::from_bits(angle)),
                None,
                None,
            )
            .unwrap();
            let (re, im) = z.parts();
            assert_eq!(re.as_f64().to_bits(), expected_real);
            assert_eq!(im.as_f64().to_bits(), expected_imag);
        }
    }
}
