//! SchemKit command-line tool: load a netlist (`.cir`) or project (`.skproj`),
//! run DC / transient / AC analyses, and emit text, CSV, JSON, and SVG plots.

use std::env;
use std::fs;
use std::process::exit;

use schemkit_core::kicad::{kicad_root, parse_kicad_sch};
use schemkit_core::netlist::{Loaded, load_file, to_deck, to_netlist};
use schemkit_core::project::Project;

/// Read an input file, or say why it cannot be one.
///
/// An empty file used to load as an empty netlist and answer `--inspect` with
/// `{"components": [], "nets": []}` and **exit 0** — a silent "all good" for a
/// file that was truncated, never written, or `/dev/null` (03-A15). A circuit
/// with nothing in it is not a circuit that works, so it is an error whatever
/// the extension says.
///
/// `-` reads the deck from stdin, which is what makes `cat deck.cir | schemkit -`
/// (and a pipe out of another program) work at all; there is no path to re-open
/// for `--netlist-out`, which is refused for a stdin deck rather than writing to
/// a file named `-`.
fn read_input(opts: &Opts) -> Result<String, String> {
    let path = &opts.input;
    let bytes: Vec<u8> = if opts.stdin {
        use std::io::Read;
        let mut buf = Vec::new();
        std::io::stdin()
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        buf
    } else {
        fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?
    };
    check_not_empty(bytes, path)
}

fn read_path(path: &str) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    check_not_empty(bytes, path)
}

fn check_not_empty(bytes: Vec<u8>, path: &str) -> Result<String, String> {
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    if text.trim().is_empty() {
        return Err(format!(
            "file is empty: {path} holds no text, so there is no circuit to read"
        ));
    }
    Ok(text)
}

/// A KiCad document whose name says something else (03-A9): named, not guessed.
fn misnamed_kicad(path: &str, root: &str) -> String {
    if root == "kicad_pcb" {
        return format!(
            "{path} holds a KiCad board (root kicad_pcb), and a board is only read by \
             `schemkit parity <sheet.kicad_sch> <board.kicad_pcb>` — pass the sheet, or \
             rename this file to *.kicad_pcb"
        );
    }
    format!(
        "{path} holds a KiCad schematic (root {root}) but its name is not *.kicad_sch: \
         the suffix is what picks the importer, so this file was read as a SPICE deck. \
         Rename it (restore the .kicad_sch suffix) and re-run."
    )
}

/// What a deck's own analysis directives asked for.
struct Directives {
    tran: Option<(f64, f64)>,
    uic: bool,
    ac: Option<(f64, f64, usize)>,
    /// Analyses the deck asked for and this engine will not perform, each with the
    /// reason. Returned instead of acted on here so the caller decides what a
    /// skipped analysis means for the exit code.
    refused: Vec<String>,
    /// How a SPICE sweep spelling was translated into the engine's own terms.
    /// Said only when the deck is actually run: `--netlist-out` does not sweep, so
    /// announcing a sweep there would describe work that never happened.
    translated: Vec<String>,
}

fn parse_directives(text: &str) -> Result<Directives, String> {
    let mut tran = None;
    let mut uic = false;
    let mut ac = None;
    let mut refused: Vec<String> = Vec::new();
    let mut translated: Vec<String> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let toks: Vec<&str> = t.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        match toks[0].to_ascii_lowercase().as_str() {
            ".tran" => {
                if toks.len() < 3 {
                    return Err(format!("malformed .tran directive: '{t}'"));
                }
                let tstep =
                    schemkit_core::unit::parse_value(toks[1]).map_err(|e| format!(".tran: {e}"))?;
                let tstop =
                    schemkit_core::unit::parse_value(toks[2]).map_err(|e| format!(".tran: {e}"))?;
                if !(tstep.is_finite() && tstop.is_finite() && tstep > 0.0 && tstop > tstep) {
                    return Err(format!(
                        "invalid .tran: need 0 < tstep < tstop, got {tstep} and {tstop}"
                    ));
                }
                if toks.iter().any(|t| t.eq_ignore_ascii_case("uic")) {
                    uic = true;
                }
                tran = Some((tstep, tstop));
            }
            ".ac" => {
                // Both spellings are read: `.ac <f0> <f1> <N>` and the SPICE
                // `.ac <dec|oct|lin> <n> <f0> <f1>`. The engine sweeps log-spaced
                // and has no sweep-type field, so the second form used to die here
                // with `.ac: invalid number: 'dec'` — on a line the loader had just
                // accepted *and explained*, which made the two halves of one tool
                // disagree about the same deck (02:O-31, seam 2).
                //
                // What happens instead depends on whether the deck's sweep type can
                // be said in the engine's own terms, without inventing a point
                // count:
                //   * `dec` / `oct` — the point count ngspice would use is exactly
                //     `n * log10(f1/f0)` (decades) resp. `n * log2(f1/f0)` +
                //     1 (octaves) over a log sweep, which is what this engine
                //     draws. Translated, and the type is named on stderr.
                //   * `lin` — 100 linearly spaced points are *not* 100 points of a
                //     log sweep. Nothing is invented: no AC analysis is requested
                //     from that line, stderr says so, and DC still runs.
                let mut rest = &toks[1..];
                let sweep = rest
                    .first()
                    .filter(|f| matches!(f.to_ascii_lowercase().as_str(), "dec" | "oct" | "lin"))
                    .map(|f| f.to_ascii_lowercase())
                    .unwrap_or_default();
                if !sweep.is_empty() {
                    rest = &rest[1..];
                }
                if rest.len() < 3 {
                    return Err(format!("malformed .ac directive: '{t}'"));
                }
                // In the SPICE form `rest[0]` is the sweep step, in `.ac <f0> <f1>
                // <N>` form `rest[2]` is the point count.
                let (a, b, step_text, count_text) = if sweep.is_empty() {
                    (rest[0], rest[1], rest[2], rest[2])
                } else {
                    (rest[1], rest[2], rest[0], "")
                };
                let f0 = schemkit_core::unit::parse_value(a).map_err(|e| format!(".ac: {e}"))?;
                let f1 = schemkit_core::unit::parse_value(b).map_err(|e| format!(".ac: {e}"))?;
                let n = if sweep.is_empty() {
                    count_text
                        .parse::<usize>()
                        .map_err(|_| format!(".ac: invalid point count '{count_text}'"))?
                } else if sweep == "lin" {
                    // Declared, not guessed at: see the comment above.
                    refused.push(format!(
                        "'.ac {sweep} {} {a} {b}' asks for a linear sweep and this engine has no \
                         sweep-type field: its sweep is always log-spaced, so running one here \
                         would be a different measurement than the deck asks for. No AC analysis \
                         ran; write '.ac {a} {b} <points>' for a log sweep.",
                        step_text
                    ));
                    continue;
                } else {
                    let per_step = schemkit_core::unit::parse_value(step_text)
                        .map_err(|e| format!(".ac: {e}"))?;
                    if !(per_step.is_finite() && per_step > 0.0) {
                        return Err(format!(
                            "invalid .ac: need a positive points-per-step, got {per_step}"
                        ));
                    }
                    let ratio = f1 / f0;
                    let bins = if sweep == "dec" {
                        ratio.log10()
                    } else {
                        ratio.log2()
                    };
                    ((bins * per_step).ceil() as usize + 1).max(2)
                };
                if !(f0.is_finite() && f1.is_finite() && f0 > 0.0 && f1 > f0 && n > 1) {
                    return Err(format!(
                        "invalid .ac: need 0 < f0 < f1 and N > 1, got {f0}, {f1}, {n}"
                    ));
                }
                ac = Some((f0, f1, n));
                if !sweep.is_empty() {
                    translated.push(format!(
                        "note: '.ac {sweep} …' translated to a log sweep of {n} point(s) from {f0} to {f1} Hz; the sweep type itself is not applied"
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(Directives {
        tran,
        uic,
        ac,
        refused,
        translated,
    })
}
use schemkit_core::measure::{
    DB_FLOOR_DB, MeasResult, SlopeWarning, eval_ac, eval_tran, parse_meas, psd,
    spectral_slope_checked,
};
use schemkit_core::results::{AcReport, DcReport, MeasReport, NO_RESPONSE, TransientReport};
use schemkit_core::solver::{solve_ac, solve_dc, solve_transient, solve_transient_uic};

/// The `--meas-json` document, assembled by the exporter that owns its shape
/// (decision 04-D1/A).
///
/// Keys: `measurements[{name,value,unit,ok,error}]`, `failed`, `error`, `psd`.
/// `value` is a number only where `ok` is true — a failed measurement carries
/// [`NO_RESPONSE`], because `0.0` is a measured zero this tool never took.
/// `error` at the top level is the failure that stopped the whole set (an
/// unparsable `.meas` line), which no individual row can hold.
fn meas_json(
    results: &[MeasResult],
    psd: Option<&serde_json::Value>,
    error: Option<&str>,
) -> Result<String, String> {
    let document = MeasReport {
        results,
        psd,
        error,
    }
    .to_json()
    .map_err(|e| e.to_string())?;
    Ok(document)
}

struct Opts {
    input: String,
    /// The deck arrived on stdin (`schemkit -`), so there is no file to re-open.
    stdin: bool,
    tran: Option<(f64, f64)>,
    uic: bool,
    ac: Option<(f64, f64, usize)>,
    plot: Option<String>,
    /// `--plot-db`: put the AC axis in dB, which is the only scale on which a
    /// filter's shape is readable.
    plot_db: bool,
    csv: Option<String>,
    json: Option<String>,
    netlist_out: Option<String>,
    headless: bool,
    inspect: bool,
    nets: bool,
    net: Option<String>,
    part: Option<String>,
    find: Option<String>,
    conn_out: Option<String>,
    psd: Option<String>,
    psd_band: Option<(f64, f64)>,
    meas_json: Option<String>,
    lib_paths: Vec<std::path::PathBuf>,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            input: String::new(),
            stdin: false,
            tran: None,
            uic: false,
            ac: None,
            plot: None,
            plot_db: false,
            csv: None,
            json: None,
            netlist_out: None,
            headless: false,
            inspect: false,
            nets: false,
            net: None,
            part: None,
            find: None,
            conn_out: None,
            psd: None,
            psd_band: None,
            meas_json: None,
            lib_paths: Vec::new(),
        }
    }
}

enum ParsedOpts {
    Help,
    Version,
    Run(Opts),
}

/// The tool's version, from the crate manifest.
///
/// `CARGO_PKG_VERSION` is the same string Cargo puts in `Cargo.lock`, so the
/// number `--version` prints cannot drift from the binary a user is holding.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn next_value(args: &[String], index: &mut usize, option: &str) -> Result<String, String> {
    let value = args
        .get(*index + 1)
        .cloned()
        .ok_or_else(|| format!("{option} needs a value"))?;
    if value.starts_with("--") {
        return Err(format!("{option} needs a value"));
    }
    *index += 1;
    Ok(value)
}

fn next_number(args: &[String], index: &mut usize, option: &str) -> Result<f64, String> {
    let value = next_value(args, index, option)?;
    schemkit_core::unit::parse_value(&value).map_err(|e| format!("{option}: {e}"))
}

fn next_count(args: &[String], index: &mut usize, option: &str) -> Result<usize, String> {
    let value = next_value(args, index, option)?;
    value
        .parse()
        .map_err(|_| format!("{option}: expected an integer, got '{value}'"))
}

fn parse_opts(args: &[String]) -> Result<ParsedOpts, String> {
    let mut opts = Opts::default();
    let mut i = 0;
    // A flag given twice with a value is two answers to one question; the second
    // used to win in silence, so a script that wrote `--csv a.csv --csv b.csv`
    // ended up with one file and no word about it (04-A10). Two *different*
    // valued flags are of course fine — only the same one twice is refused.
    let mut seen_value_flags: Vec<&'static str> = Vec::new();
    let note_repeated = |name: &'static str, seen: &mut Vec<&'static str>| -> Result<(), String> {
        if seen.contains(&name) {
            Err(format!(
                "{name} is given more than once; the last one used to win in silence, \
                 so the earlier value(s) are dropped — pass it once"
            ))
        } else {
            seen.push(name);
            Ok(())
        }
    };
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--tran" => {
                note_repeated("--tran", &mut seen_value_flags)?;
                let tstep = next_number(args, &mut i, "--tran")?;
                let tstop = next_number(args, &mut i, "--tran")?;
                opts.tran = Some((tstep, tstop));
                i += 1;
            }
            "--uic" => {
                opts.uic = true;
                i += 1;
            }
            "--ac" => {
                note_repeated("--ac", &mut seen_value_flags)?;
                let f0 = next_number(args, &mut i, "--ac")?;
                let f1 = next_number(args, &mut i, "--ac")?;
                let n = next_count(args, &mut i, "--ac N")?;
                opts.ac = Some((f0, f1, n));
                i += 1;
            }
            "--plot" => {
                note_repeated("--plot", &mut seen_value_flags)?;
                opts.plot = Some(next_value(args, &mut i, "--plot")?);
                i += 1;
            }
            "--csv" => {
                note_repeated("--csv", &mut seen_value_flags)?;
                opts.csv = Some(next_value(args, &mut i, "--csv")?);
                i += 1;
            }
            "--json" => {
                note_repeated("--json", &mut seen_value_flags)?;
                opts.json = Some(next_value(args, &mut i, "--json")?);
                i += 1;
            }
            "--netlist-out" => {
                note_repeated("--netlist-out", &mut seen_value_flags)?;
                opts.netlist_out = Some(next_value(args, &mut i, "--netlist-out")?);
                i += 1;
            }
            "--headless" => {
                opts.headless = true;
                i += 1;
            }
            "--inspect" => {
                opts.inspect = true;
                i += 1;
            }
            "--nets" => {
                opts.nets = true;
                i += 1;
            }
            "--net" => {
                note_repeated("--net", &mut seen_value_flags)?;
                opts.net = Some(next_value(args, &mut i, "--net")?);
                i += 1;
            }
            "--part" => {
                note_repeated("--part", &mut seen_value_flags)?;
                opts.part = Some(next_value(args, &mut i, "--part")?);
                i += 1;
            }
            "--find" => {
                opts.find = Some(next_value(args, &mut i, "--find")?);
                i += 1;
            }
            "--connectivity-out" => {
                note_repeated("--connectivity-out", &mut seen_value_flags)?;
                opts.conn_out = Some(next_value(args, &mut i, "--connectivity-out")?);
                i += 1;
            }
            "--psd" => {
                note_repeated("--psd", &mut seen_value_flags)?;
                opts.psd = Some(next_value(args, &mut i, "--psd")?);
                i += 1;
            }
            "--psd-band" => {
                note_repeated("--psd-band", &mut seen_value_flags)?;
                let f1 = next_number(args, &mut i, "--psd-band")?;
                let f2 = next_number(args, &mut i, "--psd-band")?;
                opts.psd_band = Some((f1, f2));
                i += 1;
            }
            "--meas-json" => {
                note_repeated("--meas-json", &mut seen_value_flags)?;
                opts.meas_json = Some(next_value(args, &mut i, "--meas-json")?);
                i += 1;
            }
            "--plot-db" => {
                opts.plot_db = true;
                i += 1;
            }
            "--lib-path" => {
                opts.lib_paths.push(std::path::PathBuf::from(next_value(
                    args,
                    &mut i,
                    "--lib-path",
                )?));
                i += 1;
            }
            "-h" | "--help" => return Ok(ParsedOpts::Help),
            "-V" | "--version" => return Ok(ParsedOpts::Version),
            // `-` is the deck on stdin. It used to fall through to "unknown or
            // unexpected argument '-'", i.e. `cat deck.cir | schemkit -` was a
            // usage error (04-B8).
            "-" if opts.input.is_empty() => {
                opts.input = "-".to_string();
                opts.stdin = true;
                i += 1;
            }
            other if opts.input.is_empty() && !other.starts_with('-') => {
                opts.input = other.to_string();
                i += 1;
            }
            other => return Err(format!("unknown or unexpected argument '{other}'")),
        }
    }
    if opts.input.is_empty() {
        Err("no input file".to_string())
    } else {
        Ok(ParsedOpts::Run(opts))
    }
}

