//! SPICE-like analyses: DC operating point, transient, AC small-signal.
//!
//! Modified Nodal Analysis. Unknowns: node voltages (net 0 = ground, fixed at 0)
//! followed by branch currents for every voltage source and inductor.

use crate::complex::{Cx, try_solve_complex};
use crate::mna::System;
use crate::schematic::{Component, Schematic};
use std::collections::HashMap;

/// Result of a DC operating-point solve.
#[derive(Debug, Clone)]
pub struct DcResult {
    /// Node voltages, indexed by net index.
    pub node_voltages: Vec<f64>,
    /// Branch current for each voltage source, in component order.
    pub source_currents: Vec<f64>,
    /// Linearized conductance (gd) per diode, in component order (for AC).
    pub diode_conductance: Vec<f64>,
    /// Converged (Vbe, Vbc) per BJT, in component order (for AC).
    pub bjt_vbe_vbc: Vec<(f64, f64)>,
    /// Small-signal operating point per MOSFET, in component order (for AC).
    pub mosfet_op: Vec<MosfetOp>,
    /// The whole solution vector — node voltages followed by every branch
    /// current, in the unknown order `branch_indices` assigns. `source_currents`
    /// covers only the source-like branches, but an inductor (a short in DC) and
    /// a voltage-type behavioural source have a branch current too, and an AC
    /// expression reading `I(B1)` needs the real value, not a zero.
    pub solution: Vec<f64>,
    /// Identity of the schematic *and* the bias this result belongs to, so an
    /// analysis can refuse a result computed somewhere else. Counts alone do
    /// not prove that: the same topology at another operating point has the same
    /// lengths and a conductance off by 3.3e11 (backlog-01 O-02).
    pub fingerprint: u64,
}

/// Result of a transient solve.
#[derive(Debug, Clone)]
pub struct TransientResult {
    pub t: Vec<f64>,
    /// node_voltages[step] = Vec of node voltages at that step.
    pub node_voltages: Vec<Vec<f64>>,
    /// Model limits this run ran into, each naming the device and the number
    /// that broke the limit. Empty for a run that stayed inside the domain of
    /// every model it used. The run is still `Ok`: a limit that is *reported* is
    /// a documented answer, whereas the same limit unnoticed is a wrong number
    /// (decision 01:D-03).
    pub warnings: Vec<String>,
}

/// Small-signal operating point of one MOSFET (for the AC stamp).
#[derive(Debug, Clone, Copy, Default)]
pub struct MosfetOp {
    pub vgs: f64,
    pub vds: f64,
    pub vbs: f64,
    pub gm: f64,
    pub gds: f64,
    pub gmb: f64,
}

/// Result of an AC sweep at a single frequency.
#[derive(Debug, Clone)]
pub struct AcResult {
    /// Complex node voltages at this frequency.
    pub node_voltages: Vec<Cx>,
}

/// Whether a transient step is linear (no Newton needed), so the convergence
/// contract only applies where an iteration actually happens.
fn transient_linear(sch: &Schematic) -> bool {
    !sch.components.iter().any(|c| {
        matches!(
            c,
            Component::Diode { .. }
                | Component::Bjt { .. }
                | Component::Mosfet { .. }
                | Component::Behavioral { .. }
        )
    })
}

/// Conductance of a resistor; 0 ohm means a short, so it gets 1 nΩ instead of an
/// infinite conductance (which turned the whole solution into NaN).
fn conductance(ohms: f64) -> f64 {
    1.0 / if ohms > 0.0 { ohms } else { 1e-9 }
}

/// Reject what the engine cannot honestly model, and non-physical values,
/// before anything is stamped. A wrong operating point is worse than an error.
fn preflight(sch: &Schematic) -> Result<(), String> {
    if sch.nets.is_empty() {
        return Err("schematic has no ground node".into());
    }
    if sch.components.is_empty() {
        return Err("schematic has no components to simulate".into());
    }
    let check_node = |c: &Component, n: usize| -> Result<(), String> {
        if n >= sch.nets.len() {
            Err(format!(
                "{} references node index {} of {}",
                c.name(),
                n,
                sch.nets.len()
            ))
        } else {
            Ok(())
        }
    };
    for c in &sch.components {
        for n in c.all_nodes() {
            check_node(c, n)?;
        }
        if let Component::Behavioral { expr, .. } = c {
            let mut nodes = std::collections::BTreeSet::new();
            expr.collect_nodes(&mut nodes);
            for n in nodes {
                check_node(c, n)?;
            }
        }
        let bad = |v: f64, what: &str| -> Result<(), String> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(format!("{} has a non-finite {what} ({v})", c.name()))
            }
        };
        match c {
            Component::Resistor { ohms, .. } => {
                bad(*ohms, "resistance")?;
                if *ohms < 0.0 {
                    return Err(format!(
                        "{} has a negative resistance ({ohms} ohm)",
                        c.name()
                    ));
                }
                // A resistance this small has no finite conductance: the stamp
                // would be an `inf` and the answer an `inf` voltage that reads
                // like a number.
                if *ohms > 0.0 && !(1.0 / *ohms).is_finite() {
                    return Err(format!(
                        "{} is so small ({ohms:e} ohm) that its conductance overflows",
                        c.name()
                    ));
                }
            }
            Component::Capacitor { farads, .. } => {
                bad(*farads, "capacitance")?;
                if *farads < 0.0 {
                    return Err(format!(
                        "{} has a negative capacitance ({farads} F)",
                        c.name()
                    ));
                }
            }
            Component::Inductor { henries, .. } => {
                bad(*henries, "inductance")?;
                if *henries < 0.0 {
                    return Err(format!(
                        "{} has a negative inductance ({henries} H)",
                        c.name()
                    ));
                }
            }
            Component::VoltageSource {
                dc,
                ac_mag,
                ac_phase,
                wave,
                ..
            } => {
                bad(*dc, "DC value")?;
                bad(*ac_mag, "AC magnitude")?;
                bad(*ac_phase, "AC phase")?;
                // `from_polar` answers NaN for a negative magnitude, which then
                // surfaces as "AC matrix singular" — a real failure wearing the
                // wrong reason. SPICE writes the sign into the phase.
                if *ac_mag < 0.0 {
                    return Err(format!(
                        "{} has a negative AC magnitude ({ac_mag}); use a phase of {} instead",
                        c.name(),
                        *ac_phase + 180.0
                    ));
                }
                for v in wave.values() {
                    bad(v, "waveform parameter")?;
                }
            }
            Component::CurrentSource {
                dc,
                ac_mag,
                ac_phase,
                wave,
                ..
            } => {
                bad(*dc, "DC current")?;
                bad(*ac_mag, "AC magnitude")?;
                bad(*ac_phase, "AC phase")?;
                if *ac_mag < 0.0 {
                    return Err(format!(
                        "{} has a negative AC magnitude ({ac_mag}); use a phase of {} instead",
                        c.name(),
                        *ac_phase + 180.0
                    ));
                }
                for v in wave.values() {
                    bad(v, "waveform parameter")?;
                }
            }
            Component::Diode { is, vt, .. } => {
                bad(*is, "IS")?;
                bad(*vt, "VT")?;
                if !(*is > 0.0) || !(*vt > 0.0) {
                    return Err(format!(
                        "{} needs IS > 0 and VT > 0 (got IS={is}, VT={vt})",
                        c.name()
                    ));
                }
            }
            Component::Bjt {
                is,
                bf,
                br,
                vaf,
                cje,
                cjc,
                cjs,
                rb,
                rc,
                re,
                tf,
                tr,
                ise,
                isc,
                ikf,
                ikr,
                nf,
                nr,
                ..
            } => {
                if !(*is > 0.0) || !(*bf > 0.0) || !(*br > 0.0) {
                    return Err(format!(
                        "{} needs IS, BF, BR > 0 (got IS={is}, BF={bf}, BR={br})",
                        c.name()
                    ));
                }
                if !(*nf > 0.0) || !(*nr > 0.0) {
                    return Err(format!(
                        "{} needs NF, NR > 0 (got NF={nf}, NR={nr})",
                        c.name()
                    ));
                }
                // `inf > 0.0` is true, so the tests above let an infinite gain
                // through and the stamp becomes an `inf` conductance.
                for (k, v) in [
                    ("IS", *is),
                    ("BF", *bf),
                    ("BR", *br),
                    ("NF", *nf),
                    ("NR", *nr),
                ] {
                    if !v.is_finite() {
                        return Err(format!("{} needs a finite {k} (got {v})", c.name()));
                    }
                }
                for (k, v) in [
                    ("VAF", *vaf),
                    ("CJE", *cje),
                    ("CJC", *cjc),
                    ("CJS", *cjs),
                    ("RB", *rb),
                    ("RC", *rc),
                    ("RE", *re),
                    ("TF", *tf),
                    ("TR", *tr),
                    ("ISE", *ise),
                    ("ISC", *isc),
                    ("IKF", *ikf),
                    ("IKR", *ikr),
                ] {
                    if !v.is_finite() || v < 0.0 {
                        return Err(format!(
                            "{} needs a finite, non-negative {k} (got {v})",
                            c.name()
                        ));
                    }
                }
            }
            Component::Vcvs { gain, .. } | Component::Vccs { gain, .. } => bad(*gain, "gain")?,
            Component::Cccs { gain, .. } | Component::Ccvs { gain, .. } => bad(*gain, "gain")?,
            Component::Mosfet {
                vth,
                kp,
                lambda,
                gamma,
                phi,
                w,
                l,
                cgs,
                cgd,
                cgb,
                cbd,
                cbs,
                bis,
                pb,
                rd,
                rs,
                ..
            } => {
                bad(*vth, "VTO")?;
                bad(*kp, "KP")?;
                bad(*lambda, "LAMBDA")?;
                bad(*gamma, "GAMMA")?;
                bad(*phi, "PHI")?;
                bad(*w, "W")?;
                bad(*l, "L")?;
                for cap in [*cgs, *cgd, *cgb, *cbd, *cbs] {
                    bad(cap, "capacitance")?;
                    if cap < 0.0 {
                        return Err(format!("{} has a negative capacitance", c.name()));
                    }
                }
                if *bis < 0.0 {
                    return Err(format!("{} has a negative bulk IS", c.name()));
                }
                if *pb <= 0.0 {
                    return Err(format!("{} needs PB > 0 (got {pb})", c.name()));
                }
                for (k, r) in [("RD", *rd), ("RS", *rs)] {
                    bad(r, k)?;
                    if r < 0.0 {
                        return Err(format!("{} has a negative {k}", c.name()));
                    }
                }
                if *kp < 0.0 {
                    return Err(format!("{} has a negative KP", c.name()));
                }
                if *w <= 0.0 || *l <= 0.0 {
                    return Err(format!(
                        "{} needs W > 0 and L > 0 (got W={w}, L={l})",
                        c.name()
                    ));
                }
                if *phi <= 0.0 {
                    return Err(format!("{} needs PHI > 0 (got {phi})", c.name()));
                }
            }
            Component::Behavioral { .. } => {}
        }
    }
    Ok(())
}

/// Assign one branch-current unknown per voltage source and per inductor (a
/// MOSFET needs none: it is a controlled current source between its pins).
fn branch_indices(sch: &Schematic) -> (usize, Vec<Option<usize>>) {
    let num_nodes = sch.nets.len();
    let mut map = vec![None; sch.components.len()];
    let mut b = 0;
    for (i, c) in sch.components.iter().enumerate() {
        match c {
            Component::VoltageSource { .. }
            | Component::Inductor { .. }
            | Component::Vcvs { .. }
            | Component::Ccvs { .. }
            | Component::Behavioral {
                is_voltage: true, ..
            } => {
                map[i] = Some(num_nodes + b);
                b += 1;
            }
            _ => {}
        }
    }
    (num_nodes + b, map)
}

/// Identity of a schematic together with its DC bias levels: the proof that a
/// `DcResult` was computed for *this* circuit at *this* operating point.
///
/// What goes in is exactly what an AC analysis reads out of the operating point
/// — the net list, which pins every component sits on, and *every field of every
/// component* — because that is what makes one result unusable with another. A
/// `u64` from `DefaultHasher` is enough: it only has to separate two operating
/// points, not resist an adversary, and std already has it (no new dependency).
///
/// Every field, not just the source DC: hashing the kind, the name and the pins
/// left `R1 1k` and `R1 100` on the same fingerprint, and `solve_ac` then ran an
/// AC sweep on a DC point that belonged to a different circuit — the same
/// "another schematic's operating point" defect WA-04 closed, reached through the
/// other door. Hashing the `Debug` text covers all of them at once, including
/// model parameters and behavioural expressions, and cannot fall behind when a
/// component gains a field. `f64` has no `Hash`, and `{:?}` prints the shortest
/// text that reads back as the same double, so `1e3` and `1000.0` — the same
/// number — still hash the same.
fn operating_point_fingerprint(sch: &Schematic) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sch.nets.len().hash(&mut h);
    for net in &sch.nets {
        net.name.hash(&mut h);
    }
    for c in &sch.components {
        format!("{c:?}").hash(&mut h);
    }
    h.finish()
}

/// Force net 0 to be the reference (0 V): identity row.
fn enforce_ground(sys: &mut System) {
    let n = sys.n;
    for j in 0..n {
        sys.a[j] = 0.0; // sys.a is row-major; row 0 is a[0..n]
    }
    sys.a[0] = 1.0;
    sys.b[0] = 0.0;
}

/// Map from component name -> branch-current column for voltage-source-like
/// elements (independent V, VCVS, CCVS). Used by current-controlled sources.
fn build_sense_map(sch: &Schematic, branch: &[Option<usize>]) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for (i, c) in sch.components.iter().enumerate() {
        if matches!(
            c,
            Component::VoltageSource { .. }
                | Component::Vcvs { .. }
                | Component::Ccvs { .. }
                | Component::Behavioral {
                    is_voltage: true,
                    ..
                }
        ) {
            if let Some(bi) = branch[i] {
                m.insert(c.name().to_string(), bi);
            }
        }
    }
    m
}

