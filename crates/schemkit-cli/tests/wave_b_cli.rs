//! Wave B of `docs/PLAN-next-mission.md`, CLI zone — the seams between the core
//! work and the user.
//!
//! Two of these are my own backlog rows, five are seams where another agent had
//! already fixed the core and the CLI still showed the old behaviour. Each test
//! drives the real binary (`CARGO_BIN_EXE_schemkit`), because the defect in every
//! one of them is the *exit code* and what lands on stderr — neither is visible
//! from a unit test of a helper function.
//!
//! * **WB-08** (04-A3) — connectivity queries answered `V=?` for every net and
//!   exited **0** on exactly the decks the full path refuses, so the solver's
//!   own diagnosis (the net it could not solve) never reached the user.
//! * **WB-11** (03-A9/A10/A15) — a KiCAD schematic under a junk name went to
//!   the SPICE parser; a legacy Eeschema ≤ 5 sheet got a message about the
//!   wrong document; an empty file loaded as an empty netlist with exit 0.
//! * **WB-01** (03-A7) — the core compares footprint assignment; the CLI called
//!   the API that cannot, and printed `PARITY OK` for a design whose every
//!   package had been replaced.
//! * **WB-03** (02:O-08) — `--netlist-out` wrote a flat component list.
//! * **WB-05** (01:O-05, 01:D-03) — `TransientResult::warnings` existed and was
//!   dropped on the floor, so an impossible trajectory printed with no word.
//! * **WB-07** (04-A2/A6/A9/B1/B2) — `--meas-json` sat below `exit(1)` and so
//!   never existed for a failed run; the PSD verdict was re-derived in the CLI
//!   and called a colour on a band one tone owned.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

/// One temp directory per test, named after it, so a failure leaves its inputs
/// on disk next to the assertion that tripped over them.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("schemkit-cli-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Self(dir)
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, contents).expect("fixture written");
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Kept on failure so the deck can be read back.
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_schemkit"))
        .args(args)
        .output()
        .expect("the CLI must be runnable")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("the CLI must exit, not signal")
}

