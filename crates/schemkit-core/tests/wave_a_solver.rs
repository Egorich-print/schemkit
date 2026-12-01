//! Wave A regression tests for the solver (`docs/PLAN-next-mission.md`):
//! WA-09 (no panic on a long CMOS inverter chain), WA-04 (a foreign operating
//! point must be refused) and WA-05 (the AC gradient over a behavioural branch
//! current is taken at the real DC branch current).
//!
//! Every deck here is the one from the backlog entry it closes, and every
//! number in an assertion was measured, not assumed.

use schemkit_core::schematic::Schematic;
use schemkit_core::solver::{solve_ac, solve_dc};

fn netlist(deck: &str) -> Schematic {
    schemkit_core::netlist::parse(deck).expect("deck parses")
}

/// `n` CMOS inverter stages, `LAMBDA = 0` so the matrix is a chain of
/// transconductances with no drain conductance anywhere. Stage `i` is driven by
/// stage `i - 1`, and the first one by a 0 V source.
fn inverter_chain(n: usize) -> String {
    let mut deck = String::from("VDD vdd 0 DC 5\nV0 g0 0 DC 0\n");
    for i in 0..n {
        let gate = if i == 0 {
            "g0".to_string()
        } else {
            format!("o{}", i - 1)
        };
        deck.push_str(&format!(
            "MNI{i} o{i} {gate} 0 0 NMN\nMPI{i} o{i} {gate} vdd vdd PMP\n"
        ));
    }
    deck.push_str(".model NMN NMOS(VTO=1 KP=200u LAMBDA=0 GAMMA=0.5)\n");
    deck.push_str(".model PMP PMOS(VTO=-1 KP=50u LAMBDA=0 GAMMA=0.5)\n");
    deck
}

/// WA-04, second input found by the independent verifier: two circuits that
/// differ **only in a value** — same topology, same net names, same source DC —
/// used to share one fingerprint, so `solve_ac` accepted the other circuit's
/// operating point and answered with a voltage off by ×2.34. The fingerprint has
/// to separate circuits the AC run would actually read differently, and `R1 1k`
/// against `R1 100` is exactly such a pair.
#[test]
fn an_operating_point_from_the_same_topology_but_other_values_is_refused() {
    let deck = |r: &str| {
        format!("V1 in 0 DC 1 AC 1\nR1 in mid {r}\nD1 mid 0 DMOD\n.model DMOD D(IS=1e-14 N=1)\n")
    };
    let mut a = netlist(&deck("1k"));
    let c = netlist(&deck("100"));
    assert_eq!(
        a.components.len(),
        c.components.len(),
        "the two circuits differ only in the resistor value"
    );
    let dc_a = solve_dc(&a).expect("DC of the 1k deck");
    let dc_c = solve_dc(&c).expect("DC of the 100-ohm deck");
    let mid = a.net_index("mid");

    // Each with its own point: both work.
    let own_a = solve_ac(&a, 100.0, &dc_a).expect("1k deck takes its own point");
    let own_c = solve_ac(&c, 100.0, &dc_c).expect("100-ohm deck takes its own point");
    assert!(
        (own_a.node_voltages[mid].mag() - own_c.node_voltages[mid].mag()).abs() > 1e-3,
        "the two circuits really do sit at different AC voltages: {} vs {}",
        own_a.node_voltages[mid].mag(),
        own_c.node_voltages[mid].mag()
    );

    // Swapped: the fingerprint has to refuse, or the AC answer is fiction.
    for (sch, foreign, label) in [(&a, &dc_c, "1k"), (&c, &dc_a, "100")] {
        let err = solve_ac(sch, 100.0, foreign)
            .err()
            .unwrap_or_else(|| panic!("the {label}-ohm deck accepted a foreign operating point"));
        assert!(
            err.contains("operating point"),
            "the refusal must name the cause: {err}"
        );
    }
}

/// WA-09 / NEW-01: the chain used to panic at n = 42 and n = 44 with
/// `min > max, or either was NaN` — `f64::clamp` refusing a NaN bound that a
/// diverged Newton step had already put into the limiter's state. A length
/// limit may be a loud error (decision 01:D-01, sparse LU is roadmap 13), but
/// never a crash, and never a number nobody solved for.
#[test]
fn an_inverter_chain_of_any_length_never_panics() {
    for n in 1..=80usize {
        let mut s = netlist(&inverter_chain(n));
        let last = s.net_index(&format!("o{}", n - 1));
        let solved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| solve_dc(&s)));
        match solved {
            Ok(Ok(dc)) => {
                // A chain fed with 0 V alternates: 5 V, 0 V, 5 V, ...
                let want = if n % 2 == 1 { 5.0 } else { 0.0 };
                let got = dc.node_voltages[last];
                assert!(
                    (got - want).abs() < 1e-3,
                    "n = {n}: V(o{}) = {got}, want {want}",
                    n - 1
                );
            }
            Ok(Err(e)) => {
                let e = e.to_lowercase();
                assert!(!e.is_empty(), "n = {n}: an empty error says nothing");
                assert!(!e.contains("panic"), "n = {n}: {e}");
            }
            Err(_) => panic!("n = {n}: solve_dc panicked; a length limit must be an error"),
        }
    }
}

