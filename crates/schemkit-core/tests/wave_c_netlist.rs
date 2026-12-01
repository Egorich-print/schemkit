//! Wave C of `docs/PLAN-next-mission.md` (WC-06), netlist-frontend zone.
//!
//! One test (or one table-driven test) per open item of
//! `docs/plan/backlog-02-netlist.md`:
//!
//! | item | what |
//! |---|---|
//! | 02:O-13 | compact B source `B1 o 0 V=expr` |
//! | 02:O-14 | bare voltage value `V1 a 0 5` (decision 02:Q-08 a) |
//! | 02:O-15 | `.param` must not rename a `.model` card name |
//! | 02:O-16 | `report_unused_tokens` must name both classes of a mixed tail |
//! | 02:O-17 | duplicate device / model / parameter names |
//! | 02:O-18 | UTF-8 BOM must not break the first line |
//! | 02:O-19 | `to_netlist` must print extreme `f64` short (exponential) |
//! | 02:O-20 | `to_netlist` must be idempotent after one pass |
//! | 02:O-21 | a shared diode model card must survive `to_netlist` |
//! | 02:O-22 | `min`/`max` take any arity >= 2 |
//! | 02:O-23 | logical operators `!`, `!=`, `<>`, `&&`, `\|\|` |
//! | 02:O-24 | the SPICE functions the engine can evaluate |
//! | 02:O-25 | `mil` and `%` suffixes |
//! | 02:O-26 | every NOTICE directive says exactly one thing |
//! | 02:O-28 | four-terminal `Q` |
//! | 02:O-29 | braced `{…}` values in a card and in an element |
//! | 02:O-30 | `I1 a 0 DC` with no value says so |
//! | 02:O-31 | SPICE-form `.ac dec/oct/lin` is never taken silently |
//! | 05:T-04 | `theta != 0` damping of a sine source |
//!
//! 02:O-27 (`S`/`W`/`J`/`T`/`U`/`P`/`K` devices) is **not** in the WC-06 line of
//! the plan and stays open; see `docs/plan/wave-c/netlist.md`.

use schemkit_core::netlist::{load_text, to_netlist};
use schemkit_core::schematic::{Component, Schematic, SourceWaveform};
use schemkit_core::unit::parse_value;

fn loaded(deck: &str) -> schemkit_core::netlist::Loaded {
    load_text(deck, None, &[]).expect("deck must load")
}

fn diags(deck: &str) -> Vec<String> {
    loaded(deck).diagnostics
}

fn diodes_of(s: &Schematic) -> Vec<(f64, f64)> {
    s.components
        .iter()
        .filter_map(|c| match c {
            Component::Diode { is, vt, .. } => Some((*is, *vt)),
            _ => None,
        })
        .collect()
}

fn rendered_expr(deck: &str) -> String {
    let l = loaded(deck);
    let nets: Vec<&str> = l.schematic.nets.iter().map(|n| n.name.as_str()).collect();
    let Component::Behavioral { expr, .. } = l
        .schematic
        .components
        .iter()
        .find(|c| matches!(c, Component::Behavioral { .. }))
        .expect("a B source")
    else {
        unreachable!()
    };
    expr.to_spice(&|i| nets[i].to_string())
}

// ---------------------------------------------------------------------------
// 02:O-13 — the compact B source `B1 o 0 V=expr`
// ---------------------------------------------------------------------------

#[test]
fn a_compact_behavioural_source_loads() {
    for (deck, want_type) in [
        ("V1 in 0 DC 1\nB1 out 0 V=V(in)*2\nR1 out 0 1k\n", true),
        ("V1 in 0 DC 1\nB1 out 0 I=1m*V(in)\nR1 out 0 1k\n", false),
    ] {
        let l = loaded(deck);
        assert_eq!(l.diagnostics, Vec::<String>::new(), "deck: {deck}");
        let Component::Behavioral { is_voltage, .. } = &l.schematic.components[1] else {
            panic!("expected a B source in {deck}");
        };
        assert_eq!(*is_voltage, want_type, "deck: {deck}");
        let nets: Vec<&str> = l.schematic.nets.iter().map(|n| n.name.as_str()).collect();
        assert!(
            nets.contains(&"in"),
            "the compact form must read a real net: {nets:?}"
        );
    }
}