fn read_json(path: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{} must exist: {e}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{} must be valid JSON: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Decks
// ---------------------------------------------------------------------------

/// 04-A3's deck: `out` carries only the current source's terminal, so nothing
/// can carry the 1 mA it pushes in. 04-01 made the full path refuse this with
/// the name of the net; the query path used to swallow the very same refusal.
const GMIN_DECK: &str = "* a current source with no return path\n\
Vmain in 0 DC 12\n\
R1 in mid 1k\n\
R2 mid 0 1k\n\
I1 out 0 DC 1m\n\
.end\n";

/// 12 lines, eight directives and a subcircuit (02:O-08 / decision 02:Q-06):
/// a deck that must survive `--netlist-out` with its analyses intact.
const ROUND_TRIP_DECK: &str = "* wave-b round trip\n\
.title wb\n\
.global vdd\n\
.param rl=2k\n\
.width out=132\n\
.plot tran v(out)\n\
V1 in 0 DC 1\n\
X1 in mid amp\n\
R2 mid out rl\n\
.tran 1u 10u\n\
.meas tran vmax MAX V(out)\n\
.op\n\
.end\n\
.subckt amp a b\n\
R1 a b 1k\n\
.ends\n";

/// A base pulse deep into saturation with `TR = 1 ns` (01:O-05). The
/// collector is dragged 0.81 V below the emitter through a 1 kOhm resistor to
/// `+5 V`: a charge the circuit cannot supply. The run is `Ok` — decision
/// 01:D-03 reports the model limit and returns the trajectory anyway — so the
/// only place the limit can be told to the user is the CLI.
const SATURATED_TRANSIT_DECK: &str = "VCC cc 0 DC 5\n\
VBB bb 0 PULSE(0.85 0 1n 0.1n 0.1n 8n 20n)\n\
RC cc c 1k\n\
Q1 c bb 0 QM\n\
.model QM NPN(IS=1e-14 BF=200 BR=2 VAF=100 TR=1n)\n\
.tran 0.5n 10n\n";

/// A `.meas` that cannot fire (`V(out)=99` is never crossed) next to one that
/// can. The failing one has to reach the JSON with its reason.
const FAILED_MEASUREMENT_DECK: &str = "V1 in 0 DC 1 AC 1\n\
R1 in out 1k\n\
R2 out 0 1k\n\
C1 out 0 100n\n\
.tran 1u 1m\n\
.ac 1 1Meg 20\n\
.meas tran never WHEN V(out)=99 RISE\n\
.meas ac x AVG V(out)\n";

/// One `.meas` line the parser refuses: the failure belongs to the whole set,
/// so no row can carry it — only the document's `error` can.
const UNPARSABLE_MEASUREMENT_DECK: &str = "V1 in 0 DC 1\n\
R1 in out 1k\n\
R2 out 0 1k\n\
.tran 1u 1m\n\
.meas tran a NOSUCHSTAT V(out)\n";

/// A pure 1 kHz sine on a divider: the fit band owns one line, so no noise
/// colour follows from its slope (04-D5/B).
const TONE_DECK: &str = "V1 in 0 SINE(0 1 1k 0 0 0)\n\
R1 in out 1k\n\
R2 out 0 1k\n\
.tran 2u 50m\n";

/// Eeschema v4 text format — a legacy sheet, which `.sch` deliberately accepts.
const LEGACY_SCH: &str = "EESchema Schematic File Version 4\n\
LIBS:power\n\
EELAYER 29 0\n\
$Descr A4 11693 8268\n\
$Comp\n\
L Device:R R1\n\
U 1 1 5F0A1B2C\n\
P 3300 2200\n\
F 0 \"R1\" H 3363 2172 50  0000 L CNN\n\
$EndComp\n\
Wire Wire Line\n\
\t3355 2200 3555 2200\n\
$EndWire\n\
$EndSCHEMATC\n";

/// A real schematic whose symbols carry a `Footprint` property: `R1`/`R2` are
/// `R_0402`, `R3` has none.
const FOOTPRINT_SHEET: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 100 140 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 140 180)) (pin "2" (at 105 140 0)))
  (symbol (lib_id "Device:R") (at 100 180 0)
    (property "Reference" "R3") (property "Value" "1k") (property "Footprint" "")
    (pin "1" (at 95 180 180)) (pin "2" (at 105 180 0)))
  (wire (pts (xy 95 100) (xy 95 180)))
  (wire (pts (xy 105 100) (xy 105 180)))
  (label "in" (at 95 140 0))
  (label "0" (at 105 140 0))
)
"#;

/// The same board with every package replaced by `R_0603`, one footprint that
/// carries no `Reference` at all, and a second footprint under `R3`'s reference.
const FOOTPRINT_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "GND")
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 20 10)
    (attr smd)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 40 10)
    (attr smd)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Capacitor_SMD:C_0603" (layer "F.Cu") (at 50 50)
    (attr smd)
    (property "Value" "100n")
    (pad "1" smd roundrect (at -0.5 0) (net 0 ""))
    (pad "2" smd roundrect (at 0.5 0) (net 0 "")))
)
"#;

/// The board for [`FOOTPRINT_SHEET`] with the *same* three packages, no
/// duplicate and no reference-less footprint: the comparison must stay clean.
const FOOTPRINT_BOARD_CLEAN: &str = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "GND")
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 10 10)
    (attr smd)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 20 10)
    (attr smd)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 30 10)
    (attr smd)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "GND")))
)
"#;

