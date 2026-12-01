//! Wave C of `docs/PLAN-next-mission.md`, CLI zone — WC-04, "CLI/UI leftovers,
//! packaged", plus the four seams the other three wave-C agents asked for.
//!
//! Everything here drives the real binary (`CARGO_BIN_EXE_schemkit`), because
//! what each of these rows is about is the **exit code** and what lands on
//! stdout/stderr — neither is reachable from a unit test of a helper.
//!
//! * **04-A10** — a flag that cannot fire (`--uic` with no transient,
//!   `--psd-band` with no `--psd`) used to be accepted with **exit 0**; a valued
//!   flag given twice used to let the last value win in silence.
//! * **04-A11** (decision 04-D2/B) — `--headless` called itself a "banner
//!   suppression" and then printed `== Measurements ==` and `== PSD of ==`.
//! * **04-B5** — an AC plot was linear `|V|` only, so a filter's whole roll-off
//!   was one pixel wide at the bottom.
//! * **04-B6** — `--json` lost every source current; `I(V1)` existed only in the
//!   human output.
//! * **04-B7** — `--csv`/`--plot` wrote one analysis per file and dropped the
//!   other with a note.
//! * **04-B8** — no `--version`, and `-` (stdin) was a usage error.
//! * **04-B14/B16** — the PSD print compared the band mean against the strongest
//!   bin of the *whole record* while reading as a level in the band, and the
//!   default band was undocumented.
//! * **04-B15** — two JSON contracts written out by hand in two files.
//! * **04-A12** — `build_json` indexed into a report it had not validated.
//!
//! Seams asked for by the other agents of wave C:
//! 1. `ParityReport.schematic_incomplete` / `board_unmodelled` never printed.
//! 2. `.ac dec/oct/lin` died with `exit 2`, and `--netlist-out` wrote no file.
//! 3. `--netlist-out` must write `to_deck(&loaded)`.
//! 4. `Project::partial` must reach the user as more than a struct field.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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

/// The same, with the deck on stdin — the `-` path.
fn run_piped(deck: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_schemkit"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the CLI must be runnable");
    child
        .stdin
        .as_mut()
        .expect("piped stdin")
        .write_all(deck.as_bytes())
        .expect("deck written to stdin");
    child.wait_with_output().expect("the CLI must finish")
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

/// Every text node of an SVG document, in order.
///
/// The plot writes `<text …>label</text>`; a plain split on `>` finds the closing
/// tag rather than the label, so the tags are walked properly.
fn svg_texts(svg: &str) -> Vec<String> {
    const CLOSE: &str = "</text>";
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(at) = rest.find("<text") {
        let after_open = &rest[at..];
        let Some(gt) = after_open.find('>') else {
            break;
        };
        let body = &after_open[gt + 1..];
        let Some(end) = body.find(CLOSE) else {
            break;
        };
        out.push(body[..end].trim().to_string());
        rest = &body[end + CLOSE.len()..];
    }
    out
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

/// RC low-pass with both analyses and a `.meas` pair, one of which cannot fire.
/// No `.tran`/`.ac` directives, so a flag and a directive can be told apart.
const RC_DECK: &str = "* rc low-pass\n\
V1 in 0 DC 1 AC 1\n\
R1 in mid 1k\n\
C1 mid 0 1u\n\
.end\n";

/// The same circuit with the analyses spelled as directives, so a deck supplies
/// the transient that `--uic` needs. Both `.meas` fire, so a run of this deck is a
/// clean exit 0 and a flag test measures the flag and nothing else.
const RC_WITH_DIRECTIVES: &str = "* rc low-pass\n\
V1 in 0 DC 1 AC 1\n\
R1 in mid 1k\n\
C1 mid 0 1u\n\
.tran 1u 2m\n\
.ac 1 1k 20\n\
.meas tran vmax MAX V(mid)\n\
.end\n";

/// 1 kHz sine through an RC: the fit band owns one line, so no noise colour
/// follows from its slope (04-D5/B, 04-B14).
const TONE_DECK: &str = "* 1 kHz tone\n\
V1 in 0 SINE(0 1 1k 0 0 0)\n\
R1 in out 1k\n\
R2 out 0 1k\n\
.tran 2u 50m\n\
.end\n";

/// [`TONE_DECK`] plus one `.meas` that cannot fire: `V(out)` never reaches 9 V
/// against a 1 V sine. The failure has to reach the user — and the exit code —
/// whether or not the tables were printed.
const TONE_WITH_A_FAILED_MEAS: &str = "* 1 kHz tone\n\
V1 in 0 SINE(0 1 1k 0 0 0)\n\
R1 in out 1k\n\
R2 out 0 1k\n\
.tran 2u 50m\n\
.meas tran vmax MAX V(out)\n\
.meas tran never WHEN V(out)=9 RISE\n\
.end\n";

/// The SPICE spelling of `.ac`: the loader names it "recognised but not
/// implemented" (zone 02), and the CLI used to die on the next line.
const AC_DEC_DECK: &str = "* spice .ac spelling\n\
V1 in 0 DC 1 AC 1\n\
R1 in out 1k\n\
C1 out 0 1u\n\
.ac dec 10 1 1k\n\
.end\n";

/// A `.skproj` that the importer could read only in part: one resistor, and the
/// flag that says the rest of the sheet was not read (seam 4).
const PARTIAL_PROJECT: &str = r#"{"title":"partial","partial":true,
  "import_diagnostics":["this sheet has no symbols; nothing to import"],
  "components":[
    {"id":"R1","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":100}
  ],
  "wires":[]}"#;

