//! Wave B regression tests for the device models in the solver
//! (`docs/PLAN-next-mission.md`):
//!
//! * WB-05 / backlog-01 O-06 — `bjt_eval`'s `gm` dropped the `-Ibc/Vaf` term, so
//!   the transconductance disagreed with its own collector current by 1.3e-4
//!   (relative) in deep saturation.
//! * WB-05 / backlog-01 O-05 + decision 01:D-03 — the transit charge `TR*Ibc`
//!   has no physical storage once the base-collector junction is saturated, and
//!   the trajectory then leaves the physical range. The deck still runs, but it
//!   says so: `TransientResult::warnings` names the device and the numbers.
//! * WB-06 / backlog-01 O-08 — the transient linearization point of a MOSFET
//!   took the raw terminal differences where the DC solve limits them to 2 V per
//!   Newton iteration, so a hard gate step could not converge.
//!
//! Every deck here is the one from the backlog entry it closes (or the deck the
//! measurement in `docs/plan/wave-b/models.md` found), and every number in an
//! assertion was measured on this tree, not assumed.

use schemkit_core::netlist::parse;
use schemkit_core::schematic::Schematic;
use schemkit_core::solver::{BjtParams, VT, bjt_eval, solve_transient};

fn netlist(deck: &str) -> Schematic {
    parse(deck).expect("deck parses")
}

/// The card every `gm` assertion uses: the backlog's `QM` (`IS=1e-14 BF=200
/// BR=2 VAF=100`), where the missing term is largest.
fn qm(npn: bool) -> BjtParams {
    BjtParams {
        npn,
        is: 1e-14,
        bf: 200.0,
        br: 2.0,
        vaf: 100.0,
        ise: 0.0,
        isc: 0.0,
        ikf: 0.0,
        ikr: 0.0,
        nf: 1.0,
        nr: 1.0,
        ne: 1.5,
        nc: 2.0,
    }
}

/// `d(Ic)/d(Vbe)` written out from the model equations in `bjt_eval`'s own
/// documentation — deliberately *not* a copy of the implementation:
///
/// ```text
/// Ibe = Is/bf * (e^(Vbe/Vt) - 1)      Ibc = Is/br * (e^(Vbc/Vt) - 1)
/// Ict = Is * (e^(Vbe/Vt) - e^(Vbc/Vt))     Ic  = (Ict - Ibc) * (1 + (Vbe - Vbc)/Vaf)
/// ```
///
/// The product rule gives `gm = dIct/dVbe * early + (Ict - Ibc) * d(early)/dVbe`,
/// and the second term is the one the engine used to drop.
fn analytic_gm(p: &BjtParams, vbe: f64, vbc: f64) -> f64 {
    let evbe = (vbe / VT).exp();
    let evbc = (vbc / VT).exp();
    let cbe = p.is * (evbe - 1.0);
    let cbc = p.is * (evbc - 1.0);
    let ict = cbe - cbc;
    let ibc = cbc / p.br;
    let early = 1.0 + (vbe - vbc) / p.vaf;
    (p.is / VT * evbe) * early + (ict - ibc) / p.vaf
}

/// WB-05 / O-06 (audit S-12): the two points the backlog names, at 1e-12.
#[test]
fn bjt_gm_matches_its_analytic_derivative() {
    let p = qm(true);
    // (Vbe, Vbc) -> the exact `gm` measured here after the fix. The two the
    // backlog quotes are the first and the last.
    for &(vbe, vbc, want) in &[
        (0.75, 0.6, 1.544266151856297e0),
        (0.75, 0.75, 1.541357882180079e0),
    ] {
        let got = bjt_eval(p, vbe, vbc).gm;
        assert!(
            (got - want).abs() <= 1e-12,
            "gm({vbe}, {vbc}) = {got:.15e}, analytic {want:.15e}"
        );
        let exact = analytic_gm(&p, vbe, vbc);
        assert!(
            (got - exact).abs() <= 1e-12,
            "gm({vbe}, {vbc}) = {got:.15e} against the formula {exact:.15e}"
        );
    }
}