#[test]
fn the_compact_and_spaced_behavioural_sources_give_the_same_answer() {
    let spaced = loaded("V1 in 0 DC 2\nB1 out 0 V = V(in)*3\nR1 out 0 1k\n");
    let compact = loaded("V1 in 0 DC 2\nB1 out 0 V=V(in)*3\nR1 out 0 1k\n");
    assert_eq!(spaced.schematic.components.len(), 3);
    assert_eq!(
        spaced.schematic.components, compact.schematic.components,
        "the two spellings must compile to the same circuit"
    );
}

// ---------------------------------------------------------------------------
// 02:O-14 — a bare value at a voltage source (decision 02:Q-08 a)
// ---------------------------------------------------------------------------

#[test]
fn a_voltage_source_takes_a_bare_value() {
    let bare = loaded("V1 a 0 5\nR1 a 0 1k\n");
    assert_eq!(
        bare.diagnostics,
        Vec::<String>::new(),
        "{:?}",
        bare.diagnostics
    );
    let Component::VoltageSource { dc, wave, .. } = &bare.schematic.components[0] else {
        panic!("expected a voltage source");
    };
    assert_eq!(*dc, 5.0);
    assert_eq!(*wave, SourceWaveform::Dc);
    // ... and it is the same DC level the explicit spelling carries, so the
    // asymmetry with `I1 a 0 5m` is gone.
    let spelled = loaded("V1 a 0 DC 5\nR1 a 0 1k\n");
    let Component::VoltageSource { dc: dc2, .. } = &spelled.schematic.components[0] else {
        panic!("expected a voltage source");
    };
    assert_eq!(*dc, *dc2);
}

#[test]
fn a_bare_value_still_refuses_a_word_it_cannot_read() {
    // Taking a bare value must not turn every four-token card into a DC source:
    // a typo has to stay an error.
    let err = load_text("V1 a 0 5volts\nR1 a 0 1k\n", None, &[]).expect_err("not a value");
    assert!(err.contains("5volts"), "{err}");
}

// ---------------------------------------------------------------------------
// 02:O-15 — `.param` must not rename a model card
// ---------------------------------------------------------------------------

#[test]
fn a_param_never_renames_a_model() {
    let deck = "Vin a 0 DC 0.6\nR1 a 0 1k\n.param dm=5\n\
                .model DM D(IS=2.5n)\nD1 a 0 DM\n";
    let l = loaded(deck);
    assert!(
        !l.text.contains(".model 5"),
        "the card name must survive: {}",
        l.text
    );
    assert!(l.text.contains(".model DM D(IS=2.5n)"), "{}", l.text);
    assert!(l.text.contains("D1 a 0 DM"), "{}", l.text);
    // ... and the device still reads the card rather than the default.
    assert_eq!(
        diodes_of(&l.schematic),
        vec![(2.5e-9, schemkit_core::solver::VT)]
    );
    // The parameter is legal SPICE and silently useless here, so it is named.
    let w = l
        .diagnostics
        .iter()
        .find(|m| m.contains("dm"))
        .unwrap_or_else(|| {
            panic!(
                "no warning names the shadowed parameter: {:?}",
                l.diagnostics
            )
        });
    assert!(w.contains(".model card name"), "{w}");
}

#[test]
fn a_param_never_renames_a_mosfet_card() {
    // Same mine, different card: renaming the model made the instance
    // unresolvable, so the deck died with a message about a name the author
    // never wrote.
    let deck = "Vg g 0 DC 2\nVdd d 0 DC 5\nRs s 0 1k\nR1 d s 10k\n\
                .param nm=5\n.model NM NMOS(VTO=1 KP=2e-5)\nM1 d g s NM\n";
    let l = loaded(deck);
    assert!(l.text.contains(".model NM NMOS"), "{}", l.text);
    assert!(l.text.contains("M1 d g s NM"), "{}", l.text);
}

// ---------------------------------------------------------------------------
// 02:O-16 — `report_unused_tokens` must name both classes
// ---------------------------------------------------------------------------