/// The same project without the flag — the control for the test above.
const WHOLE_PROJECT: &str = r#"{"title":"whole",
  "components":[
    {"id":"R1","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":100},
    {"id":"R2","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":140}
  ],
  "wires":[]}"#;

// ---------------------------------------------------------------------------
// 04-A10 — a flag that cannot fire
// ---------------------------------------------------------------------------

#[test]
fn a_flag_with_nothing_to_act_on_is_refused_with_a_nonzero_exit() {
    let scratch = Scratch::new("wc04-a10");
    let plain = scratch.write("plain.cir", RC_DECK);
    let directed = scratch.write("directed.cir", RC_WITH_DIRECTIVES);

    // `--uic` asks for a transient started from rest. A deck with no transient
    // used to be accepted and printed nothing at exit 0.
    let out = run(&[plain.to_str().unwrap(), "--uic"]);
    assert_eq!(code(&out), 2, "a dead flag must not exit 0");
    let err = stderr(&out);
    assert!(err.contains("--uic"), "{err}");
    assert!(
        err.contains("transient"),
        "the reason must name what is missing: {err}"
    );
    // The same flag on a deck that *has* a transient fires.
    let ok = run(&[directed.to_str().unwrap(), "--uic", "--headless"]);
    assert_eq!(code(&ok), 0, "{}", stderr(&ok));
    // …and on a deck that has one as a directive only, which is the case the check
    // has to survive: the deck's directives are merged in before the flag is judged.
    let ok_directive = run(&[directed.to_str().unwrap(), "--uic", "--headless"]);
    assert_eq!(
        code(&ok_directive),
        0,
        "a deck's own .tran is a transient: {}",
        stderr(&ok_directive)
    );

    // `--psd-band` sets the band of `--psd`; a run with no `--psd` fits nothing.
    let out = run(&[plain.to_str().unwrap(), "--psd-band", "1", "2"]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    let err = stderr(&out);
    assert!(err.contains("--psd-band") && err.contains("--psd"), "{err}");
    // With the flag it belongs to, the refusal is gone whatever the run's own
    // verdict is — this deck's node is flat, so the PSD block has nothing to fit
    // and the run fails for *that* reason, not for the flag.
    let tone = scratch.write("tone.cir", TONE_DECK);
    let ok = run(&[
        tone.to_str().unwrap(),
        "--psd",
        "out",
        "--psd-band",
        "400",
        "2000",
        "--headless",
    ]);
    assert_eq!(code(&ok), 0, "{}", stderr(&ok));
    let dead = run(&[
        plain.to_str().unwrap(),
        "--tran",
        "1u",
        "1m",
        "--psd",
        "mid",
        "--psd-band",
        "1",
        "2",
        "--headless",
    ]);
    assert!(
        !stderr(&dead).contains("--psd-band (needs"),
        "the flag must have been accepted: {}",
        stderr(&dead)
    );

    // `--plot-db` changes the AC plot's axis; with no `--plot` there is no plot.
    let out = run(&[plain.to_str().unwrap(), "--plot-db", "--ac", "1", "1k", "5"]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(stderr(&out).contains("--plot-db"), "{}", stderr(&out));
}

#[test]
fn a_valued_flag_given_twice_writes_one_file_and_says_which_is_dropped() {
    let scratch = Scratch::new("wc04-repeat");
    let deck = scratch.write("rc.cir", RC_DECK);
    let first = scratch.path("a.csv");
    let second = scratch.path("b.csv");
    let out = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "1u",
        "1m",
        "--csv",
        first.to_str().unwrap(),
        "--csv",
        second.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    let err = stderr(&out);
    assert!(
        err.contains("--csv") && err.contains("more than once"),
        "{err}"
    );
    assert!(
        !first.exists() && !second.exists(),
        "nothing may be written when the command line is ambiguous"
    );

    // Two *different* export flags are of course fine.
    let both = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "1u",
        "1m",
        "--csv",
        first.to_str().unwrap(),
        "--json",
        second.to_str().unwrap(),
    ]);
    assert_eq!(code(&both), 0, "{}", stderr(&both));
    assert!(first.exists() && second.exists());
}

