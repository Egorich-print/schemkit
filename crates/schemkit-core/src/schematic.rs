//! Schematic graph model: nets and components.

use serde::{Deserialize, Serialize};

/// Time-domain waveform for an independent source.
///
/// Reference (LTspice/Micro-Cap/PSpice style): a source may be a fixed DC
/// value, a pulse (for transient), or a sine (for transient/AC stimulus).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SourceWaveform {
    /// Constant value (the `dc` field of the source).
    Dc,
    /// Pulsed source: `v1` (initial) -> `v2` (pulsed) after delay `td`,
    /// rising in `tr`, falling in `tf`, with on-width `pw` and period `period`.
    Pulse {
        v1: f64,
        v2: f64,
        td: f64,
        tr: f64,
        tf: f64,
        pw: f64,
        period: f64,
    },
    /// Piecewise-linear source: `(t0, v0), (t1, v1), …` with linear
    /// interpolation, held flat before the first and after the last point.
    Pwl { points: Vec<(f64, f64)> },
    /// Sinusoidal source: `vo + va*sin(2*pi*freq*(t - td)) * exp(-theta*(t - td))`.
    Sine {
        vo: f64,
        va: f64,
        freq: f64,
        td: f64,
        theta: f64,
    },
    /// Exponential source: `v1` until `td1`, rising to `v2` with time constant
    /// `tau1`, then decaying back towards `v1` from `td2` with time constant
    /// `tau2`.
    Exp {
        v1: f64,
        v2: f64,
        td1: f64,
        tau1: f64,
        td2: f64,
        tau2: f64,
    },
    /// Single-sideband frequency-modulated source:
    /// `vo + va*sin(2*pi*fc*t + mdfs*sin(2*pi*fs*t))`.
    Sffm {
        vo: f64,
        va: f64,
        fc: f64,
        mdfs: f64,
        fs: f64,
    },
}

impl Default for SourceWaveform {
    fn default() -> Self {
        SourceWaveform::Dc
    }
}

impl SourceWaveform {
    /// Numeric parameters of the waveform (empty for DC).
    pub fn values(&self) -> Vec<f64> {
        match self {
            SourceWaveform::Dc => Vec::new(),
            SourceWaveform::Pulse {
                v1,
                v2,
                td,
                tr,
                tf,
                pw,
                period,
            } => {
                vec![*v1, *v2, *td, *tr, *tf, *pw, *period]
            }
            SourceWaveform::Pwl { points } => points.iter().flat_map(|(t, v)| [*t, *v]).collect(),
            SourceWaveform::Sine {
                vo,
                va,
                freq,
                td,
                theta,
            } => vec![*vo, *va, *freq, *td, *theta],
            SourceWaveform::Exp {
                v1,
                v2,
                td1,
                tau1,
                td2,
                tau2,
            } => vec![*v1, *v2, *td1, *tau1, *td2, *tau2],
            SourceWaveform::Sffm {
                vo,
                va,
                fc,
                mdfs,
                fs,
            } => vec![*vo, *va, *fc, *mdfs, *fs],
        }
    }