#[test]
fn a_mixed_tail_names_both_classes() {
    let d = diags("V1 a 0 DC 1\nR1 a b 1k M=2 junk\nR2 b 0 1k\n");
    let line = d
        .iter()
        .find(|m| m.contains("R1"))
        .unwrap_or_else(|| panic!("no diagnostic for R1: {d:?}"));
    assert!(line.contains("M"), "the multiplier must be named: {line}");
    assert!(line.contains("junk"), "the junk must be named: {line}");
}

#[test]
fn a_single_class_tail_keeps_one_message() {
    // Regression guard for the two messages wave A pinned: a tail that is only
    // `k=v`, or only bare tokens, still produces exactly one diagnostic of the
    // established shape.
    let only_param = diags("V1 a 0 DC 1\nR1 a b 1k M=2\nR2 b 0 1k\n");
    assert_eq!(
        only_param.iter().filter(|m| m.contains("R1")).count(),
        1,
        "{only_param:?}"
    );
    assert!(only_param[0].contains("not modelled, values ignored"));
    let only_junk = diags("V1 a 0 DC 1\nR1 a b 1k junk\nR2 b 0 1k\n");
    assert_eq!(
        only_junk.iter().filter(|m| m.contains("R1")).count(),
        1,
        "{only_junk:?}"
    );
    assert!(only_junk[0].contains("unexpected token(s) after the value"));
}

// ---------------------------------------------------------------------------
// 02:O-17 — duplicate names
// ---------------------------------------------------------------------------

#[test]
fn duplicate_names_are_reported() {
    let device = diags("V1 a 0 DC 1\nR1 a 0 1k\nR1 a 0 2k\n");
    assert!(
        device
            .iter()
            .any(|m| m.contains("duplicate") && m.contains("R1")),
        "{device:?}"
    );
    // SPICE identifiers are case-insensitive, so `R1`/`r1` is the same device.
    let case = diags("V1 a 0 DC 1\nR1 a 0 1k\nr1 a 0 2k\n");
    assert!(
        case.iter()
            .any(|m| m.contains("duplicate") && m.to_ascii_lowercase().contains("r1")),
        "{case:?}"
    );
    // ... and both lines are named, so the reader can find them.
    let line = device
        .iter()
        .find(|m| m.contains("duplicate"))
        .expect("a diagnostic");
    assert!(line.contains("lines 2 and 3"), "{line}");
}

#[test]
fn a_duplicate_model_card_is_reported() {
    let deck = "Vin a 0 DC 0.6\nR1 a 0 1k\nD1 a 0 DM\n\
                .model DM D(IS=1e-14)\n.model DM D(IS=1e-12)\n";
    let d = diags(deck);
    assert!(
        d.iter()
            .any(|m| m.contains("duplicate") && m.contains("DM")),
        "{d:?}"
    );
    // The deck still loads and the last card still wins (that is ngspice's rule),
    // but it is now said out loud.
    let l = loaded(deck);
    assert_eq!(
        diodes_of(&l.schematic),
        vec![(1e-12, schemkit_core::solver::VT)]
    );
}

#[test]
fn a_duplicate_parameter_is_reported() {
    let l = loaded("V1 a 0 DC 1\nR1 a 0 x\nR2 a 0 1k\n.param x=1k\n.param x=2k\n");
    assert!(
        l.diagnostics
            .iter()
            .any(|m| m.contains("duplicate") && m.contains('x')),
        "{:?}",
        l.diagnostics
    );
    assert!(l.text.contains("R1 a 0 2k"), "{}", l.text);
}

#[test]
fn a_clean_deck_reports_no_duplicate() {
    let d = diags("V1 a 0 DC 1\nR1 a b 1k\nR2 b 0 1k\nC1 a 0 1u\n.param k=2\n");
    assert_eq!(d, Vec::<String>::new(), "{d:?}");
}

// ---------------------------------------------------------------------------
// 02:O-18 — a UTF-8 BOM
// ---------------------------------------------------------------------------

#[test]
fn a_utf8_bom_does_not_break_the_first_line() {
    let l = load_text("\u{feff}V1 a 0 DC 5\nR1 a 0 1k\n", None, &[]).expect("deck must load");
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    let names: Vec<&str> = l.schematic.components.iter().map(|c| c.name()).collect();
    assert_eq!(names, vec!["V1", "R1"]);
}