// ---------------------------------------------------------------------------
// 04-A11 / decision 04-D2 — what `--headless` means
// ---------------------------------------------------------------------------

#[test]
fn headless_prints_no_tables_but_still_exports_every_number() {
    let scratch = Scratch::new("wc04-headless");
    let deck = scratch.write("tone.cir", TONE_WITH_A_FAILED_MEAS);
    let meas = scratch.path("m.json");
    let common = [
        deck.to_str().unwrap(),
        "--psd",
        "out",
        "--psd-band",
        "400",
        "2000",
        "--meas-json",
        meas.to_str().unwrap(),
    ];

    // Without the flag: both blocks on stdout, so the human channel exists.
    let loud = run(&common);
    assert_eq!(code(&loud), 1, "{}", stderr(&loud));
    let text = stdout(&loud);
    assert!(text.contains("== Measurements =="), "{text}");
    assert!(text.contains("== PSD of out =="), "{text}");
    assert!(text.contains("== DC operating point =="), "{text}");

    // With it: nothing on stdout except what was written. The reason for the
    // failed measurement stays on stderr — a headless run is quiet, not blind.
    let mut quiet_args = common.to_vec();
    quiet_args.push("--headless");
    let quiet = run(&quiet_args);
    assert_eq!(code(&quiet), 1, "{}", stderr(&quiet));
    let text = stdout(&quiet);
    for block in [
        "== Measurements ==",
        "== PSD of",
        "== DC operating point ==",
        "== Transient",
        "== AC sweep",
    ] {
        assert!(
            !text.contains(block),
            "--headless printed {block:?}:\n{text}"
        );
    }
    let err = stderr(&quiet);
    assert!(
        err.contains("measurement 'never' failed"),
        "the reason must survive --headless: {err}"
    );
    // And the numbers are in the document, which is written on a failed run too.
    let doc = read_json(&meas);
    let rows = doc["measurements"].as_array().expect("measurements");
    assert_eq!(rows.len(), 2, "{doc}");
    let ok = rows.iter().find(|r| r["name"] == "vmax").expect("vmax");
    assert_eq!(ok["ok"], true, "{ok}");
    let bad = rows.iter().find(|r| r["name"] == "never").expect("never");
    assert_eq!(bad["ok"], false, "{bad}");
    assert_eq!(bad["value"], "no response", "{bad}");
    assert_eq!(doc["psd"]["character"], "tone-in-band", "{doc}");
}

// ---------------------------------------------------------------------------
// 04-B6 — source currents reach `--json`
// ---------------------------------------------------------------------------