    /// Value of the waveform at time `t` (seconds). Returns `None` for DC so
    /// the caller can fall back to the source's `dc` field.
    pub fn at(&self, t: f64) -> Option<f64> {
        match self {
            SourceWaveform::Dc => None,
            SourceWaveform::Pulse {
                v1,
                v2,
                td,
                tr,
                tf,
                pw,
                period,
            } => {
                if *period <= 0.0 {
                    // single pulse
                    if t < *td {
                        return Some(*v1);
                    }
                    if t < *td + *tr {
                        let r = (t - *td) / *tr;
                        return Some(*v1 + (*v2 - *v1) * r);
                    }
                    if t < *td + *tr + *pw {
                        return Some(*v2);
                    }
                    if t < *td + *tr + *pw + *tf {
                        let r = (t - *td - *tr - *pw) / *tf;
                        return Some(*v2 + (*v1 - *v2) * r);
                    }
                    return Some(*v1);
                }
                let mut tt = t - *td;
                if tt < 0.0 {
                    return Some(*v1);
                }
                if *period > 0.0 {
                    tt = tt.rem_euclid(*period);
                }
                if tt < *tr {
                    let r = if *tr > 0.0 { tt / *tr } else { 1.0 };
                    return Some(*v1 + (*v2 - *v1) * r);
                }
                if tt < *tr + *pw {
                    return Some(*v2);
                }
                if tt < *tr + *pw + *tf {
                    let r = if *tf > 0.0 {
                        (tt - *tr - *pw) / *tf
                    } else {
                        1.0
                    };
                    return Some(*v2 + (*v1 - *v2) * r);
                }
                Some(*v1)
            }
            SourceWaveform::Pwl { points } => {
                let Some(&(first_t, first_v)) = points.first() else {
                    return Some(0.0);
                };
                if t <= first_t {
                    return Some(first_v);
                }
                for w in points.windows(2) {
                    let (t0, v0) = w[0];
                    let (t1, v1) = w[1];
                    if t <= t1 {
                        if t1 <= t0 {
                            return Some(v1);
                        }
                        return Some(v0 + (v1 - v0) * (t - t0) / (t1 - t0));
                    }
                }
                points.last().map(|p| p.1)
            }
            SourceWaveform::Sine {
                vo,
                va,
                freq,
                td,
                theta,
            } => {
                if t < *td {
                    return Some(*vo);
                }
                let dt = t - *td;
                let w = 2.0 * std::f64::consts::PI * *freq;
                let env = if *theta != 0.0 {
                    (-*theta * dt).exp()
                } else {
                    1.0
                };
                Some(*vo + *va * (w * dt).sin() * env)
            }
            SourceWaveform::Exp {
                v1,
                v2,
                td1,
                tau1,
                td2,
                tau2,
            } => {
                if t < *td1 {
                    return Some(*v1);
                }
                // A non-positive time constant means "instantly", the same reading
                // `PULSE` already gives its rise/fall times.
                let peak = if *tau1 > 0.0 {
                    *v1 + (*v2 - *v1) * (1.0 - (-(t - *td1) / *tau1).exp())
                } else {
                    *v2
                };
                if t < *td2 {
                    return Some(peak);
                }
                Some(if *tau2 > 0.0 {
                    peak + (*v1 - peak) * (1.0 - (-(t - *td2) / *tau2).exp())
                } else {
                    *v1
                })
            }
            SourceWaveform::Sffm {
                vo,
                va,
                fc,
                mdfs,
                fs,
            } => {
                let tau = std::f64::consts::TAU;
                Some(*vo + *va * (tau * *fc * t + *mdfs * (tau * *fs * t).sin()).sin())
            }
        }
    }
}

/// A named net. Index 0 is always the ground/reference net (0 V).
#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    pub name: String,
}

