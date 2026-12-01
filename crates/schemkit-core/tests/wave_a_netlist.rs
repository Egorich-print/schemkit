//! Wave A of `docs/PLAN-next-mission.md`: the two blocker defects of the
//! netlist frontend — trailing tokens dropped by `E`/`G`/`F`/`H`/`Q`/`D` (WA-01)
//! and the case-insensitive device-name collision that silently rebinds a sense
//! reference to the wrong source (WA-06).

use schemkit_core::netlist::load_text;

fn diags(deck: &str) -> Vec<String> {
    load_text(deck, None, &[])
        .expect("deck must load")
        .diagnostics
}

/// The 13 cards from `docs/plan/backlog-02-netlist.md` O-01, one per line, with
/// the token that was being dropped. Before the fix every one of them loaded
/// with zero diagnostics.
const TRAILING_CASES: &[(&str, &str)] = &[
    ("V1 in 0 DC 1\nE1 o 0 in 0 3 TEMP=30\nR1 o 0 1k\n", "TEMP"),
    ("V1 in 0 DC 1\nE1 o 0 in 0 3 junk\nR1 o 0 1k\n", "junk"),
    ("V1 in 0 DC 1\nG1 o 0 in 0 1m TEMP=30\nR1 o 0 1k\n", "TEMP"),
    ("V1 in 0 DC 1\nG1 o 0 in 0 1m junk\nR1 o 0 1k\n", "junk"),
    (
        "V1 in 0 DC 1\nR1 in 0 1k\nF1 o 0 V1 10 POLY(2)\nR2 o 0 1k\n",
        "POLY(2)",
    ),
    (
        "V1 in 0 DC 1\nR1 in 0 1k\nF1 o 0 V1 10 TEMP=30\nR2 o 0 1k\n",
        "TEMP",
    ),
    (
        "V1 in 0 DC 1\nR1 in 0 1k\nH1 o 0 V1 10 junk\nR2 o 0 1k\n",
        "junk",
    ),
    (
        "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
         .model QM NPN(IS=1e-15 BF=100)\nQ1 c b 0 QM AREA=2\n",
        "AREA",
    ),
    (
        "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
         .model QM NPN(IS=1e-15 BF=100)\nQ1 c b 0 QM OFF\n",
        "OFF",
    ),
    (
        "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
         .model QM NPN(IS=1e-15 BF=100)\nQ1 c b 0 QM TEMP=30\n",
        "TEMP",
    ),
    (
        "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
         .model QM NPN(IS=1e-15 BF=100)\nQ1 c b 0 QM junk\n",
        "junk",
    ),
    (
        "Vin a 0 DC 0.6\n.model DM D(IS=1e-14)\nD1 a 0 DM OFF\n",
        "OFF",
    ),
    (
        "Vin a 0 DC 0.6\n.model DM D(IS=1e-14)\nD1 a 0 DM junk\n",
        "junk",
    ),
];

#[test]
fn trailing_tokens_are_named_on_every_device() {
    let mut silent = Vec::new();
    for (deck, token) in TRAILING_CASES {
        let got = diags(deck);
        if !got.iter().any(|d| d.contains(token)) {
            let card = deck
                .lines()
                .find(|l| !l.starts_with(['V', 'R', '.']) && !l.trim().is_empty())
                .unwrap_or("");
            silent.push(format!("{card} -> token '{token}' unnamed, got {got:?}"));
        }
    }
    assert!(
        silent.is_empty(),
        "every dropped trailing token must be named ({} of {} silent):\n{}",
        silent.len(),
        TRAILING_CASES.len(),
        silent.join("\n")
    );
}

#[test]
fn a_trailing_token_names_its_own_device_and_line() {
    // The message must carry the element and the line, like `R`/`C`/`L` do.
    let got = diags("V1 in 0 DC 1\nE1 o 0 in 0 3 TEMP=30\nR1 o 0 1k\n");
    let msg = got
        .iter()
        .find(|d| d.contains("TEMP"))
        .unwrap_or_else(|| panic!("TEMP must be named: {got:?}"));
    assert!(msg.contains("E1"), "{msg}");
    assert!(msg.contains("line 2"), "{msg}");
}

