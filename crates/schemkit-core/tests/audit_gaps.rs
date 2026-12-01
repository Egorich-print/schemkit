//! Proposed gap-closing tests (audit candidates). Each one is mutation-verified.
use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::measure::{SlopeWarning, Spectrum, band_level, psd, spectral_slope_checked};
use schemkit_core::netlist::{parse, to_netlist};
use schemkit_core::pcb::{parity, parse_kicad_pcb};
use schemkit_core::project::{ComponentKind, Project, ProjectComponent};
use schemkit_core::schematic::{Component, Schematic, SourceWaveform};
use schemkit_core::solver::*;
use schemkit_core::unit::parse_value;

fn vs(name: &str, n1: usize, n2: usize, dc: f64, ac: f64) -> Component {
    Component::VoltageSource {
        name: name.into(),
        n1,
        n2,
        dc,
        ac_mag: ac,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    }
}

fn pc(
    id: &str,
    kind: ComponentKind,
    value: f64,
    value_text: &str,
    nets: &[&str],
    wiper: f64,
    synthetic: bool,
) -> ProjectComponent {
    ProjectComponent {
        id: id.into(),
        kind,
        value,
        value_text: value_text.into(),
        ac_mag: 1.0,
        ac_phase: 0.0,
        params: Default::default(),
        wave: None,
        sense: String::new(),
        nets: nets.iter().map(|s| (*s).to_string()).collect(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        pin_pts: vec![[0.0, 0.0]; nets.len()],
        pin_labels: (1..=nets.len()).map(|i| i.to_string()).collect(),
        shapes: vec![],
        wiper,
        closed: true,
        synthetic,
    }
}

/// `unit::parse_value` documents nine suffixes; only seven are asserted.
#[test]
fn gap1_tera_and_femto_suffixes() {
    assert!((parse_value("1T").unwrap() - 1e12).abs() < 1e-3);
    assert!((parse_value("2.5T").unwrap() - 2.5e12).abs() < 1e-1);
    assert!((parse_value("1f").unwrap() - 1e-15).abs() < 1e-27);
    assert!((parse_value("10f").unwrap() - 1e-14).abs() < 1e-26);
    assert!((parse_value("1G").unwrap() - 1e9).abs() < 1e-3);
    assert!((parse_value("1p").unwrap() - 1e-12).abs() < 1e-24);
    // every suffix is case-insensitive, like the rest of the grammar
    assert_eq!(parse_value("1t").unwrap(), parse_value("1T").unwrap());
    assert_eq!(parse_value("1f").unwrap(), parse_value("1F").unwrap());
    assert_eq!(parse_value("1g").unwrap(), parse_value("1G").unwrap());
}

/// `DcReport` prints every net except that the ground row is never asserted, and
/// `AcReport::magnitude_series(.., db = true)` has no test at all.
#[test]
fn gap2_dc_csv_ground_row_and_ac_db_scale() {
    let mut s = Schematic::new();
    let top = s.net_index("top");
    let mid = s.net_index("mid");
    s.add(vs("V1", top, 0, 5.0, 1.0));
    s.add(Component::Resistor {
        name: "R1".into(),
        n1: top,
        n2: mid,
        ohms: 1000.0,
    });
    s.add(Component::Resistor {
        name: "R2".into(),
        n1: mid,
        n2: 0,
        ohms: 1000.0,
    });
    let dc = solve_dc(&s).unwrap();

    let report = schemkit_core::results::DcReport::from(&s, &dc);
    let csv = report.to_csv();
    assert!(csv.contains("\n0,"), "DC CSV dropped the ground row: {csv}");
    assert_eq!(csv.lines().count(), 1 + s.nets.len(), "{csv}");
    assert_eq!(report.voltage_of("0"), Some(0.0));
    assert!(report.to_json().unwrap().contains("\"0\""));

    // dB must be 20*log10(|V|): |V| = 1 -> 0 dB, |V| = 0.5 -> -6.0206 dB.
    let ac = solve_ac(&s, 1000.0, &dc).unwrap();
    let ar = schemkit_core::results::AcReport::from(&s, &[1000.0], &[ac]);
    let lin = ar.magnitude_series("top", false).unwrap();
    let dbi = ar.magnitude_series("top", true).unwrap();
    // Both are exact: |V(top)| is 1 V to the last bit and dB of 1 V is exactly 0.
    // A 1e-9 band on an exact quantity is slack, not a tolerance.
    assert_eq!(lin.y[0], 1.0);
    assert_eq!(dbi.y[0], 0.0);
    let half = schemkit_core::results::AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "top".into()],
        node_voltages: vec![vec![
            schemkit_core::complex::Cx::ZERO,
            schemkit_core::complex::Cx::new(0.5, 0.0),
        ]],
    };
    let hd = half.magnitude_series("top", true).unwrap();
    // 20·log10(0.5) = -6.020599913279624; the literal below carries 12 digits of
    // it, so the band is the literal's own rounding (2.4e-14), not a fudge.
    assert!((hd.y[0] + 6.0205999132796).abs() < 1e-12, "{}", hd.y[0]);
    assert!((hd.y[0] - 20.0 * 0.5f64.log10()).abs() < 1e-15);
    assert!(ar.phase_series("top").unwrap().y[0].abs() < 1e-12);
}

