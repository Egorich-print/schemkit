//! Wave B / WB-01: five holes in `pcb::parity`, all of them silent before.
//!
//! * **03-A4** — ground and auto-named nets were matched by *exact set
//!   equality*, so one lost pin turned into "this net is missing" with two
//!   whole membership lists, and the pins that were actually equal appeared in
//!   the "difference".
//! * **03-A5** — two footprints carrying one reference matched each other
//!   through the `base_ref` fallback, so the most common assembly mistake (a
//!   duplicate reference on the board) was invisible: `PARITY OK`.
//! * **03-A6** — a footprint without a `Reference` property was skipped by the
//!   comparison and then contributed pad entries with an empty reference (`.1`)
//!   to the net report.
//! * **03-A7** — the footprint *assignment* was never compared at all: neither
//!   the schematic's `Footprint` property nor the board's library id was read,
//!   so replacing every package in the design still said `PARITY OK`.
//! * **03-B1** — a net with a single member was dropped on both sides
//!   (`if m.len() > 1`), so a pin the board has no pad for — the single-member
//!   case — was never checked. Decision 03-D2 (WA-07) gave those pins KiCAD's
//!   own `unconnected-(REF-PadN)` name, which is what makes them checkable by
//!   pin rather than by membership.
//!
//! Every deck below is synthetic and small enough to read in full; the
//! "before" numbers in `docs/plan/wave-b/parity.md` come from the same decks.

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::pcb::{
    ParityReport, Pcb, parity, parity_with_footprints, parse_kicad_pcb, schematic_footprints,
};

// ---------------------------------------------------------------------------
// Decks
// ---------------------------------------------------------------------------

/// Three resistors in a row: pins 1 share the labelled net `in`, pins 2 share
/// ground (`0`). Wire coordinates are the pin coordinates, so the two rails are
/// genuinely connected and `R3.1` dangles.
const RAIL_SCH: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 100 140 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 140 180)) (pin "2" (at 105 140 0)))
  (symbol (lib_id "Device:R") (at 100 180 0)
    (property "Reference" "R3") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 180 180)) (pin "2" (at 105 180 0)))
  (wire (pts (xy 95 100) (xy 95 140)))
  (wire (pts (xy 105 100) (xy 105 180)))
  (label "in" (at 95 120 0))
  (label "0" (at 105 140 0))
)"#;

/// The same board with `R3`'s second pad left off: the only difference between
/// the two sides is one pin (`R3.2`) that has no pad on the board.
const RAIL_PCB_MISSING_PAD: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "GND")
  (net 3 "unconnected-(R3-Pad1)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (attr smd)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 3 "unconnected-(R3-Pad1)")))
)"#;

/// `RAIL_PCB_MISSING_PAD` plus `R4`, whose second pad is on the board's ground
/// while the schematic leaves that pin open.
const RAIL_PCB_EXTRA_GROUND_PIN: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "GND")
  (net 3 "unconnected-(R3-Pad1)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (attr smd)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 3 "unconnected-(R3-Pad1)"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 40 10)
    (attr smd)
    (property "Reference" "R4") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
)"#;

/// One resistor whose pin 2 dangles, and a board that keeps that pin dangling.
const ONE_SCH: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (label "in" (at 75 100 0))
)"#;

/// The board has no second pad at all: `R1.2` cannot be soldered.
const ONE_PCB_NO_PAD: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;

/// The board keeps the pad and leaves it on no net — exactly what KiCAD calls
/// an unconnected pad, and what the schematic says with `unconnected-(R1-Pad2)`.
const ONE_PCB_OPEN_PAD: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "unconnected-(R1-Pad2)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "unconnected-(R1-Pad2)")))
)"#;

/// KiCAD 6/7 name the same single-pad net `Net-(R1-Pad2)`; decision 03-D2 has
/// SchemKit speak the newer `unconnected-(…)`. The two names must not become a
/// difference, or every board from an older KiCAD reports 91 % noise.
const ONE_PCB_LEGACY_OPEN_PAD: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "Net-(R1-Pad2)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "Net-(R1-Pad2)")))
)"#;