/// The sheet of [`FOOTPRINT_BOARD_CLEAN`]'s board: `R_0603` everywhere, so
/// nothing about the footprint assignment differs.
const FOOTPRINT_SHEET_CLEAN: &str = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0603")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 100 140 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0603")
    (pin "1" (at 95 140 180)) (pin "2" (at 105 140 0)))
  (symbol (lib_id "Device:R") (at 100 180 0)
    (property "Reference" "R3") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0603")
    (pin "1" (at 95 180 180)) (pin "2" (at 105 180 0)))
  (wire (pts (xy 95 100) (xy 95 180)))
  (wire (pts (xy 105 100) (xy 105 180)))
  (label "in" (at 95 140 0))
  (label "0" (at 105 140 0))
)
"#;

// ---------------------------------------------------------------------------
// WB-08 / 04-A3 — a connectivity query must not swallow the DC failure
// ---------------------------------------------------------------------------

#[test]
fn a_connectivity_query_names_the_net_it_could_not_solve() {
    let scratch = Scratch::new("wb08-nets");
    let deck = scratch.write("gmin.cir", GMIN_DECK);

    // The full path refuses this deck and names the net. That refusal is the
    // wording the query path has to keep.
    let sim = run(&[deck.to_str().unwrap()]);
    let sim_err = stderr(&sim);
    assert_eq!(code(&sim), 1, "the full path must still fail: {sim_err}");
    assert!(
        sim_err.contains("DC solve failed") && sim_err.contains("out"),
        "the full path must name the net: {sim_err}"
    );

    for args in [
        ["--nets"].as_slice(),
        ["--inspect"].as_slice(),
        ["--net", "out"].as_slice(),
        ["--part", "I1"].as_slice(),
        ["--find", "R1"].as_slice(),
    ] {
        let mut argv = vec![deck.to_str().unwrap()];
        argv.extend_from_slice(args);
        let out = run(&argv);
        let asked = args.join(" ");
        assert_ne!(
            code(&out),
            0,
            "{asked} must not exit 0 on a deck the solver refuses\nstdout: {}\nstderr: {}",
            stdout(&out),
            stderr(&out)
        );
        let err = stderr(&out);
        assert!(
            err.contains("DC solve failed"),
            "{asked} must print the reason, got: {err:?}"
        );
        assert!(
            err.contains("out"),
            "{asked} must name the net that has no DC path, got: {err:?}"
        );
    }
}

#[test]
fn the_inspect_document_carries_the_reason_beside_the_missing_voltages() {
    let scratch = Scratch::new("wb08-json");
    let deck = scratch.write("gmin.cir", GMIN_DECK);
    let out = run(&[deck.to_str().unwrap(), "--inspect"]);
    assert_ne!(code(&out), 0, "a failed DC solve must not exit 0");

    let doc: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("valid JSON");
    let reason = doc["dc_error"]
        .as_str()
        .expect("dc_error must carry the reason, not null");
    assert!(reason.contains("out"), "{reason}");
    // The structural answer is still there — that is what the query is for —
    // but nothing pretends a voltage was measured.
    assert!(
        doc["nets"]
            .as_array()
            .expect("nets")
            .iter()
            .all(|net| net["voltage"].is_null()),
        "voltages must be null, not invented"
    );
    assert!(doc["components"].as_array().is_some_and(|c| !c.is_empty()));
}

#[test]
fn a_query_on_a_solvable_deck_still_succeeds() {
    // The other half of WB-08: a query that *can* solve must stay a clean exit
    // 0, or the fix would be "fail loudly always" and the flags would be
    // useless.
    let scratch = Scratch::new("wb08-clean");
    let deck = scratch.write("rc.cir", "V1 in 0 DC 5\nR1 in out 1k\nR2 out 0 1k\n.end\n");
    for flag in ["--nets", "--inspect"] {
        let out = run(&[deck.to_str().unwrap(), flag]);
        assert_eq!(code(&out), 0, "{flag}: {}", stderr(&out));
        assert!(
            !stderr(&out).contains("DC solve failed"),
            "{flag} must not invent a failure: {}",
            stderr(&out)
        );
    }
    let nets = run(&[deck.to_str().unwrap(), "--nets"]);
    assert!(
        stdout(&nets).contains("V=5.0000"),
        "the voltages must still be printed: {}",
        stdout(&nets)
    );
    let doc: serde_json::Value =
        serde_json::from_str(&stdout(&run(&[deck.to_str().unwrap(), "--inspect"]))).unwrap();
    assert!(doc["dc_error"].is_null(), "a solved deck has no dc_error");
}