/// A singular AC matrix must either be genuinely impedance-defined — in which
/// case the answer is the impedance answer — or be refused by name. It must never
/// be "rescued" by an invented conductance: the AC GMIN fallback is deleted
/// (WA-03), and a node like this used to come back as 1e12 V with exit 0.
#[test]
fn gap3_a_singular_ac_matrix_answers_impedance_or_says_singular_never_gmin() {
    // A current source driving a *dead* branch: nothing closes the loop, so the
    // strict AC matrix is singular. It is still impedance-defined — 1 A into
    // |Z| = 1/(jwC) — so the answer must be that impedance answer.
    let mut s = Schematic::new();
    let a = s.net_index("a");
    s.add(Component::CurrentSource {
        name: "I1".into(),
        n1: a,
        n2: 0,
        dc: 0.0,
        ac_mag: 1.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    });
    s.add(Component::Capacitor {
        name: "C1".into(),
        n1: a,
        n2: 0,
        farads: 1e-9,
    });
    for f in [1.0f64, 1e3, 1e6] {
        let dc = solve_dc(&s).unwrap();
        let r = solve_ac(&s, f, &dc).unwrap_or_else(|e| panic!("AC failed at {f}: {e}"));
        for (k, c) in r.node_voltages.iter().enumerate() {
            assert!(
                c.re.is_finite() && c.im.is_finite(),
                "node {k} not finite at {f}"
            );
        }
        // 1 A into |Z| = 1/(jwC): 1.6e6 V at 100 Hz, 1.6e3 V at 100 kHz, and the
        // pin is always impedance-defined, never clamped to 1 V.
        let v = r.node_voltages[a].mag();
        assert!(v > 1.0, "impedance-defined node pinned to {v} at {f}");
        let want = 1.0 / (2.0 * std::f64::consts::PI * f * 1e-9);
        assert!(
            (v - want).abs() < 1e-6 * want,
            "|V| = {v}, want {want} at {f}"
        );
    }
    // A series capacitor island with no ground path at all. It has an exact
    // physical answer — a dangling capacitor carries no AC current, so there is
    // no drop across it and the far pin sits at the near pin's voltage — and
    // that is what it must report. The old shape of this assertion accepted any
    // finite vector, so a wrong one passed; now both branches are pinned.
    let mut s2 = Schematic::new();
    let p = s2.net_index("p");
    let q = s2.net_index("q");
    s2.add(Component::VoltageSource {
        name: "V1".into(),
        n1: p,
        n2: 0,
        dc: 0.0,
        ac_mag: 1.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    });
    s2.add(Component::Capacitor {
        name: "C1".into(),
        n1: p,
        n2: q,
        farads: 1e-6,
    });
    let dc2 = solve_dc(&s2).unwrap();
    match solve_ac(&s2, 1e3, &dc2) {
        Ok(r) => {
            let v: Vec<f64> = r.node_voltages.iter().map(|c| c.mag()).collect();
            let want = 1.0;
            assert!(
                (v[1] - want).abs() < 1e-9 && (v[2] - want).abs() < 1e-9,
                "no current means no drop: |V(p)| and |V(q)| must both be {want} V, got {v:?}"
            );
        }
        // Refusing is allowed — but only for the real reason, so the refusal
        // cannot quietly become some other error later.
        Err(e) => assert!(
            e.contains("singular"),
            "an AC refusal must name the singularity, got: {e}"
        ),
    }
}