#[test]
fn the_json_document_names_the_source_currents_the_text_prints() {
    let scratch = Scratch::new("wc04-b6");
    let deck = scratch.write("d.cir", "V1 in 0 DC 5\nR1 in mid 1k\nR2 mid 0 2k\n.end\n");
    let json = scratch.path("d.json");

    let text_run = run(&[deck.to_str().unwrap()]);
    assert_eq!(code(&text_run), 0, "{}", stderr(&text_run));
    let text = stdout(&text_run);
    let printed = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("I(V1) = "))
        .and_then(|rest| rest.strip_suffix(" A"))
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or_else(|| panic!("the text output must print I(V1):\n{text}"));
    // The text prints seven significant digits, so the two cannot be bit-equal;
    // they must be the same number to the digits the text keeps.

    let run_json = run(&[
        deck.to_str().unwrap(),
        "--headless",
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&run_json), 0, "{}", stderr(&run_json));
    let doc = read_json(&json);
    let from_json = doc["source_currents"]["V1"]
        .as_f64()
        .unwrap_or_else(|| panic!("V1 must be in the document: {doc}"));
    // Same number, two representations of one measurement.
    assert!(
        (printed - from_json).abs() <= 1e-6 * printed.abs().max(1e-12),
        "text says {printed}, JSON says {from_json}"
    );
    // A named key, not an index: `#0` would be unreadable.
    assert!(doc["source_currents"]["#0"].is_null(), "{doc}");
}

// ---------------------------------------------------------------------------
// 04-B7 — both analyses in one file
// ---------------------------------------------------------------------------

/// 04-B7: two analyses, one file. It was "fixed" by writing the transient and
/// then the AC sweep to the same path — and `fs::write` truncates, so the user
/// got a file without the transient right after the tool said it wrote one, while
/// the test above happily asserted the lossy outcome as expected. One file cannot
/// hold two tables (or two charts), so the honest answer is a refusal that names
/// the reason and points at `--json`, which carries both analyses in one document.
#[test]
fn one_file_cannot_hold_both_analyses_and_says_so() {
    let scratch = Scratch::new("wc04-b7");
    let deck = scratch.write("rc.cir", RC_DECK);
    let both = ["--tran", "1u", "1m", "--ac", "1", "1k", "20"];
    for (flag, name) in [("--csv", "both.csv"), ("--plot", "both.svg")] {
        let path = scratch.path(name);
        let arg = format!("both:{}", path.display());
        let mut args = vec![deck.to_str().unwrap()];
        args.extend_from_slice(&both);
        args.extend_from_slice(&[flag, &arg, "--headless"]);
        let out = run(&args);
        assert_eq!(code(&out), 2, "{flag}: {}", stderr(&out));
        let reason = stderr(&out);
        assert!(
            reason.contains("cannot hold two"),
            "{flag}: the refusal must say why: {reason}"
        );
        assert!(
            !path.exists(),
            "{flag}: a refused export must not leave a half file behind at {name}"
        );
        assert!(
            !stdout(&out).contains("wrote"),
            "{flag}: nothing was written, so nothing may be announced: {out:?}"
        );
    }

    // The way out works: `--json` carries both analyses in one document.
    let json = scratch.path("both.json");
    let mut args = vec![deck.to_str().unwrap()];
    args.extend_from_slice(&both);
    args.extend_from_slice(&["--json", json.to_str().unwrap(), "--headless"]);
    let out = run(&args);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = std::fs::read_to_string(&json).expect("json written");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    assert!(
        doc.get("transient").is_some_and(|v| !v.is_null())
            && doc.get("ac").is_some_and(|v| !v.is_null()),
        "--json must hold both analyses at once: {text}"
    );
}