/// The pin is deliberately left open on the sheet (`no_connect`), which keeps
/// the empty net, while the board names the lone pad `unconnected-(…)`. This is
/// the Arduino_Mega / stm32f100-discovery-shield case (1 board pad, 0 schematic
/// nets with that name): it must stay clean.
const NO_CONNECT_SCH: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (no_connect (at 105 100 0))
  (wire (pts (xy 95 100) (xy 75 100)))
  (label "in" (at 75 100 0))
)"#;

const NO_CONNECT_PCB: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "unconnected-(R1-Pad2)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "unconnected-(R1-Pad2)")))
)"#;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn sch(text: &str) -> schemkit_core::project::Project {
    parse_kicad_sch(text).expect("synthetic sheet parses")
}

fn pcb(text: &str) -> Pcb {
    parse_kicad_pcb(text).expect("synthetic board parses")
}

fn check(sch_text: &str, pcb_text: &str) -> ParityReport {
    parity(&sch(sch_text), &pcb(pcb_text))
}

/// `parity` plus the footprint-assignment comparison (03-A7).
fn check_footprints(sch_text: &str, pcb_text: &str) -> ParityReport {
    let fp = schematic_footprints(sch_text).expect("sheet parses");
    parity_with_footprints(&sch(sch_text), &pcb(pcb_text), &fp)
}

// ---------------------------------------------------------------------------
// 03-A4 — ground / auto-named nets are matched by membership, not by equality
// ---------------------------------------------------------------------------

/// The headline: one pin short on the board, one difference out. Before the
/// fix the schematic's ground net and the board's `GND` matched only if their
/// membership was *identical*, so the report said both nets were absent and
/// listed five pins — four of them present on both sides — while the truth
/// ("`R3.2` has no pad") was framed as a missing net.
#[test]
fn a_ground_net_missing_one_pin_is_a_difference_of_one_pin() {
    let r = check(RAIL_SCH, RAIL_PCB_MISSING_PAD);
    assert_eq!(r.net_diff.len(), 1, "{r:?}");
    let d = &r.net_diff[0];
    assert_eq!(
        d.only_schematic,
        vec!["R3.2".to_string()],
        "only the pin that is really missing may be listed: {r:?}"
    );
    assert!(
        d.only_pcb.is_empty(),
        "no pin is missing from the schematic here: {r:?}"
    );
    assert!(
        d.net.contains('0') && d.net.contains("GND"),
        "both sides' names must be visible, they differ by design: {r:?}"
    );
    assert!(!r.is_clean(), "{r:?}");
}

/// The mirror image: a pin soldered onto the board's ground that the schematic
/// leaves open (`R4` exists on both sides, and only the board put `R4.2` on
/// ground). Same rule, `only on the board` this time.
#[test]
fn a_ground_net_with_an_extra_board_pin_is_a_difference_of_one_pin() {
    let sch_text = RAIL_SCH.replace(
        r#"(wire (pts (xy 105 100) (xy 105 180)))"#,
        r#"(wire (pts (xy 105 100) (xy 105 180)))
  (symbol (lib_id "Device:R") (at 100 220 0)
    (property "Reference" "R4") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 220 180)) (pin "2" (at 105 220 0)))
  (wire (pts (xy 95 220) (xy 95 100)))"#,
    );
    let r = check(&sch_text, RAIL_PCB_EXTRA_GROUND_PIN);
    assert_eq!(r.net_diff.len(), 1, "{r:?}");
    let d = &r.net_diff[0];
    assert_eq!(d.only_pcb, vec!["R4.2".to_string()], "{r:?}");
    assert!(d.only_schematic.is_empty(), "{r:?}");
    assert!(!r.is_clean(), "{r:?}");
}