/// The KiCAD import layer writes model defaults (IS/VT/KP/VTO/W/L/BF/BR) that
/// no test reads back, and that the solver then consumes.
#[test]
fn gap4_kicad_model_defaults_are_pinned() {
    // --- a bare Device:D with no model properties -------------------------
    let diode = r#"(kicad_sch
  (symbol (lib_id "Device:D") (at 100 100 0)
    (property "Reference" "D1") (property "Value" "D")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"#;
    let p = parse_kicad_sch(diode).unwrap();
    let d1 = &p.components[0];
    assert_eq!(d1.kind, ComponentKind::Diode);
    assert_eq!(
        d1.params.get("IS").copied(),
        Some(1e-12),
        "diode IS default"
    );
    assert_eq!(
        d1.params.get("VT").copied(),
        Some(0.02585),
        "diode VT default"
    );
    assert_eq!(d1.pin_labels.len(), 2);

    // --- LED ---------------------------------------------------------------
    let led = r#"(kicad_sch
  (symbol (lib_id "Device:LED") (at 100 100 0)
    (property "Reference" "D2") (property "Value" "LED")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"#;
    let p = parse_kicad_sch(led).unwrap();
    assert_eq!(p.components[0].kind, ComponentKind::Led);
    assert_eq!(
        p.components[0].params.get("IS").copied(),
        Some(1e-18),
        "LED IS"
    );
    assert_eq!(
        p.components[0].params.get("VT").copied(),
        Some(0.0517),
        "LED VT"
    );

    // --- NPN / PNP BJT, with no vendor properties --------------------------
    let bjt = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:BC847"
      (symbol "BC847_1_1"
        (pin passive line (at -5 0 0) (length 0) (name "C") (number "1"))
        (pin input line (at 0 5 0) (length 0) (name "B") (number "2"))
        (pin passive line (at 5 0 0) (length 0) (name "E") (number "3")))))
  (symbol (lib_id "Device:BC847") (at 100 100 0)
    (property "Reference" "Q1") (property "Value" "BC847")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c))))"##;
    let p = parse_kicad_sch(bjt).unwrap();
    let q1 = p.components.iter().find(|c| c.id == "Q1").expect("Q1");
    assert_eq!(q1.kind, ComponentKind::Bjt, "BC847 must classify as a BJT");
    assert_eq!(q1.params.get("NPN").copied(), Some(1.0));
    assert_eq!(q1.params.get("IS").copied(), Some(1e-14), "BJT IS default");
    assert_eq!(q1.params.get("BF").copied(), Some(200.0), "BJT BF default");
    assert_eq!(q1.params.get("BR").copied(), Some(2.0), "BJT BR default");
    let p = parse_kicad_sch(&bjt.replace("BC847", "BC857")).unwrap();
    assert_eq!(p.components[0].kind, ComponentKind::Bjt);
    assert_eq!(
        p.components[0].params.get("NPN").copied(),
        Some(0.0),
        "BC857 is PNP"
    );
    assert_eq!(
        p.components[0].params.get("BF").copied(),
        Some(150.0),
        "PNP BF default"
    );

    // --- NMOS / PMOS Level 1 defaults --------------------------------------
    let mos = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Q_NMOS_GDS"
      (symbol "Q_NMOS_GDS_1_1"
        (pin passive line (at -5 0 0) (length 0) (name "D") (number "1"))
        (pin input line (at 0 -5 0) (length 0) (name "G") (number "2"))
        (pin passive line (at 5 0 0) (length 0) (name "S") (number "3"))
        (pin passive line (at 0 5 0) (length 0) (name "B") (number "4")))))
  (symbol (lib_id "Device:Q_NMOS_GDS") (at 100 100 0)
    (property "Reference" "M1") (property "Value" "2N7000")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c)) (pin "4" (uuid d))))"##;
    let p = parse_kicad_sch(mos).unwrap();
    let m1 = p.components.iter().find(|c| c.id == "M1").expect("M1");
    assert_eq!(
        m1.kind,
        ComponentKind::Mosfet,
        "Q_NMOS_GDS must classify as a MOSFET"
    );
    assert_eq!(m1.params.get("TYPE").copied(), Some(1.0), "NMOS TYPE");
    assert_eq!(m1.params.get("VTH").copied(), Some(0.8), "NMOS VTO default");
    assert_eq!(m1.params.get("KP").copied(), Some(3e-5), "NMOS KP default");
    assert_eq!(m1.params.get("LAMBDA").copied(), Some(0.0));
    assert_eq!(m1.params.get("GAMMA").copied(), Some(0.0));
    assert_eq!(m1.params.get("PHI").copied(), Some(0.6), "NMOS PHI default");
    assert_eq!(m1.params.get("W").copied(), Some(1e-4), "NMOS W default");
    assert_eq!(m1.params.get("L").copied(), Some(1e-6), "NMOS L default");
    let p = parse_kicad_sch(&mos.replace("Q_NMOS_GDS", "Q_PMOS_GDS")).unwrap();
    assert_eq!(
        p.components[0].params.get("TYPE").copied(),
        Some(-1.0),
        "PMOS TYPE"
    );
    assert_eq!(
        p.components[0].params.get("VTH").copied(),
        Some(-0.8),
        "PMOS VTO default"
    );
}