/// Flags that cannot do anything on their own, refused before the deck is read.
///
/// `--uic` asks for a transient started from rest; a run with no transient has
/// none to start. `--psd-band` sets the fit band of `--psd`; a run with no `--psd`
/// never fits anything. Both used to be accepted and dropped with **exit 0** — the
/// user typed a flag, got a clean run and no hint that it did nothing (04-A10).
/// A repeated valued flag is the same disease: the last value won in silence.
/// All three are refused here, which is one exit code and one sentence.
fn flag_without_its_pair(opts: &Opts) -> Result<(), String> {
    let mut dead: Vec<&'static str> = Vec::new();
    if opts.uic && opts.tran.is_none() {
        dead.push("--uic (needs a transient: --tran or a .tran directive)");
    }
    if opts.psd_band.is_some() && opts.psd.is_none() {
        dead.push("--psd-band (needs --psd NODE)");
    }
    if opts.plot_db && opts.plot.is_none() {
        dead.push("--plot-db (needs --plot FILE.svg)");
    }
    if dead.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} has no effect on this run: {}. Drop it, or add the flag it belongs to.",
        if dead.len() == 1 { "flag" } else { "flags" },
        dead.join("; ")
    ))
}

const MAX_AC_POINTS: usize = 2000;
const MAX_TRAN_STEPS: usize = 2_000_000;

fn validate_analysis_options(opts: &Opts) -> Result<(), String> {
    if let Some((tstep, tstop)) = opts.tran
        && !(tstep.is_finite() && tstop.is_finite() && tstep > 0.0 && tstop > tstep)
    {
        return Err(format!(
            "--tran needs 0 < tstep < tstop (got tstep={tstep}, tstop={tstop})"
        ));
    }
    // A deck (or a mistyped flag) must not turn into an unbounded run: the
    // engine caps a transient at 5e7 steps, but an AC sweep would first try to
    // allocate `points` complex results.
    if let Some((tstep, tstop)) = opts.tran {
        let steps = (tstop / tstep).ceil();
        if !steps.is_finite() || steps > MAX_TRAN_STEPS as f64 {
            return Err(format!(
                "--tran would need {steps:.0} steps (tstep={tstep}, tstop={tstop}); \
                 the limit is {MAX_TRAN_STEPS}"
            ));
        }
    }
    if let Some((f0, f1, n)) = opts.ac
        && !(f0.is_finite() && f1.is_finite() && f0 > 0.0 && f1 > f0 && n > 1)
    {
        return Err(format!(
            "--ac needs 0 < f0 < f1 and N > 1 (got f0={f0}, f1={f1}, N={n})"
        ));
    }
    if let Some((f0, f1, n)) = opts.ac
        && n > MAX_AC_POINTS
    {
        return Err(format!(
            "--ac N={n} is over the {MAX_AC_POINTS}-point limit (f0={f0}, f1={f1})"
        ));
    }
    if let Some((f1, f2)) = opts.psd_band
        && !(f1.is_finite() && f2.is_finite() && f1 >= 0.0 && f2 > f1)
    {
        return Err(format!(
            "--psd-band needs 0 <= f1 < f2 (got f1={f1}, f2={f2})"
        ));
    }
    Ok(())
}