/// Pairing nets by overlap must not pair nets that share nothing: a ground net
/// with no counterpart keeps its whole membership, as before.
#[test]
fn an_unrelated_ground_net_is_still_reported_as_a_whole() {
    // The board's ground sits on pad 1 where the schematic has pad 2, so the two
    // ground memberships are disjoint.
    let board_text = RAIL_PCB_MISSING_PAD
        .replace(
            r#"(pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)"#,
            r#"(pad "1" smd roundrect (at -0.5 0) (net 2 "GND"))
    (pad "2" smd roundrect (at 0.5 0) (net 1 "/in")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)"#,
        )
        .replace(
            r#"(pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 30 10)"#,
            r#"(pad "1" smd roundrect (at -0.5 0) (net 2 "GND"))
    (pad "2" smd roundrect (at 0.5 0) (net 1 "/in")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 30 10)"#,
        );
    let r = check(RAIL_SCH, &board_text);
    let ground: Vec<_> = r
        .net_diff
        .iter()
        .filter(|d| d.net.contains("ground/unnamed net"))
        .collect();
    assert!(!ground.is_empty(), "{r:?}");
    assert!(
        ground
            .iter()
            .any(|d| d.only_schematic.len() > 1 || d.only_pcb.len() > 1),
        "a ground net with no counterpart keeps its whole membership: {r:?}"
    );
    assert!(!r.is_clean(), "{r:?}");
}

// ---------------------------------------------------------------------------
// 03-A5 — two footprints, one reference
// ---------------------------------------------------------------------------

