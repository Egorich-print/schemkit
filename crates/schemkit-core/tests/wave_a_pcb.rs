//! Wave A / WA-08: `parity` must stop reading KiCAD's `(attr …)` markers as
//! "part missing from the schematic".
//!
//! A footprint marked `board_only` / `exclude_from_pos_files` /
//! `exclude_from_bom` is a mechanical item by design (mounting hole, logo,
//! silkscreen): KiCAD places it on the board and never puts it on a schematic.
//! Before this fix every such footprint came out as `pcb-only` — on the 19
//! boards KiCad 10 ships as templates that was 32 of 32 reported differences.
//! They are now listed separately as `mechanical_skipped`, while a footprint
//! that carries no such marker and really has no schematic counterpart is
//! still reported.

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::pcb::{Pcb, parity, parse_kicad_pcb};

const SCH: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 105 100) (xy 135 100)))
  (label "in" (at 95 100 0))
  (label "mid" (at 120 100 0))
)"#;

const SCH_WITH_HOLE_SYMBOL: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Mechanical:MountingHole_Pad") (at 140 100 0)
    (property "Reference" "H1") (property "Value" "MountingHole_Pad")
    (pin "1" (at 135 100 180)))
  (wire (pts (xy 105 100) (xy 135 100)))
  (label "in" (at 95 100 0))
  (label "mid" (at 120 100 0))
)"#;

/// One board footprint: library id, reference, value, an `(attr …)` line and
/// a single pad on `/in` (empty net code -> the pad is not on any net).
fn fp(library: &str, reference: &str, value: &str, attr: &str, pad_net: &str) -> String {
    let net = if pad_net.is_empty() {
        String::new()
    } else {
        format!("(net 1 \"{pad_net}\")")
    };
    format!(
        "  (footprint \"{library}\" (layer \"F.Cu\") (at 10 10)\n    {attr}\n    (property \"Reference\" \"{reference}\") (property \"Value\" \"{value}\")\n    (pad \"1\" thru_hole circle (at 0 0) {net}))"
    )
}

fn board(footprints: &[String]) -> Pcb {
    let text = format!(
        "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"/in\")\n{}\n)\n",
        footprints.join("\n")
    );
    parse_kicad_pcb(&text).expect("synthetic board parses")
}

fn check(footprints: &[String]) -> schemkit_core::pcb::ParityReport {
    parity(
        &parse_kicad_sch(SCH).expect("synthetic schematic parses"),
        &board(footprints),
    )
}

/// A mechanical footprint must not *hide* a real part. `U1A` marked
/// `board_only` used to expand to its base `U1`, and that name then excused the
/// schematic's own `U1` from the comparison — the part vanished from the report
/// and `PARITY OK` still came back with exit 0. Multi-unit folding belongs to
/// matching a real board footprint, never to excusing a missing one.
#[test]
fn a_mechanical_unit_letter_does_not_hide_the_real_part_it_shares_a_base_with() {
    let sch = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:U") (at 160 100 0)
    (property "Reference" "U1") (property "Value" "OPA")
    (pin "1" (at 155 100 180)) (pin "2" (at 165 100 0)))
  (wire (pts (xy 105 100) (xy 135 100)))
  (label "in" (at 95 100 0))
  (label "mid" (at 120 100 0))
)"#;
    let pcb = board(&[
        fp("Resistor_SMD:R_0603", "R1", "1k", "(attr smd)", "/in"),
        fp(
            "Mechanical:MountingHole",
            "U1A",
            "MountingHole",
            "(attr board_only exclude_from_pos_files exclude_from_bom)",
            "",
        ),
    ]);
    let r = parity(&parse_kicad_sch(sch).expect("sheet parses"), &pcb);
    assert!(
        r.mechanical_skipped.iter().any(|m| m.contains("U1A")),
        "U1A is board furniture and must be listed as skipped: {:?}",
        r.mechanical_skipped
    );
    assert_eq!(
        r.schematic_only,
        vec!["U1".to_string()],
        "the real U1 is missing from the board and must be reported"
    );
    assert!(
        !r.is_clean(),
        "a part that is only in the schematic is not a clean match"
    );
    assert!(
        !r.pcb_only.iter().any(|m| m.contains("U1A")),
        "and the mechanical footprint stays out of the missing-from-schematic list"
    );
}

/// The headline regression: `(attr board_only …)` on a footprint is a
/// declaration, not a discrepancy.
#[test]
fn a_board_only_footprint_is_skipped_not_reported_as_pcb_only() {
    let pcb = board(&[fp(
        "MountingHole:MountingHole_2.7mm_M2.5",
        "MH1",
        "MountingHole",
        "(attr board_only exclude_from_pos_files exclude_from_bom)",
        "",
    )]);
    assert_eq!(
        pcb.footprints[0].attrs,
        vec!["board_only", "exclude_from_pos_files", "exclude_from_bom"]
    );
    let report = parity(&parse_kicad_sch(SCH).unwrap(), &pcb);
    assert!(
        report.pcb_only.is_empty(),
        "a board_only footprint has no schematic by design: {:?}",
        report.pcb_only
    );
    // ...and it is reported, not hidden.
    assert_eq!(report.mechanical_skipped.len(), 1, "{report:?}");
    let skipped = &report.mechanical_skipped[0];
    assert!(skipped.contains("MH1"), "{skipped}");
    assert!(
        skipped.contains("MountingHole:MountingHole_2.7mm_M2.5"),
        "the library id is what tells a mounting hole from a missing part: {skipped}"
    );
    assert!(skipped.contains("board_only"), "{skipped}");
}