/// A connectivity query answers and exits; combining it with a simulation or an
/// export flag would drop that flag on the floor while still exiting 0, so the
/// combination is refused instead.
///
/// Checked before the deck is read, so only the flags the user actually typed
/// are considered (a `.tran` in the deck is not a conflict).
fn query_export_conflict(opts: &Opts) -> Result<(), String> {
    let query = [
        opts.inspect.then_some("--inspect"),
        opts.nets.then_some("--nets"),
        opts.net.as_ref().map(|_| "--net"),
        opts.part.as_ref().map(|_| "--part"),
        opts.find.as_ref().map(|_| "--find"),
        opts.conn_out.as_ref().map(|_| "--connectivity-out"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if query.is_empty() {
        return Ok(());
    }
    let other = [
        opts.tran.map(|_| "--tran"),
        opts.ac.map(|_| "--ac"),
        opts.netlist_out.as_ref().map(|_| "--netlist-out"),
        opts.csv.as_ref().map(|_| "--csv"),
        opts.json.as_ref().map(|_| "--json"),
        opts.plot.as_ref().map(|_| "--plot"),
        opts.meas_json.as_ref().map(|_| "--meas-json"),
        opts.psd.as_ref().map(|_| "--psd"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if other.is_empty() {
        return Ok(());
    }
    Err(format!(
        "connectivity query ({}) cannot be combined with {}: each mode answers and exits \
         on its own, so the other would be silently skipped. Run them separately.",
        query.join(", "),
        other.join(", ")
    ))
}

fn write_export(path: &str, contents: &str, label: &str) -> bool {
    match fs::write(path, contents) {
        Ok(()) => {
            println!("wrote {label} to {path}");
            true
        }
        Err(e) => {
            eprintln!("cannot write {path}: {e}");
            false
        }
    }
}

fn exit_code(analysis_ok: bool, export_ok: bool) -> i32 {
    if analysis_ok && export_ok { 0 } else { 1 }
}

fn print_import_diagnostics(project: Option<&Project>) {
    if let Some(project) = project {
        for diagnostic in &project.import_diagnostics {
            eprintln!("warning: {diagnostic}");
        }
        // A flag nobody is told about is a flag nobody uses: `Project::partial`
        // says the importer could not read the whole sheet, so every net list,
        // every table and every parity verdict built from it is a statement about
        // less than the design. Named here once, on stderr, next to the
        // diagnostics that explain it.
        if !project.is_complete() {
            eprintln!(
                "warning: this project was only partially imported; results below cover the parts that were read, not the whole document"
            );
        }
    }
}

fn print_help() {
    println!("{}", help_text());
}

/// `--help` mentions the one number that stands for "below the noise": the dB
/// floor is shared with `.meas … vdb` and travels in the JSON as `db_floor_db`.
fn help_text() -> String {
    format!(
        "SchemKit - local schematic/SPICE simulator\n\
usage: schemkit <input.cir|.skproj|.kicad_sch> [options]\n\
       schemkit <input> -            read the deck from stdin\n\
       schemkit parity <a.kicad_sch> <b.kicad_pcb> [--json FILE]   (refs/values/nets)\n\
  -V, --version           print the version and exit 0\n\
  --tran TSTEP TSTOP     transient analysis from the DC operating point\n\
  --uic                  start the transient from rest instead (SPICE UIC)\n\
  --ac F0 F1 N           AC sweep (log-spaced, N points); suffixes are accepted\n\
  --plot FILE.svg        render plot of the selected successful analysis\n\
                         (refused: one file cannot hold both — see the note below)\n\
  --plot-db              put the AC plot axis in dB instead of linear |V|\n\
  --csv FILE.csv         export results as CSV after successful analyses\n\
                         (refused: one file cannot hold both — see the note below)\n\
  --json FILE.json       export results as JSON after successful analyses\n\
  --netlist-out FILE     write the deck back out (directives kept) and exit, no run\n\
  --lib-path DIR         extra search dir for .include/.lib (repeatable)\n\
  --headless             print no analysis tables at all (DC/transient/AC, .meas,\n\
                         --psd); reasons still go to stderr, numbers come from\n\
                         --json / --meas-json, both written even on a failed run\n\
Responses that do not exist are marked, never guessed: a dB reading at or below \
{floor} dB is that floor (the tool-wide floor, also in the JSON as db_floor_db),\n\
and a node with no AC response has no phase: an empty CSV cell, \"{marker}\" in \
the JSON, and no phase on the plot.\n\
A flag that cannot fire is refused with exit 2, never ignored: --uic needs a\n\
transient, --psd-band needs --psd, --plot-db needs --plot, and a valued flag\n\
given twice is an error instead of the last one winning in silence.\n\
\nConnectivity queries (for tooling / AI agents; no simulation run):\n\
--inspect              print full connectivity as JSON (stdout or --connectivity-out)
                         import_diagnostics is included; warnings also go to stderr
\n\
    --connectivity-out F   write the --inspect JSON to F instead of stdout\n\
    --nets                 list every net with the pins on it\n\
                         a DC solve that failed is named on stderr and in the\n\
                         JSON as dc_error; the exit code is then 1, never 0\n\
    --net NAME             show one net (exact name, else unique substring match)\n\
    --part REF             show one component and the net of each pin\n\
    --find TEXT            search components and nets by substring\n\
                          (a query answers and exits, so it cannot be combined\n\
                           with --tran / --ac / --netlist-out / --csv / --json /\n\
                           --plot / --meas-json / --psd)\n\
                          a project the importer could read only in part reports\n\
                          partial: true in the JSON and exits 1: its nets are a\n\
                          subset of the sheet, not the sheet\n\
Post-processing (`.meas` statements run automatically when present):\n\
  --psd NODE             PSD of a transient trace + band slope (dB/decade)\n\
  --psd-band F1 F2       slope fit band for --psd (default: 10*df .. max/10;\n\
                         slope and R^2 are a least-squares fit over that band)\n\
  --meas-json FILE       write .meas results (name/value/unit/ok/error) + PSD as JSON\n\
Exit codes: 0 success, 1 runtime/query/export failure, 2 invalid command line.\n",
        floor = DB_FLOOR_DB,
        marker = NO_RESPONSE
    )
}

/// `schemkit parity <a.kicad_sch> <b.kicad_pcb> [--json FILE]`
///
/// Compares references, values and net membership between the schematic and the
/// board (the "did I push the schematic edits to the PCB?" check).
fn run_parity(args: &[String]) -> i32 {
    let mut json_out: Option<String> = None;
    let mut files: Vec<&str> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                json_out = Some(match next_value(args, &mut i, "--json") {
                    Ok(value) => value,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return 2;
                    }
                });
                i += 1;
            }
            "-h" | "--help" => {
                println!(
                    "usage: schemkit parity <a.kicad_sch> <b.kicad_pcb> [--json FILE]\n\n\
Compares refs, values, net membership and footprint assignment; exits 1 when they differ."
                );
                return 0;
            }
            other if other.starts_with('-') => {
                eprintln!("unknown option '{other}'");
                return 2;
            }
            other => {
                files.push(other);
                i += 1;
            }
        }
    }
    if files.len() != 2 {
        eprintln!("usage: schemkit parity <a.kicad_sch> <b.kicad_pcb> [--json FILE]");
        return 2;
    }
    let sch_text = match read_path(files[0]) {
        Ok(t) => t,
        Err(reason) => {
            eprintln!("error: {reason}");
            return 2;
        }
    };
    let pcb_text = match read_path(files[1]) {
        Ok(t) => t,
        Err(reason) => {
            eprintln!("error: {reason}");
            return 2;
        }
    };
    let project = match schemkit_core::kicad::parse_kicad_sch(&sch_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("schematic parse error: {}", e);
            return 2;
        }
    };
    print_import_diagnostics(Some(&project));
    let pcb = match schemkit_core::pcb::parse_kicad_pcb(&pcb_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("pcb parse error: {}", e);
            return 2;
        }
    };
    // The footprint *assignment* needs the sheet text: `ProjectComponent` does not
    // keep the symbol's `Footprint` property. Without this call every package in the
    // design could be replaced and the report still said `PARITY OK` with exit 0 —
    // a wrong answer, not a missing one (03-A7 / WB-01).
    let schematic_footprints = match schemkit_core::pcb::schematic_footprints(&sch_text) {
        Ok(pairs) => pairs,
        Err(e) => {
            eprintln!("schematic footprint scan: {}", e);
            return 2;
        }
    };
    let r = schemkit_core::pcb::parity_with_footprints(&project, &pcb, &schematic_footprints);

    println!(
        "schematic: {} components, {} pins on nets ({} unnamed nets)",
        project
            .components
            .iter()
            .filter(|c| !c.id.starts_with('#'))
            .count(),
        r.schematic_pins,
        r.unnamed_schematic
    );
    println!(
        "board:     {} footprints, {} pads on nets ({} unnamed nets)",
        pcb.footprints
            .iter()
            .filter(|f| !f.reference.starts_with('#'))
            .count(),
        r.pcb_pads,
        r.unnamed_pcb
    );
    println!();
    if r.is_clean() {
        println!("PARITY OK - refs, values and nets match");
    } else {
        println!("PARITY DIFFERENCES");
    }
    let show = |items: &[String], label: &str| {
        for x in items.iter().take(25) {
            println!("  {} {}", label, x);
        }
        if items.len() > 25 {
            println!("  ... and {} more", items.len() - 25);
        }
    };
    if !r.schematic_only.is_empty() {
        println!("only in schematic ({}):", r.schematic_only.len());
        show(&r.schematic_only, "sch-only:");
    }
    if !r.pcb_only.is_empty() {
        println!("only on the board ({}):", r.pcb_only.len());
        show(&r.pcb_only, "pcb-only:");
    }
    // The two statements that are not comparisons. `PARITY DIFFERENCES` with no
    // reason next to it is the shape of a wrong answer: the reader is told the
    // design disagrees with itself and nothing says why (03-A15 / seam 1).
    if !r.schematic_incomplete.is_empty() {
        println!("schematic not fully imported: {}", r.schematic_incomplete);
        println!(
            "  (nothing below compares the whole design: the sheet holds parts this reader did not import)"
        );
    }
    if !r.board_unmodelled.is_empty() {
        println!(
            "board constructs this reader does not model ({}):",
            r.board_unmodelled.len()
        );
        show(&r.board_unmodelled, "unmodelled:");
    }
    // A footprint the board marks as mechanical is not a missing part, but it must
    // not vanish either: it is listed separately, with its attribute spelled out.
    if !r.mechanical_skipped.is_empty() {
        println!(
            "mechanical footprints skipped ({}):",
            r.mechanical_skipped.len()
        );
        show(&r.mechanical_skipped, "mechanical:");
    }
    if !r.value_mismatch.is_empty() {
        println!("value mismatch ({}):", r.value_mismatch.len());
        for (r0, a, b) in r.value_mismatch.iter().take(25) {
            println!("  {:<10} schematic={:<12} pcb={}", r0, a, b);
        }
    }
    if !r.net_diff.is_empty() {
        println!("net differences ({}):", r.net_diff.len());
        for d in r.net_diff.iter().take(25) {
            println!("  net {}", d.net);
            if !d.only_schematic.is_empty() {
                println!("     only in schematic: {}", d.only_schematic.join(" "));
            }
            if !d.only_pcb.is_empty() {
                println!("     only on the board: {}", d.only_pcb.join(" "));
            }
        }
        if r.net_diff.len() > 25 {
            println!("  ... and {} more", r.net_diff.len() - 25);
        }
    }
    // A package the two sides place differently is the difference a "did I push
    // the edits?" check exists for, and it used to reach neither this text nor
    // the JSON (03-A7).
    if !r.footprint_mismatch.is_empty() {
        println!("footprint mismatch ({}):", r.footprint_mismatch.len());
        for (reference, schematic, board) in r.footprint_mismatch.iter().take(25) {
            println!(
                "  {:<10} schematic={:<24} pcb={}",
                reference, schematic, board
            );
        }
        if r.footprint_mismatch.len() > 25 {
            println!("  ... and {} more", r.footprint_mismatch.len() - 25);
        }
    }
    // A part the board carries and the schematic assigns no package to is one
    // KiCAD deletes on "update PCB from schematic" — the reverse of a mismatch,
    // and equally invisible before.
    if !r.footprint_unassigned.is_empty() {
        println!(
            "footprint not assigned in the schematic ({}):",
            r.footprint_unassigned.len()
        );
        show(&r.footprint_unassigned, "unassigned:");
    }
    // Two footprints under one reference: the second one used to match the
    // first through the base-reference fallback (03-A5).
    if !r.duplicate_board_reference.is_empty() {
        println!(
            "duplicate board reference ({}):",
            r.duplicate_board_reference.len()
        );
        show(&r.duplicate_board_reference, "dup-ref:");
    }
    // A placed footprint with no `Reference` property takes no part in a
    // pin-by-pin comparison — nothing identifies it — so it is named here
    // instead of being dropped in silence (03-A6).
    if !r.unnamed_footprints.is_empty() {
        println!(
            "board footprints without a Reference ({}):",
            r.unnamed_footprints.len()
        );
        show(&r.unnamed_footprints, "unnamed:");
    }
    if let Some(path) = &json_out {
        let doc = serde_json::json!({
            "schematic": files[0],
            "pcb": files[1],
            "clean": r.is_clean(),
            "schematic_only": r.schematic_only,
            "pcb_only": r.pcb_only,
            "mechanical_skipped": r.mechanical_skipped,
            "value_mismatch": r.value_mismatch.iter().map(|(a,b,c)| serde_json::json!({"ref": a, "schematic": b, "pcb": c})).collect::<Vec<_>>(),
            "net_diff": r.net_diff.iter().map(|d| serde_json::json!({"net": d.net, "only_schematic": d.only_schematic, "only_pcb": d.only_pcb})).collect::<Vec<_>>(),
            "footprint_mismatch": r.footprint_mismatch.iter().map(|(a,b,c)| serde_json::json!({"ref": a, "schematic": b, "pcb": c})).collect::<Vec<_>>(),
            "footprint_unassigned": r.footprint_unassigned,
            "duplicate_board_reference": r.duplicate_board_reference,
            "unnamed_footprints": r.unnamed_footprints,
            // Not comparisons, and the reason a clean-looking report can still be
            // exit 1: without these two keys a machine reader of the JSON has no
            // way to tell "the design agrees" from "there was nothing to compare".
            "schematic_incomplete": r.schematic_incomplete,
            "board_unmodelled": r.board_unmodelled,
            "import_diagnostics": project.import_diagnostics,
            "counts": {"schematic_pins": r.schematic_pins, "pcb_pads": r.pcb_pads},
        });
        if !write_export(
            path,
            &serde_json::to_string_pretty(&doc).unwrap_or_default(),
            "parity report",
        ) {
            return 1;
        }
    }
    if r.is_clean() { 0 } else { 1 }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) == Some("parity") {
        exit(run_parity(&args));
    }
    let mut opts = match parse_opts(&args[1..]) {
        Ok(ParsedOpts::Help) => {
            print_help();
            return;
        }
        Ok(ParsedOpts::Version) => {
            println!("schemkit {VERSION}");
            return;
        }
        Ok(ParsedOpts::Run(opts)) => opts,
        Err(e) => {
            eprintln!("error: {e}. Use --help.");
            exit(2);
        }
    };
    // Before any I/O: a connectivity query short-circuits the rest of the run,
    // and a flag that cannot fire would be dropped in silence.
    if let Err(e) = query_export_conflict(&opts) {
        eprintln!("error: {e}");
        exit(2);
    }
    let text = match read_input(&opts) {
        Ok(text) => text,
        Err(reason) => {
            eprintln!("error: {reason}");
            exit(1);
        }
    };

    let mut deck_text = text.clone();
    let lower = opts.input.to_lowercase();
    let is_project = lower.ends_with(".skproj");
    let is_kicad = lower.ends_with(".kicad_sch") || lower.ends_with(".sch");
    // The suffix is a hint; the content is the evidence. A KiCad document under
    // any other name — `design.kicad_sch.bak`, `.orig`, no extension — used to
    // be handed to the SPICE parser and be told it had malformed syntax, which
    // named neither the format nor the way out (03-A9).
    match kicad_root(&text) {
        Some(root) if root == "kicad_sch" && is_kicad => {}
        Some(root) => {
            eprintln!("error: {}", misnamed_kicad(&opts.input, root));
            exit(1);
        }
        None => {}
    }
    let mut project: Option<Project> = None;
    let mut loaded_deck: Option<Loaded> = None;
    // What the deck's own directives said, held until the deck has served the one
    // purpose that does not need it to be runnable (`--netlist-out`).
    let mut directive_error: Option<String> = None;
    let mut refused_directives: Vec<String> = Vec::new();
    let mut translated_directives: Vec<String> = Vec::new();
    let (sch, title) = if is_kicad {
        let proj = match parse_kicad_sch(&text) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("KiCAD import error: {}", e);
                exit(1);
            }
        };
        print_import_diagnostics(Some(&proj));
        let s = match proj.compile() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("compile error: {}", e);
                exit(1);
            }
        };
        let t = proj.title.clone();
        project = Some(proj);
        (s, t)
    } else if is_project {
        let proj: Project = match Project::from_json(&text) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("project parse error: {}", e);
                exit(1);
            }
        };
        print_import_diagnostics(Some(&proj));
        if opts.tran.is_none()
            && let Some(t) = &proj.tran
        {
            opts.tran = Some((t.tstep, t.tstop));
        }
        if opts.ac.is_none()
            && let Some(a) = &proj.ac
        {
            opts.ac = Some((a.f0, a.f1, a.points));
        }
        let s = match proj.compile() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("compile error: {}", e);
                exit(1);
            }
        };
        let t = proj.title.clone();
        project = Some(proj);
        (s, t)
    } else {
        // `stdin` has no path to hand to `load_file`: it opens includes relative
        // to the deck, and there is no deck path. Reading it as text is the same
        // flattening minus that search path, and it is said on stderr rather than
        // left to be discovered as a missing model card.
        let loaded = if opts.stdin {
            eprintln!(
                "note: reading the deck from stdin; .include is looked up in the working directory only"
            );
            schemkit_core::netlist::load_text(&text, None, &opts.lib_paths)
                .map_err(|e| format!("stdin: {e}"))
        } else {
            load_file(std::path::Path::new(&opts.input), &opts.lib_paths)
        };
        match loaded {
            Ok(loaded) => {
                for d in &loaded.diagnostics {
                    eprintln!("warning: {}", d);
                }
                deck_text = loaded.text.clone();
                // The directive verdict is *held*, not acted on: `--netlist-out`
                // writes the deck as loaded, and a deck whose `.ac` this engine
                // cannot run is still exactly the deck that came in (02:Q-06).
                // Reading directives used to sit above that write, so one
                // unsupported line cost the user the file as well.
                match parse_directives(&loaded.text) {
                    Ok(found) => {
                        if opts.tran.is_none() {
                            opts.tran = found.tran;
                        }
                        opts.uic |= found.uic;
                        if opts.ac.is_none() {
                            opts.ac = found.ac;
                        }
                        refused_directives = found.refused;
                        translated_directives = found.translated;
                    }
                    Err(e) => {
                        directive_error = Some(e);
                    }
                }
                // `--netlist-out` writes the deck, and the deck is what was
                // loaded: keep the whole thing (02:Q-06).
                let schematic = loaded.schematic.clone();
                loaded_deck = Some(loaded);
                (schematic, "Netlist".into())
            }
            Err(e) => {
                // The loader appends the diagnostics it collected to the error,
                // so this prints which model parameter was unreadable too.
                eprintln!("parse error: {}", e);
                exit(1);
            }
        }
    };

    if let Some(path) = &opts.netlist_out {
        // Decision 02:Q-06: a deck in is a deck out. `to_netlist` serializes the
        // *compiled schematic* — components and model cards, no `.tran`, no
        // `.op`, no `.meas`, no `.subckt`, and `.param` values already
        // substituted — so `--netlist-out` wrote a file ngspice refuses and a
        // reader cannot check against the original (02:O-08). A KiCad sheet or a
        // project has no deck behind it, so those keep the component form.
        if opts.stdin {
            eprintln!(
                "error: --netlist-out needs a file input; a deck read from stdin has no path to write to"
            );
            exit(2);
        }
        let text = match &loaded_deck {
            Some(loaded) => to_deck(loaded),
            None => to_netlist(&sch),
        };
        exit(if write_export(path, &text, "netlist") {
            0
        } else {
            1
        });
    }
    // Past this point the deck is read to be *run*, so a directive the engine
    // cannot honour stops the run instead of being dropped from it.
    for note in &translated_directives {
        eprintln!("{note}");
    }
    if let Some(e) = directive_error {
        eprintln!("directive parse error: {}", e);
        exit(2);
    }
    if let Err(e) = validate_analysis_options(&opts) {
        eprintln!("error: {e}");
        exit(2);
    }
    if let Err(e) = flag_without_its_pair(&opts) {
        eprintln!("error: {e}");
        exit(2);
    }

    // ---- connectivity queries (for tooling / AI agents) ---------------------
    if opts.inspect || opts.nets || opts.net.is_some() || opts.part.is_some() || opts.find.is_some()
    {
        let (dc_report, dc_error) = solve_dc_for_query(&sch);
        exit(run_queries(
            &opts,
            &title,
            project.as_ref(),
            &sch,
            dc_report.as_ref(),
            dc_error.as_deref(),
        ));
    }

    // Always run DC operating point.
    let dc = match solve_dc(&sch) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("DC solve failed: {}", e);
            exit(1);
        }
    };
    if dc
        .node_voltages
        .iter()
        .chain(dc.source_currents.iter())
        .any(|v| !v.is_finite())
    {
        eprintln!("DC solve returned non-finite data");
        exit(1);
    }
    let dc_report = DcReport::from(&sch, &dc);

    // A deck directive this engine will not perform is a refusal, not a note: it
    // is named on stderr and the run leaves a non-zero code, because "exit 0" here
    // would be read as "the sweep you asked for happened".
    let mut analysis_failed = false;
    for reason in &refused_directives {
        eprintln!("{}", reason);
        analysis_failed = true;
    }

    // `source_refdes` names the branch currents in the same order the solver does,
    // so the text print and the JSON cannot disagree about which is which.
    let source_refdes = voltage_source_refdes(&sch);

    if !opts.headless {
        println!("== DC operating point == ({})", title);
        for (i, v) in dc_report.node_voltages.iter().enumerate() {
            println!("  V({}) = {:.6} V", sch.nets[i].name, v);
        }
        for (i, cur) in dc_report.source_currents.iter().enumerate() {
            let Some(name) = source_refdes.get(i) else {
                continue;
            };
            println!("  I({}) = {:.6e} A", name, cur);
        }
    }

    let mut tran_report: Option<TransientReport> = None;
    if let Some((tstep, tstop)) = opts.tran {
        let run = if opts.uic {
            solve_transient_uic(&sch, tstep, tstop)
        } else {
            solve_transient(&sch, tstep, tstop)
        };
        match run {
            Ok(tr) => {
                // A model limit the run ran into is a documented answer, not a
                // silent one (01:D-03), and the trajectory is printed unchanged
                // below: a BJT whose `TR` charge saturated drags its collector
                // below ground, which no surrounding circuit can do. Without
                // this word the user reads an impossible waveform that looks
                // exactly like a real one. Always on stderr — `--headless`
                // suppresses the trace, not the diagnosis.
                for warning in &tr.warnings {
                    eprintln!("warning: {warning}");
                }
                if tr.t.iter().any(|v| !v.is_finite())
                    || tr.node_voltages.iter().flatten().any(|v| !v.is_finite())
                {
                    eprintln!("transient returned non-finite data");
                    analysis_failed = true;
                } else {
                    let rep = TransientReport::from(&sch, &tr);
                    if !opts.headless {
                        println!("\n== Transient (dt={} s, stop={} s) ==", tstep, tstop);
                        for (k, _v) in rep.node_voltages.iter().enumerate() {
                            let mut line = format!("  t={:.6}: ", rep.t[k]);
                            for (i, nv) in rep.node_voltages[k].iter().enumerate() {
                                if sch.nets[i].name == "0" {
                                    continue;
                                }
                                line.push_str(&format!("{}={:.6} ", sch.nets[i].name, nv));
                            }
                            println!("{}", line);
                        }
                    }
                    tran_report = Some(rep);
                }
            }
            Err(e) => {
                eprintln!("transient failed: {}", e);
                analysis_failed = true;
            }
        }
    }

    let mut ac_report: Option<AcReport> = None;
    if let Some((f0, f1, n)) = opts.ac {
        let freqs: Vec<f64> = (0..n)
            .map(|k| f0 * (f1 / f0).powf(k as f64 / (n - 1) as f64))
            .collect();
        let mut results = Vec::with_capacity(n);
        let mut ac_ok = true;
        for &f in &freqs {
            match solve_ac(&sch, f, &dc) {
                Ok(r) => {
                    if r.node_voltages
                        .iter()
                        .any(|v| !v.re.is_finite() || !v.im.is_finite())
                    {
                        eprintln!("ac returned non-finite data at {} Hz", f);
                        ac_ok = false;
                        break;
                    }
                    results.push(r);
                }
                Err(e) => {
                    eprintln!("ac failed at {} Hz: {}", f, e);
                    ac_ok = false;
                    break;
                }
            }
        }
        if !ac_ok {
            analysis_failed = true;
        } else {
            let rep = AcReport::from(&sch, &freqs, &results);
            if !opts.headless {
                println!("\n== AC sweep ({} pts, {}..{} Hz) ==", n, f0, f1);
                for (k, f) in freqs.iter().enumerate() {
                    let mut line = format!("  f={:>12.3} Hz:", f);
                    for (i, v) in rep.node_voltages[k].iter().enumerate() {
                        if sch.nets[i].name == "0" {
                            continue;
                        }
                        // A node with no response has no angle: printing `NaNdeg`
                        // would put a non-number where a measurement belongs.
                        let deg = match v.try_phase() {
                            Ok(phase) => format!("{}deg", phase.to_degrees()),
                            Err(_) => NO_RESPONSE.to_string(),
                        };
                        line.push_str(&format!("  {}={:.6}/{}", sch.nets[i].name, v.mag(), deg));
                    }
                    println!("{}", line);
                }
            }
            ac_report = Some(rep);
        }
    }

    // ---- post-processing: .meas + PSD -------------------------------------
    let net_names: Vec<&str> = sch.nets.iter().map(|n| n.name.as_str()).collect();
    // The reason is kept, not just printed: it is the top-level `error` of the
    // `--meas-json` document, which is the only way a script learns it without
    // scraping stderr (04-D1/A).
    let (specs, parse_error) = match parse_meas(&deck_text, &net_names) {
        Ok(v) => (v, None),
        Err(e) => {
            eprintln!("measurement parse: {}", e);
            analysis_failed = true;
            (Vec::new(), Some(e))
        }
    };
    let mut results: Vec<MeasResult> = Vec::new();
    if !specs.is_empty() {
        if let Some(rep) = &tran_report {
            results.extend(eval_tran(&specs, &rep.t, &rep.node_voltages));
        }
        if let Some(rep) = &ac_report {
            results.extend(eval_ac(&specs, &rep.freq, &rep.node_voltages));
        }
        if results.is_empty() {
            eprintln!("no requested analysis was available for .meas statements");
            analysis_failed = true;
        }
        if !results.is_empty() {
            // Decision 04-D2/B: `--headless` means *no interactive text at all*.
            // The flag used to suppress the DC/transient/AC tables and then print
            // `== Measurements ==` and `== PSD of ==` anyway, so a "headless" run
            // in a script still wrote a table to stdout. What the flag does not
            // suppress is the reason on stderr, and what it costs is stated in
            // `--help`: the numbers are in `--meas-json`, which is written whether
            // the run succeeded or not (decision 04-D1/A).
            if !opts.headless {
                println!("\n== Measurements ==");
            }
            for r in &results {
                if r.ok && r.value.is_finite() {
                    if !opts.headless {
                        println!("  {:<18} = {:.6} {}", r.name, r.value, r.unit);
                    }
                } else {
                    // "<not found>" alone hides why, and the reason is the only
                    // thing that tells 99 V from a missing record.
                    if !opts.headless {
                        println!("  {:<18} = <not found>", r.name);
                    }
                    eprintln!(
                        "measurement '{}' failed: {}",
                        r.name,
                        r.error.as_deref().unwrap_or("unknown reason")
                    );
                    analysis_failed = true;
                }
            }
        }
    }

    let mut psd_row: Option<serde_json::Value> = None;
    if let Some(node) = &opts.psd {
        if let Some(rep) = &tran_report {
            if let Some(i) = rep.net_names.iter().position(|n| n == node) {
                let y: Vec<f64> = rep.node_voltages.iter().map(|row| row[i]).collect();
                let spec = psd(&rep.t, &y);
                if spec.freqs.is_empty()
                    || !spec.df.is_finite()
                    || spec.freqs.iter().any(|v| !v.is_finite())
                    || spec.psd.iter().any(|v| !v.is_finite())
                {
                    eprintln!("--psd needs a finite transient record with at least four samples");
                    analysis_failed = true;
                } else {
                    let first = spec.freqs.first().copied().unwrap_or(0.0);
                    let last = spec.freqs.last().copied().unwrap_or(0.0);
                    let (mut f1, mut f2) = opts.psd_band.unwrap_or((first * 10.0, last / 10.0));
                    if !(f2 > f1) {
                        f1 = first.max(spec.df);
                        f2 = last;
                    }
                    // The one place a slope is classified is `spectral_slope_checked` (04-D5/B).
                    // This used to re-derive the verdict from the numbers — a manual
                    // `fit_bins < 4`, a "Hann leakage signature" guess at ≈ −60 dB/dec and its
                    // own colour thresholds — and printed `white / pink / red-brown` for a band a
                    // single tone owned: a pure 1 kHz sine came out as `between white and pink`,
                    // and the step response of `demos/v_r_c_gnd.cir` as `red/brown` with
                    // R² = 0.981 (D-27). A colour is a claim about the signal; it only survives a
                    // fit the core calls clean.
                    let fit = spectral_slope_checked(&spec, f1, f2, 10);
                    let (slope, r2, fit_bins) = (fit.slope, fit.r2, fit.bins);
                    let (band_mean, band_rel_db) =
                        schemkit_core::measure::band_level(&spec, f1, f2);
                    if !slope.is_finite()
                        || !r2.is_finite()
                        || !band_mean.is_finite()
                        || !band_rel_db.is_finite()
                    {
                        eprintln!("--psd produced non-finite data");
                        analysis_failed = true;
                    } else {
                        // A level verdict, not a slope verdict: 80 dB below the strongest bin of
                        // the record means the band holds no signal at all, whatever its slope.
                        let no_signal = band_rel_db < -80.0;
                        let narrow = fit.warning == SlopeWarning::NarrowBand;
                        let colour = if slope < -13.0 {
                            "red/brown"
                        } else if slope < -6.0 {
                            "pink"
                        } else {
                            "between white and pink"
                        };
                        let character = if narrow {
                            "band-too-narrow"
                        } else if no_signal {
                            "no-signal-in-band"
                        } else {
                            match fit.warning {
                                SlopeWarning::ToneLike => "tone-in-band",
                                SlopeWarning::PoorFit => "poor-fit",
                                // `NarrowBand` is answered above; `None` is the only verdict a
                                // colour word may follow.
                                _ => colour,
                            }
                        };
                        // Both the print and the row are gated on `--headless`
                        // for the same reason as the measurement table above
                        // (decision 04-D2/B).
                        if !opts.headless {
                            println!("\n== PSD of {} ==", node);
                            println!(
                                "  {} bins, df = {:.3} Hz, band {:.1}..{:.1} Hz ({})",
                                spec.freqs.len(),
                                spec.df,
                                f1,
                                f2,
                                if opts.psd_band.is_some() {
                                    "from --psd-band"
                                } else {
                                    "default: 10*df .. max/10; pass --psd-band to change"
                                }
                            );
                            // Two peaks, named as two peaks. `band_level` compares the
                            // band mean against the strongest bin of the *whole record*, so
                            // "N dB below peak" used to read as a level in the band when it
                            // was a level against something outside it (04-B14). The in-band
                            // number is the one that describes the band, and it is the same
                            // figure the `tone-in-band` verdict is built from.
                            println!(
                                "  mean PSD in band = {:.3e} V^2/Hz ({:.1} dB below the strongest bin of the whole record)",
                                band_mean, band_rel_db
                            );
                            if let Some((_, above_mean)) = fit.in_band_peak {
                                println!(
                                    "  strongest bin in band = {:.1} dB above the band mean",
                                    above_mean
                                );
                            }
                            if narrow {
                                println!(
                                    "  slope = unreliable: only {} log-spaced bin(s) in the band",
                                    fit_bins
                                );
                                println!("  (widen the band; 10+ bins give a stable fit)");
                            } else if no_signal {
                                println!(
                                    "  slope = {:.2} dB/decade (R^2 = {:.3}) -> NO SIGNAL in this band",
                                    slope, r2
                                );
                                println!(
                                    "  (this is the Hann window leakage signature, not the signal:"
                                );
                                println!("   pick a band where the signal actually lives)");
                            } else {
                                let slope_line =
                                    format!("  slope = {:.2} dB/decade (R^2 = {:.3})", slope, r2);
                                match fit.warning {
                                    SlopeWarning::ToneLike => {
                                        // The measurement behind the verdict, not the word: how far the
                                        // band's strongest bin stands above the band's mean. Only the
                                        // dB — the pair's first element is that bin's *power*
                                        // (V^2/Hz), not its frequency.
                                        match fit.in_band_peak {
                                            Some((_, above_mean)) => println!(
                                                "  slope = {:.2} dB/decade (R^2 = {:.3}) -> tone-in-band: \
                         the strongest bin of the band is {:.1} dB above the band mean, \
                         so the fitted slope is that one line, not the noise",
                                                slope, r2, above_mean
                                            ),
                                            None => println!(
                                                "  slope = {:.2} dB/decade (R^2 = {:.3}) -> tone-in-band",
                                                slope, r2
                                            ),
                                        }
                                        println!(
                                            "  (a noise colour needs a band no single line dominates; move the \
                     band off that line)"
                                        );
                                    }
                                    SlopeWarning::PoorFit => {
                                        println!("{slope_line} -> poor fit: R^2 = {:.3}", r2);
                                        println!(
                                            "  (the band is not a straight line in log-log, so it has no"
                                        );
                                        println!("   single dB/decade slope to report)");
                                    }
                                    _ => println!("{slope_line} -> {character}"),
                                }
                            }
                            // `slope` and `r2` are derived numbers: a least-squares fit
                            // over a binned spectrum, not a measurement of the signal.
                            // The line above is the number, this one says what it is.
                            println!(
                                "  (slope and R^2 are a least-squares fit of {} log-spaced bin(s) over the band, not a measured property of the signal)",
                                fit_bins
                            );
                        }
                        psd_row = Some(serde_json::json!({
                            "node": node,
                            "band": [f1, f2],
                            "band_source": if opts.psd_band.is_some() { "--psd-band" } else { "default" },
                            "mean_psd": band_mean,
                            "band_below_peak_db": band_rel_db,
                            "slope_db_per_decade": slope,
                            "r2": r2,
                            "character": character,
                            "fit_bins": fit_bins,
                            // The same warning the word came from, machine-readable (04-D5/B).
                            "warning": match fit.warning {
                                SlopeWarning::None => "none",
                                SlopeWarning::NarrowBand => "narrow-band",
                                SlopeWarning::PoorFit => "poor-fit",
                                SlopeWarning::ToneLike => "tone-in-band",
                            },
                            "in_band_peak_db_above_mean": fit.in_band_peak.map(|(_, db)| db),
                        }));
                    }
                }
            } else {
                eprintln!("--psd: unknown node '{}'", node);
                analysis_failed = true;
            }
        } else {
            eprintln!("--psd needs a transient analysis (add --tran or a .tran directive)");
            analysis_failed = true;
        }
    }

    let mut export_ok = true;
    if let Some(path) = &opts.meas_json {
        // Written whether the run failed or not (04-D1/A). The export used to
        // sit *below* `exit(1)`, so a failed run produced no document at all and
        // the `error`/`failed` keys the contract promises could never appear —
        // the reason of a failed measurement existed only on stderr, for a
        // script to scrape. The exit code stays 1: a failed run is still a
        // failed run, it just says so in a machine-readable place as well.
        match meas_json(&results, psd_row.as_ref(), parse_error.as_deref()) {
            Ok(document) => {
                if !write_export(path, &document, "measurements") {
                    export_ok = false;
                }
            }
            Err(e) => {
                eprintln!("measurement export refused: {}", e);
                export_ok = false;
            }
        }
    }

    if analysis_failed {
        exit(1);
    }

    if let Some(path) = &opts.csv {
        // `both:FILE` is refused below (two analyses, one file); the default — one file, transient
        // wins, AC dropped with a note — made the second half of a two-analysis run
        // silently absent (04-B7). Asking for the file is asking for the analyses.
        let both_here = tran_report.is_some() && ac_report.is_some();
        let (path, want_both) = match path.strip_prefix("both:") {
            Some(rest) if !rest.is_empty() => (rest.to_string(), true),
            Some(_) => {
                eprintln!("error: --csv both: needs a file name, e.g. --csv both:out.csv");
                exit(2);
            }
            None => (path.clone(), false),
        };
        if !both_here && want_both {
            eprintln!("error: --csv both: needs a transient and an AC analysis in the same run");
            exit(2);
        }
        if want_both {
            // Two analyses, two different tables — one file cannot hold both, and
            // `fs::write` truncates: writing the transient and then the AC sweep
            // left the user a file that did not contain the transient, right after
            // the tool said it wrote it. The lossy half-result is not an option,
            // and two header rows in one CSV are not a document either. `--json`
            // holds both analyses in one file and is the way to ask for this.
            eprintln!(
                "error: --csv both:{path} cannot hold two analyses: the transient and the AC \
                 sweep are different tables, and writing both would leave only the last one \
                 in the file (use --json, which carries both)"
            );
            exit(2);
        } else {
            // The tool exports one analysis per file; say which one, otherwise a
            // missing AC sweep is indistinguishable from a DC-only deck.
            let (kind, content) = if let Some(rep) = &tran_report {
                ("transient", rep.to_csv())
            } else if let Some(rep) = &ac_report {
                ("AC sweep", rep.to_csv())
            } else {
                ("DC operating point", dc_report.to_csv())
            };
            if both_here {
                eprintln!(
                    "note: --csv holds the transient only; --json carries both analyses in one document"
                );
            }
            if !write_export(&path, &content, &format!("{kind} CSV")) {
                export_ok = false;
            }
        }
    }

    if let Some(path) = &opts.json {
        match build_json(&dc_report, &source_refdes, &tran_report, &ac_report) {
            Ok(text) => {
                if !write_export(path, &text, "JSON") {
                    export_ok = false;
                }
            }
            Err(e) => {
                eprintln!("JSON export refused: {}", e);
                export_ok = false;
            }
        }
    }

    if let Some(path) = &opts.plot {
        let both_here = tran_report.is_some() && ac_report.is_some();
        let (path, want_both) = match path.strip_prefix("both:") {
            Some(rest) if !rest.is_empty() => (rest.to_string(), true),
            Some(_) => {
                eprintln!("error: --plot both: needs a file name, e.g. --plot both:out.svg");
                exit(2);
            }
            None => (path.clone(), false),
        };
        if !both_here && want_both {
            eprintln!("error: --plot both: needs a transient and an AC analysis in the same run");
            exit(2);
        }
        if want_both {
            // One SVG, two charts, and `fs::write` truncates: the second render
            // would leave a file without the first while the tool reported both
            // as written. Refuse instead of shipping half the answer.
            eprintln!(
                "error: --plot both:{path} cannot hold two charts: the transient and the AC \
                 sweep are different figures, and writing both would leave only the last one \
                 in the file"
            );
            exit(2);
        } else if let Some(rep) = &tran_report {
            let chart = transient_chart(&title, rep);
            if !write_export(&path, &chart.render(), "transient plot") {
                export_ok = false;
            }
        } else if let Some(rep) = &ac_report {
            let chart = ac_chart(&title, rep, opts.plot_db);
            if !write_export(&path, &chart.render(), "AC plot") {
                export_ok = false;
            }
        } else {
            eprintln!("no transient/AC analysis to plot");
            export_ok = false;
        }
        if both_here && !want_both {
            eprintln!(
                "note: --plot shows the transient only; use --plot both:{path} for both analyses"
            );
        }
    }

    exit(exit_code(true, export_ok));
}