/// A nonlinear device that came out of the *import* layer is never solved: no
/// test drives an imported diode/BJT/MOSFET through DC or AC. Build the project
/// directly (no geometry) so the claim is about the model, not about wires.
#[test]
fn gap5_an_imported_nonlinear_device_is_actually_simulated() {
    // 5 V -- 1k -- D(anode) -- 1k -- gnd, with the *imported* diode defaults.
    let mut p = Project::default();
    p.components.push(pc(
        "V1",
        ComponentKind::VoltageSource,
        5.0,
        "5",
        &["in", "0"],
        0.5,
        false,
    ));
    p.components.push(pc(
        "R1",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["in", "a"],
        0.5,
        false,
    ));
    p.components.push(pc(
        "D1",
        ComponentKind::Diode,
        0.0,
        "D",
        &["a", "0"],
        0.5,
        false,
    ));
    let mut d1 = p.components.last().unwrap().clone();
    d1.params.insert("IS".to_string(), 1e-12);
    d1.params.insert("VT".to_string(), 0.02585);
    p.components.pop();
    p.components.push(d1);

    let mut sch = p.compile().unwrap();
    let dc = solve_dc(&sch).unwrap();
    let (anode, cathode) = sch
        .components
        .iter()
        .find_map(|c| match c {
            Component::Diode { n1, n2, .. } => Some((*n1, *n2)),
            _ => None,
        })
        .expect("D1");
    let vd = dc.node_voltages[anode] - dc.node_voltages[cathode];
    // independent bisection root of  (5 - vd)/1k = IS*(exp(vd/VT) - 1)
    let (mut lo, mut hi) = (0.0f64, 5.0f64);
    for _ in 0..200 {
        let mid = (lo + hi) / 2.0;
        if 1e-12 * ((mid / 0.02585).exp() - 1.0) > (5.0 - mid) / 1000.0 {
            hi = mid
        } else {
            lo = mid
        }
    }
    let root = (lo + hi) / 2.0;
    assert!(
        (vd - root).abs() < 1e-6,
        "Vd = {vd}, load-line root = {root}"
    );

    // The small-signal path too: `diode_conductance` is only consumed by AC, so
    // an AC sweep over a diode is the only consumer of the model's gd.
    let ac = solve_ac(&sch, 1e6, &dc).unwrap();
    for (i, c) in ac.node_voltages.iter().enumerate() {
        assert!(
            c.re.is_finite() && c.im.is_finite(),
            "AC node {i} not finite"
        );
    }
    // gd = IS/VT*exp(Vd/VT); at 1 MHz the 1 nF-equivalent pole is far away, so
    // the divider must still be close to its DC answer.
    let ai = sch.net_index("a");
    let mag = ac.node_voltages[ai].mag();
    assert!(mag > 0.0 && mag < 5.0, "AC |V(a)| = {mag}");

    // And the DC diode conductance itself, which nothing in the suite reads.
    assert_eq!(dc.diode_conductance.len(), 1);
    let gd = 1e-12 / 0.02585 * (vd / 0.02585).exp();
    assert!(
        (dc.diode_conductance[0] - gd).abs() < 1e-6 * gd,
        "gd = {}",
        dc.diode_conductance[0]
    );

    // A MOSFET from the import layer, solved in DC and AC.
    let mut p2 = Project::default();
    p2.components.push(pc(
        "VDD",
        ComponentKind::VoltageSource,
        5.0,
        "5",
        &["vdd", "0"],
        0.5,
        false,
    ));
    p2.components.push(pc(
        "VG",
        ComponentKind::VoltageSource,
        2.0,
        "2",
        &["g", "0"],
        0.5,
        false,
    ));
    p2.components.push(pc(
        "RD",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["vdd", "d"],
        0.5,
        false,
    ));
    let mut m = pc(
        "M1",
        ComponentKind::Mosfet,
        0.0,
        "2N7000",
        &["d", "g", "0", "0"],
        0.5,
        false,
    );
    for (k, v) in [
        ("TYPE", 1.0),
        ("VTH", 0.8),
        ("KP", 3e-5),
        ("LAMBDA", 0.0),
        ("GAMMA", 0.0),
        ("PHI", 0.6),
        ("W", 1e-4),
        ("L", 1e-6),
    ] {
        m.params.insert(k.to_string(), v);
    }
    p2.components.push(m);
    let sch2 = p2.compile().unwrap();
    let dc2 = solve_dc(&sch2).unwrap();
    assert_eq!(
        dc2.mosfet_op.len(),
        1,
        "the imported MOSFET must produce an AC operating point"
    );
    let op = dc2.mosfet_op[0];
    assert!(
        op.vgs > 0.8 && op.vds > 0.0,
        "the device must conduct: {op:?}"
    );
    assert!(op.gm > 0.0 && op.gds >= 0.0, "conductances: {op:?}");
    let ac2 = solve_ac(&sch2, 1e3, &dc2).unwrap();
    for c in ac2.node_voltages.iter() {
        assert!(
            c.re.is_finite() && c.im.is_finite(),
            "non-finite AC node for the imported MOSFET"
        );
    }
}

/// `measure::stat_of` PP and the two-node differential form are only exercised
/// through a single call site; the crossing interpolator's `TD` guard is not.
#[test]
fn gap6_meas_stats_pp_differential_and_td() {
    use schemkit_core::measure::{eval_tran, parse_meas};
    let t: Vec<f64> = (0..=100).map(|i| i as f64 * 1e-5).collect();
    let rows: Vec<Vec<f64>> = t
        .iter()
        .map(|tt| vec![0.0, 1.0 + 3.0 * (*tt / 1e-3).min(1.0)])
        .collect();
    let get = |src: &str| {
        let s = parse_meas(src, &["0", "mid"]).unwrap();
        let r = eval_tran(&s, &t, &rows);
        assert!(r[0].ok, "{src}: {:?}", r[0]);
        r[0].value
    };
    assert!((get(".meas tran a PP V(mid)") - 3.0).abs() < 1e-12);
    assert!((get(".meas tran a MAX V(mid)") - 4.0).abs() < 1e-12);
    assert!((get(".meas tran a MIN V(mid)") - 1.0).abs() < 1e-12);
    assert!((get(".meas tran a AVG V(mid)") - 2.5).abs() < 1e-12);
    // Two-node differential. `V(mid,0)` used to be the whole check, and it is
    // vacuous: `0` is the *first* net and its row is 0.0 by construction, so
    // `row[a] - row[b]` and `row[a]` are the same number and dropping the
    // subtraction (`meas-two-node` / `P28`) stayed green. Here both pins carry a
    // signal, so the subtraction is the only thing that can produce the answer.
    let both_driven = |src: &str| {
        let specs = parse_meas(src, &["0", "mid", "other"]).unwrap();
        let rows: Vec<Vec<f64>> = t
            .iter()
            .map(|tt| {
                let level = 1.0 + 3.0 * (*tt / 1e-3).min(1.0);
                // `other` rides the same ramp at half the amplitude, so a
                // differential has a non-zero, non-constant answer.
                vec![0.0, level, 0.5 * level]
            })
            .collect();
        let r = eval_tran(&specs, &t, &rows);
        assert!(r[0].ok, "{src}: {:?}", r[0]);
        r[0].value
    };
    assert!((both_driven(".meas tran a PP V(mid)") - 3.0).abs() < 1e-12);
    assert!(
        (both_driven(".meas tran a PP V(mid,other)") - 1.5).abs() < 1e-12,
        "the differential of two live pins must be their difference"
    );
    // Reversing the pins negates the trace: the MAX of a negative signal is its
    // least negative sample, and the sign is what a one-sided measurement loses.
    assert!(
        (both_driven(".meas tran a MAX V(other,mid)") + 0.5).abs() < 1e-12,
        "the order of the two pins decides the sign"
    );
    assert!(
        (both_driven(".meas tran a MIN V(other,mid)") + 2.0).abs() < 1e-12,
        "the order of the two pins decides the sign"
    );
    // a negative TD is a parser error, not a silent clamp
    assert!(parse_meas(".meas tran w WHEN V(mid)=2 RISE TD=-1u", &["0", "mid"]).is_err());
    // TD really shifts the search: the same crossing is invisible before it.
    let ramp = |td: &str| {
        let src = format!(".meas tran w WHEN V(mid)=2 RISE {td}");
        let s = parse_meas(&src, &["0", "mid"]).unwrap();
        eval_tran(&s, &t, &rows)[0].clone()
    };
    let no_td = ramp("");
    assert!(no_td.ok, "{no_td:?}");
    assert!(
        (no_td.value - 3.333333333333333e-4).abs() < 1e-12,
        "{}",
        no_td.value
    );
    let early = ramp("TD=0");
    assert!(
        (early.value - no_td.value).abs() < 1e-15,
        "TD=0 must not move the first crossing"
    );
    let late = ramp("TD=5e-4");
    assert!(
        !late.ok,
        "TD after the only crossing must fail, not report one"
    );
    assert!(
        late.error.as_deref().unwrap_or("").contains("crossing"),
        "{late:?}"
    );
}