/// The other two markers KiCAD puts on mechanical footprints must behave the
/// same way; `smd`/`through_hole`/`virtual` say how a part is built and must
/// not silence anything.
#[test]
fn every_non_schematic_marker_skips_and_build_markers_do_not() {
    for attr in [
        "(attr board_only)",
        "(attr exclude_from_pos_files)",
        "(attr exclude_from_bom)",
        "(attr board_only exclude_from_pos_files exclude_from_bom allow_missing_courtyard)",
    ] {
        let report = check(&[fp(
            "MountingHole:MountingHole_3.2mm_M3",
            "MH1",
            "MH",
            attr,
            "",
        )]);
        assert!(
            report.pcb_only.is_empty(),
            "{attr}: a marked footprint is not a discrepancy, got {:?}",
            report.pcb_only
        );
        assert_eq!(report.mechanical_skipped.len(), 1, "{attr}: {report:?}");
    }
    for attr in [
        "(attr through_hole)",
        "(attr smd)",
        "(attr smd allow_soldermask_bridges)",
        "(attr virtual)",
        "",
    ] {
        let report = check(&[fp("Resistor_SMD:R_0402", "R9", "1k", attr, "/in")]);
        assert_eq!(
            report.pcb_only,
            vec!["R9".to_string()],
            "{attr}: a real part missing from the schematic must still be reported"
        );
        assert!(report.mechanical_skipped.is_empty(), "{attr}: {report:?}");
    }
}

/// The complement of the fix: an unmarked footprint without a schematic
/// counterpart is a genuine difference and stays visible.
#[test]
fn an_unmarked_footprint_without_a_schematic_pair_is_still_pcb_only() {
    let report = check(&[
        fp(
            "MountingHole:MountingHole_2.7mm_M2.5",
            "MH1",
            "MountingHole",
            "(attr board_only exclude_from_pos_files exclude_from_bom)",
            "",
        ),
        fp(
            "Connector_PinHeader:PinHeader_1x02",
            "J9",
            "Conn",
            "(attr through_hole)",
            "/in",
        ),
    ]);
    assert_eq!(report.pcb_only, vec!["J9".to_string()], "{report:?}");
    assert_eq!(report.mechanical_skipped.len(), 1, "{report:?}");
}

/// `exclude_from_pos_files` alone (KiCAD's `MountingHole_3mm_Pad`) is used on
/// boards where the hole *does* have a schematic symbol. Such a pair must stay
/// clean: no `schematic_only`, and no net difference from the skipped pad —
/// including when the hole pads a net that exists only on the board.
#[test]
fn a_marked_footprint_that_also_has_a_schematic_pair_stays_clean() {
    let project = parse_kicad_sch(SCH_WITH_HOLE_SYMBOL).unwrap();
    let paired = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "/mid")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at 0 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 1 0) (net 2 "/mid")))
  (footprint "MountingHole:MountingHole_3mm_Pad" (layer "F.Cu") (at 20 10)
    (attr exclude_from_pos_files)
    (property "Reference" "H1") (property "Value" "MountingHole_Pad")
    (pad "1" thru_hole circle (at 0 0) (net 2 "/mid")))
)
"#;
    let report = parity(&project, &parse_kicad_pcb(paired).unwrap());
    assert!(
        report.schematic_only.is_empty(),
        "the pair must not turn into a schematic-only difference: {:?}",
        report.schematic_only
    );
    assert!(report.net_diff.is_empty(), "{report:?}");
    assert!(report.is_clean(), "{report:?}");
    // H1 carries a schematic symbol, so it is that hole's board home and is
    // *compared* rather than skipped — it no longer belongs in the list of
    // footprints that took no part. The list is for footprints no symbol
    // claims; see `a_dnp_marked_part_is_still_compared_against_its_schematic`
    // in `wave_b_parity.rs` for the half of this rule that was wrong until the
    // Wave-B review: before, being claimed meant being excused, and a real
    // value mismatch hid behind `PARITY OK`.
    assert!(
        !report.mechanical_skipped.iter().any(|m| m.contains("H1")),
        "a claimed footprint is compared, not skipped: {report:?}"
    );

    let spare_net = paired
        .replace(
            r#"(pad "1" thru_hole circle (at 0 0) (net 2 "/mid"))"#,
            r#"(pad "1" thru_hole circle (at 0 0) (net 3 "/spare"))"#,
        )
        .replace(
            "  (net 2 \"/mid\")",
            "  (net 2 \"/mid\")\n  (net 3 \"/spare\")",
        );
    // The pad moved to a net that exists only on the board. Under the old rule
    // the hole was excused from the comparison by its marking, so this deck came
    // out clean while the schematic said `H1.1` sits on `mid` and the board said
    // `/spare` — a real connectivity difference, hidden. A hole with a symbol is
    // that hole's home, so its pad is compared like any other and the difference
    // is named.
    let report = parity(&project, &parse_kicad_pcb(&spare_net).unwrap());
    assert!(
        !report.is_clean(),
        "the schematic's `mid` holds H1.1 and the board's does not: {report:?}"
    );
    assert!(
        report
            .net_diff
            .iter()
            .any(|d| d.net == "mid" && d.only_schematic.iter().any(|p| p == "H1.1")),
        "the pin that is only on the schematic must be named: {report:?}"
    );
    assert!(
        report.net_diff.iter().any(|d| d.net == "spare"),
        "and so must the net that is only on the board: {report:?}"
    );
}