/// The most common assembly mistake on a board: the same reference twice. The
/// `base_ref` fallback made the second footprint match the first, so the report
/// had nothing to say at all — `PARITY OK`, exit 0.
#[test]
fn a_duplicate_board_reference_is_reported_with_both_footprints() {
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
  (footprint "Capacitor_SMD:C_0402" (layer "B.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;
    let r = check(ONE_SCH, board);
    assert_eq!(r.duplicate_board_reference.len(), 1, "{r:?}");
    let entry = &r.duplicate_board_reference[0];
    assert!(entry.contains("R1"), "{entry}");
    assert!(
        entry.contains("Resistor_SMD:R_0402") && entry.contains("Capacitor_SMD:C_0402"),
        "both footprints must be named, or the duplicate is not actionable: {entry}"
    );
    assert!(entry.contains("F.Cu") && entry.contains("B.Cu"), "{entry}");
    assert!(
        !r.is_clean(),
        "a duplicate reference is not a clean board: {r:?}"
    );
}

/// The duplicate reference has to be *decisive* on its own. The `dup2` deck
/// also had a net difference and an unassigned footprint, so its `!is_clean()`
/// stayed true after `duplicate_board_reference` was dropped from the gate —
/// which is how a board with the same designator silkscreened twice could still
/// call itself a clean match. Here the two footprints are identical and every
/// pin lands on its own net, so the duplicate is the only thing wrong.
#[test]
fn a_duplicate_reference_alone_makes_the_board_not_clean() {
    const TWO_NET_SCH: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (label "in" (at 95 100 0))
  (label "mid" (at 105 100 0))
)"#;
    let one = |layer: &str| {
        format!(
            "  (footprint \"Resistor_SMD:R_0402\" (layer \"{layer}\") (at 10 10)\n    (attr smd)\n    (property \"Reference\" \"R1\") (property \"Value\" \"1k\")\n    (pad \"1\" smd roundrect (at -0.5 0) (net 1 \"/in\"))\n    (pad \"2\" smd roundrect (at 0.5 0) (net 2 \"/mid\")))"
        )
    };
    let board = format!(
        "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"/in\")\n  (net 2 \"/mid\")\n{}\n{}\n)\n",
        one("F.Cu"),
        one("B.Cu")
    );
    let r = check(TWO_NET_SCH, &board);
    assert_eq!(r.duplicate_board_reference.len(), 1, "{r:?}");
    // Nothing else may be wrong, or this deck proves nothing.
    assert!(r.schematic_only.is_empty(), "{r:?}");
    assert!(r.pcb_only.is_empty(), "{r:?}");
    assert!(r.net_diff.is_empty(), "{r:?}");
    assert!(r.value_mismatch.is_empty(), "{r:?}");
    assert!(r.footprint_mismatch.is_empty(), "{r:?}");
    assert!(r.footprint_unassigned.is_empty(), "{r:?}");
    assert!(
        !r.is_clean(),
        "two footprints with one designator is not a clean board, whatever else matches: {r:?}"
    );
}

/// `(attr exclude_from_pos_files)` on a real part means "do not pick and place
/// it", not "it has no schematic symbol" — it is a hand-fitted or DNP variant
/// and it is where its schematic part physically lives. Excluding it by
/// reference let a genuine value mismatch through: schematic `1k`, board `47k`,
/// reported as `PARITY OK` with exit 0. Only `board_only` may excuse a
/// schematic part from being compared.
#[test]
fn a_dnp_marked_part_is_still_compared_against_its_schematic() {
    let sch = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (label "in" (at 95 100 0))
  (label "mid" (at 105 100 0))
)"#;
    let fp = |reference: &str, value: &str, attr: &str| {
        format!(
            "  (footprint \"Resistor_SMD:R_0402\" (layer \"F.Cu\") (at 10 10)\n    {attr}\n    (property \"Reference\" \"{reference}\") (property \"Value\" \"{value}\")\n    (pad \"1\" smd roundrect (at -0.5 0) (net 1 \"/in\"))\n    (pad \"2\" smd roundrect (at 0.5 0) (net 2 \"/mid\")))"
        )
    };
    let board = |f: String| {
        format!(
            "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"/in\")\n  (net 2 \"/mid\")\n{f}\n)\n"
        )
    };

    // The value differs, so this is a real difference and must be reported.
    let wrong = board(fp("R1", "47k", "(attr smd exclude_from_pos_files)"));
    let r = check(sch, &wrong);
    assert_eq!(
        r.value_mismatch,
        vec![("R1".to_string(), "1k".to_string(), "47k".to_string())],
        "the board's 47k against the schematic's 1k is not furniture: {r:?}"
    );
    assert!(!r.is_clean(), "{r:?}");
    assert!(
        r.mechanical_skipped.is_empty(),
        "a DNP part is compared, not skipped: {r:?}"
    );
    assert!(
        r.net_diff.is_empty(),
        "its nets must not be reported missing: {r:?}"
    );
    assert!(
        r.pcb_only.is_empty(),
        "and it is not an extra board part either: {r:?}"
    );

    // The same marking with the same value is a clean board: nothing to report.
    let same = board(fp("R1", "1k", "(attr smd exclude_from_pos_files)"));
    let r = check(sch, &same);
    assert!(
        r.is_clean(),
        "a DNP part that matches is not a difference: {r:?}"
    );
    assert!(r.net_diff.is_empty(), "{r:?}");

    // The attribute does not get a veto: a footprint whose reference a
    // schematic part claims is where that part lives, `board_only` or not. A
    // board that puts a `MountingHole` where the schematic says `1k` really does
    // disagree, and the marking is not allowed to hide it.
    let furniture = board(fp(
        "R1",
        "MountingHole",
        "(attr board_only exclude_from_pos_files exclude_from_bom)",
    ));
    let r = check(sch, &furniture);
    assert_eq!(
        r.value_mismatch,
        vec![(
            "R1".to_string(),
            "1k".to_string(),
            "MountingHole".to_string()
        )],
        "{r:?}"
    );
    assert!(r.mechanical_skipped.is_empty(), "{r:?}");

    // A mounting hole whose reference no symbol claims stays furniture — KiCAD's
    // own `MountingHole:*` and `Fiducial:*` footprints look exactly like this —
    // and a unit letter never borrows the base part's claim.
    let hole = |reference: &str| {
        format!(
            "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"/in\")\n  (net 2 \"/mid\")\n{}\n{}\n)\n",
            fp("R1", "1k", "(attr smd)"),
            fp(
                reference,
                "MountingHole",
                "(attr exclude_from_pos_files exclude_from_bom)"
            )
        )
    };
    for reference in ["H1", "R1A"] {
        let r = check(sch, &hole(reference));
        assert!(
            r.is_clean(),
            "an unclaimed mounting hole {reference} is not a difference: {r:?}"
        );
        assert_eq!(r.mechanical_skipped.len(), 1, "{reference}: {r:?}");
        assert!(r.value_mismatch.is_empty(), "{reference}: {r:?}");
    }
}