const DECK_A: &str = "V1 a 0 DC 0 AC 1\nR1 a b 1k\nD1 b 0 DM\n.model DM D(IS=1e-14)\n";
const DECK_C: &str = "V1 a 0 DC 4 AC 1\nR1 a b 1k\nD1 b 0 DM\n.model DM D(IS=1e-14)\n";

/// The AC voltage of node `b` for a 1 V AC drive, `R1` and a diode whose
/// small-signal conductance is `gd`: a divider of 1 kΩ against 1/gd.
fn divider_ac(gd: f64) -> f64 {
    1e-3 / (1e-3 + gd)
}

/// WA-04 / O-02: `solve_ac` compared lengths only, and these two decks have
/// identical lengths at both ends. Using one operating point with the other
/// deck's schematic answered 1.0000 V where the divider gives 7.739e-3 V — a
/// factor of 129, silently, with the run still "Ok".
#[test]
fn an_ac_run_with_a_foreign_operating_point_is_refused() {
    let mut a = netlist(DECK_A);
    let c = netlist(DECK_C);
    let b = a.net_index("b");
    let dc_a = solve_dc(&a).expect("DC of deck A");
    let dc_c = solve_dc(&c).expect("DC of deck C");
    assert_eq!(
        dc_a.diode_conductance.len(),
        dc_c.diode_conductance.len(),
        "the two decks differ only in the bias, which is the whole point"
    );

    // Each deck with its own operating point: the true divider answer.
    for (sch, dc, label) in [(&a, &dc_a, "A"), (&c, &dc_c, "C")] {
        let want = divider_ac(dc.diode_conductance[0]);
        let got = solve_ac(sch, 100.0, dc)
            .unwrap_or_else(|e| panic!("deck {label} must accept its own operating point: {e}"))
            .node_voltages[b]
            .mag();
        assert!(
            (got - want).abs() < 1e-6 * want,
            "deck {label}: |V(b)| = {got}, want {want}"
        );
    }
    // Measured on the unfixed tree: deck C read with deck A's operating point
    // answered 9.999999996131528e-1 where 7.739207282838842e-3 is right; the
    // other mix is wrong by the same factor. Both are errors now.
    for (sch, foreign, label) in [(&a, &dc_c, "A with C's"), (&c, &dc_a, "C with A's")] {
        let e = solve_ac(sch, 100.0, foreign)
            .expect_err("a foreign operating point must be refused, not used");
        assert!(
            e.contains("operating point of this very schematic"),
            "deck {label}: the reason must be named: {e}"
        );
        let hashes: Vec<&str> = e
            .split_whitespace()
            .filter_map(|word| word.strip_prefix("0x"))
            .collect();
        assert_eq!(
            hashes.len(),
            2,
            "deck {label}: the error must name both fingerprints: {e}"
        );
        assert_ne!(hashes[0], hashes[1], "deck {label}: {e}");
    }
}

const DECK_B: &str = concat!(
    "V1 c 0 DC 1 AC 1\n",
    "R1 c 0 1k\n",
    "B1 m 0 V = 5*V(c)\n",
    "R2 m 0 1k\n",
    "B2 a 0 I = 100*I(B1)*I(B1) - 7.5*I(B1)\n",
    "R3 a 0 1k\n"
);

/// WA-05 / O-03: `branch_indices` reserves a branch unknown for the
/// voltage-type behavioural source B1, but the AC stamp read its current out of
/// `source_currents`, which holds none for a `B` source — so `I(B1)` was
/// linearized at 0 A and the answer came out with both the wrong magnitude
/// (-37.4995 V) and a slope of -7.5 instead of -8.5.
#[test]
fn an_ac_gradient_over_a_branch_current_uses_the_dc_branch_current() {
    let mut s = netlist(DECK_B);
    let m = s.net_index("m");
    let a = s.net_index("a");
    let dc = solve_dc(&s).expect("DC");
    assert!(
        (dc.node_voltages[m] - 5.0).abs() < 1e-9,
        "Vm = {}",
        dc.node_voltages[m]
    );
    assert!(
        (dc.node_voltages[a] + 40.0).abs() < 1e-9,
        "Va = {}",
        dc.node_voltages[a]
    );

    let got = solve_ac(&s, 1.0, &dc).expect("AC").node_voltages[a].re;
    // B1 holds `m` at 5 V and R2 takes 5 mA, so I(B1) = -5 mA by the SPICE sign
    // (the same convention `dc_voltage_divider` pins for an independent source).
    // The 1 V AC drive moves it by -5 mA, and the slope of the expression at
    // that bias is 200*(-5 mA) - 7.5 = -8.5, so B2's small-signal current is
    // +42.5 mA. A positive expression current flows out of node `a` — the DC
    // operating point above is the same statement at full scale (40 mA gives
    // -40 V) — so Va = -42.5 V.
    assert!((got + 42.5).abs() < 0.5, "AC Va = {got}, want -42.5");

    // The sign is not this test's opinion: a purely linear control of the same
    // branch current, `-1*I(B1)`, must keep giving -5.0 V.
    let mut lin = netlist(&DECK_B.replace("100*I(B1)*I(B1) - 7.5*I(B1)", "0 - 1*I(B1)"));
    let got = solve_ac(
        &lin,
        1.0,
        &solve_dc(&lin).expect("DC of the linear control"),
    )
    .expect("AC of the linear control")
    .node_voltages[lin.net_index("a")]
    .re;
    assert!(
        (got + 5.0).abs() < 1e-6,
        "linear control AC Va = {got}, want -5.0"
    );
}
