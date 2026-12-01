//! Wave C regression tests for the solver's contracts (`docs/PLAN-next-mission.md`,
//! backlog-05 §Приоритет):
//!
//! * WC-01 T-03 — how a transient run turns `tstop / tstep` into a step count.
//!   The audit's probes M04 (`ceil -> floor`) and S02 (`+ 0.4999` on the ratio)
//!   both survived the whole suite: every test either used an integral ratio —
//!   where `ceil` and `floor` are the same number — or only asserted that the
//!   last sample landed on `tstop`, which `floor` also achieves, just with a
//!   coarser step. Neither the count nor `dt` was pinned.
//!
//! Everything below is a statement about the public contract of
//! `solve_transient`: how many samples a run produces, how long each step is,
//! and where the last one lands.
//!
//! Every number is measured on this tree, not assumed; the decks are the
//! wave-b RC pulse deck, which keeps a capacitor moving so a wrong step count
//! cannot pass unnoticed as "the answer did not change".

use schemkit_core::netlist::parse;
use schemkit_core::schematic::Schematic;
use schemkit_core::solver::solve_transient;

/// A 1 kOhm / 1 nF low-pass (`RC = 1 us`) driven by a 0 -> 1 V step: the cap
/// charges through `R`, so the sample *values* depend on `dt` as well as on the
/// step count. The pulse's width and period are long enough that every run here
/// sees one rising edge and nothing else, and `RC` is well under the shortest
/// window, so a run whose step was stretched still shows the whole swing.
fn rc_step() -> Schematic {
    parse("V1 in 0 DC 0 WAVE PULSE 0 1 0 1n 1n 1 2\nR1 in out 1k\nC1 out 0 1n\n")
        .expect("deck parses")
}

/// The shape every transient run must have, whatever the ratio:
/// `t = [0, dt, 2dt, .., tstop]`, uniformly.
fn assert_uniform_ladder(s: &mut Schematic, tstep: f64, tstop: f64, steps: usize) {
    let r = solve_transient(s, tstep, tstop).expect("transient runs");
    assert_eq!(
        r.t.len(),
        steps + 1,
        "tstop/tstep = {}: a run must produce the t = 0 sample plus one per step",
        tstop / tstep
    );
    let dt = tstop / steps as f64;
    // `dt` is the stretched step, not the requested one: the whole point of
    // snapping the count is that the last sample lands exactly on `tstop`.
    assert!(
        (r.t[1] - dt).abs() <= 1e-15 * dt,
        "first step = {}, want tstop/{steps} = {dt}",
        r.t[1]
    );
    for (k, t) in r.t.iter().enumerate() {
        assert!(
            (*t - k as f64 * dt).abs() <= 1e-12 * tstop,
            "sample {k} is at {t}, the ladder says {}",
            k as f64 * dt
        );
    }
    assert!(
        (*r.t.last().unwrap() - tstop).abs() <= 1e-12 * tstop,
        "last sample = {}, want exactly {tstop}",
        r.t.last().unwrap()
    );
    // And the run actually did something: a wrong step count cannot hide behind
    // a flat waveform.
    let out = s.net_index("out");
    let (lo, hi) = r
        .node_voltages
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), row| {
            (lo.min(row[out]), hi.max(row[out]))
        });
    assert!(
        hi - lo > 0.1,
        "V(out) stayed in [{lo}, {hi}]: the deck must move"
    );
}