/// Renaming the second footprint makes it an ordinary extra part — which is the
/// only reason `dup3` used to be visible at all.
#[test]
fn two_different_references_are_not_a_duplicate() {
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
  (footprint "Capacitor_SMD:C_0402" (layer "B.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;
    let r = check(ONE_SCH, board);
    assert!(r.duplicate_board_reference.is_empty(), "{r:?}");
    assert_eq!(r.pcb_only, vec!["R2".to_string()], "{r:?}");
    assert!(!r.is_clean(), "{r:?}");
}

/// WA-08's guard, from the other side: the schematic places a symbol whose
/// reference ends in a unit letter, the board carries the folded package `U1`
/// plus board furniture that happens to be called `U1A`. Folding references
/// together is how a duplicate hides, so the check is on exact references only.
#[test]
fn a_unit_letter_pair_is_not_a_duplicate_board_reference() {
    let sch_text = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:U") (at 100 100 0)
    (property "Reference" "U1") (property "Value" "TL072") (property "Footprint" "Package_SO:SOIC-8")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (wire (pts (xy 105 100) (xy 125 100)))
  (label "in" (at 75 100 0))
  (label "out" (at 125 100 0))
)"#;
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "/out")
  (footprint "Package_SO:SOIC-8" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "U1") (property "Value" "TL072")
    (pad "1" smd roundrect (at 0 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 1 0) (net 2 "/out")))
  (footprint "MountingHole:MountingHole_3mm_Pad" (layer "F.Cu") (at 30 10)
    (attr exclude_from_pos_files)
    (property "Reference" "U1A") (property "Value" "MountingHole_Pad")
    (pad "1" thru_hole circle (at 0 0)))
)"#;
    let r = check_footprints(sch_text, board);
    assert!(
        r.duplicate_board_reference.is_empty(),
        "U1A + U1 is a multi-unit pair, not a duplicate: {r:?}"
    );
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(r.mechanical_skipped.len(), 1, "{r:?}");
}

// ---------------------------------------------------------------------------
// 03-A6 — a footprint with no Reference property
// ---------------------------------------------------------------------------

/// A footprint KiCAD itself never writes, but hand-edited boards and CAD
/// exports do: it was skipped by the comparison *and* pushed pad entries with an
/// empty reference (`only on the board: .1`) into the net report.
#[test]
fn a_footprint_without_a_reference_is_named_instead_of_skipped() {
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Value" "5.1K")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;
    let r = check(ONE_SCH, board);
    assert_eq!(r.unnamed_footprints.len(), 1, "{r:?}");
    let entry = &r.unnamed_footprints[0];
    assert!(
        entry.contains("Resistor_SMD:R_0402"),
        "the library id is the only way to tell which part it is: {entry}"
    );
    assert!(
        entry.contains("10,10"),
        "an unnamed footprint must carry its placement: {entry}"
    );
    assert!(!r.is_clean(), "{r:?}");
    assert!(
        r.net_diff
            .iter()
            .flat_map(|d| d.only_pcb.iter().chain(d.only_schematic.iter()))
            .all(|pin| !pin.starts_with('.')),
        "no pad of an unnamed footprint may enter the net report as `.1`: {r:?}"
    );
}

// ---------------------------------------------------------------------------
// 03-A7 — the footprint assignment itself
// ---------------------------------------------------------------------------

fn swap_deck(board: &str) -> String {
    board.replace(":R_0402", ":R_0603")
}