/// The same statement over the whole bias box, because the term the engine lost
/// grows with `Ibc`: it was 3.9e-7 relative at `Vbc = 0.6` and 1.29e-4 at
/// `Vbc = 0.75`, so a single point could hide it.
#[test]
fn bjt_gm_is_exact_across_the_bias_box() {
    let p = qm(true);
    for &vbe in &[0.6_f64, 0.65, 0.7, 0.75, 0.8] {
        for &vbc in &[-3.0_f64, 0.0, 0.3, 0.5, 0.6, 0.7, 0.75, 0.8, 0.85] {
            let got = bjt_eval(p, vbe, vbc).gm;
            let want = analytic_gm(&p, vbe, vbc);
            // 1e-12 absolute, not relative: `gm` passes through zero at
            // `Vbe = Vbc` in deep saturation (measured -2.397e-2 at
            // `Vbe = 0.6, Vbc = 0.85`), where no relative tolerance is meaningful.
            assert!(
                (got - want).abs() <= 1e-12,
                "gm({vbe}, {vbc}) = {got:.15e}, analytic {want:.15e}"
            );
        }
    }
    // A PNP is the same model at negated junction voltages with the same
    // conductances; a sign that leaked into `gm` would show up here.
    let np = qm(false);
    for &vbc in &[0.3_f64, 0.6, 0.75] {
        let got = bjt_eval(np, -0.75, -vbc).gm;
        let want = analytic_gm(&qm(true), 0.75, vbc);
        assert!(
            (got - want).abs() <= 1e-12,
            "PNP gm = {got:.15e}, N-channel {want:.15e}"
        );
    }
}

/// An oracle the engine cannot share with its own algebra: a central difference
/// of `BjtEval::ic`, the current the stamp actually linearizes. This is what
/// makes `gm` a derivative rather than a formula that happens to agree with
/// itself.
#[test]
fn bjt_gm_agrees_with_a_difference_of_the_collector_current() {
    let p = qm(true);
    let h = 1e-6;
    for &vbe in &[0.6_f64, 0.65, 0.7, 0.75, 0.8] {
        for &vbc in &[-3.0_f64, 0.0, 0.3, 0.6, 0.75, 0.85] {
            let fd = (bjt_eval(p, vbe + h, vbc).ic - bjt_eval(p, vbe - h, vbc).ic) / (2.0 * h);
            let got = bjt_eval(p, vbe, vbc).gm;
            // Measured on the fixed tree: the worst relative gap over this box
            // is 1.297e-9, all of it the O(h^2) truncation of the difference.
            // Before the fix the same sweep measured 1.293e-4.
            assert!(
                ((got - fd) / fd).abs() < 1e-7,
                "gm({vbe}, {vbc}) = {got:.9e}, d(Ic)/d(Vbe) = {fd:.9e}"
            );
        }
    }
}

/// The deck from backlog-01 O-05: a base pulse that drives `Q1` deep into
/// saturation with `TR = 1 ns`. The excursion is the property of the model, not
/// of the step size — measured at `-0.814896 V` for `tstep` from 5e-10 to 5e-12
/// (`-0.8106 V` in the backlog, a slightly different pulse width), and the
/// collector sits *below* the emitter while `RC` can only pass 5.8 mA.
fn saturation_deck(model: &str) -> String {
    format!(
        "VCC cc 0 DC 5\n\
         VBB bb 0 PULSE(0.85 0 1n 0.1n 0.1n 8n 20n)\n\
         RC cc c 1k\n\
         Q1 c bb 0 QM\n\
         .model QM NPN({model})\n"
    )
}

