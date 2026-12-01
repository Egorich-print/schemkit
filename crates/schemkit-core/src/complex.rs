//! Minimal complex number type + dense complex linear solver for AC analysis.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cx {
    pub re: f64,
    pub im: f64,
}

impl Cx {
    pub const ZERO: Cx = Cx { re: 0.0, im: 0.0 };

    pub fn new(re: f64, im: f64) -> Self {
        Cx { re, im }
    }

    pub fn from_polar(mag: f64, phase: f64) -> Self {
        Self::try_from_polar(mag, phase).unwrap_or(Cx::new(f64::NAN, f64::NAN))
    }

    pub fn try_from_polar(mag: f64, phase: f64) -> Result<Self, String> {
        if !mag.is_finite() || mag < 0.0 || !phase.is_finite() {
            return Err(
                "polar magnitude must be finite and non-negative; phase must be finite".into(),
            );
        }
        if mag == 0.0 {
            return Ok(Cx::ZERO);
        }
        Ok(Cx {
            re: mag * phase.cos(),
            im: mag * phase.sin(),
        })
    }

    pub fn neg(self) -> Cx {
        Cx {
            re: -self.re,
            im: -self.im,
        }
    }

    /// Magnitude (absolute value).
    pub fn mag(self) -> f64 {
        self.re.hypot(self.im)
    }

    /// Phase in radians.
    pub fn phase(self) -> f64 {
        self.try_phase().unwrap_or(f64::NAN)
    }

    pub fn try_phase(self) -> Result<f64, String> {
        if !self.is_finite() {
            return Err("phase requires a finite complex value".into());
        }
        if self.re == 0.0 && self.im == 0.0 {
            return Err("phase is undefined for zero".into());
        }
        Ok(self.im.atan2(self.re))
    }

    /// Both parts finite: what `try_solve_complex` requires of a matrix, and
    /// what the AC caller checks before blaming a singularity on the topology.
    pub fn is_finite(self) -> bool {
        self.re.is_finite() && self.im.is_finite()
    }
}

impl std::ops::Add for Cx {
    type Output = Cx;
    fn add(self, o: Cx) -> Cx {
        Cx::new(self.re + o.re, self.im + o.im)
    }
}

impl std::ops::Sub for Cx {
    type Output = Cx;
    fn sub(self, o: Cx) -> Cx {
        Cx::new(self.re - o.re, self.im - o.im)
    }
}