#[test]
fn the_ac_plot_can_be_drawn_in_db_and_says_so_on_the_axis() {
    let scratch = Scratch::new("wc04-b5");
    let deck = scratch.write("rc.cir", RC_DECK);
    let linear = scratch.path("linear.svg");
    let decibel = scratch.path("db.svg");
    let out = run(&[
        deck.to_str().unwrap(),
        "--ac",
        "1",
        "1Meg",
        "80",
        "--plot",
        linear.to_str().unwrap(),
        "--headless",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out_db = run(&[
        deck.to_str().unwrap(),
        "--ac",
        "1",
        "1Meg",
        "80",
        "--plot",
        decibel.to_str().unwrap(),
        "--plot-db",
        "--headless",
    ]);
    assert_eq!(code(&out_db), 0, "{}", stderr(&out_db));

    let linear_svg = std::fs::read_to_string(&linear).expect("linear svg");
    let db_svg = std::fs::read_to_string(&decibel).expect("db svg");
    assert!(
        linear_svg.contains("|V| (V)"),
        "the default stays linear: {}",
        linear_svg.lines().nth(4).unwrap_or("")
    );
    assert!(
        db_svg.contains("|V| (dB)"),
        "the dB plot must label its axis: {}",
        db_svg.lines().nth(4).unwrap_or("")
    );
    // A dB axis is not the same document: its tick labels must have changed, and
    // the roll-off of an RC (0 .. -40 dB over six decades) must be readable —
    // on a linear |V| axis it is one pixel wide at the bottom.
    let ticks: Vec<String> = svg_texts(&db_svg)
        .into_iter()
        .filter(|value| value.parse::<f64>().is_ok())
        .collect();
    assert!(
        ticks.len() >= 5,
        "the y axis must still carry 5 ticks: {ticks:?}"
    );
    assert!(
        ticks.iter().filter(|t| t.starts_with('-')).count() >= 3,
        "a dB axis for a filter is mostly negative: {ticks:?}"
    );
    assert!(
        !linear_svg.contains("|V| (dB)"),
        "the linear plot must not have changed"
    );
    // No invented non-finite anywhere: a dB series floors at `DB_FLOOR_DB`, so the
    // document must stay parseable (04-A1 / 04-D5).
    for bad in ["NaN", "inf"] {
        assert!(!db_svg.contains(bad), "{bad} leaked into the dB plot");
    }
}

// ---------------------------------------------------------------------------
// 04-B14 / 04-B16 — the PSD print says what the numbers are
// ---------------------------------------------------------------------------

#[test]
fn the_psd_print_distinguishes_the_whole_record_peak_from_the_in_band_one() {
    let scratch = Scratch::new("wc04-b14");
    let deck = scratch.write("tone.cir", TONE_DECK);
    let meas = scratch.path("m.json");
    let out = run(&[
        deck.to_str().unwrap(),
        "--psd",
        "out",
        "--psd-band",
        "305",
        "50000",
        "--meas-json",
        meas.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("strongest bin of the whole record"),
        "the peak the mean is compared against must be named: {text}"
    );
    assert!(
        text.contains("strongest bin in band"),
        "the in-band peak must be its own line: {text}"
    );
    assert!(
        !text.contains("dB below peak)"),
        "the ambiguous phrase is what this row is about: {text}"
    );
    // `slope`/`r2` are a fit, not a measurement, and the band default is named.
    assert!(
        text.contains("least-squares fit"),
        "the derived numbers must be marked: {text}"
    );
    assert!(
        text.contains("(from --psd-band)"),
        "a band that was passed must say so: {text}"
    );
    // The same band, when passed, says so instead.
    let doc = read_json(&meas);
    assert_eq!(doc["psd"]["band_source"], "--psd-band", "{doc}");
    assert_eq!(doc["psd"]["band"][0], 305.0, "{doc}");
    assert_eq!(doc["psd"]["band"][1], 50000.0, "{doc}");
    // Both numbers survive into the document, and they are not the same claim.
    assert!(doc["psd"]["band_below_peak_db"].is_number(), "{doc}");
    assert!(
        doc["psd"]["in_band_peak_db_above_mean"].is_number(),
        "{doc}"
    );

    let default_run = run(&[deck.to_str().unwrap(), "--psd", "out"]);
    assert_eq!(code(&default_run), 0, "{}", stderr(&default_run));
    assert!(
        stdout(&default_run).contains("(default: 10*df .. max/10"),
        "{}",
        stdout(&default_run)
    );
}

// ---------------------------------------------------------------------------
// 04-B15 / 04-A12 — one JSON contract, validated before it is indexed
// ---------------------------------------------------------------------------

#[test]
fn the_combined_json_uses_the_same_keys_as_the_per_report_exporters() {
    let scratch = Scratch::new("wc04-b15");
    let deck = scratch.write("rc.cir", RC_DECK);
    let json = scratch.path("rc.json");
    let out = run(&[
        deck.to_str().unwrap(),
        "--tran",
        "1u",
        "1m",
        "--ac",
        "1",
        "1k",
        "20",
        "--headless",
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let doc = read_json(&json);
    // The document shape `results.rs` publishes, key for key (04-B15): the
    // per-report exporters were hand-written a second time in the CLI and had no
    // production caller, so a rename in one place could pass unnoticed.
    for key in ["nets", "dc", "source_currents", "transient", "ac"] {
        assert!(
            doc.get(key).is_some(),
            "{key} must be in the document: {doc}"
        );
    }
    let tran_keys: Vec<&str> = doc["transient"]
        .as_object()
        .expect("transient")
        .keys()
        .map(String::as_str)
        .collect();
    assert!(tran_keys.contains(&"time"), "{tran_keys:?}");
    assert!(
        tran_keys.iter().any(|k| k.starts_with("V(")),
        "the transient slice must carry V(...) keys: {tran_keys:?}"
    );
    let ac_keys: Vec<&str> = doc["ac"]
        .as_object()
        .expect("ac")
        .keys()
        .map(String::as_str)
        .collect();
    for expected in ["freq", "db_floor_db"] {
        assert!(
            ac_keys.contains(&expected),
            "{expected} must be in the ac slice: {ac_keys:?}"
        );
    }
    assert!(ac_keys.iter().any(|k| k.starts_with("|V(")), "{ac_keys:?}");
    assert!(
        ac_keys
            .iter()
            .any(|k| k.starts_with("phase(") && k.ends_with("_deg")),
        "the phase key must be the one results.rs writes: {ac_keys:?}"
    );
    // The ground net is never a column, in any slice.
    assert!(!tran_keys.contains(&"V(0)"), "{tran_keys:?}");
    assert!(
        !ac_keys.iter().any(|k| k.contains("(0)")),
        "ground must not be a phase column: {ac_keys:?}"
    );
    // Nothing non-finite anywhere (04-A1).
    let raw = std::fs::read_to_string(&json).unwrap();
    assert!(!raw.contains("NaN") && !raw.contains("null"), "{raw}");
}

// ---------------------------------------------------------------------------
// 04-B8 — `--version` and stdin
// ---------------------------------------------------------------------------

#[test]
fn the_version_is_printable_and_the_deck_can_arrive_on_stdin() {
    for flag in ["--version", "-V"] {
        let out = run(&[flag]);
        assert_eq!(code(&out), 0, "{flag}: {}", stderr(&out));
        let text = stdout(&out);
        assert!(
            text.starts_with("schemkit "),
            "{flag} must print `schemkit <version>`, got {text:?}"
        );
        let version = text.trim().strip_prefix("schemkit ").expect("prefix");
        assert!(
            version.split('.').count() >= 2,
            "a version, not a placeholder: {version:?}"
        );
    }

    let scratch = Scratch::new("wc04-stdin");
    let deck = scratch.write("rc.cir", RC_WITH_DIRECTIVES);
    let from_file_json = scratch.path("file.json");
    let from_stdin_json = scratch.path("stdin.json");
    let from_file = run(&[
        deck.to_str().unwrap(),
        "--headless",
        "--json",
        from_file_json.to_str().unwrap(),
    ]);
    assert_eq!(code(&from_file), 0, "{}", stderr(&from_file));
    let piped = run_piped(
        RC_WITH_DIRECTIVES,
        &[
            "-",
            "--headless",
            "--json",
            from_stdin_json.to_str().unwrap(),
        ],
    );
    assert_eq!(code(&piped), 0, "{}", stderr(&piped));
    assert_eq!(
        std::fs::read_to_string(&from_stdin_json).expect("stdin json"),
        std::fs::read_to_string(&from_file_json).expect("file json"),
        "`-` must be the same run as the file"
    );
    // What the stdin path cannot do, it says: there is no path to write a deck to.
    let refused = run_piped(RC_WITH_DIRECTIVES, &["-", "--netlist-out", "x.cir"]);
    assert_eq!(code(&refused), 2, "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("stdin"),
        "the refusal must name the reason: {}",
        stderr(&refused)
    );
    // And an empty pipe is an empty file, not an empty circuit.
    let empty = run_piped("   \n\n", &["-", "--nets"]);
    assert_eq!(code(&empty), 1, "{}", stderr(&empty));
    assert!(
        stderr(&empty).contains("file is empty"),
        "{}",
        stderr(&empty)
    );
}

// ---------------------------------------------------------------------------
// Seam 1 — the parity report says why it cannot conclude
// ---------------------------------------------------------------------------

/// A sheet with no symbols: a valid KiCAD project (an enclosure drawing), and one
/// the importer cannot compare against a board.
const SYMBOL_LESS_SHEET: &str = "(kicad_sch (version 20231120) (generator eeschema)\n  \
(title_block (title \"Enclosure drawing\"))\n  (sheet_instances (path \"/\" (page \"1\")))\n)\n";

/// A board with a via and a graphic line: both are copper/geometry the reader does
/// not model, and neither makes the parity dirty.
const UNMODELLED_BOARD: &str = "(kicad_pcb (version 20240108) (generator pcbnew)\n  \
(net 0 \"\")\n  \
(via (at 10 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 0))\n  \
(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\"))\n)\n";

#[test]
fn parity_prints_and_serialises_why_it_cannot_conclude() {
    let scratch = Scratch::new("wc04-seam1");
    let sheet = scratch.write("empty.kicad_sch", SYMBOL_LESS_SHEET);
    let board = scratch.write("z.kicad_pcb", UNMODELLED_BOARD);
    let json = scratch.path("p.json");
    let out = run(&[
        "parity",
        sheet.to_str().unwrap(),
        board.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ]);
    let text = stdout(&out);
    assert_eq!(code(&out), 1, "{text}");
    // Before: `PARITY DIFFERENCES` and four `mechanical:` lines, with the reason
    // visible only in a `print_import_diagnostics` line above it.
    assert!(text.contains("PARITY DIFFERENCES"), "{text}");
    assert!(
        text.contains("schematic not fully imported"),
        "the reason must be in the report itself: {text}"
    );
    assert!(
        text.contains("does not model") && text.contains("via"),
        "the unmodelled constructs must be listed: {text}"
    );
    let doc = read_json(&json);
    assert_eq!(doc["clean"], false, "{doc}");
    assert!(
        doc["schematic_incomplete"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "the reason must be machine-readable too: {doc}"
    );
    let unmodelled = doc["board_unmodelled"].as_array().expect("array");
    assert!(
        unmodelled
            .iter()
            .any(|u| u.as_str().is_some_and(|s| s.contains("via"))),
        "{doc}"
    );
}

// ---------------------------------------------------------------------------
// Seam 2 — `.ac dec/oct/lin` and `--netlist-out`
// ---------------------------------------------------------------------------

#[test]
fn a_spice_ac_sweep_runs_and_can_still_be_written_back_out() {
    let scratch = Scratch::new("wc04-seam2");
    let deck = scratch.write("acdec.cir", AC_DEC_DECK);
    let out = run(&[deck.to_str().unwrap(), "--headless"]);
    assert_eq!(
        code(&out),
        0,
        "a deck the loader accepted must not be refused by the CLI: {}",
        stderr(&out)
    );
    let err = stderr(&out);
    // Both halves say the same thing: the sweep type is not applied, and the
    // point count is a translation, not a reading.
    assert!(err.contains("recognized but not implemented"), "{err}");
    assert!(err.contains("translated"), "{err}");
    assert!(err.contains("31 point(s)"), "{err}");
    assert!(
        !err.contains("directive parse error"),
        "the CLI and the loader must not disagree about the same line: {err}"
    );

    // The write-back is the point: a deck this engine cannot sweep is still a
    // deck, and `--netlist-out` used to exit 2 without creating the file.
    let written = scratch.path("out.cir");
    let write = run(&[
        deck.to_str().unwrap(),
        "--netlist-out",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&write), 0, "{}", stderr(&write));
    let text = std::fs::read_to_string(&written).expect("the file must exist");
    assert!(
        text.contains(".ac dec 10 1 1k"),
        "the deck must come back as it went in:\n{text}"
    );
    assert!(text.contains("R1 in out 1k"), "{text}");

    // `.ac lin` cannot be said in the engine's own terms, and is refused with a
    // reason, a non-zero code, and the spelling that does work.
    let lin = scratch.write(
        "aclin.cir",
        &AC_DEC_DECK.replace("dec 10 1 1k", "lin 100 1 1k"),
    );
    let out = run(&[lin.to_str().unwrap(), "--headless"]);
    assert_eq!(code(&out), 1, "{}", stdout(&out));
    let err = stderr(&out);
    assert!(err.contains("linear sweep"), "{err}");
    assert!(err.contains(".ac 1 1k"), "the way out must be named: {err}");
    // …and the write-back still works for it, because it is still a deck.
    let lin_out = scratch.path("lin.cir");
    let write = run(&[
        lin.to_str().unwrap(),
        "--netlist-out",
        lin_out.to_str().unwrap(),
    ]);
    assert_eq!(code(&write), 0, "{}", stderr(&write));
    assert!(
        std::fs::read_to_string(&lin_out)
            .expect("written")
            .contains(".ac lin 100 1 1k")
    );
}

// ---------------------------------------------------------------------------
// Seam 3 — `--netlist-out` writes the deck (`to_deck(&loaded)`)
// ---------------------------------------------------------------------------

#[test]
fn netlist_out_writes_the_loaded_deck_and_not_a_flat_component_list() {
    // The netlist agent's measurement: `main.rs` used `to_netlist(&sch)`, which
    // drops every directive, so the file could not be checked against the input.
    let scratch = Scratch::new("wc04-seam3");
    let deck = scratch.write(
        "rt.cir",
        "* round trip\n.title rt\n.param rl=2k\nV1 in 0 DC 1\nR1 in out rl\n.tran 1u 10u\n.meas tran vmax MAX V(out)\n.end\n",
    );
    let written = scratch.path("rt_out.cir");
    let out = run(&[
        deck.to_str().unwrap(),
        "--netlist-out",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = std::fs::read_to_string(&written).expect("written");
    for directive in [".title", ".param", ".tran", ".meas"] {
        assert!(
            text.contains(directive),
            "{directive} must survive --netlist-out:\n{text}"
        );
    }
    // And the round trip is stable: the written deck loads and writes itself back
    // byte for byte, which is only true of the deck form.
    let again = scratch.path("rt_again.cir");
    let out = run(&[
        written.to_str().unwrap(),
        "--netlist-out",
        again.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(std::fs::read_to_string(&again).unwrap(), text);
}

// ---------------------------------------------------------------------------
// Seam 4 — `Project::partial` reaches the user
// ---------------------------------------------------------------------------

#[test]
fn a_project_the_importer_read_only_in_part_is_not_a_clean_query() {
    let scratch = Scratch::new("wc04-seam4");
    let partial = scratch.write("partial.skproj", PARTIAL_PROJECT);
    let whole = scratch.write("whole.skproj", WHOLE_PROJECT);

    for flag in ["--nets", "--inspect"] {
        let out = run(&[partial.to_str().unwrap(), flag]);
        assert_ne!(
            code(&out),
            0,
            "{flag} on a partial project must not exit 0: {}\n{}",
            stdout(&out),
            stderr(&out)
        );
        let err = stderr(&out);
        assert!(
            err.contains("partially imported"),
            "{flag} must say the document is a subset: {err}"
        );
    }
    let doc: serde_json::Value =
        serde_json::from_str(&stdout(&run(&[partial.to_str().unwrap(), "--inspect"])))
            .expect("valid JSON");
    assert_eq!(doc["partial"], true, "{doc}");
    // The structural answer is still there — that is what the query is for.
    assert!(
        doc["components"].as_array().is_some_and(|c| !c.is_empty()),
        "{doc}"
    );

    // The control: a project read in full still answers with exit 0.
    for flag in ["--nets", "--inspect"] {
        let out = run(&[whole.to_str().unwrap(), flag]);
        assert_eq!(code(&out), 0, "{flag}: {}", stderr(&out));
        assert!(
            !stderr(&out).contains("partially imported"),
            "{flag} must not invent a failure: {}",
            stderr(&out)
        );
    }
    let doc: serde_json::Value =
        serde_json::from_str(&stdout(&run(&[whole.to_str().unwrap(), "--inspect"])))
            .expect("valid JSON");
    assert_eq!(doc["partial"], false, "{doc}");

    // The simulation path keeps working on a partial project (the nets it has are
    // real), but the flag is on stderr there too — a warning, not a refusal.
    let out = run(&[partial.to_str().unwrap(), "--headless"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("partially imported"),
        "{}",
        stderr(&out)
    );
}