// ---------------------------------------------------------------------------
// WB-11 / 03-A9 — a KiCAD document under the wrong name
// ---------------------------------------------------------------------------

#[test]
fn a_kicad_schematic_under_a_junk_name_is_named_instead_of_parsed_as_spice() {
    let scratch = Scratch::new("wb11-bak");
    // The same sheet under the three names a working directory collects.
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../demos/rc_imported.kicad_sch")
        .canonicalize()
        .expect("the demo sheet");
    let sheet = std::fs::read_to_string(&source).expect("demo sheet readable");
    for name in [
        "design.kicad_sch.bak",
        "design.kicad_sch.orig",
        "design",
        "design~",
    ] {
        let path = scratch.write(name, &sheet);
        for flag in ["--inspect", "--nets"] {
            let out = run(&[path.to_str().unwrap(), flag]);
            assert_ne!(code(&out), 0, "{name} {flag} must not exit 0");
            let err = stderr(&out);
            assert!(
                err.contains("kicad_sch"),
                "{name} {flag} must say the file is KiCad: {err:?}"
            );
            assert!(
                err.contains("SPICE") || err.contains("rename"),
                "{name} {flag} must say what to do: {err:?}"
            );
            // The defect was a SPICE syntax complaint about a non-SPICE file.
            assert!(
                !err.contains("unknown component"),
                "{name} {flag} must not blame SPICE syntax: {err:?}"
            );
        }
    }
}

#[test]
fn a_kicad_board_under_a_wrong_name_points_at_the_parity_command() {
    let scratch = Scratch::new("wb11-pcb");
    let board = scratch.write(
        "board.txt",
        "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n)\n",
    );
    let out = run(&[board.to_str().unwrap(), "--inspect"]);
    assert_ne!(code(&out), 0, "a board is not a schematic");
    let err = stderr(&out);
    assert!(err.contains("kicad_pcb"), "{err:?}");
    assert!(
        err.contains("parity"),
        "must name the command that reads it: {err:?}"
    );
}