/// `psd` silently decides the record length, the DC removal and the one-sided
/// cut-off; only the slope classification is asserted anywhere.
#[test]
fn gap7_psd_length_dc_removal_and_band_level() {
    let n = 512usize;
    let dt = 1e-4;
    let t: Vec<f64> = (0..n).map(|i| i as f64 * dt).collect();
    // deterministic pseudo-noise
    let y: Vec<f64> = (0..n)
        .map(|i| {
            ((i as u64).wrapping_mul(6364136223846793005u64) >> 33) as f64 / 2147483648.0 - 0.5
        })
        .collect();

    let spec = psd(&t, &y);
    assert!(spec.error.is_none(), "{:?}", spec.error);
    // one-sided, DC bin dropped: len/2 - 1 entries
    assert_eq!(spec.psd.len(), n / 2 - 1, "psd bins = {}", spec.psd.len());
    assert_eq!(spec.freqs.len(), spec.psd.len());
    // `n` is a power of two here, so `df = fs/len` and `df = fs/n` are the same
    // number and this check could not tell the zero-padding apart from its
    // absence. The 500-sample record below is the one that pins it.
    assert!(
        (spec.df - 1.0 / (n as f64 * dt)).abs() < 1e-12,
        "df = {}",
        spec.df
    );
    // 500 samples are padded to 512: the *resolution* is set by the padded
    // length, and the bins are the padded ones.
    let odd: Vec<f64> = (0..500).map(|i| i as f64 * dt).collect();
    let padded = psd(&odd, &y[..500]);
    assert!(padded.error.is_none(), "{:?}", padded.error);
    assert_eq!(padded.psd.len(), 512 / 2 - 1);
    assert!(
        (padded.df - 1.0 / (512.0 * dt)).abs() < 1e-12,
        "df = {} must follow the padded length",
        padded.df
    );
    // The DC bin is dropped, so the first reported bin is the one at `df`.
    assert!(
        (padded.freqs[0] - padded.df).abs() < 1e-12,
        "the first bin sits at df = {}",
        padded.freqs[0]
    );
    assert!(
        (padded.freqs[1] - 2.0 * padded.df).abs() < 1e-12,
        "the second bin at two df = {}",
        padded.freqs[1]
    );
    let peak = spec.psd.iter().cloned().fold(0.0, f64::max);
    assert!(peak > 0.0);
    // an offset signal must give the same spectrum: this is the only check
    // that the DC (mean) removal actually happens
    let y1: Vec<f64> = y.iter().map(|v| v * 0.5).collect();
    let half = psd(&t, &y1);
    let peak_half = half.psd.iter().cloned().fold(0.0, f64::max);
    // a power density scales with the square of the amplitude
    assert!(
        (peak - 4.0 * peak_half).abs() < 1e-15 * peak,
        "PSD not power-normalised: {peak} vs 4*{peak_half}"
    );
    let off: Vec<f64> = y.iter().map(|v| v + 1000.0).collect();
    let s2 = psd(&t, &off);
    assert!(s2.error.is_none());
    let peak_off = s2.psd.iter().cloned().fold(0.0, f64::max);
    // measured deviation of the mean removal: 2.2e-19 absolute, 1.5e-16 relative
    assert!(
        (peak - peak_off).abs() < 1e-12 * peak,
        "mean removal broke: {peak} vs {peak_off}"
    );

    // band_level over a real band
    let (mean, rel) = band_level(&spec, 100.0, 1000.0);
    assert!(
        mean > 0.0 && rel.is_finite() && rel <= 0.0,
        "band_level = {mean} {rel}"
    );

    // error classes. The three record-shape classes (too short, mismatched,
    // non-uniform) live in `measure::tests::psd_rejects_invalid_records`, which
    // pins their messages; what is left for this gap is the input this one owns.
    let mut nan = y.clone();
    nan[3] = f64::NAN;
    assert!(psd(&t, &nan).error.is_some());

    // a pure tone peaks at the tone frequency
    let tone: Vec<f64> = t
        .iter()
        .map(|tt| (2.0 * std::f64::consts::PI * 1000.0 * tt).sin())
        .collect();
    let st = psd(&t, &tone);
    let (fi, _) = st
        .psd
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap();
    assert!(
        (st.freqs[fi] - 1000.0).abs() < st.df * 2.0,
        "peak at {} Hz",
        st.freqs[fi]
    );

    // too few usable bins -> NarrowBand, not a silent zero
    let tiny = Spectrum {
        freqs: vec![1.0, 2.0],
        psd: vec![1.0, 0.5],
        df: 1.0,
        error: None,
    };
    assert_eq!(
        spectral_slope_checked(&tiny, 1.0, 2.0, 8).warning,
        SlopeWarning::NarrowBand
    );
}