/// WB-05 / O-05 + decision 01:D-03. The waveform still leaves the physical range
/// — that needs SPICE3f5's excess phase and a trapezoidal charge integrator
/// (roadmap 3), out of scope here — so what this closes is the silence: the run
/// names the device, its `TR`, and the bias at which the model stopped being
/// physical.
#[test]
fn a_saturated_transit_charge_is_reported_and_not_silently_wrong() {
    let deck = saturation_deck("IS=1e-14 BF=200 BR=2 VAF=100 TR=1n");
    let mut sch = netlist(&deck);
    let c = sch.net_index("c");
    let bb = sch.net_index("bb");
    let r = solve_transient(&sch, 0.5e-9, 10e-9).expect("the deck still runs");

    // The defect itself, measured: the collector is dragged 0.81 V below the
    // emitter by a charge the 1 kOhm collector resistor cannot supply.
    let (min_vc, min_at) = r
        .node_voltages
        .iter()
        .enumerate()
        .map(|(k, row)| (row[c], r.t[k]))
        .fold((f64::INFINITY, 0.0), |a, b| if b.0 < a.0 { b } else { a });
    assert!(
        min_vc < -0.1,
        "the unphysical excursion is still there and the test must see it: \
         V(c) min = {min_vc} V at t = {min_at:e} s"
    );
    assert!(
        (min_vc + 0.814896).abs() < 1e-3,
        "V(c) min = {min_vc} V, measured -0.814896 V at t = 1.5 ns"
    );
    let deepest_vbc = r
        .node_voltages
        .iter()
        .map(|row| row[bb] - row[c])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        deepest_vbc > 0.5,
        "Vbc only has to reach the saturation threshold to matter: {deepest_vbc}"
    );

    assert_eq!(r.warnings.len(), 1, "warnings: {:?}", r.warnings);
    let w = &r.warnings[0];
    assert!(w.contains("Q1"), "the warning must name the device: {w}");
    assert!(
        w.contains("TR = 1e-9"),
        "the warning must quote the parameter that broke: {w}"
    );
    assert!(
        w.contains(&format!("{deepest_vbc:.6} V")),
        "the warning must quote the measured bias: {w}"
    );
    assert!(
        w.contains(&format!("{min_vc:.6} V")),
        "the warning must quote where the collector actually went: {w}"
    );
}

/// The other half of the same decision: a deck whose charge is stored
/// physically must stay silent. `TF` is the base charge — deep saturation is
/// ordinary for it, and only `TR` has the unphysical integral — so the same
/// bias with `TF` instead of `TR` must not warn even though it saturates just as
/// deeply. Measured: `max Vbc = 0.839451 V` there, deeper than the `TR` deck.
#[test]
fn a_transit_charge_that_stays_physical_reports_nothing() {
    for (label, model) in [
        ("TF instead of TR", "IS=1e-14 BF=200 BR=2 VAF=100 TF=1n"),
        ("no charge at all", "IS=1e-14 BF=200 BR=2 VAF=100"),
    ] {
        let deck = saturation_deck(model);
        let mut sch = netlist(&deck);
        let bb = sch.net_index("bb");
        let c = sch.net_index("c");
        let r = solve_transient(&sch, 0.5e-9, 10e-9).expect("tran");
        let deepest = r
            .node_voltages
            .iter()
            .map(|row| row[bb] - row[c])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            deepest > 0.5,
            "{label}: this control has to saturate too, or it proves nothing: \
             max Vbc = {deepest}"
        );
        assert!(
            r.warnings.is_empty(),
            "{label}: nothing is wrong with the model here, so nothing may be \
             reported: {:?}",
            r.warnings
        );
    }

    // And a `TR` deck that never saturates: the same card, a base pulse too weak
    // to push the collector below the emitter (measured max Vbc = -4.273816 V).
    let deck = "VCC cc 0 DC 5\n\
                VBB bb 0 PULSE(0.60 0 1n 0.1n 0.1n 8n 20n)\n\
                RC cc c 1k\n\
                Q1 c bb 0 QM\n\
                .model QM NPN(IS=1e-14 BF=200 BR=2 VAF=100 TR=1n)\n";
    let r = solve_transient(&netlist(deck), 0.5e-9, 10e-9).expect("tran");
    assert!(
        r.warnings.is_empty(),
        "a TR deck that stays out of saturation must not be warned about: {:?}",
        r.warnings
    );
}