#[test]
fn a_spice_deck_is_still_read_as_spice() {
    // The sniff must not swallow the ordinary case: a deck that starts with `(`
    // for a comment-free first line but has no KiCad root stays a deck.
    let scratch = Scratch::new("wb11-spice");
    let deck = scratch.write("rc.cir", "V1 in 0 DC 5\nR1 in 0 1k\n.end\n");
    let out = run(&[deck.to_str().unwrap(), "--inspect"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
}

// ---------------------------------------------------------------------------
// WB-11 / 03-A10 — a legacy Eeschema ≤ 5 sheet
// ---------------------------------------------------------------------------

#[test]
fn a_legacy_eeschema_sheet_says_how_to_convert() {
    let scratch = Scratch::new("wb11-legacy");
    let legacy = scratch.write("old.sch", LEGACY_SCH);
    for flag in ["--inspect", "--nets"] {
        let out = run(&[legacy.to_str().unwrap(), flag]);
        assert_ne!(code(&out), 0, "{flag} must not exit 0");
        let err = stderr(&out);
        assert!(
            err.contains("legacy") && err.contains("Eeschema"),
            "{flag} must recognise the format: {err:?}"
        );
        assert!(
            err.contains("kicad-cli sch upgrade"),
            "{flag} must name the way out: {err:?}"
        );
        assert!(
            !err.contains("expected one kicad_sch root"),
            "{flag} must not answer about the wrong document: {err:?}"
        );
    }
    // And the same sheet through the full path, which imports it too.
    let out = run(&[legacy.to_str().unwrap()]);
    assert_ne!(code(&out), 0);
    assert!(stderr(&out).contains("legacy"), "{}", stderr(&out));
}

#[test]
fn a_modern_sheet_under_a_dot_sch_name_still_imports() {
    // `.sch` is an accepted input name for a KiCAD 6+ document (audit D-13); the
    // legacy message must not swallow it.
    let scratch = Scratch::new("wb11-modern-sch");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../demos/rc_imported.kicad_sch")
        .canonicalize()
        .expect("the demo sheet");
    let sheet = std::fs::read_to_string(&source).expect("demo sheet readable");
    let path = scratch.write("modern.sch", &sheet);
    let out = run(&[path.to_str().unwrap(), "--inspect"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("\"components\""),
        "the sheet must actually be imported"
    );
}

// ---------------------------------------------------------------------------
// WB-11 / 03-A15 — an empty input
// ---------------------------------------------------------------------------

#[test]
fn an_empty_file_is_an_error_and_not_an_empty_circuit() {
    let scratch = Scratch::new("wb11-empty");
    for name in ["empty.cir", "empty.kicad_sch", "empty.sch", "blank.cir"] {
        let body = if name.starts_with("blank") {
            "\n\n   \n"
        } else {
            ""
        };
        let path = scratch.write(name, body);
        for flag in ["--inspect", "--nets"] {
            let out = run(&[path.to_str().unwrap(), flag]);
            assert_eq!(code(&out), 1, "{name} {flag} must exit 1");
            assert!(
                stderr(&out).contains("file is empty"),
                "{name} {flag}: {:?}",
                stderr(&out)
            );
        }
    }
    // `/dev/null` is the same thing, and it is not a special case any more.
    let dev_null = run(&["/dev/null", "--inspect"]);
    assert_eq!(code(&dev_null), 1, "{}", stderr(&dev_null));
    assert!(stderr(&dev_null).contains("file is empty"));
}

#[test]
fn an_empty_sheet_is_refused_by_the_parity_command_too() {
    let scratch = Scratch::new("wb11-empty-parity");
    let sheet = scratch.write("empty.kicad_sch", "");
    let board = scratch.write("empty.kicad_pcb", "");
    let out = run(&["parity", sheet.to_str().unwrap(), board.to_str().unwrap()]);
    assert_ne!(code(&out), 0, "an empty sheet is not a comparison");
    assert!(stderr(&out).contains("file is empty"), "{:?}", stderr(&out));
}

#[test]
fn a_deck_with_no_components_says_so_instead_of_reporting_an_empty_circuit() {
    // The boundary of 03-A15. An empty *file* is caught by the reader; text that
    // parses to a circuit with nothing in it is the solver's business, and it
    // names the reason. What must not happen is `{"components": []}` with
    // exit 0 — which is what a comment-only deck used to answer.
    let scratch = Scratch::new("wb11-comments");
    let deck = scratch.write("comment.cir", "* nothing but a comment\n");
    for flag in ["--inspect", "--nets"] {
        let out = run(&[deck.to_str().unwrap(), flag]);
        assert_ne!(code(&out), 0, "{flag} must not exit 0");
        let err = stderr(&out);
        assert!(
            err.contains("no components"),
            "{flag} must say the deck is empty of parts: {err:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// WB-01 seam — the CLI must call the comparison that reads the footprint
// ---------------------------------------------------------------------------

#[test]
fn parity_names_a_package_the_board_places_differently() {
    let scratch = Scratch::new("wb01-parity");
    let sheet = scratch.write("s.kicad_sch", FOOTPRINT_SHEET);
    let board = scratch.write("b.kicad_pcb", FOOTPRINT_BOARD);
    let json = scratch.path("parity.json");

    let out = run(&[
        "parity",
        sheet.to_str().unwrap(),
        board.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ]);
    let text = stdout(&out);
    assert_eq!(code(&out), 1, "differences must exit 1: {text}");
    assert!(
        !text.contains("PARITY OK"),
        "a design whose packages were replaced is not OK: {text}"
    );
    // The swap itself: two parts, named with both library ids.
    assert!(
        text.contains("R1")
            && text.contains("Resistor_SMD:R_0402")
            && text.contains("Resistor_SMD:R_0603"),
        "the swapped package must be named: {text}"
    );
    assert!(text.contains("footprint mismatch"), "{text}");
    // The part the schematic assigns no package to, the duplicate reference and
    // the footprint with no Reference: all three were computed by the core and
    // dropped by the CLI.
    assert!(text.contains("footprint not assigned"), "{text}");
    assert!(text.contains("duplicate board reference"), "{text}");
    assert!(text.contains("without a Reference"), "{text}");

    let doc = read_json(&json);
    assert_eq!(doc["clean"], false, "{doc}");
    let mismatch = doc["footprint_mismatch"].as_array().expect("key");
    assert!(
        mismatch.iter().any(|m| m["ref"] == "R1"
            && m["schematic"] == "Resistor_SMD:R_0402"
            && m["pcb"] == "Resistor_SMD:R_0603"),
        "{doc}"
    );
    for key in [
        "footprint_unassigned",
        "duplicate_board_reference",
        "unnamed_footprints",
    ] {
        assert!(
            doc[key].as_array().is_some_and(|a| !a.is_empty()),
            "{key} must be in the document and non-empty: {doc}"
        );
    }
}

#[test]
fn parity_is_still_clean_when_the_two_sides_place_the_same_packages() {
    // The other half: adding the comparison must not turn every board red.
    let scratch = Scratch::new("wb01-parity-clean");
    let sheet = scratch.write("s.kicad_sch", FOOTPRINT_SHEET_CLEAN);
    let board = scratch.write("b.kicad_pcb", FOOTPRINT_BOARD_CLEAN);
    let json = scratch.path("parity.json");
    let out = run(&[
        "parity",
        sheet.to_str().unwrap(),
        board.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    assert!(
        stdout(&out).contains("PARITY OK"),
        "identical parts must stay clean: {}",
        stdout(&out)
    );
    let doc = read_json(&json);
    assert_eq!(doc["clean"], true, "{doc}");
    assert!(
        doc["footprint_mismatch"]
            .as_array()
            .expect("key")
            .is_empty()
    );
    assert!(
        doc["footprint_unassigned"]
            .as_array()
            .expect("key")
            .is_empty()
    );
    assert!(
        doc["duplicate_board_reference"]
            .as_array()
            .expect("key")
            .is_empty()
    );
    assert!(
        doc["unnamed_footprints"]
            .as_array()
            .expect("key")
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// WB-03 seam — `--netlist-out` writes the deck
// ---------------------------------------------------------------------------

#[test]
fn netlist_out_writes_the_deck_and_not_a_flat_component_list() {
    let scratch = Scratch::new("wb03-netlist-out");
    let deck = scratch.write("wb.cir", ROUND_TRIP_DECK);
    let written = scratch.path("wb_out.cir");
    let out = run(&[
        deck.to_str().unwrap(),
        "--netlist-out",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let text = std::fs::read_to_string(&written).expect("written");
    for directive in [
        ".title", ".global", ".param", ".width", ".plot", ".tran", ".meas", ".op", ".subckt",
    ] {
        assert!(
            text.contains(directive),
            "{directive} must survive --netlist-out:\n{text}"
        );
    }
    assert!(
        text.contains("X1 in mid amp"),
        "the hierarchy must survive:\n{text}"
    );
    assert!(
        text.contains("* wave-b round trip"),
        "the comment must survive (decision: no losses):\n{text}"
    );

    // And what was written must load back into the very same circuit.
    let again = scratch.path("wb_again.cir");
    let out = run(&[
        written.to_str().unwrap(),
        "--netlist-out",
        again.to_str().unwrap(),
    ]);
    assert_eq!(
        code(&out),
        0,
        "the written deck must load: {}",
        stderr(&out)
    );
    assert_eq!(
        std::fs::read_to_string(&again).expect("second write"),
        text,
        "the round trip must be stable"
    );
}

#[test]
fn netlist_out_of_a_sheet_has_no_deck_and_says_so_by_writing_components() {
    // A KiCAD sheet has no deck behind it, so the component form is all there
    // is — the test is that this does not pretend otherwise and does not fail.
    let scratch = Scratch::new("wb03-sheet-out");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../demos/rc_imported.kicad_sch")
        .canonicalize()
        .expect("the demo sheet");
    let sheet = scratch.write("rc.kicad_sch", &std::fs::read_to_string(&source).unwrap());
    let written = scratch.path("rc_out.cir");
    let out = run(&[
        sheet.to_str().unwrap(),
        "--netlist-out",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = std::fs::read_to_string(&written).expect("written");
    assert!(!text.trim().is_empty(), "something must be written");
}

// ---------------------------------------------------------------------------
// WB-05 seam — the transient's own warnings reach the user
// ---------------------------------------------------------------------------

#[test]
fn a_transient_model_limit_is_printed_with_the_trajectory_it_belongs_to() {
    let scratch = Scratch::new("wb05-saturation");
    let deck = scratch.write("sat.cir", SATURATED_TRANSIT_DECK);
    let csv = scratch.path("sat.csv");
    let out = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "0.5n",
        "10n",
        "--csv",
        csv.to_str().unwrap(),
    ]);
    let err = stderr(&out);
    assert_eq!(
        code(&out),
        0,
        "decision 01:D-03 reports, it does not refuse"
    );
    assert!(
        err.contains("Q1"),
        "the limit must name the device: {err:?}"
    );
    assert!(
        err.contains("TR = 1e-9"),
        "the limit must quote the parameter: {err:?}"
    );

    // The trajectory really is unphysical — which is why the word is needed.
    let table = std::fs::read_to_string(&csv).expect("CSV written");
    let lowest = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut cells = line.split(',');
            cells.next()?;
            cells.next()?; // time
            cells.next()?; // V(cc)
            cells.next()?.parse::<f64>().ok()
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        lowest < -0.1,
        "the collector is dragged below ground ({lowest} V), so the run needs the word"
    );
}

// ---------------------------------------------------------------------------
// WB-07 seams — `--meas-json` exists for a failed run, and the PSD verdict is
// measured rather than guessed
// ---------------------------------------------------------------------------

#[test]
fn the_measurement_document_is_written_even_when_the_run_failed() {
    let scratch = Scratch::new("wb07-meas-json");
    let deck = scratch.write("m.cir", FAILED_MEASUREMENT_DECK);
    let json = scratch.path("m.json");
    let out = run(&[
        deck.to_str().unwrap(),
        "--meas-json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 1, "a failed measurement is still a failed run");

    let doc = read_json(&json);
    assert_eq!(doc["failed"], 1, "{doc}");
    assert!(doc["error"].is_null(), "no set-wide failure: {doc}");
    let rows = doc["measurements"].as_array().expect("measurements");
    let never = rows
        .iter()
        .find(|row| row["name"] == "never")
        .expect("the failed measurement must be in the document");
    assert_eq!(never["ok"], false, "{never}");
    assert_eq!(never["value"], "no response", "{never}");
    assert!(
        never["error"].as_str().is_some_and(|e| e.contains("99")),
        "the reason must be in the document, not only on stderr: {never}"
    );
    // The one that worked keeps a number.
    let ok = rows
        .iter()
        .find(|row| row["name"] == "x")
        .expect("the successful measurement must be there too");
    assert_eq!(ok["ok"], true, "{ok}");
    assert!(ok["value"].as_f64().is_some(), "{ok}");
    assert!(ok["error"].is_null(), "{ok}");
    for key in ["name", "value", "unit", "ok", "error"] {
        assert!(never.get(key).is_some(), "{key} must be present: {never}");
    }
}

#[test]
fn the_measurement_document_carries_a_failure_of_the_whole_set() {
    let scratch = Scratch::new("wb07-meas-parse");
    let deck = scratch.write("m.cir", UNPARSABLE_MEASUREMENT_DECK);
    let json = scratch.path("m.json");
    let out = run(&[
        deck.to_str().unwrap(),
        "--meas-json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 1, "{}", stderr(&out));
    let doc = read_json(&json);
    let error = doc["error"]
        .as_str()
        .expect("the top-level error must live");
    assert!(
        error.contains("NOSUCHSTAT"),
        "the document must name the offending form: {error}"
    );
    assert_eq!(
        doc["failed"], 0,
        "no row exists, so nothing failed as a row"
    );
}

#[test]
fn a_tone_in_the_fit_band_is_named_by_its_peak_and_not_by_a_colour() {
    let scratch = Scratch::new("wb07-tone");
    let deck = scratch.write("tone.cir", TONE_DECK);
    let json = scratch.path("tone.json");
    // No `--headless` here any more. It used to be needed to keep the transient
    // table out of the way, but it also suppressed the `== PSD of ==` block while
    // still printing the verdict into `--meas-json`; decision 04-D2/B then made
    // `--headless` suppress the block outright, so the check that belongs here is
    // on the plain run and `--headless` has its own test
    // (`headless_prints_no_tables_but_still_exports_every_number`).
    let out = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "2u",
        "50m",
        "--psd",
        "out",
        "--psd-band",
        "400",
        "2000",
        "--meas-json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    for colour in ["white", "pink", "red/brown"] {
        assert!(
            !text.contains(colour),
            "a band one tone owns has no noise colour, but it read '{colour}':\n{text}"
        );
    }
    assert!(
        text.contains("tone-in-band"),
        "the verdict must be the measured one:\n{text}"
    );
    assert!(
        text.contains("above the band mean"),
        "the measurement behind the verdict must be printed:\n{text}"
    );

    let doc = read_json(&json);
    assert_eq!(doc["psd"]["character"], "tone-in-band", "{doc}");
    assert_eq!(doc["psd"]["warning"], "tone-in-band", "{doc}");
    let above = doc["psd"]["in_band_peak_db_above_mean"]
        .as_f64()
        .expect("the peak must be machine-readable");
    assert!(
        above > 12.0,
        "the tone must stand above the band mean by more than the 12 dB criterion: {above}"
    );
}

#[test]
fn the_step_response_that_used_to_be_called_red_brown_is_not_any_more() {
    // D-27, from PROJECT_STATE.md: a band 19.8 dB below the peak with a
    // −68 dB/decade fit used to be given a confident colour. Whatever it is
    // called now, a colour is only allowed on a fit the core calls clean.
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/v_r_c_gnd.cir");
    let deck = demo
        .canonicalize()
        .expect("the demo deck from PROJECT_STATE.md D-27");
    let scratch = Scratch::new("wb07-d27");
    let json = scratch.path("d27.json");
    let out = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "10u",
        "20m",
        "--headless",
        "--psd",
        "mid",
        "--psd-band",
        "10",
        "5000",
        "--meas-json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let doc = read_json(&json);
    let character = doc["psd"]["character"].as_str().expect("character");
    let slope = doc["psd"]["slope_db_per_decade"].as_f64().expect("slope");
    assert!(
        slope < -13.0,
        "the deck must still be the steep one, or this test proves nothing: {slope}"
    );
    assert_ne!(
        character,
        "red/brown",
        "a −68 dB/decade fit is not a statement about the signal:\n{}",
        stdout(&out)
    );
}
