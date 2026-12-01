//! Dense MNA matrix + Gaussian elimination (partial pivoting).
//! Circuits in the MVP are small, so a dense solver is simple and correct.

/// Dense linear system `A x = b`.
#[derive(Debug, Clone)]
pub struct System {
    pub n: usize,
    pub a: Vec<f64>, // row-major n x n
    pub b: Vec<f64>, // length n
}

impl System {
    pub fn new(n: usize) -> Self {
        System {
            n,
            a: vec![0.0; n * n],
            b: vec![0.0; n],
        }
    }

    #[inline]
    pub fn stamp(&mut self, row: usize, col: usize, v: f64) {
        self.a[row * self.n + col] += v;
    }

    /// Add `v` to RHS at `row`.
    #[inline]
    pub fn rhs(&mut self, row: usize, v: f64) {
        self.b[row] += v;
    }

    /// Solve `A x = b` by Gaussian elimination with partial pivoting.
    ///
    /// `None` means the elimination cannot produce a usable answer: a pivot
    /// column ran out (an exactly zero column, i.e. a structurally singular
    /// matrix) or the answer itself is not finite. The test is deliberately
    /// *scale invariant* — a fixed absolute cut-off does not describe a matrix,
    /// it describes a unit system. A 1e-15 S system is perfectly conditioned
    /// and its answer is exactly 1, yet the old absolute cut-off called it
    /// singular, and the `gmin` retry then replaced the answer with a plausible
    /// wrong one. In the other direction a CMOS inverter chain has legitimate
    /// pivots around 1e-28 (the channel conductance is 1e-5 S, gmin is 1e-12 S)
    /// and the same cut-off aborted a circuit whose `cond` is about 1e5.
    ///
    /// Dividing by a subnormal is the one thing elimination cannot survive: it
    /// overflows. That, and only that, is what this guard still rejects.
    ///
    /// A *finite* matrix can still overflow into a non-finite answer; this
    /// function does not hide that, because the caller is the only one that
    /// knows whether an unusable answer should be a `None` or a message that
    /// names the value that overflowed.
    pub fn solve(&self) -> Option<Vec<f64>> {
        let n = self.n;
        // augmented copy
        let mut a = self.a.clone();
        let mut b = self.b.clone();

        for k in 0..n {
            // partial pivot
            let mut piv = k;
            let mut maxv = a[k * n + k].abs();
            for i in (k + 1)..n {
                let v = a[i * n + k].abs();
                if v > maxv {
                    maxv = v;
                    piv = i;
                }
            }
            if maxv < f64::MIN_POSITIVE {
                return None;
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
                if f == 0.0 {
                    continue;
                }
                for j in k..n {
                    a[i * n + j] -= f * a[k * n + j];
                }
                b[i] -= f * b[k];
            }
        }

        // back substitution
        let mut x = vec![0.0; n];
        for i in (0..n).rev() {
            let mut s = b[i];
            for j in (i + 1)..n {
                s -= a[i * n + j] * x[j];
            }
            x[i] = s / a[i * n + i];
        }
        Some(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_two_by_two() {
        // 2x - y = 1 ; x + y = 5
        let mut s = System::new(2);
        s.stamp(0, 0, 2.0);
        s.stamp(0, 1, -1.0);
        s.stamp(1, 0, 1.0);
        s.stamp(1, 1, 1.0);
        s.rhs(0, 1.0);
        s.rhs(1, 5.0);
        let x = s.solve().unwrap();
        assert!((x[0] - 2.0).abs() < 1e-12);
        assert!((x[1] - 3.0).abs() < 1e-12);
    }

    #[test]
    fn detects_singular() {
        let mut s = System::new(2);
        s.stamp(0, 0, 1.0);
        s.stamp(0, 1, 2.0);
        s.stamp(1, 0, 2.0);
        s.stamp(1, 1, 4.0); // dependent rows
        assert!(s.solve().is_none());
    }

    // ---------------------------------------------------------------------
    // WC-01 T-10: the audit measured **zero** killed mutants here (report 05
    // §2.1d: two smoke tests, no kill), so the elimination itself was unpinned:
    // a 2x2 system never makes the pivot search look at the last row, never
    // swaps more than one row, and never reaches a subnormal pivot. These are
    // directed at exactly those branches.
    // ---------------------------------------------------------------------

    /// A 3x3 whose *only* usable pivot in the first column is in the last row.
    /// Without the `i in (k+1)..n` part of the pivot search — or with the search
    /// stopping at `n - 1` — elimination gives up here even though the matrix is
    /// perfectly well conditioned.
    #[test]
    fn a_three_by_three_with_its_pivot_in_the_last_row_is_solved() {
        let mut s = System::new(3);
        // The first column is (0, 0, 1): the *only* usable pivot for it is in
        // the last row, so a search that stops at `n - 1` finds no pivot at all
        // and declares a matrix with `det = 1` singular. This is the branch the
        // audit's M01 (`(k+1)..n` -> `(k+1)..(n-1)`) slipped through.
        for (row, values) in [
            (0usize, [0.0, 1.0, 0.0]),
            (1usize, [0.0, 1.0, 1.0]),
            (2usize, [1.0, 1.0, 1.0]),
        ] {
            for (col, v) in values.into_iter().enumerate() {
                s.stamp(row, col, v);
            }
        }
        // y = 2 ; y + z = 4 ; x + y + z = 5  =>  x = 1, y = 2, z = 2
        s.rhs(0, 2.0);
        s.rhs(1, 4.0);
        s.rhs(2, 5.0);
        let x = s
            .solve()
            .unwrap_or_else(|| panic!("a det = 1 matrix is not singular"));
        assert!(
            x.iter().all(|v| v.is_finite()),
            "an unswapped elimination answers {x:?}"
        );
        for (got, want) in x.iter().zip([1.0, 2.0, 2.0]) {
            assert!((got - want).abs() < 1e-12, "x = {x:?}, want [1, 2, 2]");
        }
    }

    /// The right-hand side has to travel with the row it belongs to. A swap that
    /// moves `a` but not `b` (or the other way round) still returns a finite
    /// vector, so only a test with a known answer can see it.
    #[test]
    fn the_rhs_is_swapped_with_its_row() {
        let mut s = System::new(3);
        // x = 1, y = 2, z = 3, written so that elimination pivots on rows 2, 1,
        // 0 — every column needs a swap.
        for (row, values) in [
            (0usize, [0.0, 0.0, 1.0]),
            (1usize, [0.0, 1.0, 0.0]),
            (2usize, [1.0, 0.0, 0.0]),
        ] {
            for (col, v) in values.into_iter().enumerate() {
                s.stamp(row, col, v);
            }
        }
        s.rhs(0, 3.0); // z = 3
        s.rhs(1, 2.0); // y = 2
        s.rhs(2, 1.0); // x = 1
        let x = s.solve().expect("a permutation matrix is not singular");
        assert!((x[0] - 1.0).abs() < 1e-12, "x = {}", x[0]);
        assert!((x[1] - 2.0).abs() < 1e-12, "y = {}", x[1]);
        assert!((x[2] - 3.0).abs() < 1e-12, "z = {}", x[2]);
    }

    /// The singularity rule the doc comment claims: *scale invariant*. A matrix
    /// in pico-siemens is as solvable as one in siemens — a 1e-15 S system's
    /// answer is exactly 1 — while a subnormal pivot is the one thing division
    /// cannot survive.
    #[test]
    fn the_singularity_rule_is_scale_invariant_and_still_refuses_subnormals() {
        for scale in [1.0, 1e-15, 1e-30, 1e15] {
            let mut s = System::new(2);
            s.stamp(0, 0, scale);
            s.stamp(1, 1, 2.0 * scale);
            s.rhs(0, scale);
            s.rhs(1, 2.0 * scale);
            let x = s
                .solve()
                .unwrap_or_else(|| panic!("a {scale:e} S system is conditioned, not singular"));
            assert!(
                (x[0] - 1.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12,
                "scale {scale:e}: {x:?}"
            );
        }
        // 5e-324 is the smallest normal-tracking subnormal; dividing by it
        // overflows, so it must be reported rather than returned.
        let mut s = System::new(1);
        s.stamp(0, 0, f64::MIN_POSITIVE / 2.0);
        s.rhs(0, 1.0);
        assert!(s.solve().is_none(), "a subnormal pivot must be refused");
        // ...but the cut-off is where it is: a pivot that is subnormal and
        // *above* `MIN_POSITIVE` is still divided, so the guard cannot be
        // quietly widened (the audit's M03 moved it to 1e-300 and survived).
        let mut wide = System::new(1);
        wide.stamp(0, 0, 1e-305);
        wide.rhs(0, 1.0);
        let x = wide
            .solve()
            .unwrap_or_else(|| panic!("1e-305 S is above MIN_POSITIVE and must solve"));
        assert!(
            (x[0] - 1e305).abs() <= 1e-305 * 1e305 * 1e-12,
            "x = {}, want 1e305",
            x[0]
        );
    }

    /// `stamp` and `rhs` accumulate, which is the whole point of a stamped MNA
    /// matrix: every element that touches a cell adds to it.
    #[test]
    fn stamping_accumulates() {
        let mut s = System::new(2);
        s.stamp(0, 0, 1e-3);
        s.stamp(0, 0, 2e-3);
        s.rhs(0, -1.0);
        s.rhs(0, 0.25);
        assert_eq!(s.a[0], 3e-3, "a[0][0] = {}", s.a[0]);
        assert_eq!(s.b[0], -0.75, "b[0] = {}", s.b[0]);
        // And the accumulation is what the solver sees: 3e-3 * x = -0.75.
        s.stamp(1, 1, 1.0);
        let x = s.solve().expect("2x2 is not singular");
        assert!((x[0] + 250.0).abs() < 1e-9, "x = {}", x[0]);
    }
}