#[test]
fn a_swapped_package_is_a_named_footprint_mismatch() {
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;
    let r = check_footprints(ONE_SCH, &swap_deck(board));
    assert_eq!(
        r.footprint_mismatch,
        vec![(
            "R1".to_string(),
            "Resistor_SMD:R_0402".to_string(),
            "Resistor_SMD:R_0603".to_string()
        )],
        "{r:?}"
    );
    assert!(!r.is_clean(), "{r:?}");
    // The plain comparison cannot see it — that is 03-A7, measured.
    assert!(
        parity(&sch(ONE_SCH), &pcb(&swap_deck(board)))
            .footprint_mismatch
            .is_empty(),
        "sanity: without the schematic footprints there is nothing to compare"
    );
}

/// The audit's own stronger mutation: every package of the design replaced at
/// once. Every part must be named, not just the first one.
#[test]
fn every_swapped_package_of_a_design_is_reported() {
    let r = check_footprints(RAIL_SCH, &swap_deck(RAIL_PCB_MISSING_PAD));
    let mut refs: Vec<&String> = r.footprint_mismatch.iter().map(|m| &m.0).collect();
    refs.sort();
    assert_eq!(refs, vec!["R1", "R2", "R3"], "{r:?}");
    assert!(!r.is_clean(), "{r:?}");
}

/// A part the board carries while the schematic symbol assigns nothing: KiCAD
/// would delete that footprint on "update PCB from schematic".
#[test]
fn a_part_the_board_carries_without_a_schematic_assignment_is_reported() {
    let sch_text = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:U") (at 160 100 0)
    (property "Reference" "U5") (property "Value" "OPA") (property "Footprint" "~")
    (pin "1" (at 155 100 180)) (pin "2" (at 165 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (wire (pts (xy 155 100) (xy 135 100)))
  (label "in" (at 75 100 0))
  (label "out" (at 135 100 0))
)"#;
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "/out")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
  (footprint "Package_SO:SOIC-8" (layer "F.Cu") (at 20 10)
    (attr smd)
    (property "Reference" "U5") (property "Value" "OPA")
    (pad "1" smd roundrect (at 0 0) (net 2 "/out")))
)"#;
    let r = check_footprints(sch_text, board);
    assert_eq!(r.footprint_unassigned.len(), 1, "{r:?}");
    assert!(r.footprint_unassigned[0].contains("U5"), "{r:?}");
    assert!(
        r.footprint_unassigned[0].contains("Package_SO:SOIC-8"),
        "the board's package must be named: {:?}",
        r.footprint_unassigned
    );
    assert!(!r.is_clean(), "{r:?}");
}

/// A symbol with no footprint assignment that is *absent* from the board is a
/// drawing, not a difference: reporting it would flag 9 of the 11 parts on
/// BeagleBone-Black-Cape and 5 of 6 on RaspberryPi-HAT.
#[test]
fn an_unassigned_symbol_that_is_absent_from_the_board_is_not_a_difference() {
    let sch_text = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:C") (at 160 100 0)
    (property "Reference" "C9") (property "Value" "10u") (property "Footprint" "")
    (pin "1" (at 155 100 180)) (pin "2" (at 165 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (label "in" (at 75 100 0))
)"#;
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0)))
)"#;
    let r = check_footprints(sch_text, board);
    assert!(r.footprint_unassigned.is_empty(), "{r:?}");
    assert_eq!(r.footprint_mismatch, Vec::new(), "{r:?}");
}

/// `lib_symbols` carry `Reference "R"` / `Footprint "~"`, so a naive reader
/// compares library placeholders against the board and drowns the report.
#[test]
fn library_placeholders_are_not_compared_against_the_board() {
    let sch_text = r#"(kicad_sch (version 20231120) (generator eeschema)
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R") (property "Value" "R")
      (property "Footprint" "~")
      (pin "1" (at 0 3.81 270)) (pin "2" (at 0 -3.81 90))))
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (label "in" (at 75 100 0))
)"#;
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0)))
)"#;
    let fp = schematic_footprints(sch_text).expect("sheet parses");
    assert_eq!(
        fp,
        vec![("R1".to_string(), "Resistor_SMD:R_0402".to_string())],
        "{fp:?}"
    );
    assert!(check_footprints(sch_text, board).is_clean());
}