fn validate_senses(sch: &Schematic, sense: &HashMap<String, usize>) -> Result<(), String> {
    for c in &sch.components {
        match c {
            Component::Cccs { sense: s, name, .. } | Component::Ccvs { sense: s, name, .. } => {
                if !sense.contains_key(s) {
                    return Err(format!(
                        "{} senses '{}' which is not a voltage source",
                        name, s
                    ));
                }
            }
            Component::Behavioral { name, expr, .. } => {
                let mut bs = std::collections::BTreeSet::new();
                expr.collect_branches(&mut bs);
                for b in bs {
                    if !sense.contains_key(&b) {
                        return Err(format!(
                            "{} reads I({}) which is not a voltage source",
                            name, b
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// GMIN conductance added from every non-ground node to ground as a fallback
/// when the strict solve is singular (floating nodes have no DC reference).
const GMIN: f64 = 1e-12;

/// Stamp a small conductance from each non-ground node (1..nn) to ground.
fn add_gmin(sys: &mut System, nn: usize) {
    for i in 1..nn {
        sys.stamp(i, i, GMIN);
    }
}

/// Why a solve did not produce a usable answer. Kept apart from the gmin retry
/// so the caller can name the reason instead of saying "singular" for an
/// overflow.
enum SolveFailure {
    /// The elimination cannot invert the matrix even with gmin.
    Singular { nonfinite_stamp: bool },
    /// The only thing holding some nodes together was the gmin the retry
    /// invents, so any voltage reported for them would be made up.
    NoDcPathToGround { nodes: Vec<usize> },
    /// The AC twin of `NoDcPathToGround`: no admittance at all reaches a node
    /// an AC source pushes current into.
    NoAcPathToGround { nodes: Vec<usize> },
}

impl SolveFailure {
    /// `kind` is "DC" or "AC": the reasoning is the same for both analyses and
    /// only that label differs, so the caller says which one it is looking at.
    fn message(&self, what: &str, kind: &str) -> String {
        match self {
            SolveFailure::Singular {
                nonfinite_stamp: true,
            } => format!(
                "{what} matrix contains a non-finite value, so no answer exists: a device \
                 value overflowed (IS, a gain, or a conductance)"
            ),
            SolveFailure::Singular { .. } => format!(
                "{what} matrix is singular: a node has no {kind} path to ground, or ideal \
                 voltage sources form a loop"
            ),
            SolveFailure::NoDcPathToGround { .. } | SolveFailure::NoAcPathToGround { .. } => {
                format!("{what} has a node with no {kind} path to ground")
            }
        }
    }

    /// The same message with the real net names, which is the only useful part of
    /// it for an author: a lone current source pointing at nothing.
    fn named(&self, what: &str, kind: &str, sch: &Schematic) -> String {
        match self {
            SolveFailure::NoDcPathToGround { nodes } | SolveFailure::NoAcPathToGround { nodes } => {
                let names: Vec<&str> = nodes
                    .iter()
                    .map(|&i| sch.nets.get(i).map(|n| n.name.as_str()).unwrap_or("?"))
                    .collect();
                format!(
                    "{what} has no {kind} path to ground at net{} {}, and a source pushes {kind} \
                     current into it: nothing can carry that current, and adding GMIN would \
                     invent a voltage instead of solving the circuit",
                    if names.len() == 1 { "" } else { "s" },
                    names.join(", "),
                )
            }
            other => other.message(what, kind),
        }
    }
}

/// AC twin of `nodes_the_gmin_retry_would_invent`, over the complex matrix: a
/// node whose admittance row and column are both empty (its diagonal is exactly
/// zero — nothing reaches it, and in AC not even a capacitor, which stamps
/// `jωC` here) and that an AC source pushes current into. GMIN would turn that
/// current into a voltage, i.e. invent the answer.
fn ac_nodes_the_gmin_retry_would_invent(a: &[Cx], b: &[Cx], n: usize, nn: usize) -> Vec<usize> {
    (1..nn)
        .filter(|&i| a[i * n + i] == Cx::ZERO && b[i] != Cx::ZERO)
        .collect()
}

/// Nodes where a GMIN retry would invent the *answer* rather than pick a
/// conventional one: the diagonal is exactly zero (nothing ties the node to the
/// rest of the circuit — a capacitor stamps nothing in DC) **and** the node has
/// current pushed into it, so GMIN would turn that current into a
/// plausible-looking voltage.
///
/// A node with no path *and* no injected current is the ordinary capacitor-island
/// case, where SPICE's GMIN answers 0 V and that is a defensible convention: the
/// DC operating point there is genuinely undetermined, not wrong.
fn nodes_the_gmin_retry_would_invent(sys: &System, nn: usize) -> Vec<usize> {
    (1..nn)
        .filter(|&i| sys.a[i * sys.n + i] == 0.0 && sys.b[i] != 0.0)
        .collect()
}

/// Solve `sys`; on singularity, retry with GMIN so a *nearly* floating node is
/// pinned to a finite reference (mirrors SPICE's GMIN behavior).
///
/// A node with no DC path to ground at all is a different matter: GMIN would
/// turn a current source with nowhere to return into a plausible-looking voltage
/// (1 A became -1e13 V in a deck with nothing else attached), so that case is an
/// error naming the node instead of an answer.
fn solve_with_fallback(sys: System, nn: usize) -> Result<Vec<f64>, SolveFailure> {
    let nonfinite_stamp =
        sys.a.iter().any(|v| !v.is_finite()) || sys.b.iter().any(|v| !v.is_finite());
    let mut relaxed = sys;
    if let Some(x) = relaxed.solve() {
        return Ok(x);
    }
    let stranded = nodes_the_gmin_retry_would_invent(&relaxed, nn);
    add_gmin(&mut relaxed, nn);
    match relaxed.solve() {
        Some(x) if stranded.is_empty() => Ok(x),
        Some(_) => Err(SolveFailure::NoDcPathToGround { nodes: stranded }),
        None => Err(SolveFailure::Singular { nonfinite_stamp }),
    }
}

/// Parameters of the Ebers–Moll transport model.
#[derive(Clone, Copy)]
pub struct BjtParams {
    pub npn: bool,
    pub is: f64,
    pub bf: f64,
    pub br: f64,
    pub vaf: f64,
    /// Leakage / high-level injection, all zero or one when the card omits them.
    pub ise: f64,
    pub isc: f64,
    pub ikf: f64,
    pub ikr: f64,
    pub nf: f64,
    pub nr: f64,
    /// Leakage emission coefficients; SPICE defaults are 1.5 (be) and 2.0 (bc).
    pub ne: f64,
    pub nc: f64,
}

impl BjtParams {
    /// True when the card asks for more than the base Ebers-Moll + Early model,
    /// which decides whether the analytic conductances are still exact.
    fn has_extras(&self) -> bool {
        self.ise > 0.0
            || self.isc > 0.0
            || self.ikf > 0.0
            || self.ikr > 0.0
            || self.nf != 1.0
            || self.nr != 1.0
            || self.ne != 1.5
            || self.nc != 2.0
    }
}

/// Thermal voltage used by the transistor model (matches the diode default).
pub const VT: f64 = 0.02585;

/// Sign that turns this engine's "current pushed into n1" stamps into the SPICE
/// convention, where a positive value on a current-pushing element (`I`, `G`,
/// `F`, `B … I=`) flows from `n1` *through* the element to `n2`. Every such
/// stamp is written once in the into-`n1` form and scaled by this, so the
/// convention cannot drift between DC, transient and AC (ADR-003).
const PUSH: f64 = -1.0;

/// Linearized transistor at a bias point: currents plus the small-signal
/// conductances used both by Newton and by the AC analysis.
#[derive(Clone, Copy)]
pub struct BjtEval {
    pub ib: f64,
    pub ic: f64,
    /// Transport junction currents in the N-channel domain (not divided by the
    /// gains), for the diffusion charge: SPICE stores `q = TF·Ibe`, not
    /// `TF·Ibe/BF`.
    pub ibe: f64,
    pub ibc: f64,
    /// dIbe/dVbe and dIbc/dVbc — the conductances that match those currents.
    pub gcbe: f64,
    pub gcbc: f64,
    /// dIb/dVbe, dIb/dVbc, dIc/dVbe (transconductance), dIc/dVbc.
    pub gpi: f64,
    pub gmu: f64,
    pub gm: f64,
    pub goc: f64,
}

/// Ebers–Moll transport model with the Early effect (`VAF`).
///
/// `Ibe = Is/bf * (e^(Vbe/Vt) - 1)`, `Ibc = Is/br * (e^(Vbc/Vt) - 1)`,
/// transport current `Ict = Is * (e^(Vbe/Vt) - e^(Vbc/Vt))`, so
/// `Ib = Ibe + Ibc` and `Ic = Ict - Ibc`. A PNP is the same model evaluated at
/// negated junction voltages with negated currents (conductances unchanged).
pub fn bjt_eval(p: BjtParams, vbe: f64, vbc: f64) -> BjtEval {
    let s = if p.npn { 1.0 } else { -1.0 };
    let (vbe, vbc) = (s * vbe, s * vbc);
    if p.has_extras() {
        return bjt_eval_full(p, s, vbe, vbc);
    }
    let evbe = (vbe / VT).min(200.0).exp();
    let evbc = (vbc / VT).min(200.0).exp();
    let inv_vaf = if p.vaf > 0.0 { 1.0 / p.vaf } else { 0.0 };
    let early = if p.vaf > 0.0 {
        1.0 + (vbe - vbc) / p.vaf
    } else {
        1.0
    };
    let cbe = p.is * (evbe - 1.0);
    let cbc = p.is * (evbc - 1.0);
    let ibe = cbe / p.bf;
    let ibc = cbc / p.br;
    let ict = cbe - cbc;
    // Early effect: the transport current grows with |Vce| because the base
    // width shrinks. Vaf = 0 disables it.
    let gpi0 = p.is / p.bf / VT * evbe;
    let gmu0 = p.is / p.br / VT * evbc;
    let gm0 = p.is / VT * evbe;
    let goc0 = -(p.is / VT * evbc) - p.is / p.br / VT * evbc;
    BjtEval {
        ib: s * (ibe + ibc) * early,
        ic: s * (ict - ibc) * early,
        ibe: cbe * early,
        ibc: cbc * early,
        gcbe: (p.is / VT * evbe) * early + cbe * inv_vaf,
        gcbc: (p.is / VT * evbc) * early - cbc * inv_vaf,
        // Conductances stay in the junction (N-channel) domain: the sign for a
        // PNP is already carried by the current signs and the stamp layout.
        gpi: gpi0 * early + (ibe + ibc) * inv_vaf,
        gmu: gmu0 * early - (ibe + ibc) * inv_vaf,
        // d(Ic)/d(Vbe) = d(Ict - Ibc)/d(Vbe) * early + (Ict - Ibc) * d(early)/dVbe.
        // The second term carries `Ict - Ibc`, the same collector current the
        // stamp linearizes; writing `Ict` there drops `-Ibc/vaf` and makes gm
        // wrong by 1.3e-4 (relative) at Vbe = Vbc = 0.75 V — a wrong Jacobian
        // step and a wrong AC `gm` in saturation (backlog-01 O-06 / audit S-12).
        gm: gm0 * early + (ict - ibc) * inv_vaf,
        goc: goc0 * early - (ict - ibc) * inv_vaf,
    }
}

/// The four junction currents `(cbe, cbc, cben, cbcn)` in the N-channel
/// domain, before the base-charge factor, following SPICE3f5 `bjtload.c`: the
/// transport pair uses the emission coefficients `NF`/`NR` (default 1), the
/// leakage pair uses `NE`/`NC` (default 1.5 / 2.0). Using `NF` for the leakage
/// instead makes a card with `NF=1` leak hundreds of times too much.
fn bjt_junction_currents(p: BjtParams, vbe: f64, vbc: f64) -> (f64, f64, f64, f64) {
    let vtf = p.nf * VT;
    let vtr = p.nr * VT;
    let vtn = p.ne * VT;
    let vtc = p.nc * VT;
    let cbe = p.is * ((vbe / vtf).min(200.0).exp() - 1.0);
    let cbc = p.is * ((vbc / vtr).min(200.0).exp() - 1.0);
    let cben = p.ise * ((vbe / vtn).min(200.0).exp() - 1.0);
    let cbcn = p.isc * ((vbc / vtc).min(200.0).exp() - 1.0);
    (cbe, cbc, cben, cbcn)
}

/// Base-charge factor: the Early term times the high-level injection term, in
/// SPICE's root form `q1·(1 + sqrt(1 + 4·q2))/2` with `q2 = cbe/IKF + cbc/IKR`
/// (the fixed 4 is SPICE3f5's `NKF = 0.5` folded in). The linear approximation
/// `1 + q2` is not equivalent: it makes IKF a hard current limit — Ic sticks at
/// IKF whatever the load can supply. `q1` keeps the engine's Early form instead
/// of SPICE's `1/(1 - Vbc/VAF - Vbe/VAR)`; that is a pre-existing simplification
/// worth 0.15 mV of Vbe on its own, but up to 7% of Ic together with IKF, and it
/// is listed in `docs/PROJECT_STATE.md`.
fn bjt_base_charge(p: BjtParams, cbe: f64, cbc: f64, vbe: f64, vbc: f64) -> f64 {
    let early = if p.vaf > 0.0 {
        1.0 + (vbe - vbc) / p.vaf
    } else {
        1.0
    };
    if p.ikf <= 0.0 && p.ikr <= 0.0 {
        return early;
    }
    let mut q2 = 0.0;
    if p.ikf > 0.0 {
        q2 += cbe / p.ikf;
    }
    if p.ikr > 0.0 {
        q2 += cbc / p.ikr;
    }
    early * (1.0 + (1.0 + 4.0 * q2).max(0.0).sqrt()) / 2.0
}

/// Terminal currents `(ic, ib, cbe, cbc)` in the N-channel (junction) domain.
///
/// SPICE divides **only the transport pair** by the base-charge factor
/// (`bjtload.c`: `cc += (cex - cbc)/qb`, `cb = cbe/BF + cben + cbc/BR + cbcn`).
/// That asymmetry is the whole point of the model: the pushed-out base stops
/// delivering carriers to the collector while the base current keeps supplying
/// recombination, so beta falls in quasi-saturation. Dividing all four currents
/// instead cancels the factor and pins beta to BF, which is what the linear
/// approximation did too.
fn bjt_currents(p: BjtParams, vbe: f64, vbc: f64) -> (f64, f64, f64, f64) {
    let (cbe, cbc, cben, cbcn) = bjt_junction_currents(p, vbe, vbc);
    let qb = bjt_base_charge(p, cbe, cbc, vbe, vbc);
    let (cbe, cbc) = (cbe / qb, cbc / qb);
    let ic = cbe - cbc - cbc / p.br - cbcn;
    let ib = cbe / p.bf + cbc / p.br + cben + cbcn;
    (ic, ib, cbe, cbc)
}

/// Full-card evaluation. The currents are exact; the four conductances come
/// from a central difference of the same currents, which keeps the Jacobian
/// consistent with the model instead of hand-expanding every term.
fn bjt_eval_full(p: BjtParams, s: f64, vbe: f64, vbc: f64) -> BjtEval {
    let (ic, ib, cbe, cbc) = bjt_currents(p, vbe, vbc);
    let h = 1e-6;
    let (ic1, ib1, cbe1, _) = bjt_currents(p, vbe + h, vbc);
    let (ic2, ib2, cbe2, _) = bjt_currents(p, vbe - h, vbc);
    let (ic3, ib3, _, cbc3) = bjt_currents(p, vbe, vbc + h);
    let (ic4, ib4, _, cbc4) = bjt_currents(p, vbe, vbc - h);
    let inv2h = 1.0 / (2.0 * h);
    BjtEval {
        ib: s * ib,
        ic: s * ic,
        // The charge model integrates the transport currents, not the terminal
        // ones, so they must come out of here.
        ibe: cbe,
        ibc: cbc,
        gcbe: (cbe1 - cbe2) * inv2h,
        gcbc: (cbc3 - cbc4) * inv2h,
        gpi: (ib1 - ib2) * inv2h,
        gmu: (ib3 - ib4) * inv2h,
        gm: (ic1 - ic2) * inv2h,
        goc: (ic3 - ic4) * inv2h,
    }
}

/// Junction limiting (SPICE `pnjlim`): cap the per-iteration voltage step and
/// never let an exponential see a voltage beyond the critical value.
fn pnjlim(vnew: f64, vold: f64, vt: f64, vcrit: f64) -> f64 {
    if vnew > vcrit && (vnew - vold).abs() > 2.0 * vt {
        if vold > 0.0 {
            let arg = 1.0 + (vnew - vold) / vt;
            if arg > 0.0 {
                vold + vt * arg.ln()
            } else {
                vcrit
            }
        } else {
            vt * (vnew / vt).ln()
        }
    } else {
        vnew
    }
}

/// Critical junction voltage for a saturation current.
/// `pnjlim` for a junction whose forward bias may be negative (PNP).
fn junction_limit(vnew: f64, vold: f64, vt: f64, vcrit: f64, npn: bool) -> f64 {
    if npn {
        pnjlim(vnew, vold, vt, vcrit)
    } else {
        -pnjlim(-vnew, -vold, vt, vcrit)
    }
}

fn vcrit(is: f64, vt: f64) -> f64 {
    vt * (vt / (std::f64::consts::SQRT_2 * is)).ln()
}

/// Limit one Newton step to `max_step` around `old`, without `f64::clamp`'s
/// panic: clamp asserts that its bounds are ordered and non-NaN, and a bound is
/// NaN here exactly when the iteration has already diverged. The caller refuses
/// a non-finite solution before any of these limits runs, so the only job left
/// is to not crash on one.
fn limit_step(v: f64, old: f64, max_step: f64) -> f64 {
    if v.is_finite() && old.is_finite() {
        v.clamp(old - max_step, old + max_step)
    } else {
        v
    }
}

/// Conductances of the optional ohmic parasitics, between the external pins and
/// the intrinsic collector/base/emitter nodes.
fn stamp_bjt_ohmic(sys: &mut System, c: &Component) {
    let Component::Bjt {
        nc,
        nb,
        ne,
        rb,
        rc,
        re,
        ..
    } = c
    else {
        return;
    };
    let Component::Bjt {
        internal: Some(_), ..
    } = c
    else {
        return;
    };
    let [ci, bi, ei] = c.bjt_nodes();
    // An unspecified parasitic is a short (1 nΩ), not an open: the intrinsic
    // nodes exist for the whole device once any parasitic does.
    for (ext, intr, ohms) in [(*nc, ci, *rc), (*nb, bi, *rb), (*ne, ei, *re)] {
        let g = conductance(ohms);
        sys.stamp(ext, ext, g);
        sys.stamp(intr, intr, g);
        sys.stamp(ext, intr, -g);
        sys.stamp(intr, ext, -g);
    }
}

/// Linearized transistor companion for the Newton iteration.
///
/// Terminal currents, linearized about `(vbe0, vbc0)` and written in node
/// voltages, are
///   Ib = gpi*(Vb-Ve) + gmu*(Vb-Vc) + ib0
///   Ic = gm *(Vb-Ve) + goc*(Vb-Vc) + ic0
///   Ie = -(Ib + Ic)
/// with `ib0/ic0` the residual current sources; currents flow *into* the device.
/// SPICE Level 1 MOSFET parameters, with the channel aspect already folded in.
#[derive(Debug, Clone, Copy)]
struct MosfetParams {
    nmos: bool,
    beta: f64,
    lambda: f64,
    gamma: f64,
    phi: f64,
    vto: f64,
}

/// Terminal voltages of a MOSFET (drain, gate, source, bulk).
fn mosfet_terminals(c: &Component, x: &[f64]) -> (f64, f64, f64, f64) {
    let Component::Mosfet { n2, .. } = c else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let [d, src] = c.mosfet_nodes();
    let b = bulk_node(c, src);
    (x[d], x[*n2], x[src], x[b])
}

/// Bulk node of a MOSFET: the instance's fourth terminal, or — as ngspice does
/// when the netlist gives no substrate node (`mos1setup.c`:
/// `if (bNode == 0) bNode = sNodePrime`) — the *intrinsic* source. With `RS`
/// set the two are different nodes, and the body diodes must see the intrinsic
/// one: tying them to the external pin puts them in parallel with `RS` instead
/// of across the channel, which on a device whose body diode carries the
/// operating current moves the operating point by two orders of magnitude.
fn bulk_node(c: &Component, intrinsic_source: usize) -> usize {
    let Component::Mosfet { n4, .. } = c else {
        return 0;
    };
    n4.unwrap_or(intrinsic_source)
}

/// Conductances of the optional MOSFET ohmic parasitics, between the external
/// pins and the intrinsic drain/source nodes. An unspecified parasitic is a
/// short, like the BJT's.
fn stamp_mosfet_ohmic(sys: &mut System, c: &Component) {
    let Component::Mosfet { n1, n3, rd, rs, .. } = c else {
        return;
    };
    if !matches!(
        c,
        Component::Mosfet {
            internal: Some(_),
            ..
        }
    ) {
        return;
    }
    let [di, si] = c.mosfet_nodes();
    for (ext, intr, ohms) in [(*n1, di, *rd), (*n3, si, *rs)] {
        let g = conductance(ohms);
        sys.stamp(ext, ext, g);
        sys.stamp(intr, intr, g);
        sys.stamp(ext, intr, -g);
        sys.stamp(intr, ext, -g);
    }
}

/// Level 1 evaluation: Shichman-Hodges drain current, channel-length modulation
/// and the bulk (body) threshold shift, all in magnitude form so NPN-like and
/// PNP-like devices share one implementation.
fn mosfet_eval(p: MosfetParams, vgs: f64, vds: f64, vbs: f64) -> (f64, f64, f64, f64) {
    // Work in the N-channel magnitude domain so one implementation covers both
    // polarities; the sign is applied to the results at the end.
    let (vgs, vds, vbs) = if p.nmos {
        (vgs, vds, vbs)
    } else {
        (-vgs, -vds, -vbs)
    };
    // A real device swaps its terminals when the netlist "drain" is the lower
    // potential one: the channel then runs from the node this code calls the
    // source to the node it calls the drain, which is why the whole evaluation
    // below runs on the swapped triple.
    let rev = vds < 0.0;
    let (vgs, vds, vbs) = if rev {
        (vgs - vds, -vds, vbs - vds)
    } else {
        (vgs, vds, vbs)
    };
    // The threshold flips with the polarity too: a PMOS with VTO = -2 V has an
    // overdrive of |VGS| - 2 V, not |VGS| + 2 V.
    let vto = if p.nmos { p.vto } else { -p.vto };
    // SPICE's sarg (mos1load.c:485): the square root below zero, a linearised
    // continuation above it, clamped at zero. A forward-biased bulk still shifts
    // the threshold — dropping that case costs 20 % of the current at Vbs = +3 V,
    // and it also zeroes gmb at Vbs = 0, which is the commonest bias of all.
    let sarg = if vbs > 0.0 {
        (p.phi.sqrt() - vbs / (2.0 * p.phi.sqrt())).max(0.0)
    } else {
        (p.phi - vbs).max(0.0).sqrt()
    };
    let vth = vto + p.gamma * (sarg - p.phi.sqrt());
    let vov = vgs - vth;
    if vov <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    // Level 1 has two regions, and the difference is not a detail: in the linear
    // region the channel is a resistor, not a current source. Without the linear
    // branch a PMOS with its source on the high rail reports a current that
    // leaves its drain, and a pass device overstates the current by up to 2x.
    let beta = p.beta * (1.0 + p.lambda * vds);
    let (id, gm, gds) = if vds < vov {
        let id = beta * (vov - vds / 2.0) * vds;
        (
            id,
            beta * vds,
            // Exactly SPICE's mos1load.c: the first term carries the modulation
            // (betap = Beta*(1+lambda*Vds)) and the lambda term does not. That mix
            // is why gds is not the derivative of this model's own Id, and it is
            // reproduced on purpose so an AC answer matches ngspice.
            beta * (vov - vds) + p.beta * p.lambda * (vov - 0.5 * vds) * vds,
        )
    } else {
        let id = 0.5 * beta * vov * vov;
        // SPICE reports lambda*KP/2*VOV^2 here, not lambda*Id, so the drain
        // conductance is one factor of (1+lambda*Vds) away from the derivative of
        // this function. Same deliberate choice as in the linear branch.
        (id, beta * vov, p.lambda * p.beta * vov * vov / 2.0)
    };
    // A reverse-biased bulk raises the threshold, so it *reduces* the current:
    // d(Id)/d(Vbs) follows the overdrive and is positive. SPICE's arg is
    // gamma/(2*sarg) — and exactly zero once sarg reaches zero, which is what
    // keeps deep accumulation from inventing a bulk conductance.
    let gmb = if p.gamma > 0.0 && sarg > 0.0 {
        gm * p.gamma / (2.0 * sarg)
    } else {
        0.0
    };
    let (id, gm, gds, gmb) = if rev {
        // Chain rule through (vgs - vds, -vds, vbs - vds): the current is negative
        // in the netlist's drain-to-source sense, the gate and bulk conductances
        // flip, and the drain conductance collects all three because every one of
        // those voltages moves the physical source.
        (-id, -gm, gm + gds + gmb, -gmb)
    } else {
        (id, gm, gds, gmb)
    };
    // Only the current flips with the polarity. The slopes do not: a PMOS is a
    // PMOS by its voltages, so d(Id)/d(Vg), d(Id)/d(Vd) and d(Id)/d(Vb) are the
    // same numbers as the NMOS's, and flipping them makes a common-source PMOS
    // stage measure a *positive* gain.
    let sign = if p.nmos { 1.0 } else { -1.0 };
    (sign * id, gm, gds, gmb)
}

fn mosfet_params(c: &Component) -> MosfetParams {
    let Component::Mosfet {
        nmos,
        vth,
        kp,
        lambda,
        gamma,
        phi,
        ..
    } = c
    else {
        return MosfetParams {
            nmos: true,
            beta: 0.0,
            lambda: 0.0,
            gamma: 0.0,
            phi: 0.6,
            vto: 0.0,
        };
    };
    MosfetParams {
        nmos: *nmos,
        // SPICE Level 1: KP is already the transconductance parameter
        // Kn = mu*Cox*W/L, so W and L do not scale it again.
        beta: *kp,
        lambda: *lambda,
        gamma: *gamma,
        phi: *phi,
        vto: *vth,
    }
}

/// Backward-Euler companion for the BJT junction charges: Cje between base and
/// emitter, Cjc between base and collector, driven by the previous step's
/// junction voltages.
fn stamp_bjt_caps(sys: &mut System, c: &Component, prev: (f64, f64), dt: f64) {
    let Component::Bjt { cje, cjc, cjs, .. } = c else {
        return;
    };
    let [nc, nb, ne] = c.bjt_nodes();
    for (cap, a, b, v_prev) in [
        (*cje, nb, ne, prev.0),
        (*cjc, nb, nc, prev.1),
        (*cjs, ne, nc, 0.0),
    ] {
        if cap <= 0.0 {
            continue;
        }
        let gc = cap / dt;
        sys.stamp(a, a, gc);
        sys.stamp(b, b, gc);
        sys.stamp(a, b, -gc);
        sys.stamp(b, a, -gc);
        sys.rhs(a, gc * v_prev);
        sys.rhs(b, -gc * v_prev);
    }
}

/// Backward-Euler companion for the transit charges `TF`/`TR`: the base charge
/// stored in each junction is `q = TF*Ibe` (resp. `TR*Ibc`), linearized about
/// the current Newton point and driven by the charge of the previous step.
fn stamp_bjt_diffusion(sys: &mut System, c: &Component, v0: (f64, f64), prev: (f64, f64), dt: f64) {
    let Component::Bjt {
        npn,
        is,
        bf,
        br,
        vaf,
        tf,
        tr,
        ise,
        isc,
        ikf,
        ikr,
        nf,
        nr,
        ne_coef,
        nc_coef,
        ..
    } = c
    else {
        return;
    };
    if *tf <= 0.0 && *tr <= 0.0 {
        return;
    }
    // Both the stored charge and the previous step's charge must come from the
    // same model as the DC operating point, otherwise TF/TR integrate a current
    // that never biased the junction.
    let params = BjtParams {
        npn: *npn,
        is: *is,
        bf: *bf,
        br: *br,
        vaf: *vaf,
        ise: *ise,
        isc: *isc,
        ikf: *ikf,
        ikr: *ikr,
        nf: *nf,
        nr: *nr,
        ne: *ne_coef,
        nc: *nc_coef,
    };
    let e = bjt_eval(params, v0.0, v0.1);
    let e_prev = bjt_eval(params, prev.0, prev.1);
    let [nc, nb, ne] = c.bjt_nodes();
    let mut junction =
        |tau: f64, curr: f64, curr_prev: f64, g: f64, v_now: f64, a: usize, b: usize| {
            if tau <= 0.0 {
                return;
            }
            let gc = tau * g / dt;
            let q_now = tau * curr;
            let q_prev = tau * curr_prev;
            sys.stamp(a, a, gc);
            sys.stamp(b, b, gc);
            sys.stamp(a, b, -gc);
            sys.stamp(b, a, -gc);
            let rhs = gc * v_now - q_now / dt + q_prev / dt;
            sys.rhs(a, rhs);
            sys.rhs(b, -rhs);
        };
    junction(*tf, e.ibe, e_prev.ibe, e.gcbe, v0.0, nb, ne);
    junction(*tr, e.ibc, e_prev.ibc, e.gcbc, v0.1, nb, nc);
}

/// Backward-Euler companion for the fixed gate capacitances: the gate sees
/// C/dt against source, drain and bulk, driven by the previous step's voltages.
fn stamp_mosfet_caps(sys: &mut System, c: &Component, prev: (f64, f64, f64, f64, f64), dt: f64) {
    let Component::Mosfet {
        n2: g,
        cgs,
        cgd,
        cgb,
        cbd,
        cbs,
        ..
    } = c
    else {
        return;
    };
    let [d, src] = c.mosfet_nodes();
    let b = bulk_node(c, src);
    // The gate charges reference the gate; the bulk junction charges reference
    // the bulk. They are different node pairs, not one loop.
    let stamp = |sys: &mut System, a: usize, b: usize, cap: f64, v_prev: f64| {
        if cap <= 0.0 {
            return;
        }
        let gc = cap / dt;
        sys.stamp(a, a, gc);
        sys.stamp(b, b, gc);
        sys.stamp(a, b, -gc);
        sys.stamp(b, a, -gc);
        sys.rhs(a, gc * v_prev);
        sys.rhs(b, -gc * v_prev);
    };
    stamp(sys, *g, src, *cgs, prev.0);
    stamp(sys, *g, d, *cgd, prev.1);
    stamp(sys, *g, b, *cgb, prev.2);
    stamp(sys, b, d, *cbd, prev.3);
    stamp(sys, b, src, *cbs, prev.4);
}

/// The two body junctions a MOSFET always has: drain-bulk and source-bulk.
/// SPICE gives them the card's `IS` (default 1e-14) and a thermal voltage: its
/// bulk junction is `IS*(exp(v/vt) - 1)` with `vt = kT/q` (mos1load.c:438), the
/// same law as every other junction in the engine. `PB` is *not* that voltage —
/// using it as the exponent's denominator made a forward-biased bulk conduct about
/// 10^8 times too much. Nothing here reads `PB` at all: the body effect uses
/// `PHI`, and ngspice only needs `PB` for the depletion capacitance, which this
/// engine does not model. Without the junctions the bulk is a dead node and a
/// source follower silently stops following.
fn stamp_mosfet_bulk(sys: &mut System, c: &Component, vjd: f64, vjs: f64) {
    let Component::Mosfet { nmos, bis, .. } = c else {
        return;
    };
    if *bis <= 0.0 {
        return;
    }
    let pb = VT;
    // Which side is the anode follows the *body* type, not the channel: an NMOS
    // has a p-type body, so the bulk is the anode and the n+ terminals are the
    // cathodes; a PMOS is the mirror. Getting this backwards is silent at a
    // reverse-biased bulk (both sides pass IS) and enormous at a forward-biased
    // one, where the junction is a short instead of the model's intent.
    let [d, src] = c.mosfet_nodes();
    let b = bulk_node(c, src);
    for (anode, cathode, v) in if *nmos {
        [(b, d, vjd), (b, src, vjs)]
    } else {
        [(d, b, vjd), (src, b, vjs)]
    } {
        let ev = (v / pb).exp().min(1e30);
        let id = bis * (ev - 1.0);
        let gd = bis / pb * ev;
        sys.stamp(anode, anode, gd);
        sys.stamp(cathode, cathode, gd);
        sys.stamp(anode, cathode, -gd);
        sys.stamp(cathode, anode, -gd);
        let i0 = id - gd * v;
        sys.rhs(anode, -i0);
        sys.rhs(cathode, i0);
    }
}

/// Linearized drain-source current source around the given operating point, plus
/// the two bulk junction diodes.
fn stamp_mosfet_companion(
    sys: &mut System,
    c: &Component,
    vgs0: f64,
    vds0: f64,
    vbs0: f64,
    vj: (f64, f64),
) {
    let Component::Mosfet { n2: g, .. } = c else {
        return;
    };
    let [d, s] = c.mosfet_nodes();
    let b = bulk_node(c, s);
    stamp_mosfet_ohmic(sys, c);
    let p = mosfet_params(c);
    let (id, gm, gds, gmb) = mosfet_eval(p, vgs0, vds0, vbs0);
    // The gate and bulk draw no current, so the source row has to be the exact
    // negative of the drain row: anything else makes the model invent current.
    sys.stamp(d, d, gds);
    sys.stamp(d, *g, gm);
    sys.stamp(d, b, gmb);
    sys.stamp(d, s, -(gm + gds + gmb));
    sys.stamp(s, d, -gds);
    sys.stamp(s, *g, -gm);
    sys.stamp(s, b, -gmb);
    sys.stamp(s, s, gm + gds + gmb);
    let ilin = id - (gm * vgs0 + gds * vds0 + gmb * vbs0);
    sys.rhs(d, -ilin);
    sys.rhs(s, ilin);
    stamp_mosfet_bulk(sys, c, vj.0, vj.1);
}

fn stamp_bjt_companion(sys: &mut System, c: &Component, vbe0: f64, vbc0: f64) {
    let Component::Bjt {
        npn,
        is,
        bf,
        br,
        vaf,
        ise,
        isc,
        ikf,
        ikr,
        nf,
        nr,
        ne_coef,
        nc_coef,
        ..
    } = c
    else {
        return;
    };
    let p = BjtParams {
        npn: *npn,
        is: *is,
        bf: *bf,
        br: *br,
        vaf: *vaf,
        ise: *ise,
        isc: *isc,
        ikf: *ikf,
        ikr: *ikr,
        nf: *nf,
        nr: *nr,
        ne: *ne_coef,
        nc: *nc_coef,
    };
    let e = bjt_eval(p, vbe0, vbc0);
    let [ccol, b, em] = c.bjt_nodes();
    stamp_bjt_ohmic(sys, c);
    // Jacobian rows (base, collector, emitter) — each row sums to zero.
    let row_b = [e.gpi + e.gmu, -e.gmu, -e.gpi];
    let row_c = [e.gm + e.goc, -e.goc, -e.gm];
    let row_e = [-(e.gpi + e.gmu + e.gm + e.goc), e.gmu + e.goc, e.gpi + e.gm];
    for (row, vals) in [(b, row_b), (ccol, row_c), (em, row_e)] {
        for (col, v) in [(b, vals[0]), (ccol, vals[1]), (em, vals[2])] {
            sys.stamp(row, col, v);
        }
    }
    let ib0 = e.ib - e.gpi * vbe0 - e.gmu * vbc0;
    let ic0 = e.ic - e.gm * vbe0 - e.goc * vbc0;
    sys.rhs(b, -ib0);
    sys.rhs(ccol, -ic0);
    sys.rhs(em, ib0 + ic0);
}

/// Reads node voltages and branch currents for expression evaluation.
struct XCtx<'a> {
    x: &'a [f64],
    sense: &'a HashMap<String, usize>,
}

impl crate::expr::Ctx for XCtx<'_> {
    fn node(&self, index: usize) -> f64 {
        self.x.get(index).copied().unwrap_or(0.0)
    }
    fn branch(&self, name: &str) -> f64 {
        self.sense
            .get(name)
            .and_then(|b| self.x.get(*b))
            .copied()
            .unwrap_or(0.0)
    }
}

/// Value and Jacobian of a behavioural source's expression at `x`.
///
/// The gradient is taken by central finite differences over the nodes the
/// expression reads (there are few of them), which keeps the evaluator simple
/// and works for any expression, including `if(...)` and `^`.
fn bsrc_eval(c: &Component, x: &[f64], sense: &HashMap<String, usize>) -> (f64, Vec<(usize, f64)>) {
    let Component::Behavioral { expr, .. } = c else {
        return (0.0, Vec::new());
    };
    let f0 = expr.eval(&XCtx { x, sense });
    let mut nodes = std::collections::BTreeSet::new();
    expr.collect_nodes(&mut nodes);
    let mut grad = Vec::with_capacity(nodes.len());
    for &k in &nodes {
        let h = 1e-6 * (1.0 + x.get(k).copied().unwrap_or(0.0).abs());
        let mut xp = x.to_vec();
        xp[k] += h;
        let g = (expr.eval(&XCtx { x: &xp, sense }) - f0) / h;
        grad.push((k, g));
    }
    (f0, grad)
}

/// Node voltages plus the *source* branch currents of the DC operating point:
/// the state a transient run starts from.
///
/// An inductor is deliberately missing here. A transient starts its inductors at
/// the rest state (`rlc_transient_inductor` pins the 5·e⁻¹ answer that only a
/// zero initial current gives), so that branch unknown stays 0. The AC stamp does
/// need every branch current, and takes it from `ac_operating_point`.
fn dc_full_vector(sch: &Schematic, dc: &DcResult, branch: &[Option<usize>]) -> Vec<f64> {
    let nn = sch.nets.len();
    let n = nn + branch.iter().filter(|b| b.is_some()).count();
    let mut x = vec![0.0; n];
    x[..nn].copy_from_slice(&dc.node_voltages);
    let mut k = 0;
    for (i, c) in sch.components.iter().enumerate() {
        if matches!(
            c,
            Component::VoltageSource { .. } | Component::Vcvs { .. } | Component::Ccvs { .. }
        ) {
            if let Some(bi) = branch[i]
                && let Some(&cur) = dc.source_currents.get(k)
            {
                x[bi] = cur;
            }
            k += 1;
        }
    }
    x
}

/// The DC solution vector (node voltages + branch currents) that the AC stamp
/// linearizes around, taken from the solve itself: that is the only place where
/// the current of *every* branch-carrying element lives. An inductor is a short
/// in DC and a voltage-type behavioural source has a branch unknown, but neither
/// is in `source_currents` — reading `I(B1)` from there read zero, and the
/// expression was then linearized at 0 A instead of at the DC branch current,
/// which is where the wrong slope came from.
fn ac_operating_point(
    sch: &Schematic,
    dc: &DcResult,
    branch: &[Option<usize>],
) -> Result<Vec<f64>, String> {
    let nn = sch.nets.len();
    let n = nn + branch.iter().filter(|b| b.is_some()).count();
    if dc.solution.len() != n {
        return Err(format!(
            "AC analysis needs the operating point of this very schematic: the DC result holds \
             {} unknowns, this schematic has {n} ({} nets and {} branch currents)",
            dc.solution.len(),
            nn,
            n - nn
        ));
    }
    Ok(dc.solution.clone())
}

/// Linearization of a behavioural source over *all* of its references: node
/// voltages and branch currents. The AC stamp needs both, because a dependent
/// source's branch current is a real small-signal unknown (unlike an ideal
/// independent source's).
fn bsrc_grad_all(c: &Component, x: &[f64], sense: &HashMap<String, usize>) -> Vec<(usize, f64)> {
    let Component::Behavioral { expr, .. } = c else {
        return Vec::new();
    };
    let f0 = expr.eval(&XCtx { x, sense });
    let mut idx = std::collections::BTreeSet::new();
    expr.collect_nodes(&mut idx);
    let mut branches = std::collections::BTreeSet::new();
    expr.collect_branches(&mut branches);
    for name in branches {
        if let Some(&k) = sense.get(name.as_str()) {
            idx.insert(k);
        }
    }
    let mut grad = Vec::with_capacity(idx.len());
    for k in idx {
        let h = 1e-6 * (1.0 + x.get(k).copied().unwrap_or(0.0).abs());
        let mut xp = x.to_vec();
        if k >= xp.len() {
            continue;
        }
        xp[k] += h;
        grad.push((k, (expr.eval(&XCtx { x: &xp, sense }) - f0) / h));
    }
    grad
}

/// Stamp the linearized behavioural source at the trial solution `x`.
fn stamp_behavioral(
    sys: &mut System,
    c: &Component,
    branch: Option<usize>,
    x: &[f64],
    sense: &HashMap<String, usize>,
) {
    let Component::Behavioral {
        n1, n2, is_voltage, ..
    } = c
    else {
        return;
    };
    let (f0, grad) = bsrc_eval(c, x, sense);
    let lin0 = f0 - grad.iter().map(|(k, g)| g * x[*k]).sum::<f64>();
    if *is_voltage {
        let bi = branch.expect("voltage-type behavioural source needs a branch");
        sys.stamp(bi, *n1, 1.0);
        sys.stamp(bi, *n2, -1.0);
        for (k, g) in &grad {
            sys.stamp(bi, *k, -g);
        }
        sys.rhs(bi, lin0);
        sys.stamp(*n1, bi, 1.0);
        sys.stamp(*n2, bi, -1.0);
    } else {
        // I = f0 + sum g_k (V_k - x_k): a set of transconductances plus a
        // current source, in the SPICE sense: a positive value leaves n1.
        for (k, g) in &grad {
            sys.stamp(*n1, *k, -PUSH * *g);
            sys.stamp(*n2, *k, PUSH * *g);
        }
        sys.rhs(*n1, PUSH * lin0);
        sys.rhs(*n2, -PUSH * lin0);
    }
}

/// Solve the DC operating point (Newton-Raphson for diodes).
pub fn solve_dc(sch: &Schematic) -> Result<DcResult, String> {
    preflight(sch)?;
    let (n, branch) = branch_indices(sch);
    let nn = sch.nets.len();
    let mut vd_guess: Vec<Option<f64>> = vec![None; sch.components.len()];
    let mut diode_gd: Vec<f64> = Vec::new();
    let mut diode_idx: Vec<usize> = Vec::new();
    let mut bjt_guess: Vec<(f64, f64)> = vec![(0.0, 0.0); sch.components.len()];
    let mut m_guess: Vec<f64> = sch
        .components
        .iter()
        .map(|c| match c {
            Component::Mosfet {
                nmos: true, vth, ..
            } => *vth + 0.1,
            Component::Mosfet { vth, .. } => -(*vth + 0.1),
            _ => 0.0,
        })
        .collect();
    let mut m_vbs: Vec<f64> = vec![0.0; sch.components.len()];
    // The two body junctions get SPICE's junction limiting, like every other
    // diode here: a bulk forward biased by 0.4 V has a slope of e^15, and without
    // a limiter the iteration oscillates and the operating point is reported as
    // non-converged. They are kept per component because a limited junction
    // voltage is no longer a difference of two terminal voltages.
    let mut m_vjd: Vec<f64> = vec![0.0; sch.components.len()];
    let mut m_vjs: Vec<f64> = vec![0.0; sch.components.len()];
    let mut m_vds: Vec<f64> = sch
        .components
        .iter()
        .map(|c| match c {
            Component::Mosfet {
                nmos: true, vth, ..
            } => *vth + 0.1,
            Component::Mosfet { vth, .. } => -(*vth + 0.1),
            _ => 0.0,
        })
        .collect();
    let mut bjt_idx: Vec<usize> = Vec::new();
    for (i, c) in sch.components.iter().enumerate() {
        match c {
            Component::Diode { .. } => {
                vd_guess[i] = Some(0.6);
                diode_idx.push(i);
            }
            Component::Bjt { npn, .. } => {
                // Forward-active seed: ~0.6 V across the base-emitter junction.
                bjt_guess[i] = if *npn { (0.6, 0.0) } else { (-0.6, 0.0) };
                bjt_idx.push(i);
            }
            _ => {}
        }
    }

    let mut last_x: Option<Vec<f64>> = None;
    let mut converged = false;
    let mut last_residual = 0.0_f64;
    let has_bsrc = sch
        .components
        .iter()
        .any(|c| matches!(c, Component::Behavioral { .. }));
    let has_mosfet = sch
        .components
        .iter()
        .any(|c| matches!(c, Component::Mosfet { .. }));
    let mut x_trial: Vec<f64> = vec![0.0; n];
    let sense = build_sense_map(sch, &branch);
    validate_senses(sch, &sense)?;
    for iter in 0..100 {
        let mut sys = System::new(n);
        for (i, c) in sch.components.iter().enumerate() {
            stamp_static(&mut sys, c, branch[i], None, None, None, None, &sense);
            if let Component::Diode { .. } = c {
                stamp_diode_companion(&mut sys, c, vd_guess[i].unwrap_or(0.6));
            }
            if let Component::Bjt { .. } = c {
                let (vbe, vbc) = bjt_guess[i];
                stamp_bjt_companion(&mut sys, c, vbe, vbc);
            }
            if let Component::Mosfet { .. } = c {
                stamp_mosfet_companion(
                    &mut sys,
                    c,
                    m_guess[i],
                    m_vds[i],
                    m_vbs[i],
                    (m_vjd[i], m_vjs[i]),
                );
            }
            if let Component::Behavioral { .. } = c {
                stamp_behavioral(&mut sys, c, branch[i], &x_trial, &sense);
            }
        }
        enforce_ground(&mut sys);
        let x =
            solve_with_fallback(sys, nn).map_err(|e| e.named("DC operating point", "DC", sch))?;
        // The dense elimination answers a finite matrix it cannot invert with an
        // infinite or NaN vector rather than with a refusal, and every limiter
        // below turns such a value into a NaN *bound* — which `f64::clamp`
        // treats as its one illegal input and panics on. So the iteration is
        // stopped here, where the failure can still be described: a length limit
        // must be a loud error (decision 01:D-01), never a crash.
        if let Some(k) = x.iter().position(|v| !v.is_finite()) {
            let where_ = match sch.nets.get(k) {
                Some(net) => format!("net {}", net.name),
                None => format!("branch current #{}", k - nn),
            };
            return Err(format!(
                "DC operating point diverged: {where_} came out non-finite ({}) on Newton \
                 iteration {} of 100; the dense matrix cannot be inverted at this size (a \
                 longer circuit needs the sparse solver)",
                x[k],
                iter + 1
            ));
        }

        // Update diode guesses with SPICE-style junction limiting: without it a
        // low series resistance lets the first Newton step jump tens of volts
        // and the solver settles on a finite but physically wrong branch.
        let mut max_delta: f64 = 0.0;
        for &di in &diode_idx {
            let (a, b) = sch.components[di].nodes();
            let Component::Diode { is, vt, .. } = &sch.components[di] else {
                continue;
            };
            let vd_new = x[a] - x[b];
            let old = vd_guess[di].unwrap_or(0.6);
            let vd = pnjlim(vd_new, old, *vt, vcrit(*is, *vt));
            max_delta = max_delta.max((vd - old).abs());
            vd_guess[di] = Some(vd);
        }
        for i in 0..sch.components.len() {
            if !matches!(sch.components[i], Component::Mosfet { .. }) {
                continue;
            }
            let (vd, vg, vs, vb) = mosfet_terminals(&sch.components[i], &x);
            let old = m_guess[i];
            let old_vbs = m_vbs[i];
            let old_vds = m_vds[i];
            m_vbs[i] = limit_step(vb - vs, old_vbs, 2.0);
            m_vds[i] = limit_step(vd - vs, old_vds, 2.0);
            let Component::Mosfet { nmos, bis, .. } = &sch.components[i] else {
                unreachable!()
            };
            // The anode/cathode pair in `stamp_mosfet_bulk` is oriented so that a
            // positive junction voltage is the forward one for either polarity, so
            // the limiter is `pnjlim` in both cases; passing the device flag would
            // flip the sign of the very voltage being limited.
            let vc = vcrit(*bis, VT);
            m_vjd[i] = junction_limit(
                if *nmos {
                    m_vbs[i] - m_vds[i]
                } else {
                    m_vds[i] - m_vbs[i]
                },
                m_vjd[i],
                VT,
                vc,
                true,
            );
            m_vjs[i] = junction_limit(
                if *nmos { m_vbs[i] } else { -m_vbs[i] },
                m_vjs[i],
                VT,
                vc,
                true,
            );
            max_delta = max_delta
                .max((m_vbs[i] - old_vbs).abs())
                .max((m_vds[i] - old_vds).abs());
            // Limit the gate step like a junction voltage: without it a wide
            // swing makes the quadratic law explode on the first iteration.
            let vgs = limit_step(limit_step(vg - vs, old, 2.0), 0.0, 100.0);
            max_delta = max_delta.max((vgs - old).abs());
            m_guess[i] = vgs;
        }
        for &bi in &bjt_idx {
            let [nc, nb, ne] = sch.components[bi].bjt_nodes();
            let (vbe_old, vbc_old) = bjt_guess[bi];
            let Component::Bjt { npn, is, .. } = &sch.components[bi] else {
                continue;
            };
            let vc = vcrit(*is, VT);
            let vbe = junction_limit(x[nb] - x[ne], vbe_old, VT, vc, *npn);
            let vbc = junction_limit(x[nb] - x[nc], vbc_old, VT, vc, *npn);
            max_delta = max_delta.max((vbe - vbe_old).abs().max((vbc - vbc_old).abs()));
            bjt_guess[bi] = (vbe, vbc);
        }
        // Behavioural sources: iterate until the trial solution settles too.
        let bsrc_delta = x
            .iter()
            .zip(x_trial.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f64, f64::max);
        max_delta = max_delta.max(bsrc_delta);
        x_trial = x.clone();
        last_x = Some(x);
        last_residual = max_delta;
        if max_delta < 1e-9 {
            converged = true;
            break;
        }
    }

    let has_nonlinear = !diode_idx.is_empty() || !bjt_idx.is_empty() || has_bsrc || has_mosfet;
    if has_nonlinear && !converged {
        return Err(format!(
            "DC operating point did not converge in 100 Newton iterations (residual {:.3e} V)",
            last_residual
        ));
    }
    let x = last_x.ok_or("DC did not solve")?;
    if x.iter().any(|v| !v.is_finite()) {
        return Err(
            "DC operating point contains non-finite values (check device values and source levels)"
                .into(),
        );
    }
    // Collect source currents and diode conductances.
    let mut source_currents = Vec::new();
    let mut bjt_vbe_vbc: Vec<(f64, f64)> = Vec::new();
    let mut mosfet_ops: Vec<MosfetOp> = Vec::new();
    for (i, c) in sch.components.iter().enumerate() {
        match c {
            Component::VoltageSource { .. } | Component::Vcvs { .. } | Component::Ccvs { .. } => {
                let bi = branch[i].unwrap();
                source_currents.push(x[bi]);
            }
            Component::Diode { is, vt, .. } => {
                let vd = vd_guess[i].unwrap_or(0.6);
                let ev = (vd / vt).exp();
                diode_gd.push(is / vt * ev);
            }
            Component::Bjt { .. } => {
                // The converged node voltages, not the limited Newton guess:
                // AC conductances evaluated at a clamped guess belong to a bias
                // the circuit is not actually in.
                let [nc, nb, ne] = c.bjt_nodes();
                bjt_vbe_vbc.push((x[nb] - x[ne], x[nb] - x[nc]));
            }
            Component::Mosfet { .. } => {
                let (vd, vg, vs, vb) = mosfet_terminals(c, &x);
                let (vgs, vds, vbs) = (vg - vs, vd - vs, vb - vs);
                let (_id, gm, gds, gmb) = mosfet_eval(mosfet_params(c), vgs, vds, vbs);
                mosfet_ops.push(MosfetOp {
                    vgs,
                    vds,
                    vbs,
                    gm,
                    gds,
                    gmb,
                });
            }
            _ => {}
        }
    }

    Ok(DcResult {
        mosfet_op: mosfet_ops,
        node_voltages: x[0..nn].to_vec(),
        source_currents,
        diode_conductance: diode_gd,
        bjt_vbe_vbc,
        solution: x,
        fingerprint: operating_point_fingerprint(sch),
    })
}

/// Stamp a component into a real system. `cap_v`/`ind_i` are companion state
/// (previous capacitor voltage / inductor current) for transient; `None` in DC.
/// `v_override` supplies a time-varying source value for transient (voltage for
/// a V source, current for an I source).
fn stamp_static(
    sys: &mut System,
    c: &Component,
    branch: Option<usize>,
    cap_v: Option<f64>,
    ind_i: Option<f64>,
    dt: Option<f64>,
    v_override: Option<f64>,
    sense: &HashMap<String, usize>,
) {
    let (a, b) = c.nodes();
    match c {
        Component::Resistor { ohms, .. } => {
            let g = conductance(*ohms);
            sys.stamp(a, a, g);
            sys.stamp(b, b, g);
            sys.stamp(a, b, -g);
            sys.stamp(b, a, -g);
        }
        Component::Capacitor { farads, .. } => {
            // DC: open (no stamp). Transient handled by caller via cap_v.
            if let (Some(vprev), Some(dt)) = (cap_v, dt) {
                let gc = *farads / dt;
                sys.stamp(a, a, gc);
                sys.stamp(b, b, gc);
                sys.stamp(a, b, -gc);
                sys.stamp(b, a, -gc);
                sys.rhs(a, gc * vprev); // RHS[a] += gc*Vprev
                sys.rhs(b, -gc * vprev);
            }
        }
        Component::Inductor { henries, .. } => {
            let bi = branch.expect("inductor must have branch index");
            if let (Some(i_prev), Some(dt)) = (ind_i, dt) {
                // backward Euler: V - (L/dt) I = -(L/dt) I_prev
                let ldt = *henries / dt;
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.stamp(bi, bi, -ldt);
                sys.rhs(bi, -ldt * i_prev);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            } else {
                // DC: short (0 V source)
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.rhs(bi, 0.0);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            }
        }
        Component::VoltageSource { dc, .. } => {
            let bi = branch.expect("voltage source must have branch index");
            let v = v_override.unwrap_or(*dc);
            sys.stamp(bi, a, 1.0);
            sys.stamp(bi, b, -1.0);
            sys.rhs(bi, v);
            sys.stamp(a, bi, 1.0);
            sys.stamp(b, bi, -1.0);
        }
        Component::CurrentSource { dc, .. } => {
            // SPICE: a positive value flows n1 -> n2 through the source.
            let v = PUSH * v_override.unwrap_or(*dc);
            sys.rhs(a, v);
            sys.rhs(b, -v);
        }
        Component::Diode { .. } | Component::Bjt { .. } | Component::Behavioral { .. } => {
            // Nonlinear: handled via companion model + Newton iteration by the
            // caller (solve_dc / solve_transient). No static stamp here.
        }
        Component::Vcvs { c1, c2, gain, .. } => {
            let bi = branch.expect("vcvs must have branch index");
            let g = *gain;
            // branch: V(a) - V(b) = g * (V(c1) - V(c2))
            sys.stamp(bi, a, 1.0);
            sys.stamp(bi, b, -1.0);
            sys.stamp(bi, *c1, -g);
            sys.stamp(bi, *c2, g);
            sys.stamp(a, bi, 1.0);
            sys.stamp(b, bi, -1.0);
        }
        Component::Vccs { c1, c2, gain, .. } => {
            let g = PUSH * *gain;
            // SPICE: g*(V(c1)-V(c2)) flows n1 -> n2 through the source.
            sys.stamp(a, *c1, -g);
            sys.stamp(a, *c2, g);
            sys.stamp(b, *c1, g);
            sys.stamp(b, *c2, -g);
        }
        Component::Cccs { sense: s, gain, .. } => {
            if let Some(&bs) = sense.get(s) {
                let g = PUSH * *gain;
                sys.stamp(a, bs, -g);
                sys.stamp(b, bs, g);
            }
        }
        Component::Ccvs { sense: s, gain, .. } => {
            if let (Some(bi), Some(&bs)) = (branch, sense.get(s)) {
                let g = *gain;
                // V(a) - V(b) = g * I_sense
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.stamp(bi, bs, -g);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            }
        }
        Component::Mosfet { .. } => {
            // Deliberately empty: a MOSFET is a controlled current source, so its
            // nonlinear companion is stamped by `stamp_mosfet_companion` (DC and
            // transient) or by the AC builder, not by the static pass.
        }
    }
}

/// Stamp a diode's linearized companion model (conductance + current source)
/// at a trial anode-cathode voltage `vd`.
///
/// Id = Is*(exp(vd/vt) - 1), gd = dId/dVd = Is/vt*exp(vd/vt).
/// Companion current source I0 = Id - gd*Vd injects into the terminals so that
/// Id(vd_new) ≈ gd*vd_new + I0.
fn stamp_diode_companion(sys: &mut System, c: &Component, vd: f64) {
    if let Component::Diode { is, vt, .. } = c {
        // Clamp the exponent: an unbounded exp() turns a hard step into inf/NaN.
        let ev = (vd / vt).exp().min(1e30);
        let id = is * (ev - 1.0);
        let gd = is / vt * ev;
        let (a, b) = c.nodes();
        sys.stamp(a, a, gd);
        sys.stamp(b, b, gd);
        sys.stamp(a, b, -gd);
        sys.stamp(b, a, -gd);
        let i0 = id - gd * vd;
        sys.rhs(a, gd * vd - id); // = -i0
        sys.rhs(b, i0);
    }
}

/// Transient analysis (backward Euler). `tstep` and `tstop` in seconds.
pub fn solve_transient(sch: &Schematic, tstep: f64, tstop: f64) -> Result<TransientResult, String> {
    solve_transient_opts(sch, tstep, tstop, false)
}

/// Transient that starts from the rest state (all capacitors at 0 V, all
/// inductors at 0 A) instead of the DC operating point — SPICE's `UIC`.
pub fn solve_transient_uic(
    sch: &Schematic,
    tstep: f64,
    tstop: f64,
) -> Result<TransientResult, String> {
    solve_transient_opts(sch, tstep, tstop, true)
}

fn solve_transient_opts(
    sch: &Schematic,
    tstep: f64,
    tstop: f64,
    uic: bool,
) -> Result<TransientResult, String> {
    preflight(sch)?;
    let (n, branch) = branch_indices(sch);
    if !(tstep.is_finite() && tstop.is_finite()) || tstep <= 0.0 || tstop <= tstep {
        return Err(format!(
            "transient bounds are invalid: tstep={tstep}, tstop={tstop}"
        ));
    }
    let steps = tstop / tstep;
    if steps > 5e7 {
        return Err(format!(
            "transient would need {:.0} steps (tstep={tstep}, tstop={tstop})",
            steps
        ));
    }
    // A ratio that is an integer up to rounding keeps its step count; anything
    // else rounds up and stretches the step slightly so the last sample lands
    // exactly on tstop instead of overshooting or stopping short.
    let nearest = steps.round();
    let num_steps = if (steps - nearest).abs() <= 1e-9 * nearest.max(1.0) {
        nearest.max(1.0) as usize
    } else {
        steps.ceil().max(1.0) as usize
    };
    let dt = tstop / num_steps as f64;
    let sense = build_sense_map(sch, &branch);
    validate_senses(sch, &sense)?;

    // State: capacitor voltages and inductor currents, per component index.
    // By default the run starts at the DC operating point, like SPICE: a
    // transient of a circuit that is already powered up must not open with a
    // step response from the rest state. `uic` keeps the rest state.
    let op = if uic { None } else { Some(solve_dc(sch)?) };
    let mut cap_v: Vec<f64> = vec![0.0; sch.components.len()];
    let mut ind_i: Vec<f64> = vec![0.0; sch.components.len()];
    if let Some(dc) = &op {
        for (i, c) in sch.components.iter().enumerate() {
            match c {
                Component::Capacitor { .. } => {
                    let (a, b) = c.nodes();
                    cap_v[i] = dc.node_voltages[a] - dc.node_voltages[b];
                }
                Component::Inductor { .. } => {
                    if let Some(bi) = branch[i] {
                        ind_i[i] = dc_full_vector(sch, dc, &branch)[bi];
                    }
                }
                _ => {}
            }
        }
    }
    // Diode linearization voltage, carried across timesteps as the Newton seed.
    let mut vd_guess: Vec<f64> = sch
        .components
        .iter()
        .map(|c| {
            if matches!(c, Component::Diode { .. }) {
                0.6
            } else {
                0.0
            }
        })
        .collect();
    let mut bjt_guess: Vec<(f64, f64)> = sch
        .components
        .iter()
        .map(|c| match c {
            Component::Bjt { npn: true, .. } => (0.6, 0.0),
            Component::Bjt { .. } => (-0.6, 0.0),
            _ => (0.0, 0.0),
        })
        .collect();

    let mut m_guess: Vec<f64> = sch
        .components
        .iter()
        .map(|c| match c {
            Component::Mosfet {
                nmos: true, vth, ..
            } => *vth + 0.1,
            Component::Mosfet { vth, .. } => -(*vth + 0.1),
            _ => 0.0,
        })
        .collect();
    let mut m_vbs: Vec<f64> = vec![0.0; sch.components.len()];
    let mut m_vj: Vec<(f64, f64)> = vec![(0.0, 0.0); sch.components.len()];
    let mut m_vds: Vec<f64> = sch
        .components
        .iter()
        .map(|c| match c {
            Component::Mosfet {
                nmos: true, vth, ..
            } => *vth + 0.1,
            Component::Mosfet { vth, .. } => -(*vth + 0.1),
            _ => 0.0,
        })
        .collect();
    // Previous junction voltages per BJT (charge state for Cje/Cjc).
    let mut bjt_q: Vec<(f64, f64)> = vec![(0.0, 0.0); sch.components.len()];
    let mut m_cap_v: Vec<(f64, f64, f64, f64, f64)> =
        vec![(0.0, 0.0, 0.0, 0.0, 0.0); sch.components.len()];
    if let Some(dc) = &op {
        // Newton seeds and stored charges start from the operating point, so the
        // first timestep is a continuation of it instead of a cold start.
        let x = &dc.node_voltages;
        for (i, c) in sch.components.iter().enumerate() {
            match c {
                Component::Diode { .. } => {
                    let (a, b) = c.nodes();
                    vd_guess[i] = x[a] - x[b];
                }
                Component::Bjt { .. } => {
                    let [nc, nb, ne] = c.bjt_nodes();
                    bjt_guess[i] = (x[nb] - x[ne], x[nb] - x[nc]);
                    bjt_q[i] = bjt_guess[i];
                }
                Component::Mosfet { .. } => {
                    let (vd, vg, vs, vb) = mosfet_terminals(c, x);
                    m_guess[i] = vg - vs;
                    m_vbs[i] = vb - vs;
                    m_vds[i] = vd - vs;
                    m_cap_v[i] = (vg - vs, vg - vd, vg - vb, vd - vb, vs - vb);
                }
                _ => {}
            }
        }
    }
    let mut x_trial: Vec<f64> = vec![0.0; n];
    let mut t = Vec::with_capacity(num_steps + 1);
    let mut node_voltages = Vec::with_capacity(num_steps + 1);
    let nn = sch.nets.len();
    // The t = 0 sample is the operating point itself when the run starts from
    // one: the initial-condition solve models the junctions as open, which is
    // only right for a rest start.
    let x0 = match &op {
        Some(dc) => {
            let mut x = dc_full_vector(sch, dc, &branch);
            for (i, c) in sch.components.iter().enumerate() {
                if matches!(c, Component::Inductor { .. })
                    && let Some(bi) = branch[i]
                {
                    x[bi] = ind_i[i];
                }
            }
            x
        }
        None => solve_initial(sch, &cap_v, &ind_i, &sense)?,
    };
    t.push(0.0);
    node_voltages.push(x0[0..nn].to_vec());

    for step in 1..=num_steps {
        let tt = step as f64 * dt;
        // Newton iterate over the diode companion models at this timestep.
        let mut x = x0.clone();
        let mut step_converged = false;
        let mut step_residual = 0.0_f64;
        for _ in 0..100 {
            let mut sys = System::new(n);
            build_transient(
                &mut sys, sch, &branch, &cap_v, &ind_i, dt, tt, &vd_guess, &bjt_guess, &bjt_q,
                &m_guess, &m_vbs, &m_vds, &m_vj, &m_cap_v, &x_trial, &sense,
            );
            x = solve_with_fallback(sys, nn).map_err(|e| {
                format!(
                    "{} at step {step} (t={tt:e} s)",
                    e.named("transient solution", "DC", sch)
                )
            })?;
            // `max(0.0, NaN)` is 0.0, so a non-finite iterate used to read as a
            // converged step: the run finished and every sample was NaN.
            if x.iter().any(|v| !v.is_finite()) {
                return Err(format!(
                    "transient solution is not finite at step {step} (t={tt:e} s): a device \
                     value, a source level or a companion conductance overflowed"
                ));
            }
            let mut max_delta: f64 = 0.0;
            for (i, c) in sch.components.iter().enumerate() {
                if let Component::Diode { is, vt, .. } = c {
                    let (a, b) = c.nodes();
                    let old = vd_guess[i];
                    // The same junction limiting the DC solve uses. Without it a
                    // hard source step throws the linearization point tens of
                    // volts past the junction on the first iteration, the
                    // companion slope is then an e^thousand, and a circuit
                    // whose DC operating point solves in three iterations fails
                    // the transient outright.
                    let vd = pnjlim(x[a] - x[b], old, *vt, vcrit(*is, *vt));
                    max_delta = max_delta.max((vd - old).abs());
                    vd_guess[i] = vd;
                }
                if let Component::Bjt { is, npn, .. } = c {
                    let [nc, nb, ne] = c.bjt_nodes();
                    let (vbe_old, vbc_old) = bjt_guess[i];
                    let vc = vcrit(*is, VT);
                    let vbe = junction_limit(x[nb] - x[ne], vbe_old, VT, vc, *npn);
                    let vbc = junction_limit(x[nb] - x[nc], vbc_old, VT, vc, *npn);
                    max_delta = max_delta.max((vbe - vbe_old).abs().max((vbc - vbc_old).abs()));
                    bjt_guess[i] = (vbe, vbc);
                }
            }
            let bsrc_delta = x
                .iter()
                .zip(x_trial.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f64, f64::max);
            for (i, comp) in sch.components.iter().enumerate() {
                if let Component::Mosfet { nmos, bis, .. } = comp {
                    let (vd, vg, vs, vb) = mosfet_terminals(comp, &x);
                    // The DC solve limits this point to 2 V per Newton iteration
                    // (and holds Vgs inside +-100 V); the transient takes the same
                    // limiter, because a hard source step otherwise throws the
                    // linearization point tens of volts away in one iteration and
                    // the step stops converging where DC converges in three. The
                    // price is the same ceiling DC has: a node that has to travel
                    // more than 100*2 V inside one timestep answers
                    // "did not converge" instead of a number.
                    let (old_vgs, old_vbs, old_vds) = (m_guess[i], m_vbs[i], m_vds[i]);
                    m_vbs[i] = limit_step(vb - vs, old_vbs, 2.0);
                    m_vds[i] = limit_step(vd - vs, old_vds, 2.0);
                    m_guess[i] = limit_step(limit_step(vg - vs, old_vgs, 2.0), 0.0, 100.0);
                    max_delta = max_delta
                        .max((m_vbs[i] - old_vbs).abs())
                        .max((m_vds[i] - old_vds).abs())
                        .max((m_guess[i] - old_vgs).abs());
                    // The body junctions need the same limiter the DC solve uses:
                    // a forward-biased bulk has a slope of e^15 and oscillates the
                    // step otherwise. `true` because the stamp's anode/cathode pair
                    // makes a positive voltage the forward one for either polarity.
                    let vc = vcrit(*bis, VT);
                    let (vjd_old, vjs_old) = m_vj[i];
                    let vjd = junction_limit(
                        if *nmos {
                            m_vbs[i] - m_vds[i]
                        } else {
                            m_vds[i] - m_vbs[i]
                        },
                        vjd_old,
                        VT,
                        vc,
                        true,
                    );
                    let vjs = junction_limit(
                        if *nmos { m_vbs[i] } else { -m_vbs[i] },
                        vjs_old,
                        VT,
                        vc,
                        true,
                    );
                    max_delta = max_delta
                        .max((vjd - vjd_old).abs())
                        .max((vjs - vjs_old).abs());
                    m_vj[i] = (vjd, vjs);
                }
            }
            max_delta = max_delta.max(bsrc_delta);
            step_residual = max_delta;
            x_trial = x.clone();
            if max_delta < 1e-9 {
                step_converged = true;
                break;
            }
        }
        if !step_converged && !transient_linear(sch) {
            return Err(format!(
                "transient Newton iteration did not converge at t={tt} (residual {:.3e} V)",
                step_residual
            ));
        }
        // Charge states are physical history, not linearization points: they
        // only advance once the step has converged, otherwise the iteration
        // chases a moving right-hand side.
        for (i, comp) in sch.components.iter().enumerate() {
            if let Component::Bjt { .. } = comp {
                let [nc, nb, ne] = comp.bjt_nodes();
                bjt_q[i] = (x[nb] - x[ne], x[nb] - x[nc]);
            } else if let Component::Mosfet { .. } = comp {
                let (vd, vg, vs, vb) = mosfet_terminals(comp, &x);
                m_cap_v[i] = (vg - vs, vg - vd, vg - vb, vd - vb, vs - vb);
            }
        }
        // update state from converged solution
        for (i, c) in sch.components.iter().enumerate() {
            match c {
                Component::Capacitor { .. } => {
                    let (a, b) = c.nodes();
                    cap_v[i] = x[a] - x[b];
                }
                Component::Inductor { .. } => {
                    let bi = branch[i].unwrap();
                    ind_i[i] = x[bi];
                }
                _ => {}
            }
        }
        t.push(step as f64 * dt);
        node_voltages.push(x[0..nn].to_vec());
    }

    let warnings = transit_charge_model_warnings(sch, &node_voltages, &t);
    Ok(TransientResult {
        t,
        node_voltages,
        warnings,
    })
}

/// Base-collector bias past which `TR` stops being a stored charge and starts
/// being an invention. `Ibc = IS*(e^(Vbc/Vt) - 1)` is a diffusion current while
/// the junction is barely conducting; at `Vbc ~ 0.5 V` with `IS = 1e-14` it is
/// already 2 A, and `TR*Ibc` is a charge no surrounding circuit can store or
/// remove. SPICE3f5 has the same `qbc = tr*cbc` and hides it behind an excess
/// phase and a trapezoidal charge integrator, which this engine does not have
/// (decision 01:D-03, roadmap 3).
const TR_SATURATION_VBC: f64 = 0.5;

/// Name every BJT whose `TR` charge was integrated outside the model's domain,
/// with the numbers that show it. The trajectory itself is returned unchanged —
/// the choice made in 01:D-03 is to report the limit, not to refuse the deck.
fn transit_charge_model_warnings(
    sch: &Schematic,
    node_voltages: &[Vec<f64>],
    t: &[f64],
) -> Vec<String> {
    let mut out = Vec::new();
    for c in sch.components.iter() {
        let Component::Bjt { name, npn, tr, .. } = c else {
            continue;
        };
        if *tr <= 0.0 {
            continue;
        }
        let [nc, nb, ne] = c.bjt_nodes();
        let s = if *npn { 1.0 } else { -1.0 };
        let mut deepest = (0.0_f64, 0usize);
        let mut extreme = (0.0_f64, 0usize);
        for (k, row) in node_voltages.iter().enumerate() {
            // Forward bias of the base-collector junction, positive for either
            // polarity — the same orientation `junction_limit` uses.
            let vbc = s * (row[nb] - row[nc]);
            if vbc > deepest.0 {
                deepest = (vbc, k);
            }
            let vce = s * (row[nc] - row[ne]);
            if vce < extreme.0 {
                extreme = (vce, k);
            }
        }
        if deepest.0 <= TR_SATURATION_VBC {
            continue;
        }
        out.push(format!(
            "{name} is saturated past the domain of its TR = {tr:e} s charge: the deepest \
             base-collector bias was {vbc:.6} V at t = {at:e} s and the collector-emitter \
             voltage reached {vce:.6} V. The stored charge TR*Ibc is then larger than the \
             circuit can remove, so this part of the waveform is a model artefact, not \
             physics (decision 01:D-03; SPICE3f5 covers it with an excess phase and a \
             trapezoidal charge integrator, which this engine does not implement)",
            vbc = deepest.0,
            at = t.get(deepest.1).copied().unwrap_or(0.0),
            vce = extreme.0,
        ));
    }
    out
}

/// Initial-condition solve for a rest-state (`uic`) start: capacitors as
/// voltage sources at their stored voltage, inductors as current sources at
/// their stored current, junctions open.
fn solve_initial(
    sch: &Schematic,
    cap_v: &[f64],
    ind_i: &[f64],
    sense: &HashMap<String, usize>,
) -> Result<Vec<f64>, String> {
    let num_nodes = sch.nets.len();
    let mut map = vec![None; sch.components.len()];
    let mut b = 0;
    for (i, c) in sch.components.iter().enumerate() {
        if matches!(
            c,
            Component::VoltageSource { .. }
                | Component::Capacitor { .. }
                | Component::Vcvs { .. }
                | Component::Ccvs { .. }
        ) {
            map[i] = Some(num_nodes + b);
            b += 1;
        }
    }
    let n = num_nodes + b;
    let mut sys = System::new(n);
    for (i, c) in sch.components.iter().enumerate() {
        let (a, b) = c.nodes();
        match c {
            Component::Resistor { ohms, .. } => {
                let g = conductance(*ohms);
                sys.stamp(a, a, g);
                sys.stamp(b, b, g);
                sys.stamp(a, b, -g);
                sys.stamp(b, a, -g);
            }
            Component::VoltageSource { .. } => {
                let bi = map[i].unwrap();
                let v0 = c.source_voltage(0.0).unwrap_or(0.0);
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.rhs(bi, v0);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            }
            Component::CurrentSource { .. } => {
                let i0 = PUSH * c.source_current(0.0).unwrap_or(0.0);
                sys.rhs(a, i0);
                sys.rhs(b, -i0);
            }
            Component::Capacitor { .. } => {
                let bi = map[i].unwrap();
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.rhs(bi, cap_v[i]);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            }
            Component::Inductor { .. } => {
                sys.rhs(a, ind_i[i]);
                sys.rhs(b, -ind_i[i]);
            }
            Component::Diode { .. } | Component::Behavioral { .. } => {
                /* open in initial-condition MVP */
            }
            Component::Bjt { .. } => {
                // The junctions are open, but the intrinsic nodes still hang off
                // the external pins through the ohmic parasitics.
                stamp_bjt_ohmic(&mut sys, c);
            }
            Component::Vcvs { c1, c2, gain, .. } => {
                let bi = map[i].unwrap();
                let g = *gain;
                sys.stamp(bi, a, 1.0);
                sys.stamp(bi, b, -1.0);
                sys.stamp(bi, *c1, -g);
                sys.stamp(bi, *c2, g);
                sys.stamp(a, bi, 1.0);
                sys.stamp(b, bi, -1.0);
            }
            Component::Vccs { c1, c2, gain, .. } => {
                let g = PUSH * *gain;
                sys.stamp(a, *c1, -g);
                sys.stamp(a, *c2, g);
                sys.stamp(b, *c1, g);
                sys.stamp(b, *c2, -g);
            }
            Component::Cccs { sense: s, gain, .. } => {
                if let Some(&bs) = sense.get(s) {
                    let g = PUSH * *gain;
                    sys.stamp(a, bs, -g);
                    sys.stamp(b, bs, g);
                }
            }
            Component::Ccvs { sense: s, gain, .. } => {
                if let (Some(bi), Some(&bs)) = (map[i], sense.get(s)) {
                    let g = *gain;
                    sys.stamp(bi, a, 1.0);
                    sys.stamp(bi, b, -1.0);
                    sys.stamp(bi, bs, -g);
                    sys.stamp(a, bi, 1.0);
                    sys.stamp(b, bi, -1.0);
                }
            }
            Component::Mosfet {
                nmos: true, vth, ..
            } => {
                stamp_mosfet_companion(&mut sys, c, *vth + 0.1, *vth + 0.1, 0.0, (0.0, 0.0));
            }
            Component::Mosfet { vth, .. } => {
                stamp_mosfet_companion(&mut sys, c, -(*vth + 0.1), -(*vth + 0.1), 0.0, (0.0, 0.0));
            }
        }
    }
    enforce_ground(&mut sys);
    solve_with_fallback(sys, num_nodes).map_err(|e| e.named("initial condition", "DC", sch))
}

fn build_transient(
    sys: &mut System,
    sch: &Schematic,
    branch: &[Option<usize>],
    cap_v: &[f64],
    ind_i: &[f64],
    dt: f64,
    t: f64,
    vd_guess: &[f64],
    bjt_guess: &[(f64, f64)],
    bjt_q: &[(f64, f64)],
    m_guess: &[f64],
    m_vbs: &[f64],
    m_vds: &[f64],
    m_vj: &[(f64, f64)],
    m_cap_v: &[(f64, f64, f64, f64, f64)],
    x_trial: &[f64],
    sense: &HashMap<String, usize>,
) {
    for (i, c) in sch.components.iter().enumerate() {
        let v_override = match c {
            Component::CurrentSource { .. } => c.source_current(t),
            _ => c.source_voltage(t),
        };
        match c {
            Component::Capacitor { .. } => {
                stamp_static(
                    sys,
                    c,
                    branch[i],
                    Some(cap_v[i]),
                    None,
                    Some(dt),
                    None,
                    sense,
                );
            }
            Component::Inductor { .. } => {
                stamp_static(
                    sys,
                    c,
                    branch[i],
                    None,
                    Some(ind_i[i]),
                    Some(dt),
                    None,
                    sense,
                );
            }
            Component::Diode { .. } => {
                stamp_diode_companion(sys, c, vd_guess[i]);
            }
            Component::Bjt { .. } => {
                let (vbe, vbc) = bjt_guess[i];
                stamp_bjt_companion(sys, c, vbe, vbc);
                stamp_bjt_caps(sys, c, bjt_q[i], dt);
                stamp_bjt_diffusion(sys, c, (vbe, vbc), bjt_q[i], dt);
            }
            Component::Behavioral { .. } => {
                stamp_behavioral(sys, c, branch[i], x_trial, sense);
            }
            Component::Mosfet { .. } => {
                stamp_mosfet_companion(sys, c, m_guess[i], m_vds[i], m_vbs[i], m_vj[i]);
                stamp_mosfet_caps(sys, c, m_cap_v[i], dt);
            }
            _ => {
                stamp_static(sys, c, branch[i], None, None, None, v_override, sense);
            }
        }
    }
    enforce_ground(sys);
}

/// AC small-signal analysis at a single angular frequency `w = 2*pi*f`.
/// Uses the DC operating-point diode conductances.
pub fn solve_ac(sch: &Schematic, freq: f64, dc: &DcResult) -> Result<AcResult, String> {
    preflight(sch)?;
    if !freq.is_finite() || freq <= 0.0 {
        return Err(format!(
            "AC frequency must be finite and positive (got {freq})"
        ));
    }
    let (n, branch) = branch_indices(sch);
    let w = 2.0 * std::f64::consts::PI * freq;
    let sense = build_sense_map(sch, &branch);
    validate_senses(sch, &sense)?;
    // The AC stamp reads the DC result by index, one entry per device. Lengths
    // alone do not prove the result belongs here — the same topology biased
    // elsewhere has the same lengths and a conductance 3.3e11 times off — so
    // the fingerprint of the schematic and its DC levels decides first.
    let fingerprint = operating_point_fingerprint(sch);
    if dc.fingerprint != fingerprint {
        return Err(format!(
            "AC analysis needs the operating point of this very schematic: the given DC result \
             was computed for schematic/bias {:#018x}, this schematic is {fingerprint:#018x}",
            dc.fingerprint
        ));
    }
    let (diodes, bjts, mosfets) = sch
        .components
        .iter()
        .fold((0, 0, 0), |(d, b, m), c| match c {
            Component::Diode { .. } => (d + 1, b, m),
            Component::Bjt { .. } => (d, b + 1, m),
            Component::Mosfet { .. } => (d, b, m + 1),
            _ => (d, b, m),
        });
    if dc.node_voltages.len() != sch.nets.len()
        || dc.diode_conductance.len() != diodes
        || dc.bjt_vbe_vbc.len() != bjts
        || dc.mosfet_op.len() != mosfets
    {
        return Err(format!(
            "AC analysis needs the operating point of this very schematic: the given DC result \
             holds {} node voltages, {} diode conductances, {} BJT bias points and {} MOSFET \
             bias points; this schematic has {} nets, {diodes} diodes, {bjts} BJTs and \
             {mosfets} MOSFETs",
            dc.node_voltages.len(),
            dc.diode_conductance.len(),
            dc.bjt_vbe_vbc.len(),
            dc.mosfet_op.len(),
            sch.nets.len(),
        ));
    }
    let dc_full = ac_operating_point(sch, dc, &branch)?;
    let mut a = vec![Cx::ZERO; n * n];
    let mut b = vec![Cx::ZERO; n];

    let mut didx = 0;
    let mut bidx = 0;
    let mut midx = 0;
    for (i, c) in sch.components.iter().enumerate() {
        let (an, bn) = c.nodes();
        match c {
            Component::Resistor { ohms, .. } => {
                let g = Cx::new(conductance(*ohms), 0.0);
                stamp_cx(&mut a, n, an, an, g);
                stamp_cx(&mut a, n, bn, bn, g);
                stamp_cx(&mut a, n, an, bn, g.neg());
                stamp_cx(&mut a, n, bn, an, g.neg());
            }
            Component::Capacitor { farads, .. } => {
                let y = Cx::new(0.0, w * *farads); // Y = jwC
                stamp_cx(&mut a, n, an, an, y);
                stamp_cx(&mut a, n, bn, bn, y);
                stamp_cx(&mut a, n, an, bn, y.neg());
                stamp_cx(&mut a, n, bn, an, y.neg());
            }
            Component::Inductor { henries, .. } => {
                // The branch unknown reserved for this inductor has to be
                // completed: V(a) - V(b) - jwL*I = 0. Stamping the admittance
                // alone leaves the branch row/column empty (singular matrix).
                let bi = branch[i].unwrap();
                let z = Cx::new(0.0, w * *henries); // Z = jwL
                stamp_cx(&mut a, n, an, bi, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bn, bi, Cx::new(-1.0, 0.0));
                stamp_cx(&mut a, n, bi, an, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bi, bn, Cx::new(-1.0, 0.0));
                stamp_cx(&mut a, n, bi, bi, z.neg());
            }
            Component::VoltageSource {
                ac_mag, ac_phase, ..
            } => {
                let bi = branch[i].unwrap();
                let ac = Cx::from_polar(*ac_mag, ac_phase.to_radians());
                stamp_cx(&mut a, n, bi, an, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bi, bn, Cx::new(-1.0, 0.0));
                b[bi] = ac;
                stamp_cx(&mut a, n, an, bi, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bn, bi, Cx::new(-1.0, 0.0));
            }
            Component::CurrentSource {
                ac_mag, ac_phase, ..
            } => {
                // SPICE: the phasor flows n1 -> n2 through the source. The sign
                // goes on the phasor, not on the magnitude: from_polar rejects a
                // negative magnitude and would answer NaN.
                let ac = if PUSH < 0.0 {
                    Cx::from_polar(*ac_mag, ac_phase.to_radians()).neg()
                } else {
                    Cx::from_polar(*ac_mag, ac_phase.to_radians())
                };
                b[an] = b[an] + ac;
                b[bn] = b[bn] - ac;
            }
            Component::Bjt {
                npn,
                is,
                bf,
                br,
                vaf,
                ise,
                isc,
                ikf,
                ikr,
                nf,
                nr,
                ne_coef,
                nc_coef,
                cje,
                cjc,
                cjs,
                ..
            } => {
                let (vbe, vbc) = dc.bjt_vbe_vbc[bidx];
                bidx += 1;
                let [nc, nb, ne] = c.bjt_nodes();
                let e = bjt_eval(
                    BjtParams {
                        npn: *npn,
                        is: *is,
                        bf: *bf,
                        br: *br,
                        vaf: *vaf,
                        ise: *ise,
                        isc: *isc,
                        ikf: *ikf,
                        ikr: *ikr,
                        nf: *nf,
                        nr: *nr,
                        ne: *ne_coef,
                        nc: *nc_coef,
                    },
                    vbe,
                    vbc,
                );
                // Same 3x3 pattern as the Newton companion, at zero frequency.
                let rows = [
                    (nb, [e.gpi + e.gmu, -e.gmu, -e.gpi]),
                    (nc, [e.gm + e.goc, -e.goc, -e.gm]),
                    (
                        ne,
                        [-(e.gpi + e.gmu + e.gm + e.goc), e.gmu + e.goc, e.gpi + e.gm],
                    ),
                ];
                for (row, vals) in rows {
                    for (col, v) in [(nb, vals[0]), (nc, vals[1]), (ne, vals[2])] {
                        stamp_cx(&mut a, n, row, col, Cx::new(v, 0.0));
                    }
                }
                if matches!(
                    c,
                    Component::Bjt {
                        internal: Some(_),
                        ..
                    }
                ) {
                    let Component::Bjt {
                        nc,
                        nb,
                        ne,
                        rb,
                        rc,
                        re,
                        ..
                    } = c
                    else {
                        unreachable!()
                    };
                    let [ci, bi, ei] = c.bjt_nodes();
                    for (ext, intr, ohms) in [(*nc, ci, *rc), (*nb, bi, *rb), (*ne, ei, *re)] {
                        let g = Cx::new(conductance(ohms), 0.0);
                        stamp_cx(&mut a, n, ext, ext, g);
                        stamp_cx(&mut a, n, intr, intr, g);
                        stamp_cx(&mut a, n, ext, intr, g.neg());
                        stamp_cx(&mut a, n, intr, ext, g.neg());
                    }
                }
                if let Component::Bjt { tf, tr, .. } = c {
                    // `q = TF*Ibe`, so the charge follows the *transport*
                    // junction current and its slope is `gcbe`, not `gpi`:
                    // `gpi` is the base terminal's `d(Ib)/d(Vbe)`, which is
                    // `gcbe/BF`, so stamping it made the AC diffusion
                    // capacitance BF times too small and disagreed with the
                    // transient, which integrates `gcbe`.
                    for (tau, g, a_node, b_node) in [(*tf, e.gcbe, nb, ne), (*tr, e.gcbc, nb, nc)] {
                        if tau > 0.0 {
                            let y = Cx::new(0.0, w * tau * g);
                            stamp_cx(&mut a, n, a_node, a_node, y);
                            stamp_cx(&mut a, n, b_node, b_node, y);
                            stamp_cx(&mut a, n, a_node, b_node, y.neg());
                            stamp_cx(&mut a, n, b_node, a_node, y.neg());
                        }
                    }
                }
                for (cap, a_node, b_node) in [(*cje, nb, ne), (*cjc, nb, nc), (*cjs, ne, nc)] {
                    if cap <= 0.0 {
                        continue;
                    }
                    let y = Cx::new(0.0, w * cap);
                    stamp_cx(&mut a, n, a_node, a_node, y);
                    stamp_cx(&mut a, n, b_node, b_node, y);
                    stamp_cx(&mut a, n, a_node, b_node, y.neg());
                    stamp_cx(&mut a, n, b_node, a_node, y.neg());
                }
            }
            Component::Behavioral {
                n1, n2, is_voltage, ..
            } => {
                // Small-signal: the expression's gradient at the DC solution is
                // exactly the linear (trans)conductance set.
                let grad = bsrc_grad_all(c, &dc_full, &sense);
                if *is_voltage {
                    let bi = branch[i].unwrap();
                    stamp_cx(&mut a, n, bi, *n1, Cx::new(1.0, 0.0));
                    stamp_cx(&mut a, n, bi, *n2, Cx::new(-1.0, 0.0));
                    for (k, g) in &grad {
                        stamp_cx(&mut a, n, bi, *k, Cx::new(-*g, 0.0));
                    }
                    stamp_cx(&mut a, n, *n1, bi, Cx::new(1.0, 0.0));
                    stamp_cx(&mut a, n, *n2, bi, Cx::new(-1.0, 0.0));
                } else {
                    for (k, g) in &grad {
                        stamp_cx(&mut a, n, *n1, *k, Cx::new(-PUSH * *g, 0.0));
                        stamp_cx(&mut a, n, *n2, *k, Cx::new(PUSH * *g, 0.0));
                    }
                }
            }
            Component::Diode { .. } => {
                let gd = dc.diode_conductance[didx];
                didx += 1;
                let g = Cx::new(gd, 0.0);
                stamp_cx(&mut a, n, an, an, g);
                stamp_cx(&mut a, n, bn, bn, g);
                stamp_cx(&mut a, n, an, bn, g.neg());
                stamp_cx(&mut a, n, bn, an, g.neg());
            }
            Component::Vcvs { c1, c2, gain, .. } => {
                let bi = branch[i].unwrap();
                let g = Cx::new(*gain, 0.0);
                stamp_cx(&mut a, n, bi, an, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bi, bn, Cx::new(-1.0, 0.0));
                stamp_cx(&mut a, n, bi, *c1, g.neg());
                stamp_cx(&mut a, n, bi, *c2, g);
                stamp_cx(&mut a, n, an, bi, Cx::new(1.0, 0.0));
                stamp_cx(&mut a, n, bn, bi, Cx::new(-1.0, 0.0));
            }
            Component::Vccs { c1, c2, gain, .. } => {
                let g = Cx::new(PUSH * *gain, 0.0);
                stamp_cx(&mut a, n, an, *c1, g.neg());
                stamp_cx(&mut a, n, an, *c2, g);
                stamp_cx(&mut a, n, bn, *c1, g);
                stamp_cx(&mut a, n, bn, *c2, g.neg());
            }
            Component::Cccs { sense: s, gain, .. } => {
                if let Some(&bs) = sense.get(s) {
                    let g = Cx::new(PUSH * *gain, 0.0);
                    stamp_cx(&mut a, n, an, bs, g.neg());
                    stamp_cx(&mut a, n, bn, bs, g);
                }
            }
            Component::Ccvs { sense: s, gain, .. } => {
                let bi = branch[i].unwrap();
                let g = Cx::new(*gain, 0.0);
                if let Some(&bs) = sense.get(s) {
                    stamp_cx(&mut a, n, bi, an, Cx::new(1.0, 0.0));
                    stamp_cx(&mut a, n, bi, bn, Cx::new(-1.0, 0.0));
                    stamp_cx(&mut a, n, bi, bs, g.neg());
                    stamp_cx(&mut a, n, an, bi, Cx::new(1.0, 0.0));
                    stamp_cx(&mut a, n, bn, bi, Cx::new(-1.0, 0.0));
                }
            }
            Component::Mosfet {
                n1: xd,
                n2: g,
                n3: xsrc,
                cgs,
                cgd,
                cgb,
                cbd,
                cbs,
                rd,
                rs,
                ..
            } => {
                let op = dc.mosfet_op[midx];
                midx += 1;
                let [d, src] = c.mosfet_nodes();
                let b = bulk_node(c, src);
                if matches!(
                    c,
                    Component::Mosfet {
                        internal: Some(_),
                        ..
                    }
                ) {
                    for (ext, intr, ohms) in [(*xd, d, *rd), (*xsrc, src, *rs)] {
                        let y = Cx::new(conductance(ohms), 0.0);
                        stamp_cx(&mut a, n, ext, ext, y);
                        stamp_cx(&mut a, n, intr, intr, y);
                        stamp_cx(&mut a, n, ext, intr, y.neg());
                        stamp_cx(&mut a, n, intr, ext, y.neg());
                    }
                }
                stamp_cx(&mut a, n, d, d, Cx::new(op.gds, 0.0));
                stamp_cx(&mut a, n, d, *g, Cx::new(op.gm, 0.0));
                stamp_cx(&mut a, n, d, b, Cx::new(op.gmb, 0.0));
                stamp_cx(&mut a, n, d, src, Cx::new(-(op.gm + op.gds + op.gmb), 0.0));
                stamp_cx(&mut a, n, src, d, Cx::new(-op.gds, 0.0));
                stamp_cx(&mut a, n, src, *g, Cx::new(-op.gm, 0.0));
                stamp_cx(&mut a, n, src, b, Cx::new(-op.gmb, 0.0));
                stamp_cx(&mut a, n, src, src, Cx::new(op.gm + op.gds + op.gmb, 0.0));
                // Gate charges reference the gate, bulk junction charges the bulk.
                for (a_node, other, cap) in [
                    (*g, src, *cgs),
                    (*g, d, *cgd),
                    (*g, b, *cgb),
                    (b, d, *cbd),
                    (b, src, *cbs),
                ] {
                    if cap <= 0.0 {
                        continue;
                    }
                    let y = Cx::new(0.0, w * cap);
                    stamp_cx(&mut a, n, a_node, a_node, y);
                    stamp_cx(&mut a, n, other, other, y);
                    stamp_cx(&mut a, n, a_node, other, y.neg());
                    stamp_cx(&mut a, n, other, a_node, y.neg());
                }
            }
        }
    }
    // ground
    for j in 0..n {
        a[j] = Cx::ZERO;
    }
    a[0] = Cx::new(1.0, 0.0);
    b[0] = Cx::ZERO;

    let nn = sch.nets.len();
    // Decision 01:D-02, variant (a): the AC GMIN retry is gone. A capacitor
    // stamps `jωC` here, so the "floating island" that made the retry look
    // necessary in DC is not degenerate in AC at all, and the only thing left for
    // GMIN to rescue is a node no impedance reaches — where it does not rescue
    // anything: it turns the injected AC current into a voltage nobody solved
    // for (an open current-source terminal came out as 1e12 V with `exit Ok`).
    // DC has refused that circuit by name since the `NoDcPathToGround` fix, and
    // AC now refuses it the same way instead of answering.
    let nonfinite_stamp = a.iter().any(|z| !z.is_finite()) || b.iter().any(|z| !z.is_finite());
    let x = try_solve_complex(&a, &b).map_err(|_| {
        let stranded = ac_nodes_the_gmin_retry_would_invent(&a, &b, n, nn);
        if stranded.is_empty() {
            SolveFailure::Singular { nonfinite_stamp }
        } else {
            SolveFailure::NoAcPathToGround { nodes: stranded }
        }
        .named("AC analysis", "AC", sch)
    })?;
    Ok(AcResult {
        node_voltages: x[0..nn].to_vec(),
    })
}

fn stamp_cx(a: &mut [Cx], n: usize, r: usize, c: usize, v: Cx) {
    a[r * n + c] = a[r * n + c] + v;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{Schematic, SourceWaveform};

    /// Build the reference circuits used by the sub-agent test vectors.
    fn rc_divider_dc() -> Schematic {
        // 5V -- R1k -- mid -- R1k -- GND
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let mid = s.net_index("mid");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 5.0,
            ac_phase: 0.0,
            ac_mag: 1.0,
            wave: SourceWaveform::Dc,
        });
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
        s
    }

    #[test]
    fn dc_voltage_divider() {
        let mut s = rc_divider_dc();
        let mid = s.net_index("mid");
        let dc = solve_dc(&s).unwrap();
        assert!(
            (dc.node_voltages[mid] - 2.5).abs() < 1e-9,
            "got {}",
            dc.node_voltages[mid]
        );
        // source current = 5V / 2k = 2.5 mA
        assert!(
            (dc.source_currents[0] + 0.0025).abs() < 1e-12,
            "got {}",
            dc.source_currents[0]
        );
    }

    /// Ideal base drive: `Vbe = 0.65 V` exactly, so `Ic = Is*(e^(Vbe/Vt) - 1)`
    /// and `Vc = Vcc - Ic*Rc` are analytic.
    fn npn_ce(vcc: f64, rc: f64, vbb: f64) -> Schematic {
        let mut s = Schematic::new();
        let cc = s.net_index("cc");
        let base = s.net_index("b");
        let col = s.net_index("c");
        s.add(Component::VoltageSource {
            name: "VCC".into(),
            n1: cc,
            n2: 0,
            dc: vcc,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::VoltageSource {
            name: "VBB".into(),
            n1: base,
            n2: 0,
            dc: vbb,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "RC".into(),
            n1: cc,
            n2: col,
            ohms: rc,
        });
        s.add(Component::Bjt {
            name: "Q1".into(),
            nc: col,
            nb: base,
            ne: 0,
            npn: true,
            is: 1e-14,
            bf: 200.0,
            br: 2.0,
            vaf: 0.0,
            cje: 0.0,
            cjc: 0.0,
            cjs: 0.0,
            rb: 0.0,
            rc: 0.0,
            re: 0.0,
            tf: 0.0,
            tr: 0.0,
            ise: 0.0,
            isc: 0.0,
            ikf: 0.0,
            ikr: 0.0,
            nf: 1.0,
            nr: 1.0,
            ne_coef: 1.5,
            nc_coef: 2.0,
            internal: None,
        });
        s
    }

    #[test]
    fn dc_npn_ideal_base_drive() {
        let mut s = npn_ce(10.0, 1000.0, 0.65);
        let dc = solve_dc(&s).unwrap();
        // WC-01 T-09: the tolerance was `2e-3` around a literal `9.1675`, and
        // the audit's probe V02 (2e-3 -> 2e-1) survived it. The literal is
        // replaced by the closed form it stands for — the base is held by an
        // ideal 0.65 V source, so `Vbe = 0.65` exactly, `Ic = IS*(e^(0.65/Vt)-1)`
        // and `Vc = 10 V - Ic*1kOhm` — and the tolerance is now 1e-9 V. Measured
        // 9.167538516837478 V, so the closed form is the engine's answer to
        // better than a nanovolt and the number in the deck can no longer drift.
        let ic = 1e-14 * ((0.65 / VT).exp() - 1.0);
        let vc = dc.node_voltages[s.net_index("c")];
        assert!(
            (vc - (10.0 - ic * 1000.0)).abs() < 1e-9,
            "Vc = {vc}, closed form {}",
            10.0 - ic * 1000.0
        );
    }

    #[test]
    fn dc_npn_divider_bias_is_active() {
        // Classic self-bias: the transistor must settle in the forward-active
        // region with Ic/Ib ~= BF.
        let mut s = Schematic::new();
        let cc = s.net_index("cc");
        let b = s.net_index("b");
        let c = s.net_index("c");
        let e = s.net_index("e");
        s.add(Component::VoltageSource {
            name: "VCC".into(),
            n1: cc,
            n2: 0,
            dc: 12.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: cc,
            n2: b,
            ohms: 100_000.0,
        });
        s.add(Component::Resistor {
            name: "R2".into(),
            n1: b,
            n2: 0,
            ohms: 22_000.0,
        });
        s.add(Component::Resistor {
            name: "RC".into(),
            n1: cc,
            n2: c,
            ohms: 4_700.0,
        });
        s.add(Component::Resistor {
            name: "RE".into(),
            n1: e,
            n2: 0,
            ohms: 1_000.0,
        });
        s.add(Component::Bjt {
            name: "Q1".into(),
            nc: c,
            nb: b,
            ne: e,
            npn: true,
            is: 1e-14,
            bf: 200.0,
            br: 2.0,
            vaf: 0.0,
            cje: 0.0,
            cjc: 0.0,
            cjs: 0.0,
            rb: 0.0,
            rc: 0.0,
            re: 0.0,
            tf: 0.0,
            tr: 0.0,
            ise: 0.0,
            isc: 0.0,
            ikf: 0.0,
            ikr: 0.0,
            nf: 1.0,
            nr: 1.0,
            ne_coef: 1.5,
            nc_coef: 2.0,
            internal: None,
        });
        let dc = solve_dc(&s).unwrap();
        let (vb, vc, ve) = (
            dc.node_voltages[b],
            dc.node_voltages[c],
            dc.node_voltages[e],
        );
        let vbe = vb - ve;
        assert!(vbe > 0.55 && vbe < 0.75, "Vbe = {vbe}");
        assert!(vc > vb + 0.2, "must be forward-active: Vc={vc} Vb={vb}");
        let ic = (12.0 - vc) / 4_700.0;
        // Base current: what R1 pushes in minus what R2 pulls to ground.
        let ib = (12.0 - vb) / 100_000.0 - vb / 22_000.0;
        let ratio = ic / ib;
        assert!(
            (ratio - 200.0).abs() / 200.0 < 0.02,
            "Ic/Ib = {ratio} (Vb={vb} Vc={vc} Ve={ve} Ic={ic} Ib={ib})"
        );
    }

    #[test]
    fn dc_pnp_polarity_is_mirrored() {
        // PNP with the emitter on +5 V: current leaves the collector.
        let mut s = Schematic::new();
        let vp = s.net_index("vp");
        let b = s.net_index("b");
        let c = s.net_index("c");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: vp,
            n2: 0,
            dc: 5.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::VoltageSource {
            name: "VB".into(),
            n1: b,
            n2: 0,
            dc: 4.35,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "RC".into(),
            n1: c,
            n2: 0,
            ohms: 1000.0,
        });
        s.add(Component::Bjt {
            name: "Q1".into(),
            nc: c,
            nb: b,
            ne: vp,
            npn: false,
            is: 1e-14,
            bf: 200.0,
            br: 2.0,
            vaf: 0.0,
            cje: 0.0,
            cjc: 0.0,
            cjs: 0.0,
            rb: 0.0,
            rc: 0.0,
            re: 0.0,
            tf: 0.0,
            tr: 0.0,
            ise: 0.0,
            isc: 0.0,
            ikf: 0.0,
            ikr: 0.0,
            nf: 1.0,
            nr: 1.0,
            ne_coef: 1.5,
            nc_coef: 2.0,
            internal: None,
        });
        let dc = solve_dc(&s).unwrap();
        let vc = dc.node_voltages[c];
        assert!((vc - 0.8325).abs() < 2e-3, "Vc = {vc}");
    }

    #[test]
    fn ac_common_emitter_gain_is_gm_times_rc() {
        let mut s = npn_ce(10.0, 1000.0, 0.65);
        let dc = solve_dc(&s).unwrap();
        let ac = solve_ac(&s, 1000.0, &dc).unwrap();
        // WC-01 T-09: `±1.0` on a gain of 32.2 is a 3% window, and the audit's
        // probe V01 (the tolerance -> 100) survived it. Two assertions now: the
        // `±0.1` the backlog asks for (0.3%), and the transconductance itself
        // written from the model — `gm = IS/Vt * e^(Vbe/Vt)` at the 0.65 V the
        // ideal base source holds, times `RC`. Measured 32.20353900029098
        // against a predicted 32.20502901353965, i.e. 4.6e-5 relative, which is
        // the AC stamp's own bias point and not the tolerance doing the work.
        let gain = ac.node_voltages[s.net_index("c")].mag();
        assert!((gain - 32.2).abs() < 0.1, "|gain| = {gain}");
        let gm_rc = 1e-14 / VT * (0.65 / VT).exp() * 1000.0;
        assert!(
            (gain - gm_rc).abs() < 2e-4 * gm_rc,
            "|gain| = {gain}, gm*RC = {gm_rc}"
        );
    }

    /// Build `V(in) - R - out` with a `B` source from `out` to ground, plus the
    /// equivalent circuit using a VCCS.
    fn bsrc_vs_vccs(gain: f64) -> (f64, f64) {
        let mut a = Schematic::new();
        let ni = a.net_index("in");
        let no = a.net_index("out");
        a.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        a.add(Component::Resistor {
            name: "R1".into(),
            n1: ni,
            n2: no,
            ohms: 1000.0,
        });
        // parse the real expression the netlist would produce
        let mut names: HashMap<String, usize> = HashMap::new();
        names.insert("in".into(), ni);
        names.insert("out".into(), no);
        let expr = crate::expr::parse(&format!("{gain}*V(in)"), &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        a.add(Component::Behavioral {
            name: "B1".into(),
            n1: no,
            n2: 0,
            is_voltage: false,
            expr,
            src: format!("{gain}*V(in)"),
        });
        let da = solve_dc(&a).unwrap();

        let mut b = Schematic::new();
        let ni2 = b.net_index("in");
        let no2 = b.net_index("out");
        b.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni2,
            n2: 0,
            dc: 1.0,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        b.add(Component::Resistor {
            name: "R1".into(),
            n1: ni2,
            n2: no2,
            ohms: 1000.0,
        });
        b.add(Component::Vccs {
            name: "G1".into(),
            n1: no2,
            n2: 0,
            c1: ni2,
            c2: 0,
            gain,
        });
        let db = solve_dc(&b).unwrap();
        (
            da.node_voltages[a.net_index("out")],
            db.node_voltages[b.net_index("out")],
        )
    }

    #[test]
    fn bsrc_current_equals_vccs() {
        let (bv, vccs) = bsrc_vs_vccs(2e-3);
        assert!((bv - vccs).abs() < 1e-8, "B={bv} VCCS={vccs}");
    }

    #[test]
    fn bsrc_ac_equals_vccs() {
        let gain = 5e-4;
        // build the same two circuits and compare the AC output
        let mut a = Schematic::new();
        let ni = a.net_index("in");
        let no = a.net_index("out");
        a.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        a.add(Component::Resistor {
            name: "R1".into(),
            n1: ni,
            n2: no,
            ohms: 1000.0,
        });
        a.add(Component::Resistor {
            name: "R2".into(),
            n1: no,
            n2: 0,
            ohms: 1000.0,
        });
        let mut names: HashMap<String, usize> = HashMap::new();
        names.insert("in".into(), ni);
        let expr = crate::expr::parse(&format!("{gain}*V(in)"), &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        a.add(Component::Behavioral {
            name: "B1".into(),
            n1: no,
            n2: 0,
            is_voltage: false,
            expr,
            src: format!("{gain}*V(in)"),
        });
        let da = solve_dc(&a).unwrap();
        let aa = solve_ac(&a, 1000.0, &da).unwrap();
        let vo = aa.node_voltages[a.net_index("out")].mag();
        // SPICE sign: the B source pulls g*Vin out of `out`, so
        // Vout = (Vin/R1 - g*Vin) / (1/R1 + 1/R2) = 0.5/2 = 0.25 V.
        assert!((vo - 0.25).abs() < 1e-9, "|Vout| = {vo}");
    }

    #[test]
    fn bsrc_can_be_a_resistor() {
        // I = V(a)/1000 is a 1 k resistor to ground.
        let mut s = Schematic::new();
        let ni = s.net_index("in");
        let na = s.net_index("a");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: ni,
            n2: na,
            ohms: 1000.0,
        });
        let mut names: HashMap<String, usize> = HashMap::new();
        names.insert("a".into(), na);
        // SPICE convention: a positive value leaves n1, so a resistor to
        // ground is exactly `V(a)/R`.
        let expr = crate::expr::parse("V(a)/1000", &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        s.add(Component::Behavioral {
            name: "B1".into(),
            n1: na,
            n2: 0,
            is_voltage: false,
            expr,
            src: "V(a)/1000".into(),
        });
        let dc = solve_dc(&s).unwrap();
        let va = dc.node_voltages[na];
        assert!((va - 0.5).abs() < 1e-9, "Va = {va}");
    }

    #[test]
    fn bsrc_nonlinear_square_law_converges() {
        // A square-law load to ground: (1 - Va)/1k = 1m*Va^2, the SPICE sense
        // where a positive value leaves n1. ->  Va^2 + Va - 1 = 0  ->  0.6180339...
        let mut s = Schematic::new();
        let ni = s.net_index("in");
        let na = s.net_index("a");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: ni,
            n2: na,
            ohms: 1000.0,
        });
        let mut names: HashMap<String, usize> = HashMap::new();
        names.insert("a".into(), na);
        let expr = crate::expr::parse("1m*V(a)^2", &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        s.add(Component::Behavioral {
            name: "B1".into(),
            n1: na,
            n2: 0,
            is_voltage: false,
            expr,
            src: "1m*V(a)^2".into(),
        });
        let dc = solve_dc(&s).unwrap();
        let va = dc.node_voltages[na];
        assert!((va - 0.6180339887).abs() < 1e-6, "Va = {va}");
    }

    #[test]
    fn bsrc_reads_branch_current() {
        // Current mirror: I(out) = 2 * I(Vsense).
        let mut s = Schematic::new();
        let ni = s.net_index("in");
        let ns = s.net_index("sense");
        let nout = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "Vin".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        // 1 mA flows through Rsense (and the sense source)
        s.add(Component::Resistor {
            name: "Rs".into(),
            n1: ni,
            n2: ns,
            ohms: 1000.0,
        });
        s.add(Component::VoltageSource {
            name: "Vsense".into(),
            n1: ns,
            n2: 0,
            dc: 0.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        // ... mirrored into Rload
        s.add(Component::Resistor {
            name: "Rout".into(),
            n1: nout,
            n2: 0,
            ohms: 1000.0,
        });
        let names: HashMap<String, usize> = HashMap::new();
        let expr = crate::expr::parse("2*I(Vsense)", &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        s.add(Component::Behavioral {
            name: "B1".into(),
            n1: nout,
            n2: 0,
            is_voltage: false,
            expr,
            src: "2*I(Vsense)".into(),
        });
        let dc = solve_dc(&s).unwrap();
        let vo = dc.node_voltages[nout];
        // 2 mA pulled out of `out` through 1 k (SPICE) -> -2 V
        assert!((vo + 2.0).abs() < 1e-9, "Vout = {vo}");
    }

    #[test]
    fn bsrc_voltage_type_equals_vcvs() {
        let mut s = Schematic::new();
        let ni = s.net_index("in");
        let no = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: ni,
            n2: 0,
            dc: 1.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        let mut names: HashMap<String, usize> = HashMap::new();
        names.insert("in".into(), ni);
        let expr = crate::expr::parse("3*V(in)", &HashMap::new(), &mut |n| {
            *names.get(n).unwrap_or(&0)
        })
        .unwrap();
        s.add(Component::Behavioral {
            name: "B1".into(),
            n1: no,
            n2: 0,
            is_voltage: true,
            expr,
            src: "3*V(in)".into(),
        });
        s.add(Component::Resistor {
            name: "RL".into(),
            n1: no,
            n2: 0,
            ohms: 1000.0,
        });
        let dc = solve_dc(&s).unwrap();
        assert!((dc.node_voltages[no] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn dc_known_diode() {
        // 5V -- R1k -- D(anode) -> D(cathode) -- GND
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let d = s.net_index("d");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 5.0,
            ac_phase: 0.0,
            ac_mag: 1.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: d,
            ohms: 1000.0,
        });
        s.add(Component::Diode {
            name: "D1".into(),
            n1: d,
            n2: 0,
            is: 1e-12,
            vt: 0.02585,
        });
        let dc = solve_dc(&s).unwrap();
        let vd = dc.node_voltages[d];
        // reference: Vd ~ 0.574147 V
        assert!((vd - 0.574147).abs() < 1e-3, "got {}", vd);
        let id = (5.0 - vd) / 1000.0;
        assert!((id - 0.00442585).abs() < 1e-4, "got {}", id);
    }

    #[test]
    fn transient_rc_against_vectors() {
        // 5V step -- R1k -- C -- GND, C = 10uF, dt = 0.001, tau = 0.01. The
        // source steps at t = 0, so the run has to start from the rest state
        // like a real switch-on.
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let m = s.net_index("m");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 0.0,
            ac_phase: 0.0,
            ac_mag: 1.0,
            wave: SourceWaveform::Pulse {
                v1: 0.0,
                v2: 5.0,
                td: 0.0,
                tr: 1e-9,
                tf: 1e-9,
                pw: 1.0,
                period: 0.0,
            },
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: m,
            ohms: 1000.0,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: m,
            n2: 0,
            farads: 10e-6,
        });
        let tr = solve_transient(&s, 0.001, 0.01).unwrap();
        let m = s.net_index("m");
        let v0 = tr.node_voltages[0][m];
        let v1 = tr.node_voltages[1][m];
        let v2 = tr.node_voltages[2][m];
        let v10 = tr.node_voltages[10][m];
        assert!(v0.abs() < 1e-9, "v0={}", v0);
        assert!((v1 - 0.454545454545).abs() < 1e-6, "v1={}", v1);
        assert!((v2 - 0.867768595041).abs() < 1e-6, "v2={}", v2);
        assert!((v10 - 3.072283552852).abs() < 1e-4, "v10={}", v10);
    }

    #[test]
    fn ac_rc_lowpass() {
        // 1V AC -- R1k -- m -- C1u -- GND ; fc = 1/(2*pi*R*C) = 159.1549 Hz
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let m = s.net_index("m");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 0.0,
            ac_phase: 0.0,
            ac_mag: 1.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: m,
            ohms: 1000.0,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: m,
            n2: 0,
            farads: 1e-6,
        });
        let dc = solve_dc(&s).unwrap();
        let m = s.net_index("m");

        // at 100 Hz
        let r100 = solve_ac(&s, 100.0, &dc).unwrap();
        let h100 = r100.node_voltages[m]; // Vin = 1 at node top
        assert!(
            (h100.mag() - 0.8467330159648).abs() < 1e-4,
            "mag={}",
            h100.mag()
        );
        let deg = h100.phase() * 180.0 / std::f64::consts::PI;
        assert!((deg + 32.14).abs() < 1e-1, "deg={}", deg);

        // at fc = 159.154943 Hz, |H| = 0.707107, phase -45
        let fc = 1.0 / (2.0 * std::f64::consts::PI * 1000.0 * 1e-6);
        let rf = solve_ac(&s, fc, &dc).unwrap();
        let hf = rf.node_voltages[m];
        assert!(
            (hf.mag() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4,
            "mag={}",
            hf.mag()
        );
        let degf = hf.phase() * 180.0 / std::f64::consts::PI;
        assert!((degf + 45.0).abs() < 1e-1, "deg={}", degf);
    }

    /// The low-frequency RC divider `V1 - R1 - m - C1 - 0` with the source's DC
    /// level as the only free parameter. `dc_level` changes the operating point
    /// and must change nothing in the AC answer.
    fn rc_lowpass(dc_level: f64) -> (f64, f64, Cx) {
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let m = s.net_index("m");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: dc_level,
            ac_phase: 0.0,
            ac_mag: 1.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: m,
            ohms: 1000.0,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: m,
            n2: 0,
            farads: 1e-6,
        });
        let dc = solve_dc(&s).unwrap();
        let m = s.net_index("m");
        let r = solve_ac(&s, 10.0, &dc).unwrap();
        (
            dc.node_voltages[m],
            r.node_voltages[m].mag(),
            r.node_voltages[m],
        )
    }

    /// WC-01 T-09 + T-10: `|H|` used to be asserted as `0.998 ± 1e-3`, and the
    /// audit's probe V03 (`1e-3 -> 1e-1`) survived it. The closed form of a
    /// one-pole low-pass at 10 Hz — `fc = 159.15 Hz`, so `|H| = 1/sqrt(1+(wRC)^2)` —
    /// pins it to 1e-12 relative, and the "not the 100 Hz answer" control stays
    /// as the thing that would catch a frequency mix-up.
    #[test]
    fn ac_rc_10hz() {
        let (dc_m, mag, ph) = rc_lowpass(0.0);
        assert_eq!(dc_m, 0.0, "no DC source means no DC across the capacitor");
        // `H = 1/(1 + j*wRC)` at w = 2*pi*10 Hz, RC = 1e-3 s: the whole closed
        // form, both parts, not just the magnitude.
        let x = 2.0 * std::f64::consts::PI * 10.0 * 1e-3;
        let want = 1.0 / (1.0 + x * x).sqrt();
        assert!(
            (mag - want).abs() < 1e-12,
            "10Hz |H| = {mag}, the one-pole closed form is {want}"
        );
        assert!(
            (ph.im + x / (1.0 + x * x)).abs() < 1e-15,
            "10Hz imag = {}, the divider lags by {} rad",
            ph.im,
            -x.atan()
        );
        assert!(
            (ph.re - 1.0 / (1.0 + x * x)).abs() < 1e-12,
            "10Hz real = {}, want {}",
            ph.re,
            1.0 / (1.0 + x * x)
        );
        // sanity: at 10 Hz (well below fc=159 Hz) |H| ~ 0.998, not 0.8467 (100 Hz value)
        assert!((mag - 0.998).abs() < 1e-3, "10Hz |H|={}", mag);
    }

    /// WC-01 T-10: this used to be `ac_rc_10hz` with `dc: 5.0` and the same
    /// `0.998 ± 1e-3` — a duplicate that checked the same number by the same
    /// path, so the slack probe on the original passed here too. The deck is
    /// kept (it is the one the CLI netlist used to write: `V1 ... DC 5 AC 1`)
    /// and turned into the statement it can actually make: **the AC answer of a
    /// linear deck does not depend on the DC level**, while the DC answer does
    /// change. A nonlinear device would break the first half of that — which is
    /// why the assertion is worth having instead of a second copy of the first.
    #[test]
    fn ac_rc_10hz_dc5() {
        let (dc_0, mag_0, _) = rc_lowpass(0.0);
        let (dc_5, mag_5, _) = rc_lowpass(5.0);
        // The DC operating point really is different: 0 V with the source at 0,
        // the full 5 V with the source at 5 (a capacitor holds its voltage).
        assert_eq!(dc_0, 0.0);
        assert_eq!(dc_5, 5.0);
        // The AC answer is not, and it is not merely close: the deck has no
        // nonlinear element, so the small-signal system is literally the same.
        assert_eq!(
            mag_5, mag_0,
            "DC = 5 V changed |H| from {mag_0} to {mag_5}; the deck is linear"
        );
    }

    #[test]
    fn pulse_source_transient_step() {
        // V step 0->5 (Pulse width huge) into R=1k C=10u, tau=0.01s.
        // At t=0.01s (one time constant) node should be 5*(1-e^-1)=3.1606.
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let m = s.net_index("m");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 0.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Pulse {
                v1: 0.0,
                v2: 5.0,
                td: 0.0,
                tr: 1e-9,
                tf: 1e-9,
                pw: 1e9,
                period: 0.0,
            },
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: m,
            ohms: 1000.0,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: m,
            n2: 0,
            farads: 10e-6,
        });
        let results = solve_transient(&s, 1e-6, 0.01).unwrap();
        let m = s.net_index("m");
        let at = results
            .t
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (**a - 0.01).abs().partial_cmp(&(**b - 0.01).abs()).unwrap())
            .map(|(i, _)| results.node_voltages[i][m])
            .unwrap();
        let expected = 5.0 * (1.0 - (-1.0f64).exp());
        assert!(
            (at - expected).abs() < 1e-2,
            "V(t=0.01)={} expected {}",
            at,
            expected
        );
    }

    fn netlist_schematic(deck: &str) -> Schematic {
        crate::netlist::parse(deck).expect("deck parses")
    }

    #[test]
    fn low_series_resistance_diode_converges_to_the_right_branch() {
        // 10 V through 1 ohm: without junction limiting Newton settled on
        // 4.447 V with gd = 2e64 (finite, physically wrong).
        let mut s = netlist_schematic("V1 in 0 DC 10\nR1 in a 1\nD1 a 0\n");
        let dc = solve_dc(&s).unwrap();
        let a = s.net_index("a");
        let vd = dc.node_voltages[a];
        assert!((vd - 0.7717077).abs() < 1e-3, "Vd = {vd}");
    }

    #[test]
    fn very_low_series_resistance_diode_does_not_singularity_fail() {
        let mut s = netlist_schematic("V1 in 0 DC 100\nR1 in a 0.1\nD1 a 0\n");
        let dc = solve_dc(&s).unwrap();
        let a = s.net_index("a");
        assert!(
            (dc.node_voltages[a] - 0.8926).abs() < 5e-3,
            "Vd = {}",
            dc.node_voltages[a]
        );
    }

    #[test]
    fn ac_with_inductor_matches_analytic_low_pass() {
        // V1 - R - L(to ground): |V(out)| = wL/sqrt(R^2+(wL)^2), phase +atan(wL/R).
        let mut s = netlist_schematic("V1 in 0 DC 0 AC 1\nR1 in out 100\nL1 out 0 0.001\n");
        let dc = solve_dc(&s).unwrap();
        let f = 1591.5494309189535;
        let ac = solve_ac(&s, f, &dc).unwrap();
        let out = s.net_index("out");
        let got = ac.node_voltages[out];
        let mag = got.mag();
        let phase = got.phase().to_degrees();
        let w = 2.0 * std::f64::consts::PI * f;
        let zl = w * 0.001;
        let want_mag = zl / (100f64 * 100f64 + zl * zl).sqrt();
        let want_phase = 90.0 - zl.atan2(100.0).to_degrees();
        assert!((mag - want_mag).abs() < 1e-9, "|H| = {mag} want {want_mag}");
        assert!(
            (phase - want_phase).abs() < 1e-6,
            "phase = {phase} want {want_phase}"
        );
    }

    #[test]
    fn ac_series_rlc_at_resonance_matches_analytic() {
        let mut s =
            netlist_schematic("V1 in 0 DC 0 AC 1\nR1 in out 50\nL1 out m 0.001\nC1 m 0 1e-6\n");
        let dc = solve_dc(&s).unwrap();
        let f = 5032.918079596082;
        let ac = solve_ac(&s, f, &dc).unwrap();
        let m = s.net_index("m");
        let w = 2.0 * std::f64::consts::PI * f;
        let want = 1.0 / ((1.0 - w * w * 0.001 * 1e-6).powi(2) + (w * 50.0 * 1e-6).powi(2)).sqrt();
        assert!(
            (ac.node_voltages[m].mag() - want).abs() < 1e-6,
            "got {} want {want}",
            ac.node_voltages[m].mag()
        );
    }

    #[test]
    fn zero_ohm_is_a_short_and_never_produces_nan() {
        let mut s = netlist_schematic("V1 in 0 DC 5\nR1 in mid 0\nR2 mid 0 1k\n");
        let dc = solve_dc(&s).unwrap();
        for v in &dc.node_voltages {
            assert!(v.is_finite(), "non-finite node voltage in {dc:?}");
        }
        let mid = s.net_index("mid");
        assert!(
            (dc.node_voltages[mid] - 5.0).abs() < 1e-6,
            "mid = {}",
            dc.node_voltages[mid]
        );
    }

    #[test]
    fn nmos_level1_matches_the_shandy_hodges_equation() {
        // SPICE Level 1: KP is Kn = mu*Cox*W/L, so beta = KP = 2e-4;
        // Vov = 2 - 1 = 1 V;
        // Id = beta/2 * Vov^2 = 100 uA -> Vd = 5 - 0.1 = 4.9 V.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 2\nRD vdd d 1k\nM1 d g 0 0 NM\n.model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let d = s.net_index("d");
        assert!(
            (dc.node_voltages[d] - 4.9).abs() < 1e-6,
            "Vd = {}",
            dc.node_voltages[d]
        );
    }

    #[test]
    fn nmos_cutoff_leaves_the_load_untouched() {
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 0.5\nRD vdd d 1k\nM1 d g 0 0 NM\n.model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let d = s.net_index("d");
        assert!(
            (dc.node_voltages[d] - 5.0).abs() < 1e-6,
            "Vd = {}",
            dc.node_voltages[d]
        );
    }

    #[test]
    fn pmos_mirrors_the_nmos_current() {
        // Same magnitudes with VDD = -5, gate -2 V: Vd = -4.9 V. A PMOS card
        // carries a *negative* threshold, like every SPICE dialect requires; the
        // previous VTO=1 only worked because the model failed to flip its own
        // sign, which made a PMOS turn on for a negative gate drive it should
        // ignore.
        let mut s = netlist_schematic(
            "VSS vss 0 DC -5\nVG g 0 DC -2\nRD vss d 1k\nM1 d g 0 0 PM\n.model PM PMOS(level=1 VTO=-1 KP=2e-4 W=10u L=1u)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let d = s.net_index("d");
        assert!(
            (dc.node_voltages[d] + 4.9).abs() < 1e-6,
            "Vd = {}",
            dc.node_voltages[d]
        );
    }

    #[test]
    fn mosfet_kp_is_the_spice_kn_parameter_and_w_l_do_not_scale_it() {
        // SPICE Level 1 defines KP = Kn = mu*Cox*W/L, so a vendor card is used
        // verbatim; the old code multiplied by W/L a second time (10x-1000x off
        // for a card with W/L = 10).
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 10\nVG g 0 DC 3\nRL vdd d 5k\nM1 d g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=5e-4 W=2u L=0.5u)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let _d = s.net_index("d");
        let op = dc.mosfet_op[0];
        // Id = 0.5*KP*(Vgs-VTO)^2 = 0.5*5e-4*4 = 1 mA, so Vds = 10 - 1m*5k = 5 V.
        let want_id = 0.5 * 5e-4 * 2.0f64.powi(2);
        let vds = 10.0 - op.vds;
        assert!(
            (vds - (10.0 - want_id * 5000.0)).abs() < 1e-6,
            "Vds = {vds}, Id = {want_id} A (W/L must not rescale KP)"
        );
    }

    #[test]
    fn mosfet_body_effect_raises_the_threshold() {
        // Vbs = -2 V: Vth = 1 + 0.4*(sqrt(2.6)-sqrt(0.6)) = 1.3349; Vov = 0.6651;
        // Id = 1e-4*0.6651^2 = 44.2 uA.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 2\nVB b 0 DC -2\nRD vdd d 1k\nM1 d g 0 b NM\n\
.model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u GAMMA=0.4 PHI=0.6)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let d = s.net_index("d");
        let id = (5.0 - dc.node_voltages[d]) / 1000.0;
        let vth = 1.0 + 0.4 * ((0.6f64 + 2.0).sqrt() - 0.6f64.sqrt());
        let want = 1e-4 * (2.0 - vth).powi(2);
        assert!((id - want).abs() < 1e-6, "Id = {id}, want {want}");
    }

    #[test]
    fn mosfet_ac_common_source_gain_matches_gm_times_load() {
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5 AC 0\nVG g 0 DC 2 AC 1\nRD vdd d 1k\nM1 d g 0 0 NM\n.model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let op = dc.mosfet_op[0];
        let gm = 2e-4; // beta * Vov
        assert!((op.gm - gm).abs() < 1e-9, "gm = {} want {gm}", op.gm);
        let ac = solve_ac(&s, 1000.0, &dc).unwrap();
        let d = s.net_index("d");
        let gain = ac.node_voltages[d].re;
        assert!(
            (gain + gm * 1000.0).abs() < 1e-6,
            "gain = {gain}, want {}",
            -gm * 1000.0
        );
    }

    #[test]
    fn mosfet_operating_point_uses_the_real_vds_for_lambda() {
        // The transistor must be linearized at its own (vgs, vds): with
        // vds != vgs the reported gds and the DC drain current have to match
        // beta/2 * vov^2 * (1 + lambda*vds) evaluated at the solved vds.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 10\nVG g 0 DC 3\nRD vdd d 10k\nM1 d g 0 0 NM\n\
.model NM NMOS(level=1 VTO=1 KP=1e-4 W=10u L=1u LAMBDA=0.01)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let op = dc.mosfet_op[0];
        let d = s.net_index("d");
        let vds = dc.node_voltages[d];
        let beta = 1e-4;
        let id_analytic = beta / 2.0 * (op.vgs - 1.0).powi(2) * (1.0 + 0.01 * vds);
        let id_measured = (10.0 - dc.node_voltages[d]) / 10_000.0;
        assert!((op.vgs - 3.0).abs() < 1e-9, "vgs = {}", op.vgs);
        assert!((vds - op.vds).abs() < 1e-9, "vds = {vds}, op = {}", op.vds);
        assert!(
            (id_measured - id_analytic).abs() < 1e-6,
            "Id = {id_measured}, analytic {id_analytic}"
        );
        // d(Id)/d(Vds) in saturation is lambda*KP/2*VOV^2: the modulation sits
        // *inside* the product, so it cancels out of the slope. Using lambda*Id
        // instead is off by 1 + lambda*Vds (4 % here, 3x at lambda = 0.2).
        let gds_analytic = beta / 2.0 * (op.vgs - 1.0).powi(2) * 0.01;
        assert!((op.gds - gds_analytic).abs() < 1e-12, "gds = {}", op.gds);
    }

    #[test]
    fn mosfet_ohmic_parasitics_drop_the_intrinsic_terminals() {
        // The channel current sets the drops: V(d) - V(d_int) = Id*RD and the
        // intrinsic source rises by Id*RS, which also lowers Vgs a little.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 3\nRL vdd d 10k\nM1 d g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=1e-4 W=10u L=1u RD=50 RS=10)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let (d, di, si) = (
            s.net_index("d"),
            s.net_index("__int_m1d"),
            s.net_index("__int_m1s"),
        );
        let id = (5.0 - dc.node_voltages[d]) / 10_000.0;
        assert!(id > 0.0, "the transistor must conduct: {id}");
        assert!(
            (dc.node_voltages[d] - dc.node_voltages[di] - id * 50.0).abs() < 1e-6,
            "RD drop: {} vs {}",
            dc.node_voltages[d] - dc.node_voltages[di],
            id * 50.0
        );
        assert!(
            (dc.node_voltages[si] - id * 10.0).abs() < 1e-6,
            "RS rise: {} vs {}",
            dc.node_voltages[si],
            id * 10.0
        );
        let op = dc.mosfet_op[0];
        assert!((op.vds - (dc.node_voltages[di] - dc.node_voltages[si])).abs() < 1e-9);
    }

    #[test]
    fn mosfet_terminal_currents_sum_to_the_channel_current() {
        // Every terminal current of the model comes from the same channel
        // current: with a source resistor the drops must all follow Id.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 2.5\nRL vdd d 5k\nM1 d g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=2e-4 W=20u L=1u LAMBDA=0.01)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let d = s.net_index("d");
        let id = (5.0 - dc.node_voltages[d]) / 5000.0;
        let op = dc.mosfet_op[0];
        let beta = 2e-4; // KP is Kn = mu*Cox*W/L; W and L do not scale it again
        let analytic = beta / 2.0 * (op.vgs - 1.0).powi(2) * (1.0 + 0.01 * op.vds);
        assert!((id - analytic).abs() < 1e-6, "Id = {id}, model {analytic}");
        assert!(
            op.vds > 0.0 && op.vgs > 1.0,
            "must be in the active region: {op:?}"
        );
    }

    #[test]
    fn mosfet_transient_charges_the_gate_capacitance() {
        // A 1 nF gate-source capacitance driven by a 1 V step: tau = C*RD.
        let mut s = netlist_schematic(
            "VDD vdd 0 DC 2\nVG g 0 DC 0 WAVE PULSE 0 1 0 1n 1n 1 2\nRD vdd d 10k\nM1 d g 0 0 NM\n.model NM NMOS(level=1 VTO=0.5 KP=1e-2 W=100u L=1u CGS=1n CGD=0 CGB=0)\n",
        );
        let r = solve_transient(&s, 1e-8, 5e-6).unwrap();
        let g = s.net_index("g");
        let last = r.node_voltages.last().unwrap()[g];
        assert!(
            (last - 1.0).abs() < 1e-3,
            "gate should reach the drive level: {last}"
        );
        assert!(
            r.node_voltages
                .iter()
                .all(|v| v.iter().all(|x| x.is_finite())),
            "non-finite transient sample"
        );
    }

    #[test]
    fn mosfet_rejects_bad_model_numbers() {
        let s = netlist_schematic(
            "VDD vdd 0 DC 5\nVG g 0 DC 2\nM1 d g 0 0 NM\nRD d 0 1k\n.model NM NMOS(level=1 VTO=1 KP=2e-5 W=0 L=1u)\n",
        );
        assert!(solve_dc(&s).unwrap_err().contains("W > 0"));
    }

    #[test]
    fn preflight_rejects_non_physical_models() {
        let bad_is = netlist_schematic("V1 a 0 DC 1\nD1 a 0 IS=-1e-12\n");
        assert!(solve_dc(&bad_is).unwrap_err().contains("IS > 0"));
        let bad_bf = netlist_schematic("V1 c 0 DC 5\nR1 c b 1k\nQ1 c b 0 M\n.model M NPN(BF=0)\n");
        assert!(solve_dc(&bad_bf).unwrap_err().contains("BF"));
        let neg_r = netlist_schematic("V1 a 0 DC 1\nR1 a 0 -1k\n");
        assert!(
            solve_dc(&neg_r)
                .unwrap_err()
                .contains("negative resistance")
        );
    }

    #[test]
    fn dc_only_source_does_not_drive_the_ac_sweep() {
        // SPICE: a source without an AC specification has zero AC magnitude. It
        // used to default to 1 V and silently drove every sweep.
        let mut s = netlist_schematic("V1 in 0 DC 5\nR1 in out 1k\nC1 out 0 1u\n");
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        let ac = solve_ac(&s, 1e3, &dc).unwrap();
        assert!(
            ac.node_voltages[out].mag() < 1e-9,
            "AC = {:?}",
            ac.node_voltages[out]
        );
    }

    #[test]
    fn dependent_source_output_nodes_are_validated() {
        let mut s = Schematic::new();
        let a = s.net_index("a");
        s.add(Component::Vcvs {
            name: "E1".into(),
            n1: a,
            n2: 99,
            c1: a,
            c2: 0,
            gain: 2.0,
        });
        let err = solve_dc(&s).unwrap_err();
        assert!(err.contains("99"), "{err}");
    }

    #[test]
    fn pnp_junction_capacitance_rolls_off_the_ac_gain() {
        // Small-signal PNP stage: a correct Cje can only reduce the gain as
        // frequency rises. A polarity-signed companion (negative conductance)
        // would raise it instead.
        let deck = |cje: &str| {
            format!(
                "VEE e 0 DC -5\nVCC vcc 0 DC 0\nVBB bb 0 DC -4.4\nRB bb b 100k\n\
VSIG sig 0 DC -4.4 AC 1\nRS sig b 10k\nRC vcc c 1k\nQ1 c b e P\n\
.model P PNP(IS=1e-14 BF=150 CJE={cje} CJC=0)\n"
            )
        };
        let gain = |deck: &str, f: f64| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let c = s.net_index("c");
            solve_ac(&s, f, &dc).unwrap().node_voltages[c].mag()
        };
        let mid = gain(&deck("0"), 1e3);
        let mut s = netlist_schematic(&deck("1n"));
        let dc = solve_dc(&s).unwrap();
        let c = s.net_index("c");
        let rolled = solve_ac(&s, 1e6, &dc).unwrap().node_voltages[c].mag();
        assert!(mid > 0.01, "mid-band gain = {mid}");
        assert!(
            rolled < mid / 2.0,
            "Cje must roll the gain off: {rolled} vs {mid}"
        );
    }

    #[test]
    fn empty_or_broken_schematic_is_an_error_not_a_panic() {
        assert!(solve_dc(&Schematic::default()).is_err());
        let mut s = Schematic::new();
        let a = s.net_index("a");
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: a,
            n2: 99,
            ohms: 1000.0,
        });
        assert!(solve_dc(&s).is_err());
    }

    #[test]
    fn transient_last_sample_lands_on_tstop() {
        let s = netlist_schematic(
            "V1 in 0 DC 0 WAVE PULSE 0 1 0 1u 1u 10u 20u\nR1 in out 1k\nC1 out 0 1u\n",
        );
        let r = solve_transient(&s, 3e-4, 1e-3).unwrap();
        let last = *r.t.last().unwrap();
        assert!((last - 1e-3).abs() < 1e-12, "last t = {last}");
        // An integral ratio keeps the requested step exactly.
        let r2 = solve_transient(&s, 1e-6, 1e-3).unwrap();
        assert!((r2.t[1] - 1e-6).abs() < 1e-15, "first step = {}", r2.t[1]);
    }

    #[test]
    fn behavioural_branch_current_matches_cccs_in_dc_and_ac() {
        let mut b = netlist_schematic(
            "V1 in 0 DC 1 AC 1\nR1 in m 1k\nV2 m 0 DC 0\nB1 out 0 I = 0.001*I(V2)\nR3 out 0 1k\n",
        );
        let mut f = netlist_schematic(
            "V1 in 0 DC 1 AC 1\nR1 in m 1k\nV2 m 0 DC 0\nF1 out 0 V2 0.001\nR3 out 0 1k\n",
        );
        let (d1, d2) = (solve_dc(&b).unwrap(), solve_dc(&f).unwrap());
        let (o1, o2) = (b.net_index("out"), f.net_index("out"));
        assert!(
            (d1.node_voltages[o1] - d2.node_voltages[o2]).abs() < 1e-12,
            "DC differs"
        );
        assert!(
            (d1.node_voltages[o1] + 0.001).abs() < 1e-6,
            "got {}",
            d1.node_voltages[o1]
        );
        let (a1, a2) = (
            solve_ac(&b, 1000.0, &d1).unwrap(),
            solve_ac(&f, 1000.0, &d2).unwrap(),
        );
        assert!(
            (a1.node_voltages[o1].re - a2.node_voltages[o2].re).abs() < 1e-12,
            "AC differs"
        );
    }

    #[test]
    fn zero_ohm_is_a_short_in_ac_and_transient_too() {
        let mut s = netlist_schematic("V1 in 0 DC 5 AC 1\nR1 in out 0\nC1 out 0 1u\n");
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        let ac = solve_ac(&s, 1000.0, &dc).unwrap();
        assert!(ac.node_voltages[out].re.is_finite());
        assert!(
            (ac.node_voltages[out].re - 1.0).abs() < 0.01,
            "0 ohm is a short in AC: {:?}",
            ac.node_voltages[out]
        );
        let tr = solve_transient(&s, 1e-4, 1e-3).unwrap();
        assert!(
            tr.node_voltages[0].iter().all(|v| v.is_finite()),
            "t=0 must be finite: {:?}",
            tr.node_voltages[0]
        );
    }

    #[test]
    fn pnp_saturation_solves_instead_of_failing() {
        // Emitter at -10, base at -10.7 (Vbe = -0.7), collector loaded from the
        // emitter rail: a saturated PNP ends up just below the emitter.
        let mut s = netlist_schematic(
            "VEE vee 0 DC -10\nVBB vb 0 DC -10.7\nRC vee c 100\nQ1 c vb vee QP\n.model QP PNP(IS=1e-14 BF=100 BR=2)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let c = s.net_index("c");
        let vee = s.net_index("vee");
        let vce = dc.node_voltages[c] - dc.node_voltages[vee];
        assert!((-0.05..0.05).contains(&vce), "saturated PNP Vce = {vce} V");
    }

    #[test]
    fn behavioural_branch_gradient_includes_dependent_sources() {
        let mut b = netlist_schematic(
            "V1 in 0 DC 0 AC 1\nE1 mid 0 in 0 2\nB1 out 0 I = I(E1)\nR1 out 0 1k\nR2 mid 0 1k\n",
        );
        let mut f = netlist_schematic(
            "V1 in 0 DC 0 AC 1\nE1 mid 0 in 0 2\nF1 out 0 E1 1\nR1 out 0 1k\nR2 mid 0 1k\n",
        );
        let (d1, d2) = (solve_dc(&b).unwrap(), solve_dc(&f).unwrap());
        let (a1, a2) = (
            solve_ac(&b, 1000.0, &d1).unwrap(),
            solve_ac(&f, 1000.0, &d2).unwrap(),
        );
        let (o1, o2) = (b.net_index("out"), f.net_index("out"));
        let bv = a1.node_voltages[o1];
        let fv = a2.node_voltages[o2];
        assert!(
            (bv.re - fv.re).abs() < 1e-9 && (bv.im - fv.im).abs() < 1e-9,
            "B {bv:?} vs F {fv:?}"
        );
    }

    #[test]
    fn transient_starts_at_the_operating_point_unless_uic() {
        // A powered RC must not open with a step response: the first sample is
        // the DC state. `uic` keeps the rest state for a switch-on.
        let deck = "V1 in 0 DC 5\nR1 in out 1k\nC1 out 0 10u\n";
        let mut s = netlist_schematic(deck);
        let out = s.net_index("out");
        let op = solve_transient(&s, 1e-3, 1e-2).unwrap();
        assert!(
            (op.node_voltages[0][out] - 5.0).abs() < 1e-6,
            "t=0 sample must be the operating point: {}",
            op.node_voltages[0][out]
        );
        assert!((op.node_voltages.last().unwrap()[out] - 5.0).abs() < 1e-6);
        let rest = solve_transient_uic(&s, 1e-3, 1e-2).unwrap();
        assert!(
            rest.node_voltages[0][out].abs() < 1e-9,
            "uic must start at rest"
        );
        assert!((rest.node_voltages[1][out] - 0.454545454545).abs() < 1e-6);
    }

    #[test]
    fn transient_first_sample_is_the_operating_point_with_devices() {
        // The initial-condition solve opens the junctions, so a nonlinear
        // circuit must report the real operating point at t = 0, not the
        // rest-state approximation.
        let deck = "VCC cc 0 DC 5\nVBB bb 0 DC 0.8\nRB bb b 4.7k\nRC cc c 470\n\
Q1 c b 0 N\n.model N NPN(IS=1e-14 BF=200)\n";
        let mut s = netlist_schematic(deck);
        let dc = solve_dc(&s).unwrap();
        let (b, c) = (s.net_index("b"), s.net_index("c"));
        let tr = solve_transient(&s, 1e-7, 1e-6).unwrap();
        assert!(
            (tr.node_voltages[0][b] - dc.node_voltages[b]).abs() < 1e-9
                && (tr.node_voltages[0][c] - dc.node_voltages[c]).abs() < 1e-9,
            "t=0 ({}, {}) must equal the operating point ({}, {})",
            tr.node_voltages[0][b],
            tr.node_voltages[0][c],
            dc.node_voltages[b],
            dc.node_voltages[c]
        );
        let m1 = "VDD vdd 0 DC 5\nVG g 0 DC 3\nRL vdd d 10k\nM1 d g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=1e-4 W=10u L=1u)\n";
        let mut s2 = netlist_schematic(m1);
        let dc2 = solve_dc(&s2).unwrap();
        let d = s2.net_index("d");
        let tr2 = solve_transient(&s2, 1e-7, 1e-6).unwrap();
        assert!((tr2.node_voltages[0][d] - dc2.node_voltages[d]).abs() < 1e-9);
    }

    #[test]
    fn bjt_transit_charge_rolls_off_the_ac_gain() {
        // The diffusion charge is a bias-dependent capacitance TF*gm/BF, so it
        // must show up in AC as a roll-off that grows with TF.
        let deck = |tf: &str| {
            format!(
                "VCC cc 0 DC 5\nVBB bb 0 DC 0.7 AC 1\nRB bb b 10k\nRC cc c 2.2k\n\
Q1 c b 0 N\n.model N NPN(IS=1e-14 BF=200 TF={tf})\n"
            )
        };
        let gain = |deck: &str, f: f64| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let c = s.net_index("c");
            solve_ac(&s, f, &dc).unwrap().node_voltages[c].mag()
        };
        let mid = gain(&deck("0"), 1e3);
        let flat = gain(&deck("0"), 3e7);
        let rolled = gain(&deck("10n"), 3e7);
        assert!(
            (flat - mid).abs() < 1e-6,
            "no charge, no roll-off: {flat} vs {mid}"
        );
        assert!(
            rolled < flat * 0.8,
            "TF must roll the gain off: {rolled} vs {flat}"
        );
    }

    #[test]
    fn bjt_transit_charge_delays_the_turn_off() {
        // Base charge left in the junctions keeps the transistor on for a while
        // after the drive is removed; with TF = 0 the base collapses at once.
        let deck = |tf: &str| {
            format!(
                "VCC cc 0 DC 5\nVBB bb 0 DC 0 WAVE PULSE 0.8 0 1u 10n 10n 5u 20u\n\
RB bb b 1k\nRC cc c 470\nQ1 c b 0 N\n.model N NPN(IS=1e-14 BF=200 TF={tf})\n"
            )
        };
        let base_after_fall = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let r = solve_transient(&s, 2e-8, 3e-6).unwrap();
            assert!(
                r.node_voltages
                    .iter()
                    .all(|v| v.iter().all(|x| x.is_finite())),
                "non-finite transient sample"
            );
            let b = s.net_index("b");
            r.node_voltages[52][b]
        };
        let without = base_after_fall(&deck("0"));
        let with = base_after_fall(&deck("1u"));
        assert!(with > 0.3, "stored charge must hold the base up: {with}");
        assert!(
            with > without * 2.0,
            "TF must delay the turn-off: {with} vs {without}"
        );
    }

    #[test]
    fn bjt_emitter_resistance_reduces_the_bias_current() {
        // Vbe = V_bias - Ic*(RE_ext + RE_model) and Vbe = Vt*ln(Ic/Is) must hold
        // together, so the parasitic can only lower the current.
        let deck = |re: &str| {
            format!(
                "VCC cc 0 DC 5\nVB b 0 DC 0.6\nRC cc c 2.2k\nRE e 0 10\n\
Q1 c b e N\n.model N NPN(IS=1e-14 BF=200 RE={re})\n"
            )
        };
        let current = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let c = s.net_index("c");
            (5.0 - dc.node_voltages[c]) / 2200.0
        };
        let plain = current(&deck("0"));
        let with_re = current(&deck("100"));
        assert!(
            with_re < plain * 0.9,
            "RE must lower Ic: {with_re} vs {plain}"
        );
        let vbe = 0.6 - with_re * 110.0;
        let analytic = VT * (with_re / 1e-14).ln();
        assert!(
            (vbe - analytic).abs() < 1e-3 * analytic,
            "Vbe = {vbe}, analytic {analytic}"
        );
    }

    #[test]
    fn bjt_base_resistance_limits_the_base_drive() {
        // The base current has to cross RB + RB_ext, so Ic = BF*(0.7-Vbe)/11k.
        let deck = |rb: &str| {
            format!(
                "VCC cc 0 DC 5\nVBB bb 0 DC 0.7\nRB bb b 10k\nRC cc c 2.2k\n\
Q1 c b 0 N\n.model N NPN(IS=1e-14 BF=200 RB={rb})\n"
            )
        };
        let bias = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let c = s.net_index("c");
            (5.0 - dc.node_voltages[c]) / 2200.0
        };
        let plain = bias(&deck("0"));
        let with_rb = bias(&deck("1k"));
        assert!(with_rb < plain, "RB must lower Ic: {with_rb} vs {plain}");
        let ib = with_rb / 200.0;
        let vbe = 0.7 - ib * 11_000.0;
        let analytic = VT * (with_rb / 1e-14).ln();
        assert!(
            (vbe - analytic).abs() < 1e-3 * analytic,
            "Vbe = {vbe}, analytic {analytic}"
        );
    }

    #[test]
    fn bjt_collector_resistance_drops_the_intrinsic_collector() {
        let mut s = netlist_schematic(
            "VCC cc 0 DC 5\nVB b 0 DC 0.6\nRL cc c 2.2k\nQ1 c b 0 N\n\
.model N NPN(IS=1e-14 BF=200 RC=470)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let (c, ci) = (s.net_index("c"), s.net_index("__int_q1c"));
        let ic = (5.0 - dc.node_voltages[c]) / 2200.0;
        let drop = dc.node_voltages[c] - dc.node_voltages[ci];
        assert!(
            (drop - ic * 470.0).abs() < 1e-6,
            "drop = {drop}, Ic*RC = {}",
            ic * 470.0
        );
    }

    #[test]
    fn bjt_early_effect_raises_the_output_resistance() {
        // Same bias, VAF = 0 vs VAF = 100 V: Ic grows with Vce (Early effect).
        let mut s = netlist_schematic(
            "VCC cc 0 DC 10\nVBB bb 0 DC 0.8\nRB bb b 470k\nRC cc c 10k\nQ1 c b 0 Q\n.model Q NPN(IS=1e-14 BF=200 VAF=100)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let (c, b) = (s.net_index("c"), s.net_index("b"));
        let vce_early = dc.node_voltages[c] - dc.node_voltages[b];
        let ic_early = (10.0 - dc.node_voltages[c]) / 10_000.0;

        let s2 = netlist_schematic(
            "VCC cc 0 DC 10\nVBB bb 0 DC 0.8\nRB bb b 470k\nRC cc c 10k\nQ1 c b 0 Q\n.model Q NPN(IS=1e-14 BF=200)\n",
        );
        let dc2 = solve_dc(&s2).unwrap();
        let ic_plain = (10.0 - dc2.node_voltages[c]) / 10_000.0;
        assert!(vce_early > 1.0, "Vce = {vce_early}");
        assert!(
            ic_early > ic_plain,
            "Early must raise Ic: {} vs {}",
            ic_early,
            ic_plain
        );
    }

    #[test]
    fn bjt_leakage_moves_the_base_under_reverse_bias() {
        // ISE with NF=2: reverse bias the base-emitter junction, so the leakage
        // pulls the base towards the emitter by ISE*RB.
        let base_of = |card: &str| {
            let mut s = netlist_schematic(&format!(
                "VCC c 0 DC 5\nVBB bb 0 DC -5\nRB bb b 100k\nQ1 c b 0 QL\n.model QL NPN({card})\n"
            ));
            let dc = solve_dc(&s).unwrap();
            dc.node_voltages[s.net_index("b")]
        };
        let clean = base_of("IS=1e-14 BF=100");
        let leaky = base_of("IS=1e-14 BF=100 ISE=1e-9 NF=2");
        // Without a leakage parameter the base still sees IS*RB of reverse
        // transport current, i.e. 1e-9 V here, so the tolerance is not exact.
        assert!(
            (clean + 5.0).abs() < 1e-7,
            "no leakage means no shift: {clean}"
        );
        // ISE flows out of the base, so the node rises by ISE*RB = 1e-4 V.
        let want = -5.0 + 1e-9 * 100_000.0;
        assert!((leaky - want).abs() < 1e-6, "V(b) = {leaky}, want {want}");
    }

    fn card_of(npn: bool) -> BjtParams {
        BjtParams {
            npn,
            is: 1e-14,
            bf: 180.0,
            br: 2.0,
            vaf: 0.0,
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

    /// WC-01 T-08: `bjt_currents` against SPICE3f5 `bjtload.c`, as numbers.
    ///
    /// This used to be a *transcription* — the same expressions in the same
    /// order as the implementation, which is why the `4` in the base-charge
    /// root (`qb = q1*(1 + sqrt(1 + 4*q2))/2`) was protected by nothing at all:
    /// the audit's probe V06 changed `4.0` to `3.0` in **both** copies and the
    /// suite stayed green. A mirror cannot catch a shared misreading, and a
    /// constant that appears in the implementation and its own restatement is
    /// only pinned by the restatement agreeing with itself.
    ///
    /// So the reference here is a table of values, produced from the C source
    /// with the formulas written out in the comment below and *no* shared code:
    ///
    /// ```text
    /// cbe  = IS  * (exp(Vbe/(NF*Vt)) - 1)      cbc  = IS  * (exp(Vbc/(NR*Vt)) - 1)
    /// cben = ISE * (exp(Vbe/(NE*Vt)) - 1)      cbcn = ISC * (exp(Vbc/(NC*Vt)) - 1)
    /// q1   = 1 + (Vbe - Vbc)/VAF              (1 when VAF = 0)
    /// q2   = cbe/IKF + cbc/IKR                 (only the terms the card sets)
    /// qb   = q1 when neither IKF nor IKR is set, else q1*(1 + sqrt(1 + 4*q2))/2
    /// cbe /= qb ; cbc /= qb                    <- transport pair only
    /// Ic   = cbe - cbc - cbc/BR - cbcn
    /// Ib   = cbe/BF + cbc/BR + cben + cbcn
    /// ```
    ///
    /// The table is a regression guard, so a deliberate change to the model has
    /// to be entered here deliberately — with the formula above to check it
    /// against.
    #[test]
    fn bjt_leakage_and_injection_match_the_spice3f5_formulas() {
        let cards = [
            card_of(true),
            BjtParams {
                ise: 5e-13,
                isc: 2e-14,
                ..card_of(true)
            },
            BjtParams {
                ikf: 1e-3,
                ..card_of(true)
            },
            BjtParams {
                ikr: 2e-4,
                ..card_of(true)
            },
            BjtParams {
                ikf: 1e-4,
                ikr: 5e-5,
                ise: 1e-12,
                isc: 1e-12,
                nf: 1.3,
                nr: 1.1,
                ne: 2.1,
                nc: 1.4,
                vaf: 60.0,
                ..card_of(true)
            },
        ];
        // (Vbe, Vbc, Ic, Ib) per card, at the bias points where the leakage
        // terms, the base-charge roll-off and the Early term all matter.
        let table: [[(f64, f64, f64, f64); 6]; 5] = [
            [
                // base card IS=1e-14 BF=180 BR=2
                (0.0, 0.0, 0.0, 0.0),
                (0.2, -2.0, 2.2919587607210628e-11, 1.2224770892894793e-13),
                (0.5, -0.3, 2.5135070925490663e-06, 1.3963923208652265e-08),
                (0.7, 0.0, 0.005759597835889073, 3.1997765754939295e-05),
                (0.85, 0.3, 1.9075511568987935, 0.010597506984802595),
                (1.0, 0.6, 631.7716074367083, 3.509903425966456),
            ],
            [
                // leakage card +ISE=5e-13 ISC=2e-14
                (0.0, 0.0, 0.0, 0.0),
                (0.2, -2.0, 2.293958760721063e-11, 8.650723521161947e-11),
                (0.5, -0.3, 2.513507112488679e-06, 2.1310259823243412e-07),
                (0.7, 0.0, 0.005759597835889073, 6.661014375411851e-05),
                (0.85, 0.3, 1.9075511568921897, 0.01225437330013897),
                (1.0, 0.6, 631.7716074345145, 3.589216266101079),
            ],
            [
                // IKF=1e-3 card
                (0.0, 0.0, 0.0, 0.0),
                (0.2, -2.0, 2.291958708224695e-11, 1.222477061289147e-13),
                (0.5, -0.3, 2.5072209357658378e-06, 1.3929000128125155e-08),
                (0.7, 0.0, 0.0019514481099727715, 1.084137838873762e-05),
                (0.85, 0.3, 0.04317838315792719, 0.0002398799190541937),
                (1.0, 0.6, 0.7943406615066829, 0.004413080575935945),
            ],
            [
                // IKR=2e-4 card
                (0.0, 0.0, 0.0, 0.0),
                (0.2, -2.0, 2.2919587608356606e-11, 1.2224770893506033e-13),
                (0.5, -0.3, 2.5135070926747406e-06, 1.3963923209350457e-08),
                (0.7, 0.0, 0.005759597835889073, 3.1997765754939295e-05),
                (0.85, 0.3, 1.9075406951197442, 0.010597448863804818),
                (1.0, 0.6, 444.0276268892388, 2.466863136134882),
            ],
            [
                // every extra at once: IKF=1e-4 IKR=5e-5 ISE=ISC=1e-12 NF=1.3 NR=1.1 NE=2.1 NC=1.4 VAF=60
                (0.0, 0.0, 0.0, 0.0),
                (0.2, -2.0, 4.712163199953207e-12, 3.7831327878311726e-11),
                (0.5, -0.3, 2.8568745762985515e-08, 1.0159776773482521e-08),
                (0.7, 0.0, 9.990830638664297e-06, 4.5378200458603446e-07),
                (0.85, 0.3, 0.0002623935988234497, 7.774665975126702e-06),
                (1.0, 0.6, 0.002810207027775979, 0.00013186946448109324),
            ],
        ];
        for (card, rows) in cards.iter().zip(&table) {
            for &(vbe, vbc, ic, ib) in rows {
                let e = bjt_eval(*card, vbe, vbc);
                let tol = 1e-12 * (1.0 + ic.abs().max(ib.abs()));
                assert!(
                    (e.ic - ic).abs() <= tol,
                    "Ic: engine {} vs the table {ic} (ikf={} ikr={} ise={} at {vbe}/{vbc})",
                    e.ic,
                    card.ikf,
                    card.ikr,
                    card.ise
                );
                assert!(
                    (e.ib - ib).abs() <= tol,
                    "Ib: engine {} vs the table {ib} (ikf={} ikr={} ise={} at {vbe}/{vbc})",
                    e.ib,
                    card.ikf,
                    card.ikr,
                    card.ise
                );
            }
        }
    }

    /// WC-01 T-08, the part a table cannot do on its own: what the `4` in the
    /// base-charge root *means*. It is not a free constant — it is what makes
    /// the high-level-injection roll-off **tangent to the ideal curve** at the
    /// origin. With `qb = (1 + sqrt(1 + 4*q2))/2` and `q2 = cbe/IKF`,
    ///
    /// ```text
    /// Ic = cbe/qb  =>  1 - Ic/cbe = 1 - 2/(1 + sqrt(1 + 4*q2)) = q2 - q2^2 + ...
    /// ```
    ///
    /// so the first-order departure from "no IKF at all" is `cbe/IKF`, with a
    /// slope of exactly 1. Any other constant changes that slope — `3.0` gives
    /// 0.75 — which is a statement about the model's *derivative*, not about a
    /// formula restated once more.
    ///
    /// The reference is a difference of two engine runs (the same card with and
    /// without `IKF`) because that cancels the `BR` leakage exactly instead of
    /// leaving a `-1e-14` in the middle of a `1e-8` comparison; the quantity
    /// asserted is still the model's own slope.
    #[test]
    fn the_base_charge_rolloff_is_tangent_to_the_ideal_curve() {
        let (is, ikf) = (1e-14, 1e-3);
        let knee = BjtParams {
            ikf,
            ..card_of(true)
        };
        let flat = BjtParams {
            ikf: 0.0,
            ..card_of(true)
        };
        for q2 in [1e-3, 1e-4, 1e-5, 1e-6] {
            // The bias that puts exactly `q2` of the drive into the knee:
            // cbe = IS*(exp(Vbe/Vt) - 1) = q2*IKF.
            let vbe = VT * (1.0 + q2 * ikf / is).ln();
            let cbe = is * ((vbe / VT).exp() - 1.0);
            let with_knee = bjt_eval(knee, vbe, -2.0).ic;
            let without = bjt_eval(flat, vbe, -2.0).ic;
            let slope = (without - with_knee) / cbe / q2;
            assert!(
                (slope - 1.0).abs() < 0.01,
                "q2 = {q2:e}: (Ic(flat) - Ic(knee))/(cbe*q2) = {slope:.12}, want 1 within \
                 1% (the knee must leave the ideal curve with slope 1)"
            );
            // And the sanity the slope is built on: with no IKF the card *is*
            // the ideal exponential plus the reverse transport current of the
            // collector junction, which at `Vbc = -2 V` is `IS*(1 + 1/BR)` —
            // the same `BR` leakage the table above pins.
            let ideal = cbe + is * (1.0 + 1.0 / knee.br);
            assert!(
                (without - ideal).abs() < 1e-12 * cbe,
                "q2 = {q2:e}: without IKF, Ic = {without} must be {ideal}"
            );
        }
    }

    #[test]
    fn mosfet_bulk_junctions_carry_their_spice_diode_current() {
        // SPICE's body junction is a diode with the card's IS and a *thermal*
        // voltage: IS*(exp(v/vt) - 1), not IS*(exp(v/PB) - 1). PB is the
        // reverse-bias knee the body effect uses, and using it here made a
        // forward-biased bulk conduct about 10^8 times too much.
        let junction = |is: f64, v: f64| is * ((v / VT).exp().min(1e30) - 1.0);
        // The bulk sits 0.4 V above both terminals, so both junctions are forward
        // biased and the two 1 kOhm resistors each see one junction's current. The
        // gate is held below the threshold, so the channel itself is off.
        let mut s = netlist_schematic(
            "VB b 0 DC 0.4\nVG g 0 DC 0\nRD d 0 1k\nRS s 0 1k\nM1 d g s b NM\n\
             .model NM NMOS(LEVEL=1 VTH=5 KP=1e-3 W=1 L=1 IS=1e-14)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let vb = dc.node_voltages[s.net_index("b")];
        let vd = dc.node_voltages[s.net_index("d")];
        let vs = dc.node_voltages[s.net_index("s")];
        // Both terminals are pulled up by a current that leaves the bulk: 5.25e-5 V
        // across 1 kOhm is 5.25e-8 A, which is one junction at 0.4 V.
        for (v, which) in [(vd, "drain"), (vs, "source")] {
            assert!(
                (v - junction(1e-14, vb - v) * 1000.0).abs() < 1e-9,
                "{which} junction: {v} V vs {} V",
                junction(1e-14, vb - v) * 1000.0
            );
        }
        // A reverse-biased bulk passes exactly the saturation current, in the
        // direction that pulls its own terminal: the resistor sees -IS*R.
        let mut s2 = netlist_schematic(
            "VB b 0 DC -0.4\nVG g 0 DC 0\nRD d 0 1k\nM1 d g 0 b NM\n\
             .model NM NMOS(LEVEL=1 VTH=5 KP=1e-3 W=1 L=1 IS=1e-14)\n",
        );
        let dc2 = solve_dc(&s2).unwrap();
        let drain = dc2.node_voltages[s2.net_index("d")];
        assert!(
            (drain + 1e-14 * 1000.0).abs() < 1e-13,
            "a reverse bulk must pass exactly -IS: {drain} V"
        );
    }

    #[test]
    fn mosfet_bulk_capacitance_moves_charge_during_a_step() {
        // A step on the drain with the bulk hanging off a resistor must swing
        // the bulk when CBD exists, and leave it flat when it does not. The time
        // constant is RB*CBD = 1e3*1e-7 = 100 us, so the step is slow compared
        // with the sample interval.
        let peak_bulk_voltage = |extra: &str| {
            let deck = format!(
                "VDD d 0 DC 0 WAVE PULSE 0 1 0 1u 1u 20m 20m\nRB b 0 1k\nVG g 0 DC 0\nM1 d g 0 b NM\n.model NM NMOS(LEVEL=1 VTH=2 KP=1e-3 W=10u L=1u IS=1e-6 PB=0.8 {extra})\n"
            );
            let mut s = netlist_schematic(&deck);
            let b = s.net_index("b");
            let r = solve_transient(&s, 1e-5, 5e-4).unwrap();
            r.node_voltages
                .iter()
                .map(|v| v[b].abs())
                .fold(0.0_f64, f64::max)
        };
        let with = peak_bulk_voltage("CBD=1e-7");
        let without = peak_bulk_voltage("");
        assert!(with > 0.2, "CBD must move the bulk: peak {with} V");
        assert!(
            without < 0.01,
            "without CBD the bulk only sees the leakage: {without} V"
        );
        // The source junction is the same capacitor on the other side of the
        // channel, so stepping the *source* has to move the bulk just as much.
        let peak_bulk_from_source = |extra: &str| {
            let deck = format!(
                "VSRC s 0 DC 0 WAVE PULSE 0 1 0 1u 1u 20m 20m\nRB b 0 1k\n\
                 RS s 0 1k\nRD d 0 1k\nVG g 0 DC 0\nM1 d g s b NM\n\
                 .model NM NMOS(LEVEL=1 VTH=2 KP=1e-3 W=10u L=1u IS=1e-6 PB=0.8 {extra})\n"
            );
            let mut s = netlist_schematic(&deck);
            let b = s.net_index("b");
            let r = solve_transient(&s, 1e-5, 5e-4).unwrap();
            r.node_voltages
                .iter()
                .map(|v| v[b].abs())
                .fold(0.0_f64, f64::max)
        };
        let cbs = peak_bulk_from_source("CBS=1e-7");
        assert!(cbs > 0.2, "CBS must move the bulk: peak {cbs} V");
        let neither = peak_bulk_from_source("");
        assert!(
            neither < 0.01,
            "without CBS the bulk only sees the leakage: {neither} V"
        );
    }

    #[test]
    fn mosfet_bulk_junctions_are_in_the_ac_answer() {
        // With the channel off, the only path from the driven terminal to the bulk
        // is the junction capacitance, so the bulk voltage is a plain RC divider:
        // |V(b)| = x/sqrt(1+x^2) with x = w*RB*C, a little under 90 degrees. Each
        // junction needs its own deck, because the *other* terminal is grounded
        // and a capacitor to ground cannot move the bulk it is attached to.
        let bulk = |driven: &str, extra: &str| {
            let deck = if driven == "d" {
                format!(
                    "V1 d 0 DC 0 AC 1\nRB b 0 1k\nVG g 0 DC 2\nM1 d g 0 b NM\n\
                     .model NM NMOS(LEVEL=1 VTH=2 KP=1e-3 W=10u L=1u IS=1e-12 {extra})\n"
                )
            } else {
                format!(
                    "V1 s 0 DC 0 AC 1\nRB b 0 1k\nVD d 0 DC 0\nRD d 0 1k\n\
                     VG g 0 DC 2\nM1 d g s b NM\n\
                     .model NM NMOS(LEVEL=1 VTH=2 KP=1e-3 W=10u L=1u IS=1e-12 {extra})\n"
                )
            };
            let mut s = netlist_schematic(&deck);
            let (b, t) = (s.net_index("b"), s.net_index(driven));
            let dc = solve_dc(&s).unwrap();
            let r = solve_ac(&s, 1000.0, &dc).unwrap();
            (
                r.node_voltages[b].mag(),
                r.node_voltages[b].phase().to_degrees(),
                r.node_voltages[t].mag(),
            )
        };
        let x = 2.0 * std::f64::consts::PI * 1000.0 * 1e3 * 1e-9;
        let want = x / (1.0 + x * x).sqrt();
        for (driven, extra, what) in [("d", "CBD=1n", "CBD"), ("s", "CBS=1n", "CBS")] {
            let (mag, phase, driven_mag) = bulk(driven, extra);
            assert!(
                (mag - want).abs() < want * 1e-6,
                "{what}: |V(b)| = {mag}, expected {want}"
            );
            assert!(
                (phase - (90.0 - x.atan().to_degrees())).abs() < 1e-3,
                "{what}: phase = {phase} deg, expected just under 90"
            );
            assert!(
                (driven_mag - 1.0).abs() < 1e-9,
                "{what}: the driven terminal must keep 1 V, got {driven_mag}"
            );
        }
        // Without a junction capacitance the bulk is simply not driven.
        let (none, phase, _) = bulk("d", "");
        assert!(none < 1e-12, "no junction cap means no bulk drive: {none}");
        // A zero phasor has no phase at all, which is the honest answer here.
        assert!(
            phase.is_nan() || phase.abs() < 1e-9,
            "an undriven bulk has no phase: {phase} deg"
        );
    }

    #[test]
    fn a_node_without_a_dc_path_is_an_error_not_an_invented_voltage() {
        // A current source with nothing to return through used to come back as a
        // plausible-looking -1e13 V: the GMIN retry invented a conductance where
        // the circuit had none, and every downstream report agreed with it.
        let s = netlist_schematic("I1 out 0 DC 1m\n");
        let err = solve_dc(&s).unwrap_err();
        assert!(
            err.contains("no DC path to ground") && err.contains("out"),
            "the error must name the net: {err}"
        );
        // A node held only by a very high resistance is a real connection, not a
        // missing one, and still solves.
        let mut ok = netlist_schematic("I1 out 0 DC 1m\nR1 out 0 1G\n");
        let dc = solve_dc(&ok).unwrap();
        let v = dc.node_voltages[ok.net_index("out")];
        assert!(
            (v + 1e6).abs() < 1.0,
            "1 mA into 1 GOhm is -1 MV, not an error: {v} V"
        );
    }

    #[test]
    fn the_level_1_conductances_are_spices_own_formulas() {
        // A finite difference of the model against *itself* only proves
        // self-consistency: a wrong formula is perfectly consistent with its own
        // derivative. These are the expressions SPICE's mos1load.c evaluates,
        // written out here a second time, in the parameters where they are most
        // sensitive (lambda = 0.2, gamma = 0.5, a device deep in the linear
        // region). Two defects lived exactly there.
        let p = MosfetParams {
            nmos: true,
            beta: 1e-3,
            lambda: 0.2,
            gamma: 0.5,
            phi: 0.6,
            vto: 0.5,
        };
        let (kp, lam, gam, phi, vto) = (p.beta, p.lambda, p.gamma, p.phi, p.vto);
        // SPICE's sarg, written out again: the square root below zero, the
        // linearised continuation above it, clamped at zero. Nothing here is
        // copied from the implementation on purpose — this is the reference.
        let sarg = |vbs: f64| {
            if vbs > 0.0 {
                (phi.sqrt() - vbs / (2.0 * phi.sqrt())).max(0.0)
            } else {
                (phi - vbs).max(0.0).sqrt()
            }
        };
        for (vgs, vds, vbs) in [
            (9.0_f64, 8.0_f64, -1.0_f64), // linear, deep
            (2.0, 0.2, 0.0),              // linear, bulk at the source
            (3.0, 5.0, -2.0),             // saturation with a reverse bulk
            (4.0, 1.0, 0.3),              // forward bulk: the shift must survive
            (4.0, 1.0, 3.0),              // deep accumulation, past SPICE's sarg floor
            (4.0, -2.0, -1.5),            // reversed, with a bulk term to collect
        ] {
            // A device whose netlist "drain" is the lower terminal runs backwards,
            // so SPICE evaluates it on the swapped triple and the reported current
            // comes back with the opposite sign.
            let rev = vds < 0.0;
            let (vg, vd, vb) = if rev {
                (vgs - vds, -vds, vbs - vds)
            } else {
                (vgs, vds, vbs)
            };
            let vov = vg - (vto + gam * (sarg(vb) - phi.sqrt()));
            let (id, gm, gds, gmb) = mosfet_eval(p, vgs, vds, vbs);
            let (vds, vbs) = (vd, vb);
            let what = if vds < vov { "linear" } else { "saturation" };
            let (id_want, gm_want, gds_want) = if vds < vov {
                (
                    kp * (1.0 + lam * vds) * (vov - 0.5 * vds) * vds,
                    kp * (1.0 + lam * vds) * vds,
                    // The first term of gds carries the modulation, the lambda term
                    // does not: that asymmetry is ngspice's, and the model copies it.
                    kp * (1.0 + lam * vds) * (vov - vds) + kp * lam * vds * (vov - 0.5 * vds),
                )
            } else {
                (
                    0.5 * kp * (1.0 + lam * vds) * vov * vov,
                    kp * (1.0 + lam * vds) * vov,
                    0.5 * kp * lam * vov * vov,
                )
            };
            // SPICE's arg = gamma/(2*sarg), non-zero at Vbs = 0 (a bulk sitting on
            // the source still has a body conductance) and exactly zero once sarg
            // has been clamped: deep accumulation has no bulk conductance at all.
            let gmb_want = if gam > 0.0 && sarg(vbs) > 0.0 {
                gm_want * gam / (2.0 * sarg(vbs))
            } else {
                0.0
            };
            let (gm_want, gds_want, gmb_want) = if rev {
                (-gm_want, gm_want + gds_want + gmb_want, -gmb_want)
            } else {
                (gm_want, gds_want, gmb_want)
            };
            let id_want = if rev { -id_want } else { id_want };
            for (name, got, want) in [
                ("id", id, id_want),
                ("gm", gm, gm_want),
                ("gds", gds, gds_want),
                ("gmb", gmb, gmb_want),
            ] {
                assert!(
                    (got - want).abs() <= want.abs().max(1e-12) * 1e-12,
                    "{what} at vgs={vgs} vds={vds} vbs={vbs}: {name} = {got}, SPICE says {want}"
                );
            }
        }
    }

    #[test]
    fn a_reversed_mosfet_reports_the_spice_chain_rule() {
        // With the netlist "drain" below the source the device runs backwards and
        // every one of its voltages shifts by Vds, so the drain conductance
        // collects the gate *and* the bulk term. Dropping the bulk one is a 19%
        // error in saturation and worse in the linear region.
        let p = MosfetParams {
            nmos: true,
            beta: 1e-3,
            lambda: 0.05,
            gamma: 0.5,
            phi: 0.6,
            vto: 1.0,
        };
        for (vgs, vds, vbs) in [(4.0_f64, -2.0_f64, -1.5_f64), (4.0, -0.2, -1.5)] {
            let (_, gm, gds, gmb) = mosfet_eval(p, vgs, vds, vbs);
            // Mirror the operating point the other way round, where the device is
            // not reversed, and read the conductances off that instead.
            let (_, gm2, gds2, gmb2) = mosfet_eval(p, vgs - vds, -vds, vbs - vds);
            assert!(
                (gm + gm2).abs() < 1e-15,
                "the gate conductance flips when the device is reversed: {gm} vs {gm2}"
            );
            assert!(
                (gmb + gmb2).abs() < 1e-15,
                "the bulk conductance flips too: {gmb} vs {gmb2}"
            );
            let want = gm2 + gds2 + gmb2;
            assert!(
                (gds - want).abs() <= want.abs() * 1e-12,
                "reversed drain conductance = {gds}, chain rule says {want}"
            );
        }
    }

    #[test]
    fn a_common_source_stage_inverts_for_both_polarities() {
        // A PMOS differs from an NMOS in its voltages, not in its slopes: both
        // stages must have a *negative* AC gain of -gm*RL. Flipping the
        // conductances with the polarity makes the PMOS stage non-inverting,
        // which no amplifier is.
        let gain = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let r = solve_ac(&s, 1000.0, &dc).unwrap();
            (dc.mosfet_op[0].gm, r.node_voltages[s.net_index("d")].re)
        };
        // 0.2 V past the threshold keeps the load line inside saturation:
        // 4 uA of channel current costs 0.4 V of the 5 V rail. The load is `1Meg`
        // and not `1M`: in SPICE a bare `M` is milli, and a 1 mOhm load would
        // short the node and hide the gain this test is about.
        let (gm_n, gain_n) = gain(
            "VDD vdd 0 DC 5\nVG g 0 DC 1.2 AC 1\nRD vdd d 100k\nRL d 0 1Meg\nM1 d g 0 0 NM\n\
             .model NM NMOS(level=1 VTO=1 KP=2e-4 W=1 L=1)\n",
        );
        let (gm_p, gain_p) = gain(
            "VSS vss 0 DC -5\nVG g 0 DC -1.2 AC 1\nRD vss d 100k\nRL d 0 1Meg\nM1 d g 0 0 PM\n\
             .model PM PMOS(level=1 VTO=-1 KP=2e-4 W=1 L=1)\n",
        );
        let gm_n_expect = 2e-4 * 0.2;
        assert!(
            (gm_n - gm_n_expect).abs() < 1e-12,
            "NMOS gm = {gm_n}, expected {gm_n_expect}"
        );
        assert!(
            (gm_p - gm_n).abs() < 1e-12,
            "a PMOS has the same gm as its NMOS mirror: {gm_p} vs {gm_n}"
        );
        // The drain's AC load is RD || RL, so the gain is -gm*R_par: a bare
        // -gm*RL would be off by the factor RD bleeds the node with.
        let r_par = 1.0 / (1.0 / 100e3 + 1.0 / 1e6);
        let want = -gm_n_expect * r_par;
        for (what, gain) in [("NMOS", gain_n), ("PMOS", gain_p)] {
            assert!(gain < 0.0, "the {what} stage must invert, gain {gain}");
            assert!(
                (gain - want).abs() < 1e-6,
                "{what} gain = {gain}, expected {want}"
            );
        }
    }

    #[test]
    fn mosfet_conductances_agree_with_its_own_current() {
        // The gate and bulk conductances are exact partial derivatives of the
        // current this model reports. The drain one deliberately is not: SPICE
        // stores a value that predates the modulation, so reproducing it is what
        // makes the AC answer agree with ngspice (see
        // `the_level_1_conductances_are_spices_own_formulas`). The bulk term is the
        // easy one to get backwards: a reverse-biased bulk raises the threshold, so
        // d(Id)/d(Vbs) is *positive*.
        let p = MosfetParams {
            nmos: true,
            beta: 2e-4,
            lambda: 0.01,
            gamma: 0.4,
            phi: 0.6,
            vto: 1.0,
        };
        let id_at = |vgs: f64, vds: f64, vbs: f64| mosfet_eval(p, vgs, vds, vbs).0;
        for (vgs, vds, vbs) in [
            (3.0_f64, 0.5_f64, -0.5_f64), // linear
            (3.0, 4.0, -0.5),             // saturation
        ] {
            let (_id, gm, _, gmb) = mosfet_eval(p, vgs, vds, vbs);
            let h = 1e-6;
            let fd_gm = (id_at(vgs + h, vds, vbs) - id_at(vgs - h, vds, vbs)) / (2.0 * h);
            let fd_gmb = (id_at(vgs, vds, vbs + h) - id_at(vgs, vds, vbs - h)) / (2.0 * h);
            let what = if vds < vgs - p.vto {
                "linear"
            } else {
                "saturation"
            };
            for (name, got, want) in [("gm", gm, fd_gm), ("gmb", gmb, fd_gmb)] {
                let scale = want.abs().max(1e-12);
                assert!(
                    (got - want).abs() < scale * 1e-5,
                    "{what} {name}: code {got} vs finite difference {want}"
                );
            }
            assert!(gmb > 0.0, "{what}: a reverse bulk reduces the current");
        }
    }

    #[test]
    fn the_cutoff_boundary_is_exactly_closed() {
        // At Vgs = VTO the channel carries nothing; the comparison has to include
        // the boundary, or a device a hair above the threshold comes out at zero.
        let p = MosfetParams {
            nmos: true,
            beta: 2e-4,
            lambda: 0.0,
            gamma: 0.0,
            phi: 0.6,
            vto: 1.0,
        };
        let (id, gm, gds, gmb) = mosfet_eval(p, 1.0, 4.0, 0.0);
        assert_eq!((id, gm, gds, gmb), (0.0, 0.0, 0.0, 0.0));
        // One millivolt above it the device conducts.
        assert!(mosfet_eval(p, 1.001, 4.0, 0.0).0 > 0.0);
        // The same gate voltage with the terminals the other way round is *not* a
        // cutoff: the physical source is now the higher terminal, so the effective
        // overdrive is Vgs - Vds. The current then enters the netlist drain, which
        // is what the sign flip in the reversed branch is for.
        let (id, ..) = mosfet_eval(p, 1.0, -4.0, 0.0);
        assert!(
            id < 0.0,
            "reversed, the device must conduct into its drain: {id}"
        );
        // A `<` where SPICE has `<=` changes nothing at the boundary: every term of
        // both regions is proportional to VOV^2, so the answer is zero either way.
        // That is what makes that mutation site equivalent rather than uncovered.
    }

    #[test]
    fn a_pmos_with_swapped_terminals_conducts_the_same() {
        // SPICE does not care which of the two outer pins the netlist calls the
        // drain: the device picks the higher potential one as its source. Wiring a
        // PMOS the other way round has to give the same current, not a reversed
        // one and not a dead device.
        let node_d = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            dc.node_voltages[s.net_index("d")]
        };
        let card = ".model PM PMOS(level=1 VTO=-1 KP=2e-4 W=10u L=1u)";
        // Same circuit twice: the rail is the physical source in both, but the
        // netlist swaps which pin carries the name.
        let straight = node_d(&format!(
            "VDD vdd 0 DC 5\nVG g 0 DC 3\nRD d 0 1k\nM1 d g vdd vdd PM\n{card}\n"
        ));
        let swapped = node_d(&format!(
            "VDD vdd 0 DC 5\nVG g 0 DC 3\nRD d 0 1k\nM1 vdd g d vdd PM\n{card}\n"
        ));
        // VGS = -2 V against VTO = -1 V, so the overdrive is 1 V and the device
        // passes 0.5*KP*1^2 = 1e-4 A, which is 0.1 V across the 1 kOhm load. The
        // tolerance leaves room for the bulk leakage, which is 5 nV here.
        let want = 0.5 * 2e-4 * 1000.0;
        assert!(
            (straight - want).abs() < want * 1e-6,
            "straight wiring: {straight} V, expected {want} V"
        );
        assert!(
            (swapped - straight).abs() < 1e-12,
            "the same device must conduct the same both ways: {straight} vs {swapped}"
        );
    }

    #[test]
    fn a_pmos_bulk_is_the_mirror_of_an_nmos_bulk() {
        // The junction pair swaps with the body type, so a forward-biased PMOS bulk
        // pulls its terminals *down* where the NMOS pulls them up — by the same
        // amount, not by a similar one.
        let drain_voltage = |kind: &str, bulk: &str, card: &str| {
            let deck =
                format!("VB b 0 DC {bulk}\nVG g 0 DC 0\nRD d 0 1k\nM1 d g 0 b {kind}\n{card}\n");
            let mut s = netlist_schematic(&deck);
            let dc = solve_dc(&s).unwrap();
            dc.node_voltages[s.net_index("d")]
        };
        let n = drain_voltage(
            "NM",
            "0.4",
            ".model NM NMOS(LEVEL=1 VTH=5 KP=1e-3 W=1 L=1 IS=1e-14)",
        );
        let p = drain_voltage(
            "PM",
            "-0.4",
            ".model PM PMOS(LEVEL=1 VTH=-5 KP=1e-3 W=1 L=1 IS=1e-14)",
        );
        assert!(n > 0.0, "an NMOS bulk must pull its drain up: {n} V");
        assert!(p < 0.0, "a PMOS bulk must pull its drain down: {p} V");
        assert!(
            (n + p).abs() < 1e-12,
            "the PMOS must be the exact mirror: {n} V vs {p} V"
        );
    }

    #[test]
    fn is_zero_switches_the_body_diodes_off_entirely() {
        // IS = 0 is a real setting, not a small number: a reverse-biased bulk has
        // to pass exactly zero, not a leakage that merely looks small.
        let mut s = netlist_schematic(
            "VB b 0 DC 5\nVG g 0 DC 0\nRD d 0 1k\nM1 d g 0 b NM\n\
             .model NM NMOS(LEVEL=1 VTH=2 KP=1e-3 W=10u L=1u IS=0 PB=0.8)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let drain = dc.node_voltages[s.net_index("d")];
        assert_eq!(drain, 0.0, "IS=0 must leave the drain node untouched");
    }

    #[test]
    fn bjt_leakage_uses_the_spice_ne_nc_defaults_not_nf() {
        // SPICE scales the leakage exponent with NE/NC (1.5/2.0), not with
        // NF/NR (1.0). With NF in the wrong place a card with `NF=1` leaks
        // hundreds of times too much, and NF would move the leakage at all.
        let mut card = card_of(true);
        card.ise = 5e-13;
        let (cbe, _, cben, _) = bjt_junction_currents(card, 0.6, -0.2);
        let mut explicit = card;
        explicit.ne = 1.5;
        explicit.nc = 2.0;
        let (_, _, cben_explicit, _) = bjt_junction_currents(explicit, 0.6, -0.2);
        assert_eq!(cben, cben_explicit, "NE/NC must default to 1.5 / 2.0");
        let mut nf2 = card;
        nf2.nf = 2.0;
        let (_, _, cben_nf2, _) = bjt_junction_currents(nf2, 0.6, -0.2);
        assert_eq!(cben, cben_nf2, "NF must not scale the leakage");
        // NF does move the transport current, which is what it is for: it halves
        // the exponent, which at 0.6 V is a factor of ~1e5, not a few percent.
        let (cbe_nf2, _, _, _) = bjt_junction_currents(nf2, 0.6, -0.2);
        let ratio = ((0.6 / (2.0 * VT)).exp() - 1.0) / ((0.6 / VT).exp() - 1.0);
        assert!(
            (cbe_nf2 / cbe - ratio).abs() < ratio * 1e-9,
            "NF must halve the transport exponent: {} vs {cbe} (ratio {ratio})",
            cbe_nf2 / cbe
        );
        // A larger NE means a weaker leakage.
        let mut ne3 = card;
        ne3.ne = 3.0;
        let (_, _, cben_ne3, _) = bjt_junction_currents(ne3, 0.6, -0.2);
        assert!(cben_ne3 < cben, "NE=3 leaks less than NE=1.5");
    }

    #[test]
    fn bjt_high_level_injection_is_not_a_hard_current_limit() {
        // The linear base-charge approximation `1 + q2` pins the current at IKF
        // whatever the load can supply; SPICE's root form must not.
        let mut s = netlist_schematic(
            "VBB bb 0 DC 1.1\nRB bb b 1k\nVCC cc 0 DC 5\nRC cc c 0.1\nQ1 c b 0 QL\n.model QL NPN(IS=1e-14 BF=100 IKF=1m)\n",
        );
        let dc = solve_dc(&s).unwrap();
        let ic = (5.0 - dc.node_voltages[s.net_index("c")]) / 0.1;
        assert!(ic > 5.0 * 1e-3, "IKF must not cap Ic at IKF: got {ic} A");
    }

    #[test]
    fn bjt_junction_capacitance_rolls_off_the_ac_gain() {
        // Common-emitter driven through 10k: Cje then forms an input pole at
        // 1/(2*pi*10k*Cje) = 16 kHz for 1 nF.
        let deck = |cje: &str| {
            format!(
                "VCC cc 0 DC 5\nVSIG sig 0 DC 0.5516 AC 1\nRS sig b 10k\n\
RC cc c 10k\nQ1 c b 0 Q\n.model Q NPN(IS=1e-14 BF=200 VAF=80 CJE={cje} CJC=0 CJS=0)\n"
            )
        };
        let mut s = netlist_schematic(&deck("0"));
        let dc = solve_dc(&s).unwrap();
        let c = s.net_index("c");
        let mid = solve_ac(&s, 5e2, &dc).unwrap().node_voltages[c].mag();
        let s2 = netlist_schematic(&deck("1n"));
        let dc2 = solve_dc(&s2).unwrap();
        let rolled = solve_ac(&s2, 5e5, &dc2).unwrap().node_voltages[c].mag();
        assert!(mid > 0.01, "mid-band gain = {mid}");
        assert!(
            rolled < mid / 5.0,
            "Cje must roll the gain off: {rolled} vs {mid}"
        );
    }

    #[test]
    fn bjt_junction_capacitance_is_charged_in_transient() {
        // A 20 mV step arrives through 10k; with Cje = 1n the junction
        // capacitance absorbs it, so the collector must barely move compared
        // with the ideal-junction reference run.
        let deck = |cje: &str| {
            format!(
                "VCC cc 0 DC 5\nVSIG sig 0 DC 0.5516 WAVE PULSE 0.5516 0.5716 30u 0.1u 3u 0 0\n\
RS sig b 10k\nRC cc c 10k\nQ1 c b 0 Q\n.model Q NPN(IS=1e-14 BF=200 CJE={cje} CJC=0 CJS=0)\n"
            )
        };
        let dip = |deck: &str| {
            let mut s = netlist_schematic(deck);
            let dc = solve_dc(&s).unwrap();
            let c = s.net_index("c");
            let v0 = dc.node_voltages[c];
            let r = solve_transient(&s, 2e-7, 5e-5).unwrap();
            assert!(
                r.node_voltages
                    .iter()
                    .all(|v| v.iter().all(|x| x.is_finite())),
                "non-finite sample"
            );
            let tail = &r.node_voltages[r.node_voltages.len() / 2..];
            v0 - tail.iter().map(|v| v[c]).fold(f64::MAX, f64::min)
        };
        let plain = dip(&deck("0"));
        let with_cap = dip(&deck("1n"));
        assert!(plain > 0.1, "the step must reach the collector: {plain}");
        assert!(
            with_cap < plain / 5.0,
            "Cje must absorb the step: {with_cap} vs {plain}"
        );
    }

    #[test]
    fn rlc_transient_inductor() {
        // V=5, R=1k, L=0.1H in series to ground. Node V = 5*e^(-R t / L).
        // At t = L/R = 0.1ms, node = 5*e^-1 = 1.8394.
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let m = s.net_index("m");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 5.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: m,
            ohms: 1000.0,
        });
        s.add(Component::Inductor {
            name: "L1".into(),
            n1: m,
            n2: 0,
            henries: 0.1,
        });
        let results = solve_transient(&s, 1e-6, 5e-4).unwrap();
        let m = s.net_index("m");
        let at = results
            .t
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (**a - 1e-4).abs().partial_cmp(&(**b - 1e-4).abs()).unwrap())
            .map(|(i, _)| results.node_voltages[i][m])
            .unwrap();
        let expected = 5.0 * (-1.0f64).exp();
        assert!(
            (at - expected).abs() < 1e-2,
            "V(t=0.1ms)={} expected {}",
            at,
            expected
        );
    }

    #[test]
    fn half_wave_rectifier_transient() {
        // 50 Hz sine (4 V amplitude) -> 1k -> D(anode) -> out -> GND.
        // During the positive half-cycle the output follows (va - Vd); during
        // the negative half-cycle the diode blocks and the output sits at ~0.
        let mut s = Schematic::new();
        let top = s.net_index("top");
        let out = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 0.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Sine {
                vo: 0.0,
                va: 4.0,
                freq: 50.0,
                td: 0.0,
                theta: 0.0,
            },
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: out,
            n2: 0,
            ohms: 1000.0,
        });
        s.add(Component::Diode {
            name: "D1".into(),
            n1: top,
            n2: out,
            is: 1e-12,
            vt: 0.02585,
        });

        let dt = 2e-4; // 0.2ms, 100 steps per 20ms period
        let results = solve_transient(&s, dt, 0.02).unwrap();
        let out = s.net_index("out");

        let at = |t_target: f64| -> f64 {
            results
                .t
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (**a - t_target)
                        .abs()
                        .partial_cmp(&(**b - t_target).abs())
                        .unwrap()
                })
                .map(|(i, _)| results.node_voltages[i][out])
                .unwrap()
        };

        // Peak (t = 5ms, quarter period): source +4 V, diode conducting.
        // WC-01 T-09: the tolerance was `±0.05` around a literal `3.43` and the
        // audit's slack probe (the same class as V01-V03) passed. It is now
        // `±5e-3`, which is the recommended factor of ten over a measured
        // deviation of 2.424e-3 V — a 2x window, and the value itself is the
        // one measured at this step size (the exact diode equation would give
        // 3.4817 V at dt = 0, which is a statement about backward Euler, not
        // about the model).
        let vpeak = at(0.005);
        assert!((vpeak - 3.43).abs() < 5e-3, "vpeak={}", vpeak);

        // Negative half (t = 15ms): source -4 V, diode reverse-biased -> ~0.
        let vneg = at(0.015);
        assert!(vneg.abs() < 1e-3, "vneg={}", vneg);
    }

    #[test]
    fn floating_source_terminal_resolves_with_gmin() {
        // V1 (5V) with its positive terminal tied to ground through R1, but its
        // negative terminal floating (no return path). Without GMIN this is a
        // singular matrix; the fallback must pin the floating net and solve.
        let mut s = Schematic::new();
        let in_ = s.net_index("in");
        let neg = s.net_index("neg");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: in_,
            n2: neg,
            dc: 5.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: in_,
            n2: 0,
            ohms: 1000.0,
        });

        let dc = solve_dc(&s).expect("floating-node circuit should solve via GMIN fallback");
        let in_idx = s.net_index("in");
        let neg_idx = s.net_index("neg");
        let vin = dc.node_voltages[in_idx];
        let vneg = dc.node_voltages[neg_idx];
        // The source floats: R1 drains its positive terminal to ground (~0 V),
        // so the source's negative terminal sits at -5 V. GMIN pins it finite.
        assert!(vin.is_finite() && vneg.is_finite());
        assert!(vin.abs() < 1e-6, "in={} expected ~0", vin);
        assert!((vneg + 5.0).abs() < 1e-6, "neg={} expected -5", vneg);
        assert!(
            ((vin - vneg) - 5.0).abs() < 1e-3,
            "source not enforced: {} {}",
            vin,
            vneg
        );
    }

    #[test]
    fn the_spice_sign_holds_in_the_uic_start_and_in_ac() {
        // The same deck in DC: 1 A is pushed from a into the free node m, which
        // settles symmetrically. Both rows of the stamp are pinned by these two
        // numbers — flip either sign and one of them moves to +1000/21.
        let deck = "V1 c 0 DC 1\nR1 a 0 1k\nRm m 0 1k\nRa a m 100\nB1 a m I = V(c)\n.end\n";
        let mut s = netlist_schematic(deck);
        let r = solve_dc(&s).expect("DC solve");
        let va = r.node_voltages[s.net_index("a")];
        let vm = r.node_voltages[s.net_index("m")];
        assert!((va + 1000.0 / 21.0).abs() < 1e-6, "V(a) = {va}");
        assert!((vm - 1000.0 / 21.0).abs() < 1e-6, "V(m) = {vm}");
        // The constant term of an expression lands on the reference node the same
        // way: 1 mA pushed out of a arrives at m, so m rises by 1 V. The slope
        // term is present but sits on a grounded node, because the constant term
        // is stamped by the same branch as the gradient and a purely constant
        // expression never reaches it.
        for (what, source) in [
            ("constant only", "1m"),
            ("constant plus a slope", "1m + 0.001*V(c)"),
        ] {
            let deck = format!("R1 a 0 1k\nRm m 0 1k\nV0 c 0 DC 0\nB1 a m I = {source}\n.end\n");
            let mut s = netlist_schematic(&deck);
            let r = solve_dc(&s).expect("DC solve");
            assert!(
                (r.node_voltages[s.net_index("a")] + 1.0).abs() < 1e-9,
                "{what}: V(a) = {}",
                r.node_voltages[s.net_index("a")]
            );
            assert!(
                (r.node_voltages[s.net_index("m")] - 1.0).abs() < 1e-9,
                "{what}: V(m) = {}",
                r.node_voltages[s.net_index("m")]
            );
        }
        // UIC starts every capacitor at 0 V, so the t=0 sample of a *resistive*
        // deck is the linear solve itself: it must already carry the SPICE sign
        // for every current-pushing element. A capacitor there would pin the
        // sample to 0 and hide the bug.
        let t0 = |deck: &str, net: &str| {
            let mut s = netlist_schematic(deck);
            let i = s.net_index(net);
            solve_transient_uic(&s, 1e-6, 2e-6).unwrap().node_voltages[0][i]
        };
        assert!(
            (t0("V1 c 0 DC 1\nG1 a 0 c 0 2m\nR1 a 0 1k\n.end\n", "a") + 2.0).abs() < 1e-9,
            "VCCS"
        );
        // A behavioural source is deliberately open in the UIC initial sample
        // (there is no diode model behind it there yet), so its sign is pinned
        // by the DC and AC assertions instead.
        assert!(
            (t0(
                "V1 in 0 DC 1\nR1 in q 1k\nV2 q 0 DC 0\nF1 o 0 V2 10\nRL o 0 1k\n.end\n",
                "o"
            ) + 10.0)
                .abs()
                < 1e-9,
            "CCCS"
        );
        assert!(
            (t0("V1 c 0 DC 1\nI1 a 0 DC 2m\nR1 a 0 1k\n.end\n", "a") + 2.0).abs() < 1e-9,
            "independent I"
        );

        // AC follows the same sign. The deck is purely resistive so the expected
        // phase is exactly 180 deg; with a capacitor the node's own impedance
        // would add its own phase on top.
        let ac_phase = |deck: &str, net: &str| {
            let mut s = netlist_schematic(deck);
            let i = s.net_index(net);
            let dc = solve_dc(&s).unwrap();
            let v = solve_ac(&s, 1000.0, &dc).unwrap().node_voltages[i];
            (v.mag(), v.phase().to_degrees())
        };
        // (deck, what, expected |V(a)| in volts). The magnitude is pinned exactly
        // and not just "greater than zero": flipping the sign of the stamp on the
        // *reference* node of a source leaves the phase alone and only moves the
        // amplitude, so `mag > 0` would hide it.
        for (deck, what, want) in [
            (
                "V1 c 0 DC 0 AC 1\nG1 a 0 c 0 2m\nR1 a 0 1k\n.end\n",
                "VCCS",
                2.0,
            ),
            (
                "V1 c 0 DC 0 AC 1\nI1 a 0 DC 0 AC 1\nR1 a 0 1k\n.end\n",
                "independent I",
                1000.0,
            ),
            // A behavioural current source and a CCCS must obey the same sign as
            // a VCCS, so their phase is asserted, not only the magnitude.
            (
                "V1 c 0 DC 0 AC 1\nB1 a 0 I = 2m*V(c)\nR1 a 0 1k\n.end\n",
                "B current",
                2.0,
            ),
            (
                "V1 in 0 DC 0 AC 1\nR1 in q 1k\nV2 q 0 DC 0\nF1 a 0 V2 2000\nRL a 0 1k\n.end\n",
                "CCCS",
                2000.0,
            ),
            // The reference node of a current source is a real node: keeping it
            // free is what proves the sign of the stamp on *both* of its nodes.
            (
                "V1 c 0 DC 0 AC 1\nR1 a 0 1k\nRm m 0 1k\nRa a m 100\nB1 a m I = V(c)\n.end\n",
                "B with a free reference node",
                1000.0 / 21.0,
            ),
        ] {
            let (mag, phase) = ac_phase(deck, "a");
            assert!(
                (mag - want).abs() < 1e-6 * want,
                "{what}: |V| = {mag}, expected {want}"
            );
            assert!(
                (phase.abs() - 180.0).abs() < 1e-6,
                "{what} must be inverting: {phase} deg"
            );
        }
    }

    #[test]
    fn current_source_transient_rc() {
        // SPICE: a 1 mA source into n1 with the cap to ground pulls current out
        // of the node, so V(t) = -I*t/C: at t = 1 ms, V = -1e-3*1e-3/1e-6 = -1 V.
        let mut s = Schematic::new();
        let n = s.net_index("n");
        s.add(Component::CurrentSource {
            name: "I1".into(),
            n1: n,
            n2: 0,
            dc: 1e-3,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: n,
            n2: 0,
            farads: 1e-6,
        });
        let results = solve_transient_uic(&s, 1e-6, 1e-3).unwrap();
        let n = s.net_index("n");
        let at = results
            .t
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (**a - 1e-3).abs().partial_cmp(&(**b - 1e-3).abs()).unwrap())
            .map(|(i, _)| results.node_voltages[i][n])
            .unwrap();
        assert!((at + 1.0).abs() < 1e-2, "V(1ms)={} expected ~-1", at);
    }

    #[test]
    fn vcvs_amplifier() {
        // E out 0 c 0 10 -> Vout = 10 * Vc. With Vc = 1 V, Vout = 10 V.
        let mut s = Schematic::new();
        let c = s.net_index("c");
        let out = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: c,
            n2: 0,
            dc: 1.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Vcvs {
            name: "E1".into(),
            n1: out,
            n2: 0,
            c1: c,
            c2: 0,
            gain: 10.0,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: out,
            n2: 0,
            ohms: 1000.0,
        });
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        assert!(
            (dc.node_voltages[out] - 10.0).abs() < 1e-9,
            "got {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn vccs_transresistance() {
        // G out 0 c 0 1mS pulls 1mS*Vc out of `out` (SPICE). With Vc = 1 V and
        // R1 = 1k to ground, Vout = -1 V.
        let mut s = Schematic::new();
        let c = s.net_index("c");
        let out = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: c,
            n2: 0,
            dc: 1.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Vccs {
            name: "G1".into(),
            n1: out,
            n2: 0,
            c1: c,
            c2: 0,
            gain: 1e-3,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: out,
            n2: 0,
            ohms: 1000.0,
        });
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        assert!(
            (dc.node_voltages[out] + 1.0).abs() < 1e-9,
            "got {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn cccs_current_mirror() {
        // Vmain (1V) drives 1 mA through R1 -> V1 (0 V sense source).
        // F1 out 0 V1 10 pulls 10*I(V1) = 10 mA *out of* out (SPICE), so R2
        // sees -10 V.
        let mut s = Schematic::new();
        let in_ = s.net_index("in");
        let q = s.net_index("q");
        let out = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "Vmain".into(),
            n1: in_,
            n2: 0,
            dc: 1.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: in_,
            n2: q,
            ohms: 1000.0,
        });
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: q,
            n2: 0,
            dc: 0.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Cccs {
            name: "F1".into(),
            n1: out,
            n2: 0,
            sense: "V1".into(),
            gain: 10.0,
        });
        s.add(Component::Resistor {
            name: "R2".into(),
            n1: out,
            n2: 0,
            ohms: 1000.0,
        });
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        assert!(
            (dc.node_voltages[out] + 10.0).abs() < 1e-9,
            "got {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn ccvs_transresistance() {
        // Vmain (1V) drives 1 mA through R1 -> V1 (0 V sense). H1 out 0 V1 1000
        // forces V(out) = 1000 * I(V1) = 1 V (across R2 for self-consistency).
        let mut s = Schematic::new();
        let in_ = s.net_index("in");
        let q = s.net_index("q");
        let out = s.net_index("out");
        s.add(Component::VoltageSource {
            name: "Vmain".into(),
            n1: in_,
            n2: 0,
            dc: 1.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: in_,
            n2: q,
            ohms: 1000.0,
        });
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: q,
            n2: 0,
            dc: 0.0,
            ac_phase: 0.0,
            ac_mag: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Ccvs {
            name: "H1".into(),
            n1: out,
            n2: 0,
            sense: "V1".into(),
            gain: 1000.0,
        });
        s.add(Component::Resistor {
            name: "R2".into(),
            n1: out,
            n2: 0,
            ohms: 1000.0,
        });
        let dc = solve_dc(&s).unwrap();
        let out = s.net_index("out");
        assert!(
            (dc.node_voltages[out] - 1.0).abs() < 1e-9,
            "got {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn kicad_imported_demo_schematic_solves() {
        // End-to-end check of the KiCAD path on a committed deck: project ->
        // schematic -> DC. The path is repo-relative, so it works for anyone.
        let deck = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../demos/rc_imported.kicad_sch"
        );
        let text = std::fs::read_to_string(deck).expect("demo deck");
        let project = crate::kicad::parse_kicad_sch(&text).expect("demo parses");
        assert_eq!(project.components.len(), 9, "symbols in the demo");
        let mut sch = project.compile().expect("demo compiles");
        assert_eq!(sch.components.len(), 5, "grounds compile away");
        let dc = solve_dc(&sch).expect("demo solves");
        // Vmain sets `in` to 1 V, R1 carries 1 mA into V1 (which holds `q` at 0),
        // and the current source pushes 10 mA into `out`, which R2 returns to
        // ground: -10 V by the SPICE sign.
        //
        // The deck used to carry a `Sense` property on the current source and
        // expect a controlled source. Nothing maps that: the importer makes an
        // independent source out of `Device:I`, and a current-controlled source
        // cannot be drawn in a KiCAD sheet at all yet, so the property was
        // dropped and the deck solved as a 10 A source.
        let mut v = |net: &str| dc.node_voltages[sch.net_index(net)];
        assert!((v("in") - 1.0).abs() < 1e-6, "V(in) = {}", v("in"));
        assert!(v("q").abs() < 1e-9, "V(q) = {}", v("q"));
        assert!((v("out") + 10.0).abs() < 1e-6, "V(out) = {}", v("out"));
    }

    /// `in --C1-- out --C2-- x`: {out, x} have no *DC* path to ground, and the old
    /// name of this test claimed the strict AC matrix was singular because of it.
    /// It is not: a capacitor stamps `jωC` in AC, so both nets are impedance
    /// defined and the strict solve answers. That is also why the AC GMIN retry
    /// was dead code (decision 01:D-02) — this deck never reached it.
    fn capacitor_island_deck() -> Schematic {
        let mut s = Schematic::new();
        let in_ = s.net_index("in");
        let out = s.net_index("out");
        let x = s.net_index("x");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: in_,
            n2: 0,
            dc: 0.0,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: in_,
            n2: out,
            farads: 1e-6,
        });
        s.add(Component::Capacitor {
            name: "C2".into(),
            n1: out,
            n2: x,
            farads: 1e-6,
        });
        s
    }

    #[test]
    fn a_series_capacitor_island_is_impedance_defined_in_ac() {
        let mut s = capacitor_island_deck();
        let out = s.net_index("out");
        let x = s.net_index("x");
        let dc = solve_dc(&s).unwrap();
        let r = solve_ac(&s, 1000.0, &dc).expect("a capacitive island is defined in AC");
        for (k, z) in r.node_voltages.iter().enumerate() {
            assert!(z.re.is_finite() && z.im.is_finite(), "node {k} not finite");
        }
        // `x` is a dead end, so no current leaves the chain and no voltage drops
        // across C2: the whole island rides at the drive potential. GMIN — which
        // ties every node to ground — would have pinned `out` and `x` near 0 V
        // instead, which is the invented answer the retry is now removed for.
        let got = r.node_voltages[out].re;
        assert!(
            (got - 1.0).abs() < 1e-9,
            "V(out) = {got}, want 1.0: the island is impedance defined, not GMIN-pinned"
        );
        let got = r.node_voltages[x].re;
        assert!(
            (got - 1.0).abs() < 1e-9,
            "V(x) = {got}, want 1.0: no current, no drop"
        );
    }

    #[test]
    fn an_open_ac_terminal_is_an_error_not_a_gmin_voltage() {
        // A current source with nothing attached: node `out` has no admittance
        // anywhere, so the AC system has no answer for it. GMIN used to supply
        // one — 1e12 V, `exit Ok` — which is the invented-voltage answer the DC
        // side refuses by name.
        let mut s = netlist_schematic("I1 out 0 DC 0 AC 1\n");
        let out = s.net_index("out");
        let dc = solve_dc(&s).expect("an open terminal is a vacuum in DC, not a failure");
        match solve_ac(&s, 1000.0, &dc) {
            Ok(r) => panic!(
                "an open AC terminal must be an error, got {} V at node {out}",
                r.node_voltages[out].mag()
            ),
            Err(e) => {
                assert!(e.contains("AC analysis"), "{e}");
                assert!(e.contains("out"), "the error must name the net: {e}");
                assert!(e.contains("GMIN"), "{e}");
            }
        }
    }

    /// A CMOS inverter chain: the `n`-th stage's gates are driven by the
    /// previous stage's output, so the matrix is a chain of transconductances
    /// with no drain conductance at all (`LAMBDA = 0` leaves `gds = 0`).
    fn inverter_chain(n: usize) -> Schematic {
        let mut s = Schematic::new();
        let vdd = s.net_index("vdd");
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: vdd,
            n2: 0,
            dc: 5.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        let mut prev = s.net_index("g0");
        s.add(Component::VoltageSource {
            name: "V0".into(),
            n1: prev,
            n2: 0,
            dc: 0.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        for i in 0..n {
            let o = s.net_index(&format!("o{i}"));
            for (name, src, nmos, vth, kp) in [
                ("MP", vdd, false, -1.0, 50e-6),
                ("MN", 0, true, 1.0, 200e-6),
            ] {
                s.add(Component::Mosfet {
                    name: format!("{name}{i}"),
                    n1: o,
                    n2: prev,
                    n3: src,
                    n4: None,
                    nmos,
                    vth,
                    kp,
                    lambda: 0.0,
                    gamma: 0.0,
                    phi: 0.6,
                    w: 10e-6,
                    l: 1e-6,
                    cgs: 0.0,
                    cgd: 0.0,
                    cgb: 0.0,
                    cbd: 0.0,
                    cbs: 0.0,
                    bis: 1e-14,
                    pb: 0.8,
                    rd: 0.0,
                    rs: 0.0,
                    internal: None,
                });
            }
            prev = o;
        }
        s
    }

    #[test]
    fn an_inverter_chain_is_not_a_singular_matrix() {
        // The chain's own pivots are gmin-sized (1e-12 S) next to a channel
        // conductance of 2e-5 S, so the elimination legitimately walks down to
        // 1e-28. The old absolute 1e-15 cut-off called that singular and the
        // engine refused a four-stage chain, which is the smallest circuit in
        // which it shows up.
        for n in [4usize, 5, 12, 24] {
            let mut s = inverter_chain(n);
            let last = s.net_index(&format!("o{}", n - 1));
            let dc = solve_dc(&s)
                .unwrap_or_else(|e| panic!("a {n}-stage inverter chain must solve: {e}"));
            // A chain fed with 0 V alternates: stage 0 inverts to 5 V, stage 1
            // back to 0 V, and so on.
            let expected = if n % 2 == 1 { 5.0 } else { 0.0 };
            let got = dc.node_voltages[last];
            assert!(
                (got - expected).abs() < 1e-3,
                "{n} stages: V(o{}) = {got}, expected {expected}",
                n - 1
            );
        }
    }

    #[test]
    fn a_transient_diode_junction_is_limited_like_dc() {
        // A 1 ohm series resistor turns a 0 -> 5 V step into a first Newton
        // update of tens of volts. DC limits the junction (pnjlim); the
        // transient used the raw update, so the companion slope was an
        // e^thousand and this circuit reported a non-convergence.
        let deck = "V1 in 0 DC 5 WAVE PULSE 0 5 0 1p 1p 1 0\nR1 in a 1\nD1 a 0\n";
        let mut s = netlist_schematic(deck);
        let a = s.net_index("a");
        let dc = solve_dc(&s).unwrap();
        let op = dc.node_voltages[a];
        let tr = solve_transient_uic(&s, 1e-9, 10e-9)
            .expect("a transient the DC solve already handles must not fail");
        assert!(
            tr.node_voltages.iter().flatten().all(|v| v.is_finite()),
            "every sample must be a number"
        );
        // Sample 0 is the rest state a UIC run starts from; every step after it
        // must be the operating point.
        for (i, v) in tr.node_voltages.iter().enumerate().skip(1) {
            assert!(
                (v[a] - op).abs() < 1e-3,
                "sample {i}: Vd = {} but the operating point is {op}",
                v[a]
            );
        }
    }

    /// Common-emitter deck with a *stiff* base drive, so the base node's own
    /// conductance (`RB*gpi`, femtosiemens) is negligible and its response is a
    /// clean one-pole roll-off set by the stored charge.
    fn stiff_drive_ce(tf: f64) -> Schematic {
        let mut s = Schematic::new();
        let cc = s.net_index("cc");
        let drive = s.net_index("drive");
        let b = s.net_index("b");
        let c = s.net_index("c");
        s.add(Component::VoltageSource {
            name: "VCC".into(),
            n1: cc,
            n2: 0,
            dc: 5.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        s.add(Component::VoltageSource {
            name: "VBB".into(),
            n1: drive,
            n2: 0,
            dc: 0.55,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        // The base has to be reachable through a resistance, or an ideal drive
        // hides every capacitance on the node.
        s.add(Component::Resistor {
            name: "RB".into(),
            n1: drive,
            n2: b,
            ohms: 1.0,
        });
        s.add(Component::Resistor {
            name: "RC".into(),
            n1: cc,
            n2: c,
            ohms: 1000.0,
        });
        s.add(Component::Bjt {
            name: "Q1".into(),
            nc: c,
            nb: b,
            ne: 0,
            npn: true,
            is: 1e-14,
            bf: 200.0,
            br: 2.0,
            vaf: 0.0,
            cje: 0.0,
            cjc: 0.0,
            cjs: 0.0,
            rb: 0.0,
            rc: 0.0,
            re: 0.0,
            tf,
            tr: 0.0,
            ise: 0.0,
            isc: 0.0,
            ikf: 0.0,
            ikr: 0.0,
            nf: 1.0,
            nr: 1.0,
            ne_coef: 1.5,
            nc_coef: 2.0,
            internal: None,
        });
        s
    }

    #[test]
    fn bjt_diffusion_charge_uses_the_transport_conductance() {
        // q = TF*Ibe, so the AC stamp's slope is gcbe = d(Ibe)/d(Vbe). gpi =
        // d(Ib)/d(Vbe) is BF = 200 times smaller, so stamping gpi made the AC
        // diffusion capacitance 200x too small — and the transient, which
        // integrates gcbe, disagreed with it. The pole of the stiff-drive base
        // node is 1/(2*pi*TF*gbe), where gbe comes from the operating point.
        let at_pole = |tf: f64| {
            let mut s = stiff_drive_ce(tf);
            let b = s.net_index("b");
            let dc = solve_dc(&s).unwrap();
            let gbe = 1e-14 / VT * (dc.bjt_vbe_vbc[0].0 / VT).exp();
            let f = 1.0 / (2.0 * std::f64::consts::PI * tf * gbe);
            let low = solve_ac(&s, 1.0, &dc).unwrap().node_voltages[b].mag();
            let here = solve_ac(&s, f, &dc).unwrap().node_voltages[b].mag();
            (here / low, f, dc.bjt_vbe_vbc[0].0)
        };
        let (ratio, f, vbe) = at_pole(10e-9);
        assert!(
            (ratio - 1.0 / 2f64.sqrt()).abs() < 0.02,
            "TF*gbe must set the pole (f={f:e} Hz, Vbe={vbe}): |Vb| is {ratio} of its \
             low-frequency value, a one-pole roll-off needs {}",
            1.0 / 2f64.sqrt()
        );
        // Ten times the charge has to move the pole ten times down.
        let (ratio10, f10, _) = at_pole(100e-9);
        assert!(
            (ratio10 - 1.0 / 2f64.sqrt()).abs() < 0.02 && (f10 * 10.0 - f).abs() / f < 1e-6,
            "the pole must follow TF: {f:e} Hz at 10 ns vs {f10:e} Hz at 100 ns"
        );
        // No charge at all: nothing to roll off.
        let mut s = stiff_drive_ce(0.0);
        let b = s.net_index("b");
        let dc = solve_dc(&s).unwrap();
        let low = solve_ac(&s, 1.0, &dc).unwrap().node_voltages[b].mag();
        for f in [1e3, 1e9, 1e12] {
            let here = solve_ac(&s, f, &dc).unwrap().node_voltages[b].mag();
            assert!(
                (here - low).abs() < 1e-9,
                "TF = 0 must not invent a capacitance: {here} vs {low} at {f} Hz"
            );
        }
    }

    #[test]
    fn the_bulk_junction_sits_on_the_intrinsic_source() {
        // ngspice ties an unspecified substrate node to sNodePrime, not to the
        // external pin (`mos1setup.c`: `if (bNode == 0) bNode = sNodePrime`).
        // With RS set they are different nodes, and here the body diode carries
        // the operating current, so the two differ by a factor of 200.
        // D(VD) = 4 V and the source sits at 5 V, so the bulk-drain diode is
        // forward biased and its current flows through RS.
        let deck = || {
            let mut s = Schematic::new();
            let g = s.net_index("g");
            let d = s.net_index("d");
            let si = s.net_index("si");
            let sx = s.net_index("sx");
            s.add(Component::VoltageSource {
                name: "VG".into(),
                n1: g,
                n2: 0,
                dc: 5.0,
                ac_mag: 0.0,
                ac_phase: 0.0,
                wave: SourceWaveform::Dc,
            });
            s.add(Component::VoltageSource {
                name: "VD".into(),
                n1: d,
                n2: 0,
                dc: 4.0,
                ac_mag: 0.0,
                ac_phase: 0.0,
                wave: SourceWaveform::Dc,
            });
            s.add(Component::VoltageSource {
                name: "VS".into(),
                n1: sx,
                n2: 0,
                dc: 5.0,
                ac_mag: 0.0,
                ac_phase: 0.0,
                wave: SourceWaveform::Dc,
            });
            s.add(Component::Mosfet {
                name: "M1".into(),
                n1: d,
                n2: g,
                n3: sx,
                n4: None,
                nmos: true,
                vth: 1.0,
                kp: 2e-4,
                lambda: 0.0,
                gamma: 0.5,
                phi: 0.6,
                w: 10e-6,
                l: 1e-6,
                cgs: 0.0,
                cgd: 0.0,
                cgb: 0.0,
                cbd: 0.0,
                cbs: 0.0,
                bis: 1e-14,
                pb: 0.8,
                rd: 0.0,
                rs: 100.0,
                internal: Some([d, si]),
            });
            (s, si)
        };
        let solve = |name_the_bulk: bool| {
            let (mut s, si) = deck();
            if name_the_bulk
                && let Component::Mosfet { n4, .. } = &mut s.components.last_mut().unwrap()
            {
                *n4 = Some(si);
            }
            let dc = solve_dc(&s).unwrap();
            (dc.node_voltages[si], dc.source_currents[2])
        };
        let (implicit_v, implicit_i) = solve(false);
        let (explicit_v, explicit_i) = solve(true);
        assert_eq!(
            (implicit_v, implicit_i),
            (explicit_v, explicit_i),
            "an unnamed substrate is the intrinsic source: {implicit_v} V / {implicit_i} A \
             vs {explicit_v} V / {explicit_i} A"
        );
        // And the answer is not vacuous: the diode really does carry the
        // current, which is what makes the difference visible at all.
        assert!(
            implicit_i.abs() > 1e-3,
            "this deck must exercise the body diode: {implicit_i} A"
        );
    }

    #[test]
    fn ac_names_the_failure_instead_of_reading_past_the_operating_point() {
        let mut s = netlist_schematic("V1 in 0 DC 5 AC 1\nR1 in out 1k\nR2 out 0 1k\n");
        let dc = solve_dc(&s).unwrap();
        // Same schematic plus a diode, but the old operating point reused.
        let mut with_diode = s.clone();
        with_diode.add(Component::Diode {
            name: "D1".into(),
            n1: s.net_index("out"),
            n2: 0,
            is: 1e-14,
            vt: 0.02585,
        });
        let e = solve_ac(&with_diode, 1000.0, &dc)
            .expect_err("a stale operating point must be an error, not a panic");
        assert!(e.contains("operating point"), "{e}");
        assert!(solve_ac(&s, 1000.0, &dc).is_ok());
    }

    #[test]
    fn a_negative_ac_magnitude_is_named_not_reported_as_a_singular_matrix() {
        let mut s = netlist_schematic("V1 in 0 DC 5 AC 1\nR1 in out 1k\nR2 out 0 1k\n");
        if let Component::VoltageSource { ac_mag, .. } = &mut s.components[0] {
            *ac_mag = -1.0;
        }
        let e = solve_dc(&s).expect_err("a negative AC magnitude is rejected");
        assert!(e.contains("negative AC magnitude"), "{e}");
        assert!(e.contains("180"), "the message must name the way out: {e}");
    }

    #[test]
    fn a_conductance_that_overflows_is_named() {
        let s = netlist_schematic("I1 in 0 DC 1m\nR1 in 0 1e-320\n");
        let e = solve_dc(&s).expect_err("an overflowing conductance is rejected");
        assert!(e.contains("conductance overflows"), "{e}");
    }

    #[test]
    fn a_transient_never_reports_a_non_finite_sample() {
        // A resistance below the smallest normal has no finite conductance, and
        // an inductance whose L/dt overflows is only visible once dt is known.
        // Both stamps an `inf`, and because every Newton delta was then a NaN
        // the convergence test read `max(0, NaN) == 0` and called the step
        // converged: the run finished and every sample was NaN.
        let mut s = netlist_schematic("I1 a b DC 1m\nR1 a b 1e-320\nC1 b 0 1u\n");
        match solve_transient_uic(&s, 1e-3, 2e-3) {
            Ok(tr) => panic!(
                "expected a failure, got {:?}",
                tr.node_voltages[1][s.net_index("b")]
            ),
            Err(e) => assert!(e.contains("conductance overflows"), "{e}"),
        }
        // L/dt = 1e300/1e-300 overflows while the card itself is fine, so the
        // transient step is the only place this can be caught.
        let mut s = Schematic::new();
        let a = s.net_index("a");
        s.add(Component::Inductor {
            name: "L1".into(),
            n1: a,
            n2: 0,
            henries: 1e300,
        });
        s.add(Component::VoltageSource {
            name: "V1".into(),
            n1: a,
            n2: 0,
            dc: 0.0,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
        match solve_transient_uic(&s, 1e-300, 2e-300) {
            Ok(tr) => panic!("expected a failure, got {:?}", tr.node_voltages[1][a]),
            Err(e) => assert!(e.contains("not finite"), "{e}"),
        }
    }

    #[test]
    fn an_infinite_saturation_current_is_named() {
        let mut s = netlist_schematic("V1 in 0 DC 5\nR1 in a 1k\nD1 a 0\n");
        if let Component::Diode { is, .. } = &mut s.components[2] {
            *is = f64::INFINITY;
        }
        let e = solve_dc(&s).expect_err("an infinite IS is rejected");
        assert!(e.contains("finite IS"), "{e}");
    }

    // ---------------------------------------------------------------------
    // WC-01 T-02: the junction limiter's threshold.
    //
    // `vcrit` is the voltage above which `pnjlim` stops trusting the Newton
    // step, so its value decides *whether a circuit converges at all*: 0.5 V of
    // drift there changes the trajectory, not the last digit. Nothing pinned
    // it — the formula below was the only place it was written down, and the
    // audit's probes (mutants M02 `SQRT_2 -> 2` and S01 `+ 0.5 V`) both
    // survived the whole suite.
    //
    // SPICE3f5 `devsup.c`, `DEVpnjlim`, computes it as
    //
    // ```text
    //     vcrit = vt * log(vt / (sqrt(2) * SatCur))
    // ```
    //
    // which is where `sqrt(2)` comes from: it is the point where the linearised
    // and the true exponential first differ by `vt` under the two-sided
    // approximation SPICE uses near zero bias. The formula is written out here
    // from that line, deliberately not by calling `vcrit`.
    // ---------------------------------------------------------------------
    #[test]
    fn the_junction_limiter_threshold_is_spices_critical_voltage() {
        let from_spice = |is: f64, vt: f64| vt * (vt / (2.0f64.sqrt() * is)).ln();
        for (is, vt) in [
            (1e-14, VT), // the diode default and the card every test uses
            (1e-16, VT),
            (1e-12, VT),
            (1e-9, VT),
            (1e-14, 0.026), // a card that sets its own thermal voltage
            (1e-14, 1.0),   // and a deliberately absurd one
        ] {
            let got = vcrit(is, vt);
            let want = from_spice(is, vt);
            assert!(
                (got - want).abs() < 1e-9,
                "vcrit({is:e}, {vt:e}) = {got:.15e}, SPICE's {want:.15e}"
            );
        }
        // The values themselves, so the 1e-9 above is not doing the work: these
        // are the numbers `devsup.c` produces, one per decade of `is` at
        // VT = 25.85 mV, and they are pinned to 1e-12.
        for (is, pinned) in [
            (1e-16, 8.488970222265841e-1),
            (1e-14, 7.298533729187918e-1),
            (1e-12, 6.108097236109997e-1),
            (1e-9, 4.322442496493114e-1),
        ] {
            let got = vcrit(is, VT);
            assert!(
                (got - pinned).abs() < 1e-12,
                "vcrit({is:e}) = {got:.15e}, pinned {pinned:.15e}"
            );
        }
        assert!(
            (vcrit(1e-14, 0.026) - 7.342389332375763e-1).abs() < 1e-12,
            "vcrit with a 26 mV thermal voltage = {:.15e}",
            vcrit(1e-14, 0.026)
        );
        // A larger saturation current means a *smaller* critical voltage, and
        // the dependence is logarithmic: 0.5 V of drift in either direction is
        // about a decade of `is`, which is why a wrong constant silently
        // changes the limiter's whole job rather than the last digit.
        assert!(vcrit(1e-12, VT) < vcrit(1e-14, VT));
        assert!(vcrit(1e-14, VT) < vcrit(1e-16, VT));
    }

    /// The limiter `pnjlim` applies once `vnew` is past `vcrit`, written out
    /// from `devsup.c` again — and the three branches the constant selects
    /// between, which is what a wrong `vcrit` or a wrong `2 * vt` would change.
    #[test]
    fn the_junction_limiter_follows_spice_branch_by_branch() {
        let (vt, vc) = (VT, vcrit(1e-14, VT));
        // Below the threshold nothing is limited at all, however big the step:
        // `vcrit` is what switches the limiter on.
        assert_eq!(pnjlim(0.5, 0.0, vt, vc), 0.5);
        // Inside the threshold the step is under `2 * vt` and also passes:
        // 0.01 V < 2 * 25.85 mV.
        assert_eq!(pnjlim(0.6, 0.59, vt, vc), 0.6);
        // Past both, from a forward-biased old value: `vold + vt*ln(1 + dv/vt)`.
        // 0.6 + 0.02585*ln(1 + 0.3/0.02585) = 0.6655071713646491.
        let limited = pnjlim(0.9, 0.6, vt, vc);
        assert!(
            (limited - 0.6655071713646491).abs() < 1e-12,
            "limited step = {limited:.15e}"
        );
        // The `2 * vt` itself, which is the *other* half of the branch, and the
        // `vcrit` that has to be passed at the same time: 55 mV is over
        // `2 * vt` (51.7 mV) and under `3 * vt` (77.6 mV), and 0.735 V is over
        // `vcrit` (0.7299 V), so this step is limited where a limiter with a
        // wider gate would pass it through. The audit's R31 (`2 * vt -> 3 * vt`)
        // survived every test before this line.
        let edge = pnjlim(0.735, 0.68, vt, vc);
        assert!(
            (edge - 7.094763668640253e-1).abs() < 1e-12,
            "a 55 mV step past vcrit is over the gate: got {edge:.15e}"
        );
        // Past both, from `vold <= 0`: `vt*ln(vnew/vt)`, the logarithm taken
        // from zero bias. 0.02585*ln(0.9/0.02585) = 0.09176967559726121.
        let from_zero = pnjlim(0.9, 0.0, vt, vc);
        assert!(
            (from_zero - 0.09176967559726121).abs() < 1e-12,
            "step from zero bias = {from_zero:.15e}"
        );
        // A *falling* junction past the threshold: `1 + dv/vt` goes negative,
        // and the answer is the threshold itself rather than a NaN from `ln`.
        assert_eq!(pnjlim(0.75, 0.9, vt, vc), vc);
        // Reverse bias is never limited, and a PNP is the same function with
        // both voltages negated — `junction_limit` is exactly that.
        assert_eq!(pnjlim(-0.9, -0.6, vt, vc), -0.9);
        assert_eq!(
            junction_limit(-0.9, -0.6, vt, vc, false),
            -0.6655071713646491
        );
        assert_eq!(junction_limit(0.9, 0.6, vt, vc, true), 0.6655071713646491);
    }

    /// `limit_step` is the clamp the transient MOSFET inherits from DC
    /// (`limit_step(.., 2.0)`), plus the `±100 V` `Vgs` guard. Both exist to
    /// survive a diverged iterate, so the contract is two-sided: bound a finite
    /// step, and pass a non-finite one straight through instead of panicking in
    /// `f64::clamp`'s debug assertions.
    #[test]
    fn the_linearization_clamp_bounds_finite_steps_and_passes_the_rest_through() {
        assert_eq!(limit_step(5.0, 0.0, 2.0), 2.0);
        assert_eq!(limit_step(-5.0, 0.0, 2.0), -2.0);
        assert_eq!(limit_step(1.0, 0.0, 2.0), 1.0);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                !limit_step(bad, 0.0, 2.0).is_finite(),
                "{bad} must pass through untouched"
            );
            assert!(
                limit_step(1.0, bad, 2.0) == 1.0,
                "a non-finite old value must not clamp: {bad}"
            );
        }
    }

    // ---------------------------------------------------------------------
    // WC-01 T-01: the DC GMIN retry.
    //
    // The AC retry is gone (decision 01:D-02 variant (a)), so `GMIN` is only
    // stamped by `solve_with_fallback`. The audit's remaining probe was
    // `GMIN x 1000` (S04): *shrinking* gmin leaves every stranded node at 0 V,
    // because `gmin * v = 0` has the solution `v = 0` for any non-zero gmin —
    // but the retry stamps **every** node, so on a high-impedance node gmin
    // sits in parallel with the circuit's own conductance and the answer *does*
    // move. This deck is built so that it moves by 25% under S04 and by 5e-7
    // under the shipped constant.
    // ---------------------------------------------------------------------
    #[test]
    fn the_gmin_retry_rescues_the_island_without_moving_the_rest_of_the_circuit() {
        // `float` reaches ground through a capacitor, which stamps nothing in
        // DC: its row is empty, the strict solve is singular, and the retry is
        // what answers. No source pushes current into it, so this is SPICE's
        // ordinary GMIN case — 0 V, the conventional answer.
        let mut s = netlist_schematic("V1 in 0 DC 5\nR1 in mid 1e6\nR2 mid 0 1e6\nC1 float 0 1u\n");
        let (mid, float) = (s.net_index("mid"), s.net_index("float"));
        let dc = solve_dc(&s).expect("the retry must answer the stranded island");
        // The island reads the ground reference, not a voltage of its own.
        assert_eq!(dc.node_voltages[float], 0.0, "a stranded node is 0 V");
        // And the retry is a rescue, not a model change: `mid` sits behind a
        // 1 MOhm leg (1e-6 S), six orders of magnitude above `GMIN`, so the
        // divider must still be half of 5 V. Measured 2.499998750000625 V —
        // the 1.25e-6 V of slack is gmin itself, 1e-12 S in parallel with the
        // 2e-6 S of the two legs. Under S04 (1e-9 S) the same deck answers
        // 2.375 V, and under M30 (1e-3 S) it answers ~0.
        assert!(
            (dc.node_voltages[mid] - 2.5).abs() < 1e-3,
            "V(mid) = {} V: the retry must not become a conductance",
            dc.node_voltages[mid]
        );
    }
}