impl std::ops::Mul for Cx {
    type Output = Cx;
    fn mul(self, o: Cx) -> Cx {
        Cx::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl std::ops::Div for Cx {
    type Output = Cx;
    fn div(self, o: Cx) -> Cx {
        if o == Cx::ZERO || !self.is_finite() || !o.is_finite() {
            return Cx::new(f64::NAN, f64::NAN);
        }
        let scale = o.re.abs().max(o.im.abs());
        let or = o.re / scale;
        let oi = o.im / scale;
        let sr = self.re / scale;
        let si = self.im / scale;
        let denominator = or * or + oi * oi;
        Cx::new(
            (sr * or + si * oi) / denominator,
            (si * or - sr * oi) / denominator,
        )
    }
}

/// Solve `A x = b` over complex numbers by Gaussian elimination (partial pivot).
pub fn solve_complex(a: &[Cx], b: &[Cx]) -> Option<Vec<Cx>> {
    try_solve_complex(a, b).ok()
}

pub fn try_solve_complex(a: &[Cx], b: &[Cx]) -> Result<Vec<Cx>, String> {
    let n = b.len();
    let expected = n
        .checked_mul(n)
        .ok_or_else(|| "complex matrix size overflow".to_string())?;
    if a.len() != expected {
        return Err(format!(
            "complex matrix must be {n}x{n}, got {} values",
            a.len()
        ));
    }
    if a.iter().any(|z| !z.is_finite()) || b.iter().any(|z| !z.is_finite()) {
        return Err("complex system contains a non-finite value".into());
    }

    let mut a = a.to_vec();
    let mut b = b.to_vec();
    for k in 0..n {
        let mut piv = k;
        let mut maxv = a[k * n + k].mag();
        for i in (k + 1)..n {
            let value = a[i * n + k].mag();
            if value > maxv {
                maxv = value;
                piv = i;
            }
        }
        if maxv < f64::MIN_POSITIVE {
            // Same scale-invariant rule as `mna::System::solve`: a zero (or
            // subnormal) pivot is the only thing elimination cannot survive, so
            // this is the structural singularity and nothing else. An absolute
            // cut-off here would reject a uniformly small — but perfectly
            // conditioned — admittance matrix. Handing back a finite answer by
            // inventing a conductance would be the worse failure (WA-03: an open
            // terminal used to come back as 1e12 V), so this stays a refusal.
            return Err("complex matrix is singular".into());
        }
        if piv != k {
            for j in k..n {
                a.swap(k * n + j, piv * n + j);
            }
            b.swap(k, piv);
        }
        let d = a[k * n + k];
        for i in (k + 1)..n {
            let f = a[i * n + k] / d;
            if !f.is_finite() {
                return Err("complex elimination produced a non-finite value".into());
            }
            if f == Cx::ZERO {
                continue;
            }
            for j in k..n {
                let value = a[i * n + j] - f * a[k * n + j];
                if !value.is_finite() {
                    return Err("complex elimination produced a non-finite value".into());
                }
                a[i * n + j] = value;
            }
            let value = b[i] - f * b[k];
            if !value.is_finite() {
                return Err("complex elimination produced a non-finite value".into());
            }
            b[i] = value;
        }
    }

    let mut x = vec![Cx::ZERO; n];
    for i in (0..n).rev() {
        let mut s = b[i];
        for j in (i + 1)..n {
            s = s - a[i * n + j] * x[j];
            if !s.is_finite() {
                return Err("complex back substitution produced a non-finite value".into());
            }
        }
        x[i] = s / a[i * n + i];
        if !x[i].is_finite() {
            return Err("complex solution is non-finite".into());
        }
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mna::System;

    #[test]
    fn complex_arith() {
        let a = Cx::new(1.0, 2.0);
        let b = Cx::new(3.0, -1.0);
        let s = a + b;
        assert!((s.re - 4.0).abs() < 1e-12 && (s.im - 1.0).abs() < 1e-12);
        let p = a * b;
        // (1+2i)(3-i) = 3 - i + 6i -2i^2 = 3+5i+2 = 5+5i
        assert!((p.re - 5.0).abs() < 1e-12 && (p.im - 5.0).abs() < 1e-12);
        let q = a / b;
        let expected = Cx::new(0.1, 0.7); // (1+2i)/(3-i)
        assert!((q.re - expected.re).abs() < 1e-12);
        assert!((q.im - expected.im).abs() < 1e-12);
    }

    #[test]
    fn magnitude_phase() {
        let z = Cx::new(1.0, 1.0);
        assert!((z.mag() - 2.0f64.sqrt()).abs() < 1e-12);
        assert!((z.phase() - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
    }

    #[test]
    fn polar_and_phase_boundaries() {
        assert!(Cx::try_from_polar(0.0, f64::NAN).is_err());
        assert_eq!(Cx::try_from_polar(0.0, 1.0), Ok(Cx::ZERO));
        assert!(Cx::try_from_polar(-1.0, 0.0).is_err());
        assert!(Cx::try_from_polar(f64::INFINITY, 0.0).is_err());
        assert!(Cx::try_from_polar(1.0, f64::NAN).is_err());
        assert!(Cx::from_polar(f64::INFINITY, 0.0).re.is_nan());

        assert_eq!(Cx::ZERO.mag(), 0.0);
        assert_eq!(Cx::new(f64::INFINITY, 1.0).mag(), f64::INFINITY);
        assert!(Cx::new(f64::NAN, 1.0).mag().is_nan());
        assert!((Cx::new(1e308, 1e308).mag() / 1e308 - 2f64.sqrt()).abs() < 1e-12);
        assert!(Cx::ZERO.try_phase().is_err());
        assert!(Cx::ZERO.phase().is_nan());
        assert!(Cx::new(f64::INFINITY, 0.0).try_phase().is_err());
        assert_eq!(Cx::new(1.0, 0.0).try_phase(), Ok(0.0));
        assert_eq!(
            Cx::new(0.0, 1.0).try_phase(),
            Ok(std::f64::consts::FRAC_PI_2)
        );
    }

    #[test]
    fn division_handles_extreme_scales_and_zero() {
        assert_eq!(
            Cx::new(1e308, 1e308) / Cx::new(1e308, 1e308),
            Cx::new(1.0, 0.0)
        );
        assert_eq!(
            Cx::new(1e-308, 1e-308) / Cx::new(1e-308, 1e-308),
            Cx::new(1.0, 0.0)
        );
        assert!((Cx::new(1.0, 0.0) / Cx::ZERO).re.is_nan());
    }

    #[test]
    fn complex_solver_matches_real_solver() {
        let a_real = [0.0, 2.0, 3.0, 4.0];
        let rhs = [4.0, 10.0];
        let mut real = System::new(2);
        for (index, value) in a_real.into_iter().enumerate() {
            real.a[index] = value;
        }
        real.b.copy_from_slice(&rhs);
        let expected = real.solve().unwrap();
        let a = a_real.map(|re| Cx::new(re, 0.0));
        let b = rhs.map(|re| Cx::new(re, 0.0));
        let actual = try_solve_complex(&a, &b).unwrap();
        assert_eq!(actual[0], Cx::new(expected[0], 0.0));
        assert_eq!(actual[1], Cx::new(expected[1], 0.0));
    }

    #[test]
    fn complex_solver_rejects_invalid_systems() {
        let one = Cx::new(1.0, 0.0);
        let error = try_solve_complex(&[], &[one]).unwrap_err();
        assert!(error.contains("1x1"));
        assert!(try_solve_complex(&[one, one], &[one]).is_err());
        assert!(try_solve_complex(&[one], &[]).is_err());
        assert!(try_solve_complex(&[Cx::new(f64::NAN, 0.0)], &[one]).is_err());
        assert!(try_solve_complex(&[one], &[Cx::new(f64::INFINITY, 0.0)]).is_err());
        assert!(try_solve_complex(&[Cx::ZERO], &[one]).is_err());
        assert!(solve_complex(&[], &[one]).is_none());
        assert_eq!(try_solve_complex(&[], &[]).unwrap(), Vec::<Cx>::new());
    }

    // ---------------------------------------------------------------------
    // WC-01 T-10: report 05 §2.1d measured **six tests, zero kills** here, so
    // none of the elimination was pinned. These are directed at the branches the
    // six could not reach: a 3x3 with its pivot in the last row, the row swap
    // carrying the right-hand side, a singular 3x3, and the polar/phase
    // boundaries where the phasor has no angle at all.
    // ---------------------------------------------------------------------

    /// Row-major helper so the matrices below read as matrices.
    fn matrix(rows: &[[Cx; 3]; 3]) -> Vec<Cx> {
        rows.iter().flat_map(|r| r.iter().copied()).collect()
    }

    /// The first column is `(0, 0, 1i)`: the only usable pivot for it is in the
    /// **last** row, so a pivot search that stops at `n - 1` finds nothing and
    /// refuses a matrix whose determinant is `-1`. That branch is what the
    /// audit's C01 slipped through. The answer mixes real and imaginary parts:
    /// `A x = b` with
    ///
    /// ```text
    ///   [  0   1   0 ] [x]   [  2  ]      y = 2,  z = 2,
    ///   [  0   1   1i] [y] = [ 2+2i ] =>   x = 1
    ///   [ 1i  0   1 ] [z]   [ 2+1i ]
    /// ```
    #[test]
    fn a_complex_three_by_three_with_its_pivot_in_the_last_row_is_solved() {
        let one = Cx::new(1.0, 0.0);
        let i = Cx::new(0.0, 1.0);
        let a = matrix(&[
            [Cx::ZERO, one, Cx::ZERO],
            [Cx::ZERO, one, i],
            [i, Cx::ZERO, one],
        ]);
        let b = [Cx::new(2.0, 0.0), Cx::new(2.0, 2.0), Cx::new(2.0, 1.0)];
        let x = try_solve_complex(&a, &b).expect("a nonsingular 3x3 must solve");
        for (got, want) in
            x.iter()
                .copied()
                .zip([Cx::new(1.0, 0.0), Cx::new(2.0, 0.0), Cx::new(2.0, 0.0)])
        {
            assert!((got - want).re.abs() < 1e-12, "x = {x:?}, want {want:?}");
            assert!((got - want).im.abs() < 1e-12, "x = {x:?}, want {want:?}");
        }
        // The residual, so the check does not depend on my arithmetic above:
        // every row of A x has to reproduce its own b.
        for (row, want) in a.chunks(3).zip(&b) {
            let got = row[0] * x[0] + row[1] * x[1] + row[2] * x[2];
            assert!(
                (got - *want).re.abs() < 1e-12 && (got - *want).im.abs() < 1e-12,
                "residual {got:?} against {want:?}"
            );
        }
    }

    /// A 3x3 with a dependent row is the shape a real admittance matrix takes
    /// when two nodes are shorted. It must be a *refusal*, by name — the caller
    /// turns this into the message that tells an author which net is stranded.
    #[test]
    fn a_singular_complex_three_by_three_is_refused_by_name() {
        let one = Cx::new(1.0, 0.0);
        let i = Cx::new(0.0, 1.0);
        // Row 2 = row 0 + row 1, so `det = 0` however the rows are permuted.
        let a = matrix(&[[one, i, Cx::ZERO], [Cx::ZERO, one, i], [one, one + i, i]]);
        // b is consistent with the dependency, so the refusal can only come
        // from the matrix itself.
        let b = [one, one, one + i + i];
        let e = try_solve_complex(&a, &b).expect_err("dependent rows are singular");
        assert!(
            e.contains("singular"),
            "the refusal must name the cause: {e}"
        );
        assert!(solve_complex(&a, &b).is_none());
        // The same matrix one entry away from singular must still solve: the
        // rule is "no usable pivot", not "small determinant".
        let mut ok = a.clone();
        ok[8] = Cx::new(1.0000001, 0.0);
        assert!(
            try_solve_complex(&ok, &b).is_ok(),
            "one entry away from the dependency the system has an answer"
        );
    }

    /// `try_from_polar` and `try_phase` are the two doors through which a
    /// malformed phasor reaches a report. Both refuse a zero magnitude's phase
    /// and both accept the degenerate magnitude itself, and `from_polar` turns
    /// the refusal into NaN rather than a panic.
    #[test]
    fn a_zero_phasor_has_no_phase_and_no_negative_magnitude() {
        // Zero magnitude is a legal phasor — SPICE's "no answer here" — and it
        // is exactly zero, not `cos(phase)` scaled by an epsilon.
        assert_eq!(Cx::try_from_polar(0.0, 1.234).unwrap(), Cx::ZERO);
        assert_eq!(Cx::from_polar(0.0, 1.234), Cx::ZERO);
        // A negative magnitude is not a phase-shifted phasor, it is a mistake.
        for bad in [-1e-300, -1.0, f64::NEG_INFINITY] {
            let e = Cx::try_from_polar(bad, 0.0).expect_err("a negative magnitude is refused");
            assert!(e.contains("non-negative"), "{bad}: {e}");
            assert!(Cx::from_polar(bad, 0.0).re.is_nan(), "{bad}");
        }
        // `phase()` on zero is NaN — the honest "there is no angle here" that
        // the AC report has to survive — while `try_phase` explains it.
        assert!(Cx::ZERO.phase().is_nan());
        assert!(Cx::ZERO.try_phase().unwrap_err().contains("zero"));
        // And the degenerate magnitude survives the round trip through a real
        // phase, which is the case the AC path actually builds.
        let z = Cx::from_polar(2.5, std::f64::consts::FRAC_PI_3);
        assert!((z.mag() - 2.5).abs() < 1e-15, "|z| = {}", z.mag());
        assert!(
            (z.phase() - std::f64::consts::FRAC_PI_3).abs() < 1e-15,
            "phase = {}",
            z.phase()
        );
        assert_eq!(z.neg().neg(), z, "neg is its own inverse");
        assert_eq!(Cx::ZERO.neg(), Cx::ZERO);
    }
}