/// One SVG of every net of a transient report.
fn transient_chart(title: &str, rep: &TransientReport) -> schemkit_plot::Chart {
    let mut chart = schemkit_plot::Chart::new(title, "time (s)", "voltage (V)");
    for n in &rep.net_names {
        if n == "0" {
            continue;
        }
        if let Some(s) = rep.series(n) {
            chart = chart.with_series(s);
        }
    }
    chart
}

/// One SVG of every net of an AC sweep.
///
/// `db` puts the magnitude axis in dB, floored at the tool-wide `DB_FLOOR_DB`.
/// For a filter everything interesting lives between −60 and 0 dB, and on a linear
/// `|V|` axis the whole roll-off is one pixel wide at the bottom — a plot that is
/// technically correct and practically useless (04-B5).
fn ac_chart(title: &str, rep: &AcReport, db: bool) -> schemkit_plot::Chart {
    let y_label = if db { "|V| (dB)" } else { "|V| (V)" };
    let mut chart = schemkit_plot::Chart::new(title, "frequency (Hz)", y_label).log_x();
    for n in &rep.net_names {
        if n == "0" {
            continue;
        }
        if let Some(mut s) = rep.magnitude_series(n, db) {
            if db {
                s.label = format!("|V({n})| dB");
            }
            chart = chart.with_series(s);
        }
    }
    chart
}