/// WB-06 / O-08: a CMOS inverter whose gate steps 0 -> 5 V in 1 fs with a
/// 100 MOhm pull-up. The gate node is an ideal source, so the drain is the only
/// node that can move, and it moves by the whole rail in one Newton iteration.
///
/// Measured on the unfixed tree, at both step sizes:
/// `transient Newton iteration did not converge at t=1e-11 (residual 2.585e-2 V)`.
/// With the clamp the run converges and the inverter does what an inverter does.
#[test]
fn a_hard_gate_step_needs_the_transient_linearization_clamp() {
    let deck = "VDD vdd 0 DC 5\n\
                VG g 0 PULSE(0 5 1e-15 1e-15 1e-15 1 2)\n\
                RD vdd d 1e8\n\
                MN d g 0 0 MN\n\
                MP d g vdd vdd MP\n\
                .model MN NMOS(VTO=1 KP=10000 GAMMA=0.5)\n\
                .model MP PMOS(VTO=-1 KP=10000 GAMMA=0.5)\n";
    for &(tstep, tstop, samples) in &[(1e-11_f64, 5e-9, 501usize), (1e-9, 5e-8, 51)] {
        let mut sch = netlist(deck);
        let d = sch.net_index("d");
        let r = solve_transient(&sch, tstep, tstop).unwrap_or_else(|e| {
            panic!(
                "tstep = {tstep:e}: a hard gate step must converge once the \
                 linearization point is limited like DC's, got: {e}"
            )
        });
        assert_eq!(r.t.len(), samples, "tstep = {tstep:e}: sample count");
        let lo = r
            .node_voltages
            .iter()
            .map(|row| row[d])
            .fold(f64::INFINITY, f64::min);
        let hi = r
            .node_voltages
            .iter()
            .map(|row| row[d])
            .fold(f64::NEG_INFINITY, f64::max);
        // Measured: [1e-12, 5.000000000000] at both step sizes. The lower end is
        // the point of the test — an inverter driven to 5 V must pull its output
        // to the ground rail, and an unclamped run that "converged" would leave it
        // sitting at the supply.
        assert!(lo < 1e-6, "tstep = {tstep:e}: V(d) min = {lo}, want ~0");
        assert!(
            (hi - 5.0).abs() < 1e-9,
            "tstep = {tstep:e}: V(d) max = {hi}, want the 5 V rail"
        );
    }
}

/// The other half of WB-06: the clamp must not be a blanket. Backlog-01 O-08's
/// own deck — a 1 ns gate step into `RD = 100` — is the case where the engine
/// already converged, and its numbers are pinned here so a clamp that changed
/// well-behaved runs would fail rather than pass unnoticed.
#[test]
fn the_transient_clamp_leaves_a_gentle_gate_step_alone() {
    let deck = "VDD dd 0 DC 5\n\
                VG g 0 PULSE(0 5 1e-9 1e-9 1e-9 1 2)\n\
                RD dd d 100\n\
                M1 d g 0 0 NM\n\
                .model NM NMOS(VTO=1 KP=200u GAMMA=0.5)\n";
    let mut sch = netlist(deck);
    let d = sch.net_index("d");
    let r = solve_transient(&sch, 0.1e-9, 3e-9).expect("tran");
    assert_eq!(r.t.len(), 31, "the backlog's deck answers in 31 steps");
    let lo = r
        .node_voltages
        .iter()
        .map(|row| row[d])
        .fold(f64::INFINITY, f64::min);
    let hi = r
        .node_voltages
        .iter()
        .map(|row| row[d])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (lo - 4.84).abs() < 1e-9 && (hi - 5.0).abs() < 1e-9,
        "V(d) in [{lo}, {hi}], the range backlog-01 O-08 measured"
    );
    assert!(
        (r.node_voltages.last().unwrap()[d] - 4.84).abs() < 1e-9,
        "the last sample is the pulled-down one"
    );
    assert!(r.warnings.is_empty(), "a MOSFET deck warns about nothing");
}