/// Basic circuit components supported by the MVP solver.
#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    /// Resistor, positive current flows n1 -> n2.
    Resistor {
        name: String,
        n1: usize,
        n2: usize,
        ohms: f64,
    },
    /// Capacitor (transient via companion model).
    Capacitor {
        name: String,
        n1: usize,
        n2: usize,
        farads: f64,
    },
    /// Inductor (transient via companion model).
    Inductor {
        name: String,
        n1: usize,
        n2: usize,
        henries: f64,
    },
    /// Independent voltage source; positive terminal n1. `dc` value in volts.
    /// `ac_mag` is the small-signal magnitude for AC analysis. `ac_phase` is the
    /// phase in degrees. `wave` is the optional time-varying waveform for transient analysis.
    VoltageSource {
        name: String,
        n1: usize,
        n2: usize,
        dc: f64,
        ac_mag: f64,
        ac_phase: f64,
        wave: SourceWaveform,
    },
    /// Independent current source: a positive value flows from n1 through the
    /// source to n2, as in SPICE. `ac_mag` is
    /// the small-signal magnitude for AC analysis; `ac_phase` is the phase in degrees.
    /// `wave` the optional transient waveform.
    CurrentSource {
        name: String,
        n1: usize,
        n2: usize,
        dc: f64,
        ac_mag: f64,
        ac_phase: f64,
        wave: SourceWaveform,
    },
    /// P-N diode: anode n1, cathode n2. Shockley model I = Is*(exp(Vd/Vt)-1).
    Diode {
        name: String,
        n1: usize,
        n2: usize,
        is: f64,
        vt: f64,
    },
    /// Voltage-controlled voltage source: V(n1) - V(n2) = gain * (V(c1) - V(c2)).
    Vcvs {
        name: String,
        n1: usize,
        n2: usize,
        c1: usize,
        c2: usize,
        gain: f64,
    },
    /// Voltage-controlled current source: a positive `gain * (V(c1) - V(c2))`
    /// flows from n1 through the source to n2, as in SPICE.
    Vccs {
        name: String,
        n1: usize,
        n2: usize,
        c1: usize,
        c2: usize,
        gain: f64,
    },
    /// Current-controlled current source: a positive `gain * I(sense)` flows from
    /// n1 through the source to n2, as in SPICE, where `I(sense)` is the current
    /// through a voltage source named `sense`.
    Cccs {
        name: String,
        n1: usize,
        n2: usize,
        sense: String,
        gain: f64,
    },
    /// Current-controlled voltage source: V(n1) - V(n2) = gain * I(sense),
    /// where `I(sense)` is the current through a voltage source named `sense`.
    Ccvs {
        name: String,
        n1: usize,
        n2: usize,
        sense: String,
        gain: f64,
    },
    /// Bipolar transistor: collector, base, emitter. Ebers–Moll transport model
    /// with the Early effect, junction capacitances and optional ohmic
    /// parasitics.
    Bjt {
        name: String,
        nc: usize,
        nb: usize,
        ne: usize,
        /// NPN when true, PNP otherwise.
        npn: bool,
        /// Saturation current.
        is: f64,
        /// Forward / reverse current gain.
        bf: f64,
        br: f64,
        /// Early voltage (0 disables the base-width effect).
        vaf: f64,
        /// Base-emitter / base-collector / substrate junction capacitances.
        cje: f64,
        cjc: f64,
        cjs: f64,
        /// Omic base/collector/emitter resistances; 0 means ideal terminal.
        rb: f64,
        rc: f64,
        re: f64,
        /// Forward / reverse transit (diffusion) charges.
        tf: f64,
        tr: f64,
        /// Base-emitter / base-collector leakage saturation currents.
        ise: f64,
        isc: f64,
        /// High-level injection (quasi-saturation) knee currents; 0 disables.
        ikf: f64,
        ikr: f64,
        /// Forward / reverse transport emission (ideality) coefficients.
        nf: f64,
        nr: f64,
        /// Base-emitter / base-collector *leakage* emission coefficients
        /// (SPICE `NE`/`NC`, defaults 1.5 / 2.0). Named `_coef` because
        /// `nc`/`ne` on this variant are already the collector/emitter nodes.
        ne_coef: f64,
        nc_coef: f64,
        /// Intrinsic `[collector, base, emitter]` nodes when an ohmic parasitic
        /// is present; the external terminals reach them through the
        /// resistances above.
        internal: Option<[usize; 3]>,
    },
    /// Behavioural source: `I = <expr>` or `V = <expr>`, evaluated from node
    /// voltages and voltage-source currents (see [`crate::expr`]).
    Behavioral {
        name: String,
        n1: usize,
        n2: usize,
        /// `true` for a voltage-type source (which adds a branch unknown).
        is_voltage: bool,
        expr: crate::expr::Expr,
        /// Original expression text (kept so the netlist round-trips verbatim).
        src: String,
    },
    /// MOSFET: drain n1, gate n2, source n3, bulk n4 (optional, defaults to source).
    /// SPICE Level 1 (`VTO`, `KP`, `LAMBDA`, `GAMMA`, `PHI`, `W`, `L`) plus the
    /// fixed gate capacitances used by the transient/AC stamps.
    Mosfet {
        name: String,
        n1: usize,
        n2: usize,
        n3: usize,
        n4: Option<usize>,
        nmos: bool,
        vth: f64,
        kp: f64,
        lambda: f64,
        gamma: f64,
        phi: f64,
        w: f64,
        l: f64,
        cgs: f64,
        cgd: f64,
        cgb: f64,
        /// Bulk junction capacitances (drain-bulk, source-bulk) and the
        /// saturation current of the two body diodes.
        cbd: f64,
        cbs: f64,
        bis: f64,
        /// Built-in potential of the bulk junctions (SPICE `PB`).
        pb: f64,
        /// Ohmic drain/source resistances; 0 means an ideal pin.
        rd: f64,
        rs: f64,
        /// Intrinsic `[drain, source]` nodes when an ohmic parasitic exists.
        internal: Option<[usize; 2]>,
    },
}