/// The voltage sources of a schematic, in the order the solver numbers the branch
/// currents of `DcReport::source_currents`.
///
/// The solver emits one current per voltage source, in component order; the text
/// print used to re-derive that by counting `VoltageSource` variants inline and the
/// JSON had no name at all, so `I(V1)` existed only in the human output (04-B6).
fn voltage_source_refdes(sch: &schemkit_core::Schematic) -> Vec<String> {
    sch.components
        .iter()
        .filter(|c| matches!(c, schemkit_core::Component::VoltageSource { .. }))
        .map(|c| c.name().to_string())
        .collect()
}

/// The combined `--json` document, assembled **through** the per-report exporters
/// `results.rs` exposes.
///
/// The two forms used to be written out by hand, one key at a time, in two files:
/// `--json` gave `{"nets", "dc", "transient", "ac"}` built here, while
/// `DcReport::to_json` / `TransientReport::to_json` / `AcReport::to_json` gave the
/// same slices for a reader that has only one of them. `DcReport::to_json` had no
/// production caller at all, so the two could drift without anything noticing
/// (04-B15). Now the combined document *is* the per-report documents merged, and a
/// test asserts the two agree byte for byte.
///
/// Every report is validated first, exactly like the per-report exporters: a
/// mismatched length used to be walked into by index and panic here, while the
/// same data answered `Err` one layer down (04-A12).
fn build_json(
    dc: &DcReport,
    source_refdes: &[String],
    tran: &Option<TransientReport>,
    ac: &Option<AcReport>,
) -> Result<String, String> {
    use std::collections::BTreeMap;
    let mut root = BTreeMap::new();
    // The DC slice, from its own exporter — then the branch currents, which is the
    // one field `DcReport` itself cannot name (it holds amplitudes and no refdes;
    // `voltage_source_refdes` supplies the names).
    let mut dc_slice: serde_json::Value =
        serde_json::from_str(&dc.to_json()?).map_err(|e| e.to_string())?;
    let dc_object = dc_slice
        .as_object_mut()
        .ok_or_else(|| "DC report did not serialize as an object".to_string())?;
    for (key, value) in dc_object.iter() {
        root.insert(key.clone(), value.clone());
    }
    let mut currents = serde_json::Map::new();
    for (i, current) in dc.source_currents.iter().enumerate() {
        // A current the solver produced without a name would land under a key
        // nobody can look up, so it is spelled out rather than numbered.
        let key = source_refdes
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("#{i}"));
        currents.insert(key, serde_json::Value::from(*current));
    }
    root.insert(
        "source_currents".to_string(),
        serde_json::Value::Object(currents),
    );

    if let Some(tr) = tran {
        let slice: serde_json::Value =
            serde_json::from_str(&tr.to_json()?).map_err(|e| e.to_string())?;
        let transient = slice.get("transient").cloned().unwrap_or(slice);
        root.insert("transient".to_string(), transient);
    }
    if let Some(ar) = ac {
        let slice: serde_json::Value =
            serde_json::from_str(&ar.to_json()?).map_err(|e| e.to_string())?;
        let ac_slice = slice.get("ac").cloned().unwrap_or(slice);
        root.insert("ac".to_string(), ac_slice);
    }
    Ok(serde_json::to_string_pretty(&root).unwrap())
}

// ---------------------------------------------------------------------------
// Connectivity queries
// ---------------------------------------------------------------------------

/// One component and the net attached to each of its pins.
struct Conn {
    refdes: String,
    kind: String,
    value: f64,
    synthetic: bool,
    /// (pin label, net name)
    pins: Vec<(String, String)>,
}

fn conns_from_project(p: &Project) -> Vec<Conn> {
    p.components
        .iter()
        .map(|c| {
            let labels: Vec<String> = if c.pin_labels.len() == c.nets.len() {
                c.pin_labels.clone()
            } else {
                (1..=c.nets.len()).map(|i| i.to_string()).collect()
            };
            Conn {
                refdes: c.id.clone(),
                kind: c.kind.as_str().to_string(),
                value: c.value,
                synthetic: c.synthetic,
                pins: labels
                    .into_iter()
                    .zip(c.nets.iter().cloned())
                    .map(|(l, n)| (if l.is_empty() { "?".to_string() } else { l }, n))
                    .collect(),
            }
        })
        .collect()
}