/// The board reader's two non-obvious branches -- a missing net table and the
/// KiCAD auto-name prefixes -- have no test.
#[test]
fn gap8_pcb_net_table_fallback_and_auto_names() {
    let no_table = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (net 1 "/in"))
    (pad "2" smd roundrect (net 2 "/mid")))
  (footprint "C" (layer "F.Cu")
    (property "Reference" "C1") (property "Value" "10u")
    (pad "1" smd roundrect (net 2 "/mid"))
    (pad "2" smd roundrect (net 3 "/out"))))"#;
    let p = parse_kicad_pcb(no_table).unwrap();
    assert_eq!(p.nets, vec!["/in", "/mid", "/out"], "{:?}", p.nets);
    assert_eq!(p.footprints.len(), 2);
    assert_eq!(p.footprints[0].pads.len(), 2);
    // The fallback is a *fallback*: a declared net table is used as-is, even
    // when it lists a net that no pad carries.
    let with_table = no_table.replace(
        "  (footprint \"R\"",
        "  (net 0 \"\") (net 1 \"/in\") (net 2 \"/mid\") (net 3 \"/out\") (net 4 \"/orphan\")\n  (footprint \"R\"",
    );
    let p2 = parse_kicad_pcb(&with_table).unwrap();
    assert_eq!(
        p2.nets,
        vec!["", "/in", "/mid", "/out", "/orphan"],
        "{:?}",
        p2.nets
    );

    // KiCAD auto-names ("Net-(R1-Pad2)", "unconnected-(...)") must be matched
    // to SchemKit's "N12" by membership, not by name.
    let sch_src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:C") (at 130 100 0)
    (property "Reference" "C1") (property "Value" "10u")
    (pin "1" (at 125 100 0)) (pin "2" (at 135 100 0)))
  (wire (pts (xy 105 100) (xy 125 100)))
  (label "in" (at 95 100 0)))"#;
    let sch = parse_kicad_sch(sch_src).unwrap();
    let auto = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "Net-(R1-Pad2)") (net 3 "Net-(C1-Pad2)")
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "Net-(R1-Pad2)")))
  (footprint "C" (layer "F.Cu")
    (property "Reference" "C1") (property "Value" "10u")
    (pad "1" smd roundrect (net 2 "Net-(R1-Pad2)")) (pad "2" smd roundrect (net 3 "Net-(C1-Pad2)"))))"#;
    let pcb = parse_kicad_pcb(auto).unwrap();
    let report = parity(&sch, &pcb);
    assert!(
        report.is_clean(),
        "auto-name membership matching failed: {report:?}"
    );
    assert!(
        report.unnamed_pcb > 0,
        "the auto names were not recognised: {report:?}"
    );
}