// ---------------------------------------------------------------------------
// 03-B1 — single-member nets
// ---------------------------------------------------------------------------

/// The single-member case the old `if m.len() > 1` threw away: a pin the
/// schematic dangles and the board has no pad for. `PARITY OK` before.
#[test]
fn an_unconnected_pin_without_a_pad_on_the_board_is_reported() {
    let r = check(ONE_SCH, ONE_PCB_NO_PAD);
    assert_eq!(r.net_diff.len(), 1, "{r:?}");
    let d = &r.net_diff[0];
    assert!(
        d.net.contains("unconnected-(R1-Pad2)"),
        "the net must be named the way KiCAD names it: {r:?}"
    );
    assert_eq!(d.only_schematic, vec!["R1.2".to_string()], "{r:?}");
    assert!(d.only_pcb.is_empty(), "{r:?}");
    assert!(!r.is_clean(), "{r:?}");
}

/// The board keeps the pad and leaves it open, which is what the schematic
/// says too (`unconnected-(R1-Pad2)`): agreement, not a difference.
#[test]
fn an_unconnected_pin_with_an_open_pad_on_the_board_stays_clean() {
    assert!(check(ONE_SCH, ONE_PCB_OPEN_PAD).is_clean());
}

/// The same pin named the KiCAD 6/7 way on the board. Comparing single-member
/// nets by *name* would report this; comparing them by *pin* does not.
#[test]
fn an_unconnected_pin_named_the_older_kicad_way_is_not_a_difference() {
    assert!(
        check(ONE_SCH, ONE_PCB_LEGACY_OPEN_PAD).is_clean(),
        "Net-(R1-Pad2) and unconnected-(R1-Pad2) are the same state"
    );
}

/// A `no_connect` marker is a decision, not a defect: the schematic has no net
/// there at all, and the board names the lone pad `unconnected-(…)`. Measured on
/// the KiCad 10 template corpus this pair is 6 boards' worth of pads.
#[test]
fn a_no_connect_pin_does_not_become_a_missing_pad() {
    let project = sch(NO_CONNECT_SCH);
    assert_eq!(
        project
            .components
            .iter()
            .find(|c| c.id == "R1")
            .expect("R1")
            .nets[1],
        "",
        "deck sanity: a no_connect pin keeps the empty net"
    );
    assert!(
        check(NO_CONNECT_SCH, NO_CONNECT_PCB).is_clean(),
        "a deliberate open pin is not a pad missing from the board"
    );
}

/// The reverse direction stays with the named nets: a pad pulled off an open
/// pin onto a real net is a difference, and it is the net that says so.
#[test]
fn a_pad_moved_from_open_onto_a_real_net_is_still_reported() {
    let board = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 1 "/in")))
)"#;
    let r = check(ONE_SCH, board);
    assert!(!r.is_clean(), "{r:?}");
    assert!(
        r.net_diff
            .iter()
            .any(|d| d.only_pcb.contains(&"R1.2".to_string())),
        "{r:?}"
    );
}

/// A single-member net with a *declared* name is not an open pin: KiCAD and
/// SchemKit both name it, so it is compared by name — that path must survive.
#[test]
fn a_labelled_single_pin_net_is_still_compared_by_name() {
    let sch_text = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 95 100) (xy 75 100)))
  (wire (pts (xy 105 100) (xy 125 100)))
  (label "in" (at 75 100 0))
  (label "spare" (at 125 100 0))
)"#;
    let missing = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in")))
)"#;
    let r = check(sch_text, missing);
    assert!(!r.is_clean(), "{r:?}");
    assert!(
        r.net_diff.iter().any(|d| d.net.contains("spare")),
        "a declared name is compared as a net, not as an open pin: {r:?}"
    );
    assert!(
        !r.net_diff
            .iter()
            .any(|d| d.net.contains("no pad on the board")),
        "the pad exists, it is just on no net: {r:?}"
    );
    let present = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "spare")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "spare")))
)"#;
    let clean = check(sch_text, present);
    assert!(clean.is_clean(), "{clean:?}");
}