impl Component {
    /// Node indices touched by this component.
    pub fn nodes(&self) -> (usize, usize) {
        match self {
            Component::Resistor { n1, n2, .. }
            | Component::Capacitor { n1, n2, .. }
            | Component::Inductor { n1, n2, .. }
            | Component::VoltageSource { n1, n2, .. }
            | Component::CurrentSource { n1, n2, .. }
            | Component::Diode { n1, n2, .. }
            | Component::Vcvs { n1, n2, .. }
            | Component::Vccs { n1, n2, .. }
            | Component::Cccs { n1, n2, .. }
            | Component::Ccvs { n1, n2, .. }
            | Component::Mosfet { n1, n2, .. } => (*n1, *n2),
            Component::Bjt { nb, nc, .. } => (*nb, *nc),
            Component::Behavioral { n1, n2, .. } => (*n1, *n2),
        }
    }

    /// Intrinsic `[drain, source]` nodes: the internal ones when the
    /// transistor carries ohmic parasitics, otherwise the external pins.
    pub fn mosfet_nodes(&self) -> [usize; 2] {
        match self {
            Component::Mosfet {
                n1, n3, internal, ..
            } => internal.unwrap_or([*n1, *n3]),
            _ => [0, 0],
        }
    }

    /// Bulk node of a MOSFET, defaulting to the source when the instance ties
    /// the bulk to the source (the common 3-terminal MOSFET).
    pub fn mosfet_bulk(&self) -> usize {
        match self {
            Component::Mosfet { n3, n4, .. } => n4.unwrap_or(*n3),
            _ => 0,
        }
    }

    /// Intrinsic `[collector, base, emitter]` nodes: the internal ones when the
    /// transistor carries ohmic parasitics, otherwise the external terminals.
    pub fn bjt_nodes(&self) -> [usize; 3] {
        match self {
            Component::Bjt {
                nc,
                nb,
                ne,
                internal,
                ..
            } => internal.unwrap_or([*nc, *nb, *ne]),
            _ => [0, 0, 0],
        }
    }

    /// DC/operating voltage of a voltage source (waveform fallback to `dc`).
    pub fn source_voltage(&self, t: f64) -> Option<f64> {
        match self {
            Component::VoltageSource { dc, wave, .. } => wave.at(t).or(Some(*dc)),
            _ => None,
        }
    }

    /// Current of an independent current source at time `t` (waveform fallback
    /// to `dc`).
    pub fn source_current(&self, t: f64) -> Option<f64> {
        match self {
            Component::CurrentSource { dc, wave, .. } => wave.at(t).or(Some(*dc)),
            _ => None,
        }
    }

    /// Every net index this device touches, including control and substrate
    /// terminals (used by the solver preflight).
    pub fn all_nodes(&self) -> Vec<usize> {
        match self {
            Component::Bjt {
                nc,
                nb,
                ne,
                internal,
                ..
            } => {
                let mut v = vec![*nc, *nb, *ne];
                if let Some([c, b, e]) = internal {
                    v.extend_from_slice(&[*c, *b, *e]);
                }
                v
            }
            Component::Mosfet {
                n1,
                n2,
                n3,
                n4,
                internal,
                ..
            } => {
                let mut v = vec![*n1, *n2, *n3, n4.unwrap_or(*n3)];
                if let Some([d, s]) = internal {
                    v.extend_from_slice(&[*d, *s]);
                }
                v
            }
            Component::Vcvs { n1, n2, c1, c2, .. } | Component::Vccs { n1, n2, c1, c2, .. } => {
                vec![*n1, *n2, *c1, *c2]
            }
            _ => {
                let (a, b) = self.nodes();
                vec![a, b]
            }
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Component::Resistor { name, .. }
            | Component::Capacitor { name, .. }
            | Component::Inductor { name, .. }
            | Component::VoltageSource { name, .. }
            | Component::CurrentSource { name, .. }
            | Component::Diode { name, .. }
            | Component::Vcvs { name, .. }
            | Component::Vccs { name, .. }
            | Component::Cccs { name, .. }
            | Component::Ccvs { name, .. }
            | Component::Bjt { name, .. }
            | Component::Behavioral { name, .. }
            | Component::Mosfet { name, .. } => name,
        }
    }
}