fn sch_kind(c: &schemkit_core::Component) -> &'static str {
    use schemkit_core::Component as C;
    match c {
        C::Resistor { .. } => "resistor",
        C::Capacitor { .. } => "capacitor",
        C::Inductor { .. } => "inductor",
        C::VoltageSource { .. } => "vsource",
        C::CurrentSource { .. } => "isource",
        C::Diode { .. } => "diode",
        C::Vcvs { .. } => "vcvs",
        C::Vccs { .. } => "vccs",
        C::Cccs { .. } => "cccs",
        C::Ccvs { .. } => "ccvs",
        C::Mosfet { .. } => "mosfet",
        C::Bjt { .. } => "bjt",
        C::Behavioral { .. } => "bsource",
    }
}

/// Terminals (net indices) a compiled component touches, in pin order.
fn terminals(c: &schemkit_core::Component) -> Vec<usize> {
    use schemkit_core::Component as C;
    match c {
        C::Resistor { n1, n2, .. }
        | C::Capacitor { n1, n2, .. }
        | C::Inductor { n1, n2, .. }
        | C::VoltageSource { n1, n2, .. }
        | C::CurrentSource { n1, n2, .. }
        | C::Diode { n1, n2, .. }
        | C::Cccs { n1, n2, .. }
        | C::Ccvs { n1, n2, .. } => vec![*n1, *n2],
        C::Vcvs { n1, n2, c1, c2, .. } | C::Vccs { n1, n2, c1, c2, .. } => {
            vec![*n1, *n2, *c1, *c2]
        }
        C::Bjt { nc, nb, ne, .. } => vec![*nc, *nb, *ne],
        C::Behavioral { n1, n2, .. } => vec![*n1, *n2],
        C::Mosfet { n1, n2, n3, n4, .. } => {
            let mut v = vec![*n1, *n2, *n3];
            if let Some(b) = n4 {
                v.push(*b);
            }
            v
        }
    }
}

fn schematic_value(c: &schemkit_core::Component) -> f64 {
    use schemkit_core::Component as C;
    match c {
        C::Resistor { ohms, .. } => *ohms,
        C::Capacitor { farads, .. } => *farads,
        C::Inductor { henries, .. } => *henries,
        C::VoltageSource { dc, .. } | C::CurrentSource { dc, .. } => *dc,
        C::Vcvs { gain, .. }
        | C::Vccs { gain, .. }
        | C::Cccs { gain, .. }
        | C::Ccvs { gain, .. } => *gain,
        _ => 0.0,
    }
}

fn terminal_labels(c: &schemkit_core::Component) -> Vec<String> {
    use schemkit_core::Component as C;
    match c {
        C::Bjt { .. } => vec!["C".into(), "B".into(), "E".into()],
        C::Vcvs { .. } | C::Vccs { .. } => vec!["+".into(), "-".into(), "c+".into(), "c-".into()],
        C::Mosfet { .. } => vec!["D".into(), "G".into(), "S".into(), "B".into()],
        _ => vec!["1".into(), "2".into()],
    }
}