#[test]
fn a_poly_f_source_is_no_longer_a_silent_linear_cccs() {
    // The worst case of WA-01: `POLY(2)` turned a nonlinear CCCS into a linear
    // one and the deck still solved. The device now says the token is ignored.
    let got = diags("V1 in 0 DC 1\nR1 in 0 1k\nF1 o 0 V1 10 POLY(2)\nR2 o 0 1k\n");
    assert!(
        got.iter()
            .any(|d| d.contains("F1") && d.contains("POLY(2)")),
        "{got:?}"
    );
    // The device itself is still the linear CCCS the engine models — the fix is
    // that the deck now says so instead of pretending POLY was honoured.
    let loaded = load_text(
        "V1 in 0 DC 1\nR1 in 0 1k\nF1 o 0 V1 10 POLY(2)\nR2 o 0 1k\n",
        None,
        &[],
    )
    .unwrap();
    assert!(
        loaded
            .schematic
            .components
            .iter()
            .any(|c| matches!(c, schemkit_core::Component::Cccs { gain, .. } if *gain == 10.0)),
        "F1 must still parse as a CCCS with gain 10"
    );
}

#[test]
fn a_clean_tail_stays_silent() {
    // The neighbouring `R`/`C`/`L`/`M` contract: no tail, no notice.
    for deck in [
        "V1 a 0 DC 1\nE1 o 0 a 0 3\nR1 o 0 1k\n",
        "V1 a 0 DC 1\nE1 o 0 VALUE={V(a)*2}\nR1 o 0 1k\n",
        "V1 a 0 DC 1\nE1 o 0 VALUE = V(a)*2\nR1 o 0 1k\n",
        "V1 a 0 DC 1\nG1 o 0 a 0 1m\nR1 o 0 1k\n",
        "V1 a 0 DC 1\nRa a 0 1k\nF1 o 0 V1 10\nR1 o 0 1k\n",
        "V1 a 0 DC 1\nRa a 0 1k\nH1 o 0 V1 10\nR1 o 0 1k\n",
        "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n.model QM NPN(BF=100)\nQ1 c b 0 QM\n",
        "Vin a 0 DC 0.6\nR1 a 0 1k\n.model DM D(IS=1e-14)\nD1 a 0 DM\n",
        "Vin a 0 DC 0.6\nR1 a 0 1k\nD1 a 0 IS=2.5e-9 VT=25m\n",
    ] {
        assert_eq!(diags(deck), Vec::<String>::new(), "deck: {deck}");
    }
}

#[test]
fn a_token_after_a_value_block_is_named_too() {
    // `E1 o 0 VALUE={V(a)*2} junk` hid the token behind the closing brace.
    let got = diags("V1 a 0 DC 1\nE1 o 0 VALUE={V(a)*2} junk\nR1 o 0 1k\n");
    assert!(
        got.iter().any(|d| d.contains("E1") && d.contains("junk")),
        "{got:?}"
    );
}

#[test]
fn a_case_insensitive_device_collision_is_never_resolved_silently() {
    // `V1` and `v1` are one device in SPICE, so `resolve_sense_names` cannot
    // choose between them: the deck must be refused by name.
    let err = load_text(
        "V1 a 0 DC 1\nRa a 0 1k\nv1 b 0 DC 100\nRb b 0 1k\nF1 d 0 V1 10\nR1 d 0 1k\n",
        None,
        &[],
    )
    .expect_err("V1/v1 must not load");
    assert!(err.contains("V1") && err.contains("v1"), "{err}");
    assert!(
        err.to_ascii_lowercase().contains("case-insensitive"),
        "the reason must be the case rule, not a lookup miss: {err}"
    );
}

#[test]
fn a_case_insensitive_collision_is_refused_for_a_b_source_too() {
    // `I(V1)` inside a `B` expression goes through the same table, so the same
    // deck must be refused instead of binding to the 100 V source (x100 error).
    let err = load_text(
        "V1 a 0 DC 1\nRa a 0 1k\nv1 b 0 DC 100\nRb b 0 1k\nB1 d 0 V = I(V1)\nR1 d 0 1m\n",
        None,
        &[],
    )
    .expect_err("V1/v1 must not load");
    assert!(err.contains("V1") && err.contains("v1"), "{err}");
}

#[test]
fn a_single_case_spelling_still_resolves_its_sense() {
    // The control case: no collision, so the `F`/`H`/`I(...)` lookup keeps
    // working exactly as before (case-insensitively, ADR-004).
    let loaded = load_text(
        "V1 a 0 DC 1\nRa a 0 1k\nF1 d 0 v1 10\nR1 d 0 1k\n",
        None,
        &[],
    )
    .expect("a lone V1 must load");
    assert!(
        loaded
            .schematic
            .components
            .iter()
            .any(|c| matches!(c, schemkit_core::Component::Cccs { sense, .. } if sense == "V1")),
        "`F1 d 0 v1 10` must bind to the source the deck calls `V1`: {:?}",
        loaded.schematic.components
    );
}