/// A schematic: named nets plus a list of components.
#[derive(Debug, Clone, Default)]
pub struct Schematic {
    pub nets: Vec<Net>,
    pub components: Vec<Component>,
}

impl Schematic {
    pub fn new() -> Self {
        // Net 0 is ground.
        let mut s = Self::default();
        s.nets.push(Net { name: "0".into() });
        s
    }

    /// Add a net (if not present) and return its index.
    pub fn net_index(&mut self, name: &str) -> usize {
        for (i, n) in self.nets.iter().enumerate() {
            if n.name == name {
                return i;
            }
        }
        self.nets.push(Net { name: name.into() });
        self.nets.len() - 1
    }

    /// Allocates the intrinsic nodes a BJT needs when its model carries ohmic
    /// parasitics, and normalizes the resistances to zero when it does not.
    pub fn bjt_ohmic(
        &mut self,
        name: &str,
        (rb, rc, re): (f64, f64, f64),
    ) -> (Option<[usize; 3]>, (f64, f64, f64)) {
        if rb <= 0.0 && rc <= 0.0 && re <= 0.0 {
            return (None, (0.0, 0.0, 0.0));
        }
        let sfx = format!("__int_{}", name.to_ascii_lowercase());
        let nodes = [
            self.net_index(&format!("{sfx}c")),
            self.net_index(&format!("{sfx}b")),
            self.net_index(&format!("{sfx}e")),
        ];
        (Some(nodes), (rb, rc, re))
    }

    /// Allocates the intrinsic nodes a MOSFET needs when its model carries ohmic
    /// parasitics, and normalizes the resistances to zero when it does not.
    pub fn mosfet_ohmic(
        &mut self,
        name: &str,
        (rd, rs): (f64, f64),
    ) -> (Option<[usize; 2]>, (f64, f64)) {
        if rd <= 0.0 && rs <= 0.0 {
            return (None, (0.0, 0.0));
        }
        let sfx = format!("__int_{}", name.to_ascii_lowercase());
        (
            Some([
                self.net_index(&format!("{sfx}d")),
                self.net_index(&format!("{sfx}s")),
            ]),
            (rd, rs),
        )
    }

    pub fn add(&mut self, c: Component) {
        self.components.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_is_net_zero() {
        let s = Schematic::new();
        assert_eq!(s.nets[0].name, "0");
    }

    #[test]
    fn nets_are_deduplicated() {
        let mut s = Schematic::new();
        let a = s.net_index("a");
        let a2 = s.net_index("a");
        let b = s.net_index("b");
        assert_eq!(a, a2);
        assert_ne!(a, b);
    }

    #[test]
    fn pulse_waveform_rises_and_falls() {
        let w = SourceWaveform::Pulse {
            v1: 0.0,
            v2: 5.0,
            td: 0.0,
            tr: 1.0,
            tf: 1.0,
            pw: 2.0,
            period: 0.0,
        };
        assert!((w.at(-1.0).unwrap() - 0.0).abs() < 1e-12);
        assert!((w.at(0.5).unwrap() - 2.5).abs() < 1e-12);
        assert!((w.at(1.5).unwrap() - 5.0).abs() < 1e-12);
        assert!((w.at(3.5).unwrap() - 2.5).abs() < 1e-12);
        assert!((w.at(4.5).unwrap() - 0.0).abs() < 1e-12);
    }

    #[test]
    fn sine_waveform_at_zero() {
        let w = SourceWaveform::Sine {
            vo: 0.0,
            va: 1.0,
            freq: 1.0,
            td: 0.0,
            theta: 0.0,
        };
        assert!((w.at(0.0).unwrap() - 0.0).abs() < 1e-12);
        assert!((w.at(0.25).unwrap() - 1.0).abs() < 1e-12);
    }
}