/// WC-01 T-03, the backlog's own numbers: `tstop / tstep = 10.4` is not an
/// integer, so the count is `ceil(10.4) = 11` and the step is stretched to
/// `tstop / 11 = 9.4545... us` instead of the requested 10 us.
///
/// * `ceil -> floor` (M04) answers 10 steps of 10.4 us, which still lands on
///   `tstop` — so a test that only watched the last sample could not see it.
/// * `+0.4999` on the ratio (S02) leaves 10.4 alone (`ceil(10.8999) = 11`),
///   which is why the ratio below with a larger fraction is needed as well.
#[test]
fn a_non_integral_step_count_rounds_up_and_stretches_the_step() {
    let mut s = rc_step();
    assert_uniform_ladder(&mut s, 1e-5, 1.04e-4, 11);
    assert_uniform_ladder(&mut s, 1e-5, 1.06e-4, 11);
    // 10.6 + 0.4999 = 11.0999 -> 12 steps under S02, 11 here. This is the
    // ratio that catches the shift; 10.4 is the one that catches `floor`. The
    // same ratio at twice the step size must give the same count, since only
    // the ratio enters.
    assert_uniform_ladder(&mut s, 2e-5, 2.12e-4, 11);
    // And a small one, where `floor` would leave the run a whole step short.
    assert_uniform_ladder(&mut s, 1e-5, 2.5e-5, 3);
}

/// The other half of the contract: a ratio that *is* an integer keeps the
/// step the caller asked for, so a run never silently re-times a deck that
/// already fits its output grid — and a ratio that is an integer only up to
/// floating-point noise counts as one.
#[test]
fn an_integral_step_count_keeps_the_requested_step() {
    let s = rc_step();
    for (tstep, tstop, steps) in [
        (1e-6_f64, 1e-3, 1000usize),
        (2e-4, 1e-3, 5),
        (1e-7, 1e-4, 1000),
    ] {
        let r = solve_transient(&s, tstep, tstop).expect("transient runs");
        assert_eq!(r.t.len(), steps + 1, "{tstep:e}/{tstop:e}: sample count");
        assert!(
            (r.t[1] - tstep).abs() <= 1e-15 * tstep,
            "{tstep:e}/{tstop:e}: first step = {}, want the requested {tstep:e}",
            r.t[1]
        );
        assert!(
            (*r.t.last().unwrap() - tstop).abs() <= 1e-12 * tstop,
            "{tstep:e}/{tstop:e}: last sample = {}",
            r.t.last().unwrap()
        );
    }
    // 1000.0000000001 is an integer to within the ratio's own precision, and
    // the run must take it as 1000 steps of exactly 1 us rather than stretching
    // to 1001. The tolerance that decides this is relative: 1e-9 of the count,
    // i.e. 1e-6 steps here — and 1.0000001e-3 / 1e-6 is 1000.0001, which is
    // *outside* it and must therefore stretch.
    let r = solve_transient(&s, 1e-6, 1.0000000001e-3).expect("transient runs");
    assert_eq!(r.t.len(), 1001, "a near-integer ratio keeps its count");
    assert!(
        (r.t[1] - 1e-6).abs() <= 1e-9 * 1e-6,
        "first step = {}, want 1e-6 to within the ratio's own 1e-10",
        r.t[1]
    );
    let stretched = solve_transient(&s, 1e-6, 1.0000001e-3).expect("transient runs");
    assert_eq!(
        stretched.t.len(),
        1002,
        "a ratio 1e-4 off an integer is stretched to 1001 steps"
    );
}

/// The bound the snapping exists to respect: a run that would need more than
/// 5e7 steps is refused by name rather than attempted, and `tstop <= tstep` is
/// refused too — both are contracts of the same function, and both were
/// reachable only through `Err`.
#[test]
fn a_transient_that_cannot_be_stepped_is_refused_by_name() {
    let s = rc_step();
    for (tstep, tstop, needle) in [
        (1e-10, 1.0, "steps"),
        (1e-9, 1.0, "steps"),
        (1e-3, 1e-3, "bounds"),
        (1e-3, 1e-4, "bounds"),
        (0.0, 1e-3, "bounds"),
        (f64::NAN, 1e-3, "bounds"),
    ] {
        let e = solve_transient(&s, tstep, tstop)
            .expect_err("an unsteppable run must be an error, not a truncated answer");
        assert!(
            e.to_lowercase().contains(needle),
            "tstep = {tstep:e}, tstop = {tstop:e}: {e}"
        );
    }
}