fn conns_from_schematic(s: &schemkit_core::Schematic) -> Vec<Conn> {
    s.components
        .iter()
        .map(|c| {
            let labels = terminal_labels(c);
            Conn {
                refdes: c.name().to_string(),
                kind: sch_kind(c).to_string(),
                value: schematic_value(c),
                synthetic: false,
                pins: terminals(c)
                    .into_iter()
                    .enumerate()
                    .map(|(i, n)| {
                        (
                            labels
                                .get(i)
                                .cloned()
                                .unwrap_or_else(|| (i + 1).to_string()),
                            s.nets.get(n).map(|x| x.name.clone()).unwrap_or_default(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

fn net_pins(conns: &[Conn]) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut m: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for c in conns {
        for (pin, net) in &c.pins {
            if net.is_empty() {
                continue;
            }
            m.entry(net.clone())
                .or_default()
                .push(format!("{}.{}", c.refdes, pin));
        }
    }
    m
}

/// Pins on a single-pin net: `floating` when open, otherwise `no_connect`.
fn pin_issues(p: &Project) -> (Vec<String>, Vec<String>) {
    let mut count: std::collections::HashMap<&str, usize> = Default::default();
    for c in &p.components {
        for n in &c.nets {
            if !n.is_empty() {
                *count.entry(n.as_str()).or_default() += 1;
            }
        }
    }
    let mut floating = Vec::new();
    let mut no_connect = Vec::new();
    for c in &p.components {
        let labels: Vec<String> = if c.pin_labels.len() == c.nets.len() {
            c.pin_labels.clone()
        } else {
            (1..=c.nets.len()).map(|i| i.to_string()).collect()
        };
        for (i, net) in c.nets.iter().enumerate() {
            let label = labels
                .get(i)
                .cloned()
                .unwrap_or_else(|| (i + 1).to_string());
            let id = format!("{}.{}", c.id, label);
            let marked = c.pin_pts.get(i).is_some_and(|pt| {
                p.no_connects
                    .iter()
                    .any(|nc| (nc[0] - pt[0]).abs() < 0.05 && (nc[1] - pt[1]).abs() < 0.05)
            });
            // An empty net means the pin is deliberately open (KiCAD no_connect).
            if marked || net.is_empty() {
                no_connect.push(id);
                continue;
            }
            if count.get(net.as_str()).copied().unwrap_or(0) <= 1 {
                floating.push(id);
            }
        }
    }
    floating.sort();
    no_connect.sort();
    (floating, no_connect)
}

fn schematic_pin_issues(conns: &[Conn]) -> (Vec<String>, Vec<String>) {
    let nets = net_pins(conns);
    let mut floating = Vec::new();
    for c in conns {
        for (label, net) in &c.pins {
            if !net.is_empty() && nets.get(net).is_some_and(|pins| pins.len() <= 1) {
                floating.push(format!("{}.{}", c.refdes, label));
            }
        }
    }
    floating.sort();
    (floating, Vec::new())
}

fn voltage_of(s: &schemkit_core::Schematic, dc: Option<&DcReport>, net: &str) -> Option<f64> {
    let d = dc?;
    let i = s.nets.iter().position(|n| n.name == net)?;
    d.node_voltages.get(i).copied().filter(|v| v.is_finite())
}

/// DC operating point for a connectivity query, together with the reason it
/// could not be had.
///
/// `solve_dc(&sch).ok()` dropped the solver's own diagnosis — the net it could
/// not solve — on the floor. The query then printed `V=?` for every net and
/// `"voltage": null` for every one of them and exited **0**, on exactly the
/// decks the full path refuses with a named net: a silent "no voltages here"
/// that reads as "this circuit has no DC path in it" (04-A3). The structural
/// answer is still worth having, so the reason travels with it and leaves as a
/// non-zero exit; the full path is left as the single wording of the failure.
fn solve_dc_for_query(s: &schemkit_core::Schematic) -> (Option<DcReport>, Option<String>) {
    match solve_dc(s) {
        Ok(dc) => {
            if dc
                .node_voltages
                .iter()
                .chain(dc.source_currents.iter())
                .any(|v| !v.is_finite())
            {
                (None, Some("DC solve returned non-finite data".to_string()))
            } else {
                (Some(DcReport::from(s, &dc)), None)
            }
        }
        Err(e) => (None, Some(e)),
    }
}

fn run_queries(
    opts: &Opts,
    title: &str,
    project: Option<&Project>,
    sch: &schemkit_core::Schematic,
    dc: Option<&DcReport>,
    dc_error: Option<&str>,
) -> i32 {
    let conns = match project {
        Some(p) => conns_from_project(p),
        None => conns_from_schematic(sch),
    };
    let nets = net_pins(&conns);
    let mut query_failed = false;

    // Said once, before any `V=?`: a reader has to be able to tell a solve that
    // failed from a net that simply has no DC path through it (04-A3).
    if let Some(reason) = dc_error {
        eprintln!("DC solve failed: {reason}");
        query_failed = true;
    }
    // The same argument one level up: a project the importer could only read in
    // part answers with a *subset* of the sheet, and a subset that exits 0 is
    // indistinguishable from the whole design. Named on stderr, in the JSON, and
    // in the exit code (seam 4).
    let partial = project.is_some_and(|p| !p.is_complete());
    if partial {
        eprintln!(
            "project only partially imported: the nets below are what the importer could read, not the whole document (parity reports the same as a difference, exit 1)"
        );
        query_failed = true;
    }

    if opts.inspect || opts.conn_out.is_some() {
        let mut comps = Vec::new();
        for c in &conns {
            let pins: Vec<serde_json::Value> = c
                .pins
                .iter()
                .map(|(pin, net)| serde_json::json!({ "pin": pin, "net": net }))
                .collect();
            comps.push(serde_json::json!({
                "ref": c.refdes,
                "kind": c.kind,
                "value": c.value,
                "synthetic": c.synthetic,
                "pins": pins,
            }));
        }
        let net_rows: Vec<serde_json::Value> = nets
            .iter()
            .map(|(name, pins)| {
                serde_json::json!({
                    "name": name,
                    "pins": pins,
                    "voltage": voltage_of(sch, dc, name),
                })
            })
            .collect();
        let (floating, nc) = project
            .map(pin_issues)
            .unwrap_or_else(|| schematic_pin_issues(&conns));
        let root = serde_json::json!({
            "file": opts.input,
            "title": title,
            "format": if project.is_some() { "project" } else { "netlist" },
            "counts": {
                "components": conns.len(),
                "nets": nets.len(),
                "pins": conns.iter().map(|c| c.pins.len()).sum::<usize>(),
            },
            "components": comps,
            "nets": net_rows,
            // The reason the voltages are missing, in the document as well as on
            // stderr: `--inspect` is read by agents that never see stderr, and
            // `"voltage": null` alone says nothing about why (04-A3).
            "dc_error": dc_error,
            // Same truth as `dc_error`, one level out: this document describes a
            // subset of the sheet. A reader that only looks at `nets` cannot see
            // that from the arrays alone (seam 4).
            "partial": partial,
            "issues": {
                "floating_pins": floating,
                "no_connect_pins": nc,
            },
            "import_diagnostics": project
                .map(|project| project.import_diagnostics.clone())
                .unwrap_or_default(),
        });
        let text = serde_json::to_string_pretty(&root).unwrap_or_default();
        match &opts.conn_out {
            Some(path) => {
                if !write_export(path, &text, "connectivity JSON") {
                    query_failed = true;
                }
            }
            None => println!("{}", text),
        }
        if opts.conn_out.is_some()
            && !opts.nets
            && opts.net.is_none()
            && opts.part.is_none()
            && opts.find.is_none()
        {
            return if query_failed { 1 } else { 0 };
        }
    }

    if opts.nets {
        for (name, pins) in &nets {
            let v = voltage_of(sch, dc, name)
                .map(|v| format!("V={:.4}", v))
                .unwrap_or_else(|| "V=?".into());
            println!(
                "{:<28} {:>3} pins  {:<12} {}",
                name,
                pins.len(),
                v,
                pins.join(" ")
            );
        }
    }

    if let Some(q) = &opts.net {
        let found: Vec<(String, Vec<String>)> = if let Some(pins) = nets.get(q) {
            vec![(q.clone(), pins.clone())]
        } else {
            nets.iter()
                .filter(|(n, _)| n.to_lowercase().contains(&q.to_lowercase()))
                .map(|(n, p)| (n.clone(), p.clone()))
                .collect()
        };
        if found.len() != 1 {
            if found.is_empty() {
                eprintln!("no net matches '{}'", q);
            } else {
                eprintln!(
                    "ambiguous net '{}': {}",
                    q,
                    found
                        .iter()
                        .map(|(n, _)| n.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            query_failed = true;
        } else {
            let (name, pins) = &found[0];
            let v = voltage_of(sch, dc, name)
                .map(|v| format!("{:.6} V", v))
                .unwrap_or_else(|| "?".into());
            println!("net {}  ({} pins, {})", name, pins.len(), v);
            for p in pins {
                println!("  {}", p);
            }
        }
    }

    if let Some(q) = &opts.part {
        let up = q.to_uppercase();
        let exact: Vec<&Conn> = conns
            .iter()
            .filter(|c| c.refdes.to_uppercase() == up)
            .collect();
        let hits = if exact.is_empty() {
            conns
                .iter()
                .filter(|c| c.refdes.to_uppercase().contains(&up))
                .collect()
        } else {
            exact
        };
        if hits.len() != 1 {
            if hits.is_empty() {
                eprintln!("no component matches '{}'", q);
            } else {
                eprintln!(
                    "ambiguous component '{}': {}",
                    q,
                    hits.iter()
                        .map(|c| c.refdes.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            query_failed = true;
        } else {
            let c = hits[0];
            println!("{}  {}  value={}", c.refdes, c.kind, c.value);
            for (pin, net) in &c.pins {
                let v = voltage_of(sch, dc, net)
                    .map(|v| format!("{:.4} V", v))
                    .unwrap_or_else(|| "?".into());
                println!("  {:<12} -> {:<24} {}", pin, net, v);
            }
        }
    }

    if let Some(q) = &opts.find {
        let ql = q.to_lowercase();
        let mut found = false;
        for c in conns.iter().filter(|c| {
            c.refdes.to_lowercase().contains(&ql) || c.kind.to_lowercase().contains(&ql)
        }) {
            found = true;
            println!(
                "component {}  {}  ({} pins)",
                c.refdes,
                c.kind,
                c.pins.len()
            );
        }
        for (name, pins) in nets.iter().filter(|(n, _)| n.to_lowercase().contains(&ql)) {
            found = true;
            println!("net {}  ({} pins)", name, pins.len());
        }
        if !found {
            eprintln!("no matches '{}'", q);
            query_failed = true;
        }
    }

    if query_failed { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schemkit_core::Cx;

    fn options(args: &[&str]) -> Opts {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        match parse_opts(&args).unwrap() {
            ParsedOpts::Run(opts) => opts,
            ParsedOpts::Help => panic!("unexpected help"),
            ParsedOpts::Version => panic!("unexpected version request"),
        }
    }

    #[test]
    fn option_parser_uses_engineering_suffixes() {
        let opts = options(&["input.cir", "--tran", "1u", "2m", "--ac", "1", "1Meg", "3"]);
        assert_eq!(opts.tran, Some((1e-6, 2e-3)));
        assert_eq!(opts.ac, Some((1.0, 1e6, 3)));
        assert!(validate_analysis_options(&opts).is_ok());
    }

    #[test]
    fn option_parser_rejects_unknown_and_missing_values() {
        let unknown: Vec<String> = ["input.cir", "--definitely-unknown"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert!(parse_opts(&unknown).is_err());
        let missing: Vec<String> = ["input.cir", "--json"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert!(parse_opts(&missing).is_err());
    }

    #[test]
    fn directives_are_strict_and_suffix_aware() {
        let values = parse_directives(".tran 1u 2m\n.ac 1 1Meg 3").unwrap();
        assert_eq!(values.tran, Some((1e-6, 2e-3)));
        assert!(!values.uic);
        assert_eq!(values.ac, Some((1.0, 1e6, 3)));
        let uic = parse_directives(".tran 1u 2m UIC").unwrap();
        assert!(uic.uic, "`.tran ... UIC` must request a rest start");
        match parse_opts(&["in.cir".to_string(), "--uic".to_string()]).unwrap() {
            ParsedOpts::Run(o) => assert!(o.uic, "--uic must reach the run options"),
            ParsedOpts::Help => panic!("--uic must not be parsed as help"),
            ParsedOpts::Version => panic!("--uic must not be parsed as --version"),
        }
        assert!(parse_directives(".tran 1 0").is_err());
        assert!(parse_directives(".ac 1 2 nope").is_err());
    }

    #[test]
    fn analysis_flags_are_capped_so_a_run_cannot_run_away() {
        let huge_ac = options(&["in.cir", "--ac", "1", "1000", "100000"]);
        let err = validate_analysis_options(&huge_ac).unwrap_err();
        assert!(err.contains("2000-point limit"), "{err}");
        let ok_ac = options(&["in.cir", "--ac", "1", "1000", "2000"]);
        assert!(validate_analysis_options(&ok_ac).is_ok());
        let huge_tran = options(&["in.cir", "--tran", "1e-12", "1"]);
        let err = validate_analysis_options(&huge_tran).unwrap_err();
        assert!(err.contains("2000000"), "{err}");
        let ok_tran = options(&["in.cir", "--tran", "1e-6", "1"]);
        assert!(validate_analysis_options(&ok_tran).is_ok());
    }

    #[test]
    fn a_query_cannot_swallow_an_export_flag() {
        let combined = options(&[
            "in.cir",
            "--inspect",
            "--csv",
            "out.csv",
            "--json",
            "out.json",
            "--plot",
            "o.svg",
        ]);
        let err = query_export_conflict(&combined).unwrap_err();
        for flag in ["--inspect", "--csv", "--json", "--plot"] {
            assert!(err.contains(flag), "{flag} missing from: {err}");
        }
        let simulated = options(&["in.cir", "--nets", "--tran", "1u", "1m", "--psd", "out"]);
        let err = query_export_conflict(&simulated).unwrap_err();
        assert!(err.contains("--tran") && err.contains("--psd"), "{err}");
        // Each side on its own is fine.
        assert!(query_export_conflict(&options(&["in.cir", "--inspect"])).is_ok());
        assert!(query_export_conflict(&options(&["in.cir", "--csv", "o.csv"])).is_ok());
        assert!(query_export_conflict(&options(&["in.cir", "--tran", "1u", "1m"])).is_ok());
    }

    #[test]
    fn failure_exit_code_is_nonzero() {
        assert_eq!(exit_code(true, true), 0);
        assert_eq!(exit_code(false, true), 1);
        assert_eq!(exit_code(true, false), 1);
    }

    #[test]
    fn export_directory_is_an_error() {
        assert!(!write_export("/", "data", "test"));
    }

    #[test]
    fn build_json_refuses_a_mismatched_report() {
        // `DcReport::to_json` answers `Err` on this report; the combined document
        // used to walk into `node_voltages[i]` and panic instead.
        let dc = DcReport {
            node_voltages: vec![],
            source_currents: vec![],
            net_names: vec!["0".into()],
        };
        let err = build_json(&dc, &[], &None, &None).expect_err("must refuse");
        assert!(err.contains("mismatch"), "{err}");
        // The transient and AC reports go through the same gate.
        let dc_ok = DcReport {
            node_voltages: vec![0.0],
            source_currents: vec![],
            net_names: vec!["0".into()],
        };
        let short_tran = TransientReport {
            t: vec![0.0, 1e-6],
            net_names: vec!["0".into()],
            node_voltages: vec![vec![0.0]],
        };
        assert!(build_json(&dc_ok, &[], &Some(short_tran), &None).is_err());
        let short_ac = AcReport {
            freq: vec![1.0],
            net_names: vec!["0".into(), "out".into()],
            node_voltages: vec![vec![Cx::ZERO]],
        };
        assert!(build_json(&dc_ok, &[], &None, &Some(short_ac)).is_err());
        assert!(build_json(&dc_ok, &[], &None, &None).is_ok());
    }

    #[test]
    fn build_json_marks_a_node_without_a_response() {
        let dc = DcReport {
            node_voltages: vec![0.0, 1.0, 0.0],
            source_currents: vec![],
            net_names: vec!["0".into(), "in".into(), "mid".into()],
        };
        let ac = AcReport {
            freq: vec![1.0, 10.0],
            net_names: vec!["0".into(), "in".into(), "mid".into()],
            node_voltages: vec![
                vec![Cx::ZERO, Cx::new(1.0, 0.0), Cx::ZERO],
                vec![Cx::ZERO, Cx::new(1.0, 0.0), Cx::ZERO],
            ],
        };
        let text = build_json(&dc, &[], &None, &Some(ac)).expect("valid reports");
        assert!(!text.contains("null") && !text.contains("NaN"), "{text}");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let phase = doc["ac"]["phase(mid)_deg"].as_array().expect("array");
        assert_eq!(phase.len(), 2, "the marked samples keep their slots");
        assert!(phase.iter().all(|s| s == NO_RESPONSE), "{phase:?}");
        assert_eq!(doc["ac"]["db_floor_db"], DB_FLOOR_DB);
    }

    #[test]
    fn the_parity_json_names_the_mechanical_footprints_it_skipped() {
        // `mechanical_skipped` was computed and then dropped from both the text
        // output and the JSON: the report said nothing about the board furniture
        // it deliberately ignored, so a reader could not tell a deliberate skip
        // from a clean match. Mutation check: renaming the JSON key turns this
        // test red.
        let dir = std::env::temp_dir().join("schemkit-parity-mech");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let sheet = dir.join("m.kicad_sch");
        let board = dir.join("m.kicad_pcb");
        let json = dir.join("m.json");
        let sheet_deck = r#"(kicad_sch (version 20231120) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (wire (pts (xy 105 100) (xy 135 100)))
  (label "in" (at 95 100 0))
  (label "mid" (at 120 100 0))
)"#;
        let footprint = |reference: &str, attr: &str| {
            let net = if attr.contains("board_only") {
                String::new()
            } else {
                "(net 1 \"/in\")".to_string()
            };
            format!(
                "  (footprint \"Resistor_SMD:R_0603\" (layer \"F.Cu\") (at 10 10)\n    {attr}\n    (property \"Reference\" \"{reference}\") (property \"Value\" \"1k\")\n    (pad \"1\" thru_hole circle (at 0 0) {net}))"
            )
        };
        let board_deck = format!(
            "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"/in\")\n{}\n{}\n)\n",
            footprint(
                "MH1",
                "(attr board_only exclude_from_pos_files exclude_from_bom)"
            ),
            footprint("R1", "(attr smd)")
        );
        std::fs::write(&sheet, sheet_deck).expect("sheet written");
        std::fs::write(&board, board_deck).expect("board written");
        let args: Vec<String> = [
            "schemkit",
            "parity",
            &sheet.to_string_lossy(),
            &board.to_string_lossy(),
            "--json",
            &json.to_string_lossy(),
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let _ = run_parity(&args);
        let text = std::fs::read_to_string(&json).expect("parity json written");
        let v: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        let skipped = v["mechanical_skipped"]
            .as_array()
            .expect("mechanical_skipped must be an array");
        assert!(
            skipped
                .iter()
                .any(|m| m.as_str().is_some_and(|s| s.contains("MH1"))),
            "the marked footprint must be listed as skipped: {text}"
        );
        let only = v["pcb_only"].as_array().expect("pcb_only must be an array");
        assert!(
            !only
                .iter()
                .any(|m| m.as_str().is_some_and(|s| s.contains("MH1"))),
            "and it must not be reported as missing from the schematic: {text}"
        );
    }

    #[test]
    fn help_states_the_floor_and_the_missing_response_marker() {
        let help = help_text();
        assert!(
            help.contains(&DB_FLOOR_DB.to_string()),
            "--help must name the dB floor the tool uses: {help}"
        );
        assert!(
            help.contains(NO_RESPONSE),
            "--help must say how a missing response is written: {help}"
        );
    }

    // -----------------------------------------------------------------
    // Wave C — the CLI/UI leftovers of backlog 04 (WC-04)
    // -----------------------------------------------------------------

    #[test]
    fn a_flag_that_cannot_fire_is_refused_instead_of_dropped() {
        // 04-A10. `--uic` on a deck with no transient has nothing to start; before,
        // this was exit 0 and an empty printout, i.e. a flag that does nothing
        // looks exactly like a flag that worked.
        let uic = options(&["in.cir", "--uic"]);
        assert!(uic.uic, "the flag itself must parse");
        let err = flag_without_its_pair(&uic).expect_err("--uic alone must be refused");
        assert!(err.contains("--uic") && err.contains("transient"), "{err}");
        // With a transient it fires, and stops being refused.
        let uic_with = options(&["in.cir", "--uic", "--tran", "1u", "1m"]);
        assert!(flag_without_its_pair(&uic_with).is_ok());

        let band = options(&["in.cir", "--psd-band", "1", "2"]);
        let err = flag_without_its_pair(&band).expect_err("--psd-band alone must be refused");
        assert!(err.contains("--psd-band") && err.contains("--psd"), "{err}");
        let band_with = options(&["in.cir", "--psd-band", "1", "2", "--psd", "out"]);
        assert!(flag_without_its_pair(&band_with).is_ok());

        let db = options(&["in.cir", "--plot-db"]);
        assert!(flag_without_its_pair(&db).is_err());
        assert!(
            flag_without_its_pair(&options(&["in.cir", "--plot-db", "--plot", "o.svg"])).is_ok()
        );

        // A deck with nothing to plot must not accept the dB switch either.
        assert!(flag_without_its_pair(&options(&["in.cir"])).is_ok());
    }

    #[test]
    fn a_valued_flag_given_twice_is_an_error_not_the_last_one_winning() {
        // 04-A10, second half: `--csv a --csv b` used to write only `b.csv`.
        let twice: Vec<String> = ["in.cir", "--csv", "a.csv", "--csv", "b.csv"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let err = parse_opts(&twice)
            .err()
            .expect("a repeated valued flag must be refused");
        assert!(
            err.contains("--csv") && err.contains("more than once"),
            "{err}"
        );
        // Two *different* valued flags are of course fine, and so is a repeated
        // boolean one.
        let fine = options(&[
            "in.cir",
            "--tran",
            "1u",
            "1m",
            "--ac",
            "1",
            "1k",
            "3",
            "--headless",
        ]);
        assert_eq!(fine.tran, Some((1e-6, 1e-3)));
        assert_eq!(fine.ac, Some((1.0, 1e3, 3)));
        let repeat_bool = options(&["in.cir", "--headless", "--headless", "--nets"]);
        assert!(repeat_bool.headless && repeat_bool.nets);
    }

    #[test]
    fn version_and_stdin_are_parsed_instead_of_becoming_usage_errors() {
        // 04-B8: `schemkit --version` used to exit 2 with "unknown or unexpected
        // argument", and so did `cat deck.cir | schemkit -`.
        for flag in ["--version", "-V"] {
            match parse_opts(&[flag.to_string()]).expect("must parse") {
                ParsedOpts::Version => {}
                _ => panic!("{flag} must parse as a version request"),
            }
        }
        let piped = options(&["-", "--headless"]);
        assert!(piped.stdin, "`-` must mean stdin, not an unknown argument");
        assert_eq!(piped.input, "-");
        let named = options(&["deck.cir"]);
        assert!(!named.stdin, "a file is not stdin");
        // `--version` still wins over anything after it, as `-h` does.
        assert!(matches!(
            parse_opts(&["deck.cir".to_string(), "--version".to_string()]).unwrap(),
            ParsedOpts::Version
        ));
    }

    #[test]
    fn the_spice_ac_sweep_spellings_are_translated_or_refused_never_dropped() {
        // Seam 2 / 02:O-31. The loader prints "recognised but not implemented" for
        // `.ac dec …`; the CLI used to die right after with `.ac: invalid number:
        // 'dec'`, so one deck got two contradictory answers from one tool.
        let dec = parse_directives(".ac dec 10 1 1k").expect("the SPICE form must parse");
        // 10 points per decade over three decades, plus the closing point.
        assert_eq!(dec.ac, Some((1.0, 1000.0, 31)), "{:?}", dec.ac);
        assert!(
            dec.refused.is_empty(),
            "a dec sweep is translatable and must not be refused: {:?}",
            dec.refused
        );
        assert_eq!(dec.translated.len(), 1, "{:?}", dec.translated);
        assert!(
            dec.translated[0].contains("31 point(s)"),
            "{:?}",
            dec.translated
        );
        let oct = parse_directives(".ac oct 2 10 1000").expect("oct form");
        // Two points per octave over 6.64 octaves.
        assert_eq!(oct.ac, Some((10.0, 1000.0, 15)), "{:?}", oct.ac);
        // `.ac lin` cannot be said in the engine's own terms: 100 linearly spaced
        // points are not 100 points of a log sweep. Refused with the reason and the
        // way out, never silently turned into something else.
        let lin = parse_directives(".ac lin 100 1 1k").expect("the line itself parses");
        assert_eq!(lin.ac, None, "no sweep may be invented for `lin`");
        assert_eq!(lin.refused.len(), 1, "{:?}", lin.refused);
        assert!(lin.refused[0].contains("linear sweep"), "{:?}", lin.refused);
        assert!(lin.refused[0].contains(".ac 1 1k"), "{:?}", lin.refused);
        // The engine's own spelling is untouched.
        let plain = parse_directives(".ac 1 1Meg 20").unwrap();
        assert_eq!(plain.ac, Some((1.0, 1e6, 20)));
        assert!(plain.translated.is_empty() && plain.refused.is_empty());
        // Still strict about nonsense.
        assert!(parse_directives(".ac dec 10 1 1").is_err());
        assert!(parse_directives(".ac dec 0 1 1k").is_err());
    }

    #[test]
    fn the_combined_json_is_the_per_report_documents_merged() {
        // 04-B15: the two JSON contracts were written out by hand in two files and
        // `DcReport::to_json` had no production caller at all, so they could drift
        // unnoticed. Now the combined document is built *from* them: this compares
        // the two slices byte for byte on the same report.
        let dc = DcReport {
            node_voltages: vec![0.0, 1.0, 0.5],
            source_currents: vec![-1e-3],
            net_names: vec!["0".into(), "in".into(), "mid".into()],
        };
        let tran = TransientReport {
            t: vec![0.0, 1e-6],
            net_names: vec!["0".into(), "in".into(), "mid".into()],
            node_voltages: vec![vec![0.0, 1.0, 1.0], vec![0.0, 1.0, 0.9]],
        };
        let ac = AcReport {
            freq: vec![1.0, 10.0],
            net_names: vec!["0".into(), "in".into(), "mid".into()],
            node_voltages: vec![
                vec![Cx::ZERO, Cx::new(1.0, 0.0), Cx::new(0.5, 0.1)],
                vec![Cx::ZERO, Cx::new(1.0, 0.0), Cx::ZERO],
            ],
        };
        let refs = vec!["V1".to_string()];
        let text =
            build_json(&dc, &refs, &Some(tran.clone()), &Some(ac.clone())).expect("valid reports");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");

        let dc_only: serde_json::Value =
            serde_json::from_str(&dc.to_json().expect("dc slice")).expect("json");
        assert_eq!(doc["nets"], dc_only["nets"], "nets must be the same list");
        assert_eq!(doc["dc"], dc_only["dc"], "dc must be the same object");

        let tran_only: serde_json::Value =
            serde_json::from_str(&tran.to_json().expect("tran slice")).expect("json");
        assert_eq!(
            doc["transient"], tran_only["transient"],
            "the transient slice must be the one results.rs writes"
        );

        let ac_only: serde_json::Value =
            serde_json::from_str(&ac.to_json().expect("ac slice")).expect("json");
        assert_eq!(
            doc["ac"], ac_only["ac"],
            "the ac slice must be the one results.rs writes"
        );

        // And the one field `results.rs` cannot name, added here rather than lost.
        assert_eq!(doc["source_currents"]["V1"], -1e-3, "{doc}");
        // Every key, so a rename cannot pass unnoticed.
        for key in ["nets", "dc", "source_currents", "transient", "ac"] {
            assert!(doc.get(key).is_some(), "{key} must be in the document");
        }
    }

    #[test]
    fn the_parity_report_says_why_it_cannot_conclude() {
        // Seam 1 (asked for by the KiCAD/PCB agent, `docs/plan/wave-c/kicad.md`
        // §6): `ParityReport` gained `schematic_incomplete` and `board_unmodelled`
        // and the CLI builds both outputs by hand, so neither appeared anywhere —
        // the sheet showed `PARITY DIFFERENCES` with no reason next to it. Two
        // things at once here: a sheet the importer could not read in full, and a
        // board carrying constructs the reader does not model.
        let dir = std::env::temp_dir().join("schemkit-parity-incomplete");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let sheet = dir.join("empty.kicad_sch");
        let board = dir.join("zone.kicad_pcb");
        let json = dir.join("p.json");
        std::fs::write(
            &sheet,
            "(kicad_sch (version 20231120) (generator eeschema)\n  (title_block (title \"Enclosure\"))\n)\n",
        )
        .expect("sheet");
        std::fs::write(
            &board,
            "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  \
             (via (at 10 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 0))\n  \
             (gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\"))\n)\n",
        )
        .expect("board");
        let args: Vec<String> = [
            "schemkit",
            "parity",
            &sheet.to_string_lossy(),
            &board.to_string_lossy(),
            "--json",
            &json.to_string_lossy(),
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(run_parity(&args), 1, "an unverifiable report is not clean");
        let text = std::fs::read_to_string(&json).expect("parity json written");
        let v: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        assert_eq!(v["clean"], false, "{text}");
        let why = v["schematic_incomplete"]
            .as_str()
            .expect("the reason must be in the document, not only on stderr");
        assert!(why.contains("no symbols"), "{why}");
        let unmodelled = v["board_unmodelled"]
            .as_array()
            .expect("board_unmodelled must be an array");
        assert!(!unmodelled.is_empty(), "{text}");
        assert!(
            unmodelled
                .iter()
                .any(|u| u.as_str().is_some_and(|s| s.contains("via"))),
            "the via must be listed: {text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn help_promises_nothing_it_does_not_do() {
        let help = help_text();
        for expected in [
            "--version",
            "stdin",
            "--headless",
            "--plot-db",
            "--psd-band",
            "10*df",
        ] {
            assert!(
                help.contains(expected),
                "--help must mention {expected}: {help}"
            );
        }
        // `both:` survives only as the spelling of a refusal: one file cannot hold
        // the transient and the AC sweep, and the help must not offer it as a way
        // to get both.
        assert!(
            help.contains("cannot hold both"),
            "--help must state that one file cannot hold both analyses: {help}"
        );
        // 04-D2/B: the flag is described by what it now does.
        assert!(
            help.contains("print no analysis tables at all"),
            "--help must state what --headless suppresses: {help}"
        );
        // The old wording promised a "banner", which was never what it did.
        assert!(
            !help.contains("suppress interactive text banner"),
            "the old --headless description is stale: {help}"
        );
    }

    #[test]
    fn the_measurement_document_keeps_the_contract_it_promises() {
        // The export sat below `exit(1)` and built its rows in place, so neither
        // the `failed`/`error` keys nor the "a failed value is not a number"
        // rule could be relied on by a reader (04-D1/A, 04-B1).
        let results = vec![
            MeasResult {
                name: "vmax".into(),
                value: 4.5,
                ok: true,
                error: None,
                unit: "V",
            },
            MeasResult {
                name: "never".into(),
                value: f64::NAN,
                ok: false,
                error: Some("crossing of level 99 not found".into()),
                unit: "V",
            },
        ];
        let psd = serde_json::json!({"character": "tone-in-band"});
        let text = meas_json(&results, Some(&psd), Some("'.meas' line 3 is not a form"))
            .expect("the document must be written");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        for key in ["measurements", "failed", "error", "psd"] {
            assert!(doc.get(key).is_some(), "{key} must be in {text}");
        }
        assert_eq!(doc["failed"], 1, "{text}");
        assert_eq!(doc["error"], "'.meas' line 3 is not a form", "{text}");
        assert_eq!(doc["psd"]["character"], "tone-in-band", "{text}");
        let rows = doc["measurements"].as_array().expect("rows");
        for row in rows {
            for key in ["name", "value", "unit", "ok", "error"] {
                assert!(row.get(key).is_some(), "{key} must be in {row}");
            }
        }
        assert_eq!(rows[0]["value"], 4.5, "a reading stays a number: {text}");
        assert!(
            rows[0]["error"].is_null(),
            "success carries no error: {text}"
        );
        // A `0.0` here is a measured zero this tool never took, and `null` in an
        // array of numbers reads as a value.
        assert_eq!(rows[1]["value"], NO_RESPONSE, "{text}");
        assert_eq!(rows[1]["ok"], false, "{text}");
        assert!(
            rows[1]["error"].as_str().is_some_and(|e| e.contains("99")),
            "the reason has to be in the document: {text}"
        );
        // Without a set-wide failure the key is still there, as null.
        let clean = meas_json(&results[..1], None, None).expect("document");
        assert!(
            serde_json::from_str::<serde_json::Value>(&clean).expect("json")["error"].is_null(),
            "{clean}"
        );
    }

    #[test]
    fn an_empty_file_is_refused_whatever_it_is_called() {
        let dir = std::env::temp_dir().join("schemkit-cli-empty-unit");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        for (name, body) in [("e.cir", ""), ("b.cir", "\n  \n"), ("w.txt", " ")] {
            let path = dir.join(name);
            std::fs::write(&path, body).expect("written");
            let err = read_path(&path.to_string_lossy()).expect_err("must refuse");
            assert!(err.contains("file is empty"), "{name}: {err}");
        }
        let path = dir.join("real.cir");
        std::fs::write(&path, "V1 in 0 DC 1\n").expect("written");
        assert!(
            read_path(&path.to_string_lossy()).is_ok(),
            "a file with a circuit in it must load"
        );
        let missing = dir.join("nope.cir");
        let err = read_path(&missing.to_string_lossy()).expect_err("must refuse");
        assert!(err.contains("cannot read"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kicad_root_is_read_from_the_content_not_the_name() {
        let sheet = "(kicad_sch (version 20231120) (generator eeschema)\n)\n";
        let board = "(kicad_pcb (version 20240108) (generator pcbnew)\n)\n";
        assert_eq!(kicad_root(sheet), Some("kicad_sch"));
        assert_eq!(kicad_root(board), Some("kicad_pcb"));
        // A BOM must not change what the file is taken for (audit K-10).
        assert_eq!(kicad_root(&format!("\u{feff}{sheet}")), Some("kicad_sch"));
        // Indented, the way a text editor writes one.
        assert_eq!(kicad_root("\n\n   (kicad_sch)\n"), Some("kicad_sch"));
        for deck in [
            "V1 in 0 DC 1\nR1 in 0 1k\n",
            "* rc\n.title x\n",
            "",
            "(  )",
            "{\"format\":1}",
        ] {
            assert_eq!(kicad_root(deck), None, "{deck:?} is not KiCAD");
        }
        // And the refusal names the format and the way out.
        let message = misnamed_kicad("design.kicad_sch.bak", "kicad_sch");
        assert!(message.contains("kicad_sch"), "{message}");
        assert!(message.contains("design.kicad_sch.bak"), "{message}");
        assert!(message.contains(".kicad_sch"), "{message}");
        let board_message = misnamed_kicad("board.txt", "kicad_pcb");
        assert!(board_message.contains("parity"), "{board_message}");
    }

    #[test]
    fn a_legacy_eeschema_sheet_is_named_before_the_parser_sees_it() {
        assert!(schemkit_core::kicad::is_legacy_eeschema(
            "EESchema Schematic File Version 4\n$Comp\n"
        ));
        assert!(schemkit_core::kicad::is_legacy_eeschema(
            "  \nEESchema Schematic File Version 2\n"
        ));
        assert!(!schemkit_core::kicad::is_legacy_eeschema(
            "(kicad_sch (version 20231120))\n"
        ));
        let err = schemkit_core::kicad::parse_kicad_sch(
            "EESchema Schematic File Version 4\n$Comp\nL Device:R R1\n$EndComp\n",
        )
        .expect_err("a legacy sheet is not a kicad_sch");
        assert!(err.contains("legacy"), "{err}");
        assert!(err.contains("kicad-cli sch upgrade"), "{err}");
        assert!(
            !err.contains("expected one kicad_sch root"),
            "the old message talked about the wrong document: {err}"
        );
    }
}