// ---------------------------------------------------------------------------
// 02:O-19 — `to_netlist` prints `f64` short
// ---------------------------------------------------------------------------

#[test]
fn an_extreme_value_round_trips_through_a_short_line() {
    let deck = "V1 a 0 DC 1e-300\nR1 a 0 1e300\n.model DM D(IS=1e-300)\nD1 a 0 DM\n";
    let s = loaded(deck).schematic;
    let text = to_netlist(&s);
    // Before: 317 / 323 / 308 characters. A card name and a parameter name still
    // cost their characters, so the bound is a readable line, not a number.
    for line in text.lines() {
        assert!(line.len() < 45, "{line} ({} chars)", line.len());
    }
    assert!(text.contains("1e-300"), "{text}");
    // Round trip: the very same doubles come back.
    let back = loaded(&text).schematic;
    assert_eq!(diodes_of(&s), diodes_of(&back), "{text}");
    let ohms = |s: &Schematic| {
        s.components
            .iter()
            .filter_map(|c| match c {
                Component::Resistor { ohms, .. } => Some(*ohms),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(ohms(&s), ohms(&back), "{text}");
}

#[test]
fn the_exponential_form_is_used_only_where_it_is_needed() {
    // An ordinary deck must stay readable; the exponential spelling is for the
    // values the positional one cannot carry.
    let text = to_netlist(&loaded("V1 a 0 DC 5\nR1 a 0 1000\nC1 a 0 1u\n").schematic);
    assert!(text.contains("R1 a 0 1000"), "{text}");
    for line in text.lines().filter(|l| !l.starts_with('.')) {
        assert!(!line.contains('e'), "{line}");
    }
}

// ---------------------------------------------------------------------------
// 02:O-20 — `to_netlist` idempotence
// ---------------------------------------------------------------------------

#[test]
fn a_netlist_is_idempotent_after_one_pass() {
    let deck = "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
                .model QM NPN(BF=100 RC=20)\nQ1 c b 0 QM\n";
    let t1 = to_netlist(&loaded(deck).schematic);
    let t2 = to_netlist(&loaded(&t1).schematic);
    assert_eq!(t1, t2, "pass 1 differs from pass 2:\n{t1}---\n{t2}");
    let t3 = to_netlist(&loaded(&t2).schematic);
    assert_eq!(t2, t3);
}

// ---------------------------------------------------------------------------
// 02:O-21 — a shared diode card survives `to_netlist`
// ---------------------------------------------------------------------------

#[test]
fn a_shared_diode_model_survives_a_round_trip() {
    let deck = "Vin a 0 DC 0.6\nR1 a mid 1k\nD1 a mid DM\nR2 mid 0 1k\nD2 mid 0 DM\n\
                .model DM D(IS=2.5n N=1.2)\n";
    let first = loaded(deck);
    let text = to_netlist(&first.schematic);
    // One card, referenced by both diodes.
    let cards: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with(".model"))
        .collect();
    assert_eq!(cards.len(), 1, "{text}");
    let model = cards[0].split_whitespace().nth(1).expect("a card name");
    assert!(text.contains(&format!("D1 a mid {model}")), "{text}");
    assert!(text.contains(&format!("D2 mid 0 {model}")), "{text}");
    // The card name is a real reference, not a comment: re-reading it gives the
    // very same devices.
    let back = loaded(&text);
    assert_eq!(
        diodes_of(&first.schematic),
        diodes_of(&back.schematic),
        "{text}"
    );
    assert_eq!(
        back.diagnostics,
        Vec::<String>::new(),
        "{:?}",
        back.diagnostics
    );
}

// ---------------------------------------------------------------------------
// 02:O-22 — `min`/`max` take any arity
// ---------------------------------------------------------------------------

#[test]
fn min_and_max_take_any_arity() {
    for (src, want) in [
        (
            "V1 in 0 DC 5\nB1 out 0 V = min(V(in),2,3,4)\nR1 out 0 1k\n",
            "min(V(in),2,3,4)",
        ),
        (
            "V1 in 0 DC 5\nB1 out 0 V = max(V(in),2,3,4)\nR1 out 0 1k\n",
            "max(V(in),2,3,4)",
        ),
    ] {
        assert_eq!(rendered_expr(src), want, "{src}");
    }
    // The numbers, through the engine.
    let ctx = Zero;
    for (src, value) in [
        ("min(1,2,3)", 1.0),
        ("max(1,2,3,4)", 4.0),
        ("min(3,3)", 3.0),
        ("max(-1,-2,-3)", -1.0),
    ] {
        assert_eq!(eval_num(src, &ctx), value, "{src}");
    }
}

#[test]
fn min_and_max_still_refuse_a_single_argument() {
    let err = load_text(
        "V1 in 0 DC 5\nB1 out 0 V = min(V(in))\nR1 out 0 1k\n",
        None,
        &[],
    )
    .expect_err("ngspice's min() needs at least two arguments");
    assert!(err.contains("min()"), "{err}");
}

// ---------------------------------------------------------------------------
// 02:O-23 — logical operators
// ---------------------------------------------------------------------------

struct Zero;

impl schemkit_core::expr::Ctx for Zero {
    fn node(&self, _index: usize) -> f64 {
        0.0
    }
    fn branch(&self, _name: &str) -> f64 {
        0.0
    }
}

fn eval_num(src: &str, ctx: &dyn schemkit_core::expr::Ctx) -> f64 {
    let mut index = 1;
    let expr = schemkit_core::expr::parse(src, &std::collections::HashMap::new(), &mut |_| {
        let i = index;
        index += 1;
        i
    })
    .unwrap_or_else(|e| panic!("{src} must compile: {e}"));
    expr.try_eval(ctx).unwrap_or_else(|e| panic!("{src}: {e}"))
}

#[test]
fn logical_operators_are_understood() {
    for (src, value) in [
        ("!0", 1.0),
        ("!1", 0.0),
        ("1<2 && 2<3", 1.0),
        ("1>2 && 2<3", 0.0),
        ("1>2 || 2>1", 1.0),
        ("1>2 || 2<3", 1.0),
        ("1>2 || 3<2", 0.0),
        ("1!=2", 1.0),
        ("1!=1", 0.0),
        ("1<>2", 1.0),
        ("!(1>2)", 1.0),
        ("!(1<2)", 0.0),
    ] {
        assert_eq!(eval_num(src, &Zero), value, "{src}");
    }
    for src in ["!0", "1<2 && 2<3", "1>2 || 2>1", "1!=2", "1<>2", "!(1>2)"] {
        let deck = format!("V1 in 0 DC 5\nB1 out 0 V = {src}\nR1 out 0 1k\n");
        assert_eq!(diags(&deck), Vec::<String>::new(), "{src}");
    }
}

#[test]
fn a_logical_operator_diagnostic_names_the_operator() {
    // A lone `&`/`|` is a typo, and the message has to say which operator.
    for (src, want) in [("1 & 2", "&&"), ("1 | 2", "||")] {
        let err = load_text(
            &format!("V1 in 0 DC 5\nB1 out 0 V = {src}\nR1 out 0 1k\n"),
            None,
            &[],
        )
        .expect_err(src);
        assert!(err.contains(want), "{src}: {err}");
    }
}

// ---------------------------------------------------------------------------
// 02:O-24 — the SPICE functions the engine can evaluate
// ---------------------------------------------------------------------------

#[test]
fn the_spice_functions_are_evaluated() {
    // Semantics pinned here; `expr.rs` pins the same table plus the edge cases.
    for (src, value) in [
        ("db(100)", 40.0),
        ("db(0.01)", -40.0),
        ("sgn(-3)", -1.0),
        ("sgn(0)", 0.0),
        ("pow(2,10)", 1024.0),
        ("pwr(-2,3)", 8.0),
        ("pwrs(-2,3)", -8.0),
        ("limit(5,0,3)", 3.0),
        ("limit(-5,0,3)", 0.0),
        ("u(1)", 1.0),
        ("u(-1)", 0.0),
        ("uramp(2)", 2.0),
        ("uramp(-2)", 0.0),
        ("u2(3)", 1.0),
        ("u2(0.25)", 0.25),
        ("buf(0.9)", 1.0),
        ("buf(0.1)", 0.0),
        ("inv(0.1)", 1.0),
        ("int(-1.7)", -1.0),
        ("nint(1.6)", 2.0),
        ("floor(-1.2)", -2.0),
        ("ceil(-1.2)", -1.0),
        ("fabs(-2)", 2.0),
        ("fmod(7,3)", 1.0),
        ("ternary(1,5,6)", 5.0),
        ("ternary(0,5,6)", 6.0),
        ("tan(0)", 0.0),
        ("atan(1)", std::f64::consts::FRAC_PI_4),
        ("atan2(1,1)", std::f64::consts::FRAC_PI_4),
        ("asin(1)", std::f64::consts::FRAC_PI_2),
        ("acos(1)", 0.0),
        ("sinh(0)", 0.0),
        ("cosh(0)", 1.0),
    ] {
        assert!((eval_num(src, &Zero) - value).abs() < 1e-12, "{src}");
    }
}

#[test]
fn a_spice_function_reaches_a_deck() {
    // `db(V1)` in an AC deck is the commonest of the missing ones, so it has to
    // survive the whole loader path, not just the parser.
    let deck = "V1 in 0 DC 5 AC 1\nB1 out 0 I = db(100)\nR1 out 0 1k\n";
    let l = loaded(deck);
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    assert_eq!(rendered_expr(deck), "db(100)");
}

#[test]
fn the_functions_that_need_solver_state_stay_loud() {
    // `time`, `ddt`, `sdt`, `table`, `gauss`/`agauss`/`unif` and `temper` cannot
    // be evaluated by a tree evaluator: they need the solver's time, state or
    // random source. They must keep saying so by name instead of quietly
    // becoming zero.
    for name in [
        "time", "temper", "ddt", "sdt", "table", "gauss", "agauss", "unif",
    ] {
        let e = load_text(
            &format!("V1 in 0 DC 5\nB1 out 0 I = {name}(1)\nR1 out 0 1k\n"),
            None,
            &[],
        )
        .expect_err(name);
        assert!(
            e.contains(&format!("unknown function '{name}'")),
            "{name}: {e}"
        );
    }
}

// ---------------------------------------------------------------------------
// 02:O-25 — `mil` and `%`
// ---------------------------------------------------------------------------

#[test]
fn the_mil_suffix_is_spice_accurate() {
    for (text, want) in [("1mil", 2.54e-5), ("2MIL", 5.08e-5), ("10mil", 2.54e-4)] {
        assert!((parse_value(text).unwrap() - want).abs() < 1e-18, "{text}");
    }
}

#[test]
fn the_percent_suffix_is_spice_accurate() {
    for (text, want) in [("1%", 1e-2), ("50%", 0.5), ("100%", 1.0)] {
        assert!((parse_value(text).unwrap() - want).abs() < 1e-12, "{text}");
    }
}

#[test]
fn a_mil_value_reaches_a_deck() {
    let l = loaded("V1 a 0 DC 1\nR1 a 0 10mil\nR2 a 0 1k\n");
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    let Component::Resistor { ohms, .. } = l.schematic.components[1] else {
        panic!("expected a resistor");
    };
    assert!((ohms - 2.54e-4).abs() < 1e-18, "ohms = {ohms}");
}

// ---------------------------------------------------------------------------
// 02:O-26 — every NOTICE directive says exactly one thing
// ---------------------------------------------------------------------------

#[test]
fn every_notice_directive_says_exactly_once() {
    for name in [
        "four", "noise", "disto", "step", "temp", "tf", "pz", "sens", "ic", "nodeset", "dc",
        "func", "csparam", "option", "options",
    ] {
        let deck = format!(".{name} junkvalue\nV1 a 0 DC 1\nR1 a 0 1k\n");
        let d = diags(&deck);
        let mine: Vec<&String> = d
            .iter()
            .filter(|m| m.contains(&format!("'.{name}'")))
            .collect();
        assert_eq!(mine.len(), 1, "{name}: {d:?}");
        assert!(
            mine[0].contains("recognized but not implemented"),
            "{name}: {}",
            mine[0]
        );
    }
}

// ---------------------------------------------------------------------------
// 02:O-28 — a four-terminal `Q`
// ---------------------------------------------------------------------------

fn transistors_of(s: &Schematic) -> Vec<String> {
    s.components
        .iter()
        .filter_map(|c| match c {
            Component::Bjt {
                name,
                nc,
                nb,
                ne,
                bf,
                internal,
                ..
            } => Some(format!(
                "{name} {} {} {} bf={bf} internal={internal:?}",
                s.nets[*nc].name, s.nets[*nb].name, s.nets[*ne].name
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_four_terminal_bjt_loads() {
    let three = "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n.model QM NPN(BF=100)\nQ1 c b 0 QM\n";
    let four = "Vcc c0 0 DC 5\nVin b 0 DC 0.7\nRc c c0 1k\n\
                .model QM NPN(BF=100)\nQ1 c b 0 sub QM\n";
    let l = loaded(four);
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    // SPICE ties a Level 1 substrate to the collector, so the device is the same
    // one — and the substrate node must not quietly become the model name.
    assert_eq!(
        transistors_of(&loaded(three).schematic),
        transistors_of(&l.schematic)
    );
    let nets: Vec<&str> = l.schematic.nets.iter().map(|n| n.name.as_str()).collect();
    assert!(!nets.contains(&"QM"), "{nets:?}");
}

#[test]
fn a_three_terminal_bjt_with_a_missing_model_still_says_which_token() {
    let err = load_text("V1 c 0 DC 5\nQ1 c b 0 QM\n", None, &[]).expect_err("no QM card");
    assert!(err.contains("QM"), "{err}");
    // The four-terminal spelling names the substrate slot, not the model.
    let err = load_text("V1 c 0 DC 5\nQ1 c b 0 sub QM\n", None, &[]).expect_err("no QM card");
    assert!(err.contains("QM"), "{err}");
}

// ---------------------------------------------------------------------------
// 02:O-29 — braced values
// ---------------------------------------------------------------------------

#[test]
fn a_braced_model_and_element_value_is_computed() {
    // Element slot.
    let l = loaded("V1 a 0 DC 1\nR1 a 0 {2*3}\nR2 a 0 1k\n");
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    let Component::Resistor { ohms, .. } = l.schematic.components[1] else {
        panic!("expected a resistor");
    };
    assert_eq!(ohms, 6.0);

    // `.model` card.
    let m = loaded("Vin a 0 DC 0.6\nR1 a 0 1k\n.model DM D(IS={2.5n*2})\nD1 a 0 DM\n");
    assert_eq!(m.diagnostics, Vec::<String>::new(), "{:?}", m.diagnostics);
    assert_eq!(
        diodes_of(&m.schematic),
        vec![(5e-9, schemkit_core::solver::VT)]
    );

    // `.param` value.
    let p = loaded("V1 a 0 DC 1\nR1 a 0 x\nR2 a 0 1k\n.param x={2*3}\n");
    assert_eq!(p.diagnostics, Vec::<String>::new(), "{:?}", p.diagnostics);
    assert!(p.text.contains("R1 a 0 {2*3}"), "{}", p.text);
}

#[test]
fn an_unbraced_parameter_expression_says_what_to_write() {
    let err = load_text(
        "V1 a 0 DC 1\nR1 a 0 x\nR2 a 0 1k\n.param x=2*3\n",
        None,
        &[],
    )
    .expect_err("SPICE arithmetic needs braces");
    assert!(err.contains('{'), "{err}");
}

#[test]
fn a_braced_value_may_not_name_a_net() {
    // `{V(in)}` would be a value that depends on the solution; refusing it is the
    // honest answer, and the message has to name the reason.
    let err = load_text("V1 a 0 DC 1\nR1 a 0 {V(b)}\nR2 a 0 1k\n", None, &[])
        .expect_err("a braced value is a number");
    assert!(err.to_ascii_lowercase().contains("net"), "{err}");
}

// ---------------------------------------------------------------------------
// 02:O-30 — `I1 a 0 DC` with no value
// ---------------------------------------------------------------------------

#[test]
fn a_current_source_without_a_value_says_so() {
    let err =
        load_text("V1 a 0 DC 1\nI1 a 0 DC\nR2 a 0 1k\n", None, &[]).expect_err("no value after DC");
    assert!(
        err.contains("value after DC"),
        "the message must name the missing value: {err}"
    );
    // The voltage source gets the same treatment — the two are one front end.
    let err = load_text("V1 a 0 DC\nR1 a 0 1k\n", None, &[]).expect_err("no value after DC");
    assert!(err.contains("value after DC"), "{err}");
}

// ---------------------------------------------------------------------------
// 02:O-31 — the SPICE form of `.ac`
// ---------------------------------------------------------------------------

#[test]
fn an_spice_form_ac_directive_is_accepted_or_refused_by_the_loader() {
    for kind in ["dec", "oct", "lin"] {
        let d = diags(&format!(
            ".ac {kind} 10 1 1k\nV1 a 0 DC 1 AC 1\nR1 a 0 1k\n"
        ));
        let line = d
            .iter()
            .find(|m| m.contains(&format!(".ac {kind} ")))
            .unwrap_or_else(|| panic!("'.ac {kind} 10 1 1k' was taken silently: {d:?}"));
        assert!(
            line.contains("recognized but not implemented"),
            "{kind}: {line}"
        );
        // ... and the message has to say what the engine sweeps instead.
        assert!(line.contains("log"), "{kind}: {line}");
    }
}

#[test]
fn a_plain_ac_directive_is_still_accepted_in_silence() {
    // The engine's own `.ac <f0> <f1> <N>` form is the one the CLI runs; it must
    // not grow a warning.
    let d = diags(".ac 1 1k 10\nV1 a 0 DC 1 AC 1\nR1 a 0 1k\n");
    assert_eq!(d, Vec::<String>::new(), "{d:?}");
}

// ---------------------------------------------------------------------------
// 05:T-04 — the `theta` damping of a sine source
// ---------------------------------------------------------------------------

#[test]
fn a_sine_source_damps_by_theta() {
    // No test in the tree set `theta != 0`, so both the "branch disabled"
    // mutation (S03) and "envelope -> 1.0" (R18) survived.
    let mut s = Schematic::new();
    let n = s.net_index("out");
    let src = Component::VoltageSource {
        name: "V1".into(),
        n1: n,
        n2: 0,
        dc: 0.0,
        ac_mag: 0.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Sine {
            vo: 1.5,
            va: 2.0,
            freq: 250.0,
            td: 0.1,
            theta: 40.0,
        },
    };
    let w = 2.0 * std::f64::consts::PI * 250.0;
    for k in 0..=50 {
        let t = 0.1 + k as f64 * 1e-3;
        let dt = t - 0.1;
        let want = 1.5 + 2.0 * (w * dt).sin() * (-40.0 * dt).exp();
        let got = src.source_voltage(t).expect("a voltage source has a value");
        assert!(
            (got - want).abs() < 1e-12,
            "t = {t}: {got} != {want} (the envelope must decay)"
        );
    }
    // Before the delay the source is `vo`, whatever the damping says.
    assert!((src.source_voltage(0.05).unwrap() - 1.5).abs() < 1e-12);
}

#[test]
fn a_sine_source_without_damping_is_a_plain_sine() {
    let mut s = Schematic::new();
    let n = s.net_index("out");
    let src = Component::VoltageSource {
        name: "V1".into(),
        n1: n,
        n2: 0,
        dc: 0.0,
        ac_mag: 0.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Sine {
            vo: 0.0,
            va: 1.0,
            freq: 1000.0,
            td: 0.0,
            theta: 0.0,
        },
    };
    for k in 0..=20 {
        let t = k as f64 * 1e-4;
        let want = (2.0 * std::f64::consts::PI * 1000.0 * t).sin();
        assert!(
            (src.source_voltage(t).unwrap() - want).abs() < 1e-12,
            "t = {t}"
        );
    }
}

#[test]
fn a_damped_sine_survives_a_deck_round_trip() {
    // The damping has to survive the netlist too, or the closed form above is a
    // test of a path no deck reaches.
    let deck = "V1 in 0 DC 0 WAVE SINE 1.5 2 100 0.25 4k\nR1 in 0 1k\n";
    let l = loaded(deck);
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    let Component::VoltageSource { wave, .. } = &l.schematic.components[0] else {
        panic!("expected a voltage source");
    };
    assert_eq!(
        *wave,
        SourceWaveform::Sine {
            vo: 1.5,
            va: 2.0,
            freq: 100.0,
            td: 0.25,
            theta: 4.0e3,
        }
    );
}