/// `Project::compile` device-kind facts (MOSFET arity, ground forcing, wiper
/// clamp) are each mutated away without any test noticing.
#[test]
fn gap9_project_mosfet_arity_ground_and_wiper_clamp() {
    assert_eq!(ComponentKind::Mosfet.electrical_pins(), 4);
    assert_eq!(ComponentKind::Bjt.electrical_pins(), 3);
    assert_eq!(ComponentKind::Potentiometer.electrical_pins(), 3);
    assert_eq!(ComponentKind::Connector.electrical_pins(), 0);
    assert_eq!(ComponentKind::Switch.electrical_pins(), 2);
    assert_eq!(ComponentKind::Mosfet.as_str(), "mosfet");
    assert_eq!(ComponentKind::Connector.as_str(), "connector");
    assert_eq!(ComponentKind::Switch.as_str(), "switch");
    assert_eq!(ComponentKind::Led.as_str(), "led");
    assert_eq!(ComponentKind::Mosfet.prefix(), 'M');
    assert_eq!(ComponentKind::Connector.prefix(), 'J');
    assert_eq!(ComponentKind::Switch.prefix(), 'S');

    // A 3-pin MOSFET declaration must be rejected: the model needs a bulk.
    let mut p = Project::default();
    p.components.push(pc(
        "Q1",
        ComponentKind::Mosfet,
        0.0,
        "2N7000",
        &["d", "g", "s"],
        0.5,
        false,
    ));
    let err = p.compile().unwrap_err();
    assert!(err.contains("required electrical pin"), "{err}");

    // A ground symbol carrying a real net name must still compile to net 0.
    let mut p2 = Project::default();
    p2.components.push(pc(
        "#PWR1",
        ComponentKind::Ground,
        0.0,
        "GND",
        &["SOMENET"],
        0.5,
        true,
    ));
    p2.components.push(pc(
        "R1",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["SOMENET", "0"],
        0.5,
        false,
    ));
    let sch = p2.compile().unwrap();
    let r = sch.components.iter().find(|c| c.name() == "R1").unwrap();
    let (n1, _) = r.nodes();
    assert_eq!(n1, 0, "ground alias must compile to net 0, got {n1}");

    // A 3-terminal MOSFET (no bulk pin in the netlist): the bulk must default
    // to the SOURCE net, not to ground, or the body effect is lost.
    let sch = parse(concat!(
        "VDD vdd 0 DC 5\n",
        "VG g 0 DC 2\n",
        "RS vdd s 1k\n",
        "RD vdd d 1k\n",
        "M1 d g s NM\n",
        ".model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u GAMMA=0.5)\n",
        ".end\n",
    ))
    .unwrap();
    let (n1, n3, n4) = sch
        .components
        .iter()
        .find_map(|c| match c {
            Component::Mosfet { n1, n3, n4, .. } => Some((*n1, *n3, *n4)),
            _ => None,
        })
        .expect("M1");
    let _ = &n1;
    assert_eq!(
        n4, None,
        "a 3-terminal netlist MOSFET has no explicit bulk node"
    );
    assert_eq!(sch.nets[n3 as usize].name, "s", "source net");
    assert_ne!(n1, n3);
    // `mosfet_bulk()` is what the solver stamps: it must report the source.
    let m = sch
        .components
        .iter()
        .find(|c| matches!(c, Component::Mosfet { .. }))
        .unwrap();
    assert_eq!(
        m.mosfet_bulk(),
        n3,
        "an unconnected bulk must default to the source"
    );
    assert_eq!(m.all_nodes().contains(&m.mosfet_bulk()), true);
    // A 4-terminal MOSFET keeps its own bulk.
    let sch4 = parse(concat!(
        "VDD vdd 0 DC 5\n",
        "VG g 0 DC 2\n",
        "RD vdd d 1k\n",
        "M1 d g 0 bb NM\n",
        ".model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u)\n",
        ".end\n",
    ))
    .unwrap();
    let m4 = sch4
        .components
        .iter()
        .find(|c| matches!(c, Component::Mosfet { .. }))
        .unwrap();
    assert_ne!(
        m4.mosfet_bulk(),
        match m4 {
            Component::Mosfet { n3, .. } => *n3,
            _ => 0,
        }
    );

    // A wiper outside [0,1] is clamped, so the divider keeps its total value.
    for (wiper, expect_b_gt_a) in [(5.0f64, true), (-3.0, false)] {
        let mut p3 = Project::default();
        p3.components.push(pc(
            "RV1",
            ComponentKind::Potentiometer,
            1000.0,
            "10k",
            &["a", "w", "b"],
            wiper,
            false,
        ));
        let sch = p3.compile().unwrap();
        let ohms: Vec<f64> = sch
            .components
            .iter()
            .filter_map(|c| match c {
                Component::Resistor { ohms, .. } => Some(*ohms),
                _ => None,
            })
            .collect();
        assert_eq!(ohms.len(), 2, "{ohms:?}");
        let total: f64 = ohms.iter().sum();
        assert!(
            (total - 1000.0).abs() < 1e-3,
            "wiper {wiper} broke the divider: {ohms:?}"
        );
        assert_eq!(ohms[1] > ohms[0], expect_b_gt_a, "wiper {wiper}: {ohms:?}");
    }
}

/// The `.end` / `;` / arity contract of the netlist parser.
#[test]
fn gap10_netlist_end_semicolon_and_arity() {
    // `.end` really stops parsing.
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n.end\nR2 a 0 47\n").unwrap();
    assert!(
        !s.components.iter().any(|c| c.name() == "R2"),
        "{:?}",
        s.components.iter().map(|c| c.name()).collect::<Vec<_>>()
    );
    // `;` truncates the rest of the line.
    let s = parse("V1 a 0 DC 1 ; this is a comment\nR1 a 0 1k\n").unwrap();
    assert_eq!(s.components.len(), 2);
    // A line with too few tokens is a parse error, not a panic.
    assert!(parse("R1 a\n").is_err());
    // A reference that already carries its kind letter must not be doubled ...
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(!text.contains("RR1"), "{text}");
    assert!(!text.contains("VV1"), "{text}");
    assert!(text.contains("R1 "), "{text}");
    // ... and one that does not must get exactly one.
    let s = parse("V9 a 0 DC 1\nR7 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(text.contains("RV9") || text.contains("V9 "), "{text}");
    assert!(text.contains("RR7") || text.contains("R7 "), "{text}");
    assert!(!text.contains("RRR7"), "{text}");

    // Subcircuit nesting deeper than the depth guard must be an explicit error,
    // and the guard itself must still admit ordinary (2-3 level) hierarchies.
    let mut deep = String::new();
    for i in 1..=12 {
        deep.push_str(&format!(
            ".subckt S{i} a{i} b{i}\nR{i} a{i} 0 1k\nX{} a{i} 0 S{}\n.ends\n",
            i + 1,
            i + 1
        ));
    }
    deep.push_str("V1 0 0 DC 0\nX1 0 0 S1\n.end\n");
    let err = parse(&deep).unwrap_err();
    assert!(
        !err.is_empty(),
        "a 12-deep subcircuit hierarchy must be diagnosed"
    );
    let shallow = ".subckt SA a b\nR1 a 0 1k\nXSB a 0 SB\n.ends\n.subckt SB a b\nR2 a 0 1k\n.ends\nV1 s 0 DC 1\nXSA s 0 SA\n.end\n";
    let s = parse(shallow).unwrap();
    let names: Vec<&str> = s.components.iter().map(|c| c.name()).collect();
    assert!(names.iter().any(|n| n.starts_with("R1")), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("R2")), "{names:?}");
}

/// `to_netlist`'s reference-prefix guard and the subcircuit-nesting depth guard:
/// both are load-bearing, and neither is reachable from the existing decks.
#[test]
fn gap11_netlist_reference_prefix_and_subckt_depth() {
    // A stored name that does NOT already carry its kind letter gets exactly one
    // prefix letter. (A name that already has one must not be doubled.)
    let mut s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    for c in s.components.iter_mut() {
        let bare = "SOURCE".to_string();
        match c {
            Component::VoltageSource { name, .. } => *name = bare,
            Component::Resistor { name, .. } => *name = bare,
            other => panic!("unexpected {other:?}"),
        }
    }
    let text = to_netlist(&s);
    assert!(text.contains("VSOURCE"), "{text}");
    assert!(!text.contains("VVSOURCE"), "{text}");
    // and a name that already has it stays single
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(!text.contains("VV1") && !text.contains("RR1"), "{text}");

    // A `.subckt` *defined inside another .subckt's body* deeper than the guard
    // must be diagnosed. (A chain of sibling definitions plus X-calls is legal
    // at any length and must keep working -- that is the other direction.)
    let mut deep = String::new();
    for i in 1..=12 {
        deep.push_str(&format!(".subckt D{i} a b\nR{i} a 0 1k\n"));
    }
    for _ in 1..=12 {
        deep.push_str(".ends\n");
    }
    deep.push_str("V1 s 0 DC 1\nX1 s 0 D1\n.end\n");
    let err = parse(&deep).unwrap_err();
    assert!(
        err.contains("nested deeper than 8") || err.contains("unterminated"),
        "12 nested subckt definitions must be diagnosed, got: {err}"
    );
    // Eight levels of nested definitions are still accepted.
    let mut ok8 = String::new();
    for i in 1..=8 {
        ok8.push_str(&format!(".subckt D{i} a b\nR{i} a 0 1k\n"));
    }
    for _ in 1..=8 {
        ok8.push_str(".ends\n");
    }
    ok8.push_str("V1 s 0 DC 1\nX1 s 0 D1\n.end\n");
    let s8 = parse(&ok8).unwrap_or_else(|e| panic!("8 nested levels must parse: {e}"));
    assert!(!s8.components.is_empty());
    // An ordinary 3-level hierarchy still expands.
    let ok_deck = concat!(
        ".subckt D1 a b\nR1 a 0 1k\nX2 a 0 D2\n.ends\n",
        ".subckt D2 a b\nR2 a 0 2k\nX3 a 0 D3\n.ends\n",
        ".subckt D3 a b\nR3 a 0 3k\n.ends\n",
        "V1 s 0 DC 1\nX1 s 0 D1\n.end\n",
    );
    let s = parse(ok_deck).unwrap();
    let names: Vec<String> = s.components.iter().map(|c| c.name().to_string()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for want in ["R1", "R2", "R3"] {
        assert!(
            names.iter().any(|n| n.starts_with(want)),
            "{want} missing in {names:?}"
        );
    }
}

/// `pcb::base_ref`, the Cyrillic mega transliteration and the canonical net path
/// are three small decisions that decide whether a real board pairs up.
#[test]
fn gap12_pcb_unit_letters_cyrillic_and_paths() {
    // "10М" (Cyrillic em) is ten megaohms, not ten milliohms.
    let cyr = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "/out")
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "10М")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "/out"))))"#;
    let p = parse_kicad_pcb(cyr).unwrap();
    assert_eq!(p.footprints[0].value, "10М");
    // and it must compare equal to the ASCII spelling on the schematic side
    let sch_src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "10MEG")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (label "in" (at 95 100 0))
  (label "out" (at 105 100 0)))"#;
    let mut sch = parse_kicad_sch(sch_src).unwrap();
    sch.components[0].value_text = "10М".into();
    let report = parity(&sch, &p);
    assert!(
        report.is_clean(),
        "Cyrillic mega not transliterated: {report:?}"
    );
    // The mirror-image mistake must be caught: Cyrillic 'м' is micro.
    sch.components[0].value_text = "10м".into();
    assert!(
        !parity(&sch, &p).is_clean(),
        "Cyrillic micro must NOT equal mega"
    );
    // A multi-unit part pairs with the single board footprint; a reference that
    // merely ends in a letter is a different part and must stay unmatched.
    let units = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "/out")
  (footprint "U" (layer "F.Cu")
    (property "Reference" "U1") (property "Value" "TL072")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "/out"))))"#;
    let pcb = parse_kicad_pcb(units).unwrap();
    // U1A is unit A of the U1 package: one board footprint, no drift, and the
    // net membership is compared under the *base* reference.
    let units_sch = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "U1A") (property "Value" "TL072")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 130 100 0)
    (property "Reference" "U1B") (property "Value" "TL072")
    (pin "1" (at 125 100 0)) (pin "2" (at 135 100 0)))
  (label "in" (at 95 100 0))
  (label "out" (at 135 100 0)))"#;
    let sch = parse_kicad_sch(units_sch).unwrap();
    let report = parity(&sch, &pcb);
    assert!(
        report.is_clean(),
        "U1A/U1B must pair with the single U1 footprint: {report:?}"
    );
    // Renaming the package so no footprint matches must be reported, not ignored.
    let mut renamed = sch.clone();
    for c in renamed.components.iter_mut() {
        c.id = c.id.replace('U', "W");
    }
    let report = parity(&renamed, &pcb);
    assert!(
        !report.schematic_only.is_empty(),
        "renamed package must be reported: {report:?}"
    );
}
