//! Project: a saveable schematic with geometry (component positions, wires),
//! analysis settings, and compilation to a simulation [`Schematic`].
//!
//! The electrical model is the [`Schematic`](crate::Schematic); a `Project`
//! additionally carries canvas layout (positions, pin coordinates, wires) that
//! the UI renders and that round-trips through the `.skproj` JSON format. There
//! is no in-app editor yet, so the geometry is read-only for the simulation. Net names on component pins define
//! connectivity: pins that share a net name are electrically connected. The
//! ground net must be named `0` (a `GND` symbol assigns its pin to `0`).

use serde::{Deserialize, Serialize};

use crate::schematic::{Component, Schematic, SourceWaveform};

/// Catalog kind of a placeable component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ComponentKind {
    Resistor,
    Capacitor,
    Inductor,
    VoltageSource,
    CurrentSource,
    Diode,
    Ground,
    /// Power-rail symbol (e.g. `+12V`): a visual marker only, no electrical
    /// model. Its pin sits on the rail named by its net.
    Power,
    /// Current-controlled current source (CCCS, SPICE F)
    Cccs,
    /// Current-controlled voltage source (CCVS, SPICE H)
    Ccvs,
    /// MOSFET (Level 1 model)
    Mosfet,
    /// Light-emitting diode (diode with a visible-light forward voltage).
    Led,
    /// Potentiometer: A·W + W·B resistances set by `wiper` ∈ [0,1].
    Potentiometer,
    /// Ideal single-ended op-amp: `V(out) = A·(V+ − V−)` (A very large).
    OpAmp,
    /// К140УД12 / LM13600-class operational transconductance amplifier.
    /// Pins: BAL1, −IN, +IN, V−, BAL2, OUT, V+, ISET.
    Ud1208,
    /// Bipolar transistor (Ebers–Moll). Params: IS, BF, BR, NPN.
    Bjt,
    /// Connector / jack / port: mechanical pins, no electrical model.
    Connector,
    /// Switch / push-button: conducts when `closed`.
    Switch,
}

impl ComponentKind {
    /// Human-readable SPICE-like prefix used when auto-naming instances.
    pub fn prefix(&self) -> char {
        match self {
            ComponentKind::Resistor => 'R',
            ComponentKind::Capacitor => 'C',
            ComponentKind::Inductor => 'L',
            ComponentKind::VoltageSource => 'V',
            ComponentKind::CurrentSource => 'I',
            ComponentKind::Diode | ComponentKind::Led => 'D',
            ComponentKind::Potentiometer => 'R',
            ComponentKind::Ground => 'G',
            ComponentKind::Power => 'P',
            ComponentKind::Cccs => 'F',
            ComponentKind::Ccvs => 'H',
            ComponentKind::Mosfet => 'M',
            ComponentKind::OpAmp => 'U',
            ComponentKind::Ud1208 => 'U',
            ComponentKind::Connector => 'J',
            ComponentKind::Switch => 'S',
            ComponentKind::Bjt => 'Q',
        }
    }

    /// Stable machine-readable name (also used by the UI graph payload).
    pub fn as_str(&self) -> &'static str {
        match self {
            ComponentKind::Resistor => "resistor",
            ComponentKind::Capacitor => "capacitor",
            ComponentKind::Inductor => "inductor",
            ComponentKind::VoltageSource => "vsource",
            ComponentKind::CurrentSource => "isource",
            ComponentKind::Diode => "diode",
            ComponentKind::Ground => "ground",
            ComponentKind::Power => "power",
            ComponentKind::Cccs => "cccs",
            ComponentKind::Ccvs => "ccvs",
            ComponentKind::Mosfet => "mosfet",
            ComponentKind::Led => "led",
            ComponentKind::Potentiometer => "potentiometer",
            ComponentKind::OpAmp => "opamp",
            ComponentKind::Ud1208 => "ud1208",
            ComponentKind::Connector => "connector",
            ComponentKind::Switch => "switch",
            ComponentKind::Bjt => "bjt",
        }
    }

    /// Number of pins the solver actually uses. `Connector` is 0 (no model).
    pub fn electrical_pins(&self) -> usize {
        match self {
            ComponentKind::Ground | ComponentKind::Power => 1,
            ComponentKind::Connector => 0,
            ComponentKind::Bjt => 3,
            ComponentKind::Potentiometer => 3,
            ComponentKind::OpAmp => 3,
            ComponentKind::Ud1208 => 8,
            ComponentKind::Mosfet => 4,
            _ => 2,
        }
    }
}

/// One component instance on the schematic canvas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectComponent {
    /// Unique instance id (e.g. "R1").
    pub id: String,
    pub kind: ComponentKind,
    /// Primary value: R = ohms, C = farads, L = henries, V/I = dc volts/amps.
    /// For Cccs/Ccvs: gain factor.
    pub value: f64,
    /// Original value text as written in the source (`"1k"`, `"TL072"`), kept
    /// for display and for board/schematic parity checks.
    #[serde(default)]
    pub value_text: String,
    /// Small-signal AC magnitude (voltage/current sources only).
    #[serde(default)]
    pub ac_mag: f64,
    /// Small-signal AC phase in degrees (voltage/current sources only).
    #[serde(default)]
    pub ac_phase: f64,
    /// Diode model params (IS, VT), CCCS/CCVS sense source name, and any extras.
    #[serde(default)]
    pub params: std::collections::HashMap<String, f64>,
    /// Time-varying waveform for sources (None => DC only).
    #[serde(default)]
    pub wave: Option<SourceWaveform>,
    /// For CCCS/CCVS: name of the voltage source whose current is sensed.
    #[serde(default)]
    pub sense: String,
    /// Net name per pin, in the same order as the component's electrical pins.
    pub nets: Vec<String>,
    /// Canvas position (grid units / pixels).
    pub x: f64,
    pub y: f64,
    /// Rotation in degrees (0, 90, 180, 270).
    #[serde(default)]
    pub rotation: f64,
    /// Absolute pin coordinates in schematic units, when imported from CAD.
    /// Optional: used for faithful geometry rendering (empty for hand-authored
    /// projects, which are laid out from `x`/`y`).
    #[serde(default)]
    pub pin_pts: Vec<[f64; 2]>,
    /// Human/tool readable label per pin (parallel to `nets` / `pin_pts`),
    /// e.g. `"3:V+"` or `"1"`.
    #[serde(default)]
    pub pin_labels: Vec<String>,
    /// CAD symbol graphics (transformed to sheet coordinates) for faithful
    /// rendering of the real symbol (op-amps, jacks, USB-C, ...).
    #[serde(default)]
    pub shapes: Vec<Shape>,
    /// Potentiometer wiper position in `[0, 1]` (0 = pin A, 1 = pin B).
    #[serde(default = "half")]
    pub wiper: f64,
    /// Switch / push-button state: `true` = closed (conducting).
    #[serde(default)]
    pub closed: bool,
    /// True for auto-generated helper parts (e.g. idealized rail sources):
    /// they are solved but not drawn on the sheet.
    #[serde(default)]
    pub synthetic: bool,
}

/// A visual wire connecting two pins (for the editor). Connectivity is enforced
/// by shared net names; wires are stored so the editor can redraw them and so
/// two unlabeled pins can be linked by assigning them a common net.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wire {
    pub from: WireEnd,
    pub to: WireEnd,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireEnd {
    pub component: String,
    pub pin: usize,
}

/// A graphic primitive of an imported CAD symbol, in sheet coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Shape {
    /// Open or filled polygon (rectangles are emitted as 4-point polygons).
    Poly {
        pts: Vec<[f64; 2]>,
        #[serde(default)]
        fill: bool,
        #[serde(default)]
        width: f64,
    },
    /// Circle (rotation/mirror invariant).
    Circle {
        c: [f64; 2],
        r: f64,
        #[serde(default)]
        fill: bool,
        #[serde(default)]
        width: f64,
    },
}

/// A net label (local `label` or `global_label`) placed on the schematic.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetLabel {
    pub text: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub angle: f64,
    /// `true` for a global label (drawn with an outline).
    #[serde(default)]
    pub global: bool,
}

fn half() -> f64 {
    0.5
}

/// Transient analysis settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranConfig {
    pub tstep: f64,
    pub tstop: f64,
}

impl Default for TranConfig {
    fn default() -> Self {
        TranConfig {
            tstep: 1e-3,
            tstop: 0.01,
        }
    }
}

/// AC small-signal sweep settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcConfig {
    /// Start frequency (Hz).
    pub f0: f64,
    /// Stop frequency (Hz).
    pub f1: f64,
    /// Number of points (logarithmically spaced).
    pub points: usize,
}

impl Default for AcConfig {
    fn default() -> Self {
        AcConfig {
            f0: 1.0,
            f1: 1000.0,
            points: 50,
        }
    }
}

/// A complete, saveable SchemKit project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub title: String,
    pub components: Vec<ProjectComponent>,
    pub wires: Vec<Wire>,
    /// Absolute wire segments `[x1, y1, x2, y2]` imported from CAD, kept so the
    /// schematic can be drawn with its original geometry.
    #[serde(default)]
    pub sketch: Vec<[f64; 4]>,
    /// Net name for each entry in `sketch` (parallel array), for net colouring.
    #[serde(default)]
    pub sketch_nets: Vec<String>,
    /// Net labels placed on the sheet (local + global), for faithful rendering.
    #[serde(default)]
    pub labels: Vec<NetLabel>,
    /// No-connect markers (`[x, y]`), i.e. pins the designer deliberately left open.
    #[serde(default)]
    pub no_connects: Vec<[f64; 2]>,
    #[serde(default)]
    pub import_diagnostics: Vec<String>,
    /// The importer could not read everything the source document holds, so
    /// this project is a **subset** of it. Set for a `.kicad_sch` with no
    /// symbols at all (a valid KiCAD project — an enclosure drawing, a
    /// mechanical sheet — which the text importer used to reject outright), and
    /// reserved for future partial reads.
    ///
    /// It exists because silence here is a false all-clear: `parity` on such a
    /// project compares nothing and used to report `PARITY OK` at exit 0.
    /// [`Project::is_complete`] is what a caller should check, and
    /// [`crate::pcb::parity`] turns it into a difference rather than a pass.
    #[serde(default)]
    pub partial: bool,
    #[serde(default)]
    pub tran: Option<TranConfig>,
    #[serde(default)]
    pub ac: Option<AcConfig>,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            title: "Untitled".into(),
            components: Vec::new(),
            wires: Vec::new(),
            sketch: Vec::new(),
            sketch_nets: Vec::new(),
            labels: Vec::new(),
            no_connects: Vec::new(),
            import_diagnostics: Vec::new(),
            partial: false,
            tran: None,
            ac: None,
        }
    }
}

impl Project {
    /// Whether this project holds everything its source document does.
    ///
    /// `false` means the importer gave up on part of the input, so any
    /// comparison built from it is a statement about less than the design — see
    /// [`Project::partial`].
    pub fn is_complete(&self) -> bool {
        !self.partial
    }

    /// Compile the project into a simulation [`Schematic`].
    ///
    /// Net names map to node indices; the net named `0` is the reference
    /// (ground). A `Ground` component forces its pin's net to `0`.
    pub fn compile(&self) -> Result<Schematic, String> {
        let mut sch = Schematic::new();
        let mut counters: std::collections::HashMap<char, usize> = std::collections::HashMap::new();
        let ground_aliases: std::collections::HashSet<String> = self
            .components
            .iter()
            .filter(|component| component.kind == ComponentKind::Ground)
            .flat_map(|component| component.nets.iter())
            .filter(|net| !net.trim().is_empty())
            .map(|net| net.trim().to_string())
            .collect();

        let mut comps: Vec<ProjectComponent> = self.components.clone();
        for (component_index, c) in comps.iter_mut().enumerate() {
            let required_pins = c.kind.electrical_pins();
            if c.nets.len() < required_pins {
                return Err(format!(
                    "component '{}' has {} required electrical pin(s), but only {} net(s) were provided",
                    c.id,
                    required_pins,
                    c.nets.len()
                ));
            }
            for (pin_index, n) in c.nets.iter_mut().enumerate() {
                let is_open = n.trim().is_empty();
                let is_ground_alias = ground_aliases.contains(n.trim());
                if is_open {
                    *n = format!("__open__{component_index}_{}_{pin_index}", c.id);
                } else if is_ground_alias {
                    *n = "0".to_string();
                }
            }
            if c.kind == ComponentKind::Ground && !c.nets.is_empty() {
                // a ground symbol ties its pin to the reference net
                c.nets[0] = "0".to_string();
            }
        }

        for c in &comps {
            // Ground is the reference net; connectors are mechanical only.
            if matches!(
                c.kind,
                ComponentKind::Ground | ComponentKind::Power | ComponentKind::Connector
            ) {
                continue;
            }
            let n1 = sch.net_index(&c.nets[0]);
            let n2 = if c.kind.electrical_pins() >= 2 {
                sch.net_index(&c.nets[1])
            } else {
                0
            };

            let name = if c.id.is_empty() {
                let p = c.kind.prefix();
                let n = counters.entry(p).or_insert(0);
                *n += 1;
                format!("{}{}", p, n)
            } else {
                c.id.clone()
            };

            // Potentiometer: A–W and W–B resistances set by the wiper position.
            if c.kind == ComponentKind::Potentiometer {
                let w = c.wiper.clamp(0.0, 1.0);
                let wnet = sch.net_index(&c.nets[1]);
                let bnet = sch.net_index(&c.nets[2]);
                let r_a = (c.value * (1.0 - w)).max(1e-3);
                let r_b = (c.value * w).max(1e-3);
                sch.add(Component::Resistor {
                    name: format!("{name}A"),
                    n1,
                    n2: wnet,
                    ohms: r_a,
                });
                sch.add(Component::Resistor {
                    name: format!("{name}B"),
                    n1: wnet,
                    n2: bnet,
                    ohms: r_b,
                });
                continue;
            }

            let comp = match c.kind {
                ComponentKind::Resistor => Component::Resistor {
                    name,
                    n1,
                    n2,
                    ohms: c.value,
                },
                ComponentKind::Capacitor => Component::Capacitor {
                    name,
                    n1,
                    n2,
                    farads: c.value,
                },
                ComponentKind::Inductor => Component::Inductor {
                    name,
                    n1,
                    n2,
                    henries: c.value,
                },
                ComponentKind::VoltageSource => Component::VoltageSource {
                    name,
                    n1,
                    n2,
                    dc: c.value,
                    ac_mag: c.ac_mag,
                    ac_phase: c.ac_phase,
                    wave: c.wave.clone().unwrap_or(SourceWaveform::Dc),
                },
                ComponentKind::CurrentSource => Component::CurrentSource {
                    name,
                    n1,
                    n2,
                    dc: c.value,
                    ac_mag: c.ac_mag,
                    ac_phase: c.ac_phase,
                    wave: c.wave.clone().unwrap_or(SourceWaveform::Dc),
                },
                ComponentKind::Bjt => {
                    let npn = c.params.get("NPN").copied().unwrap_or(1.0) != 0.0;
                    let is = c.params.get("IS").copied().unwrap_or(1e-14);
                    let bf = c.params.get("BF").copied().unwrap_or(100.0);
                    let br = c.params.get("BR").copied().unwrap_or(1.0);
                    let emitter = sch.net_index(&c.nets[2]);
                    let ohmic = (
                        c.params.get("RB").copied().unwrap_or(0.0),
                        c.params.get("RC").copied().unwrap_or(0.0),
                        c.params.get("RE").copied().unwrap_or(0.0),
                    );
                    let (internal, (rb, rc, re)) = sch.bjt_ohmic(&name, ohmic);
                    sch.add(Component::Bjt {
                        name,
                        nc: n1,
                        nb: n2,
                        ne: emitter,
                        npn,
                        is,
                        bf,
                        br,
                        vaf: c.params.get("VAF").copied().unwrap_or(0.0),
                        cje: c.params.get("CJE").copied().unwrap_or(0.0),
                        cjc: c.params.get("CJC").copied().unwrap_or(0.0),
                        cjs: c.params.get("CJS").copied().unwrap_or(0.0),
                        rb,
                        rc,
                        re,
                        tf: c.params.get("TF").copied().unwrap_or(0.0),
                        tr: c.params.get("TR").copied().unwrap_or(0.0),
                        ise: c.params.get("ISE").copied().unwrap_or(0.0),
                        isc: c.params.get("ISC").copied().unwrap_or(0.0),
                        ikf: c.params.get("IKF").copied().unwrap_or(0.0),
                        ikr: c.params.get("IKR").copied().unwrap_or(0.0),
                        nf: c.params.get("NF").copied().unwrap_or(1.0),
                        nr: c.params.get("NR").copied().unwrap_or(1.0),
                        ne_coef: c.params.get("NE").copied().unwrap_or(1.5),
                        nc_coef: c.params.get("NC").copied().unwrap_or(2.0),
                        internal,
                    });
                    continue;
                }
                ComponentKind::Cccs => Component::Cccs {
                    name,
                    n1,
                    n2,
                    sense: c.sense.clone(),
                    gain: c.value,
                },
                ComponentKind::Ccvs => Component::Ccvs {
                    name,
                    n1,
                    n2,
                    sense: c.sense.clone(),
                    gain: c.value,
                },
                ComponentKind::Mosfet => {
                    let n3 = sch.net_index(&c.nets[2]);
                    let n4 = if c.nets.len() > 3 && !c.nets[3].is_empty() {
                        sch.net_index(&c.nets[3])
                    } else {
                        n3 // bulk defaults to source
                    };
                    let (internal, (rd, rs)) = sch.mosfet_ohmic(
                        &name,
                        (
                            c.params.get("RD").copied().unwrap_or(0.0),
                            c.params.get("RS").copied().unwrap_or(0.0),
                        ),
                    );
                    Component::Mosfet {
                        name,
                        n1,
                        n2,
                        n3,
                        n4: Some(n4),
                        nmos: c.params.get("TYPE").copied().unwrap_or(1.0) >= 0.0,
                        w: c.params.get("W").copied().unwrap_or(1e-4),
                        l: c.params.get("L").copied().unwrap_or(1e-4),
                        cgs: c.params.get("CGS").copied().unwrap_or(0.0),
                        cgd: c.params.get("CGD").copied().unwrap_or(0.0),
                        cgb: c.params.get("CGB").copied().unwrap_or(0.0),
                        cbd: c.params.get("CBD").copied().unwrap_or(0.0),
                        cbs: c.params.get("CBS").copied().unwrap_or(0.0),
                        bis: c.params.get("IS").copied().unwrap_or(1e-14),
                        pb: c.params.get("PB").copied().unwrap_or(0.8),
                        vth: c.params.get("VTH").copied().unwrap_or(0.7),
                        kp: c.params.get("KP").copied().unwrap_or(2e-5),
                        lambda: c.params.get("LAMBDA").copied().unwrap_or(0.0),
                        gamma: c.params.get("GAMMA").copied().unwrap_or(0.0),
                        phi: c.params.get("PHI").copied().unwrap_or(0.6),
                        rd,
                        rs,
                        internal,
                    }
                }
                ComponentKind::Diode => Component::Diode {
                    name,
                    n1,
                    n2,
                    is: c.params.get("IS").copied().unwrap_or(1e-12),
                    vt: c.params.get("VT").copied().unwrap_or(0.02585),
                },
                // LED: a diode with a ~1.9 V forward drop (N≈2).
                ComponentKind::Led => Component::Diode {
                    name,
                    n1,
                    n2,
                    is: c.params.get("IS").copied().unwrap_or(1e-18),
                    vt: c.params.get("VT").copied().unwrap_or(0.0517),
                },
                // Op-amp: the historic model is a differential input resistance
                // plus a VCVS of gain A; with a `GBW` parameter the model gains
                // the compensated single-pole response and a soft output limit
                // (see `crate::devices`).
                ComponentKind::OpAmp => {
                    crate::devices::expand_opamp(&mut sch, &name, &c.nets, &c.params)?;
                    continue;
                }
                // К140УД12 / LM13600-class OTA: the macro-model in
                // `crate::devices` follows the datasheet's structure.
                ComponentKind::Ud1208 => {
                    crate::devices::expand_ud1208(&mut sch, &name, &c.nets, &c.params)?;
                    continue;
                }
                // Switch: a near-short when closed, nothing when open.
                ComponentKind::Switch => {
                    if !c.closed {
                        continue;
                    }
                    Component::Resistor {
                        name,
                        n1,
                        n2,
                        ohms: 1e-3,
                    }
                }
                // Handled by the two-resistor expansion above.
                ComponentKind::Potentiometer => unreachable!("potentiometer handled above"),
                ComponentKind::Ground | ComponentKind::Power | ComponentKind::Connector => continue,
            };
            sch.add(comp);
        }
        Ok(sch)
    }

    /// Serialize to pretty JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Parse from JSON.
    pub fn from_json(text: &str) -> Result<Project, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_project() -> Project {
        // V1 (5V) -> R1 (1k) -> C1 (10u) -> GND, with a node "mid"
        Project {
            title: "RC demo".into(),
            components: vec![
                ProjectComponent {
                    id: "V1".into(),
                    kind: ComponentKind::VoltageSource,
                    value: 5.0,
                    value_text: String::new(),
                    ac_mag: 1.0,
                    ac_phase: 0.0,
                    params: std::collections::HashMap::new(),
                    wave: None,
                    sense: String::new(),
                    nets: vec!["top".into(), "0".into()],
                    x: 0.0,
                    y: 0.0,
                    rotation: 0.0,
                    pin_pts: vec![],
                    pin_labels: Vec::new(),
                    shapes: vec![],
                    wiper: 0.5,
                    closed: false,
                    synthetic: false,
                },
                ProjectComponent {
                    id: "R1".into(),
                    kind: ComponentKind::Resistor,
                    value: 1000.0,
                    value_text: String::new(),
                    ac_mag: 0.0,
                    ac_phase: 0.0,
                    params: std::collections::HashMap::new(),
                    wave: None,
                    sense: String::new(),
                    nets: vec!["top".into(), "mid".into()],
                    x: 100.0,
                    y: 0.0,
                    rotation: 0.0,
                    pin_pts: vec![],
                    pin_labels: Vec::new(),
                    shapes: vec![],
                    wiper: 0.5,
                    closed: false,
                    synthetic: false,
                },
                ProjectComponent {
                    id: "C1".into(),
                    kind: ComponentKind::Capacitor,
                    value: 10e-6,
                    value_text: String::new(),
                    ac_mag: 0.0,
                    ac_phase: 0.0,
                    params: std::collections::HashMap::new(),
                    wave: None,
                    sense: String::new(),
                    nets: vec!["mid".into(), "0".into()],
                    x: 200.0,
                    y: 0.0,
                    rotation: 0.0,
                    pin_pts: vec![],
                    pin_labels: Vec::new(),
                    shapes: vec![],
                    wiper: 0.5,
                    closed: false,
                    synthetic: false,
                },
                ProjectComponent {
                    id: "G1".into(),
                    kind: ComponentKind::Ground,
                    value: 0.0,
                    value_text: String::new(),
                    ac_mag: 0.0,
                    ac_phase: 0.0,
                    params: std::collections::HashMap::new(),
                    wave: None,
                    sense: String::new(),
                    nets: vec!["0".into()],
                    x: 200.0,
                    y: 100.0,
                    rotation: 0.0,
                    pin_pts: vec![],
                    pin_labels: Vec::new(),
                    shapes: vec![],
                    wiper: 0.5,
                    closed: false,
                    synthetic: false,
                },
            ],
            wires: vec![],
            sketch: vec![],
            sketch_nets: vec![],
            labels: vec![],
            no_connects: vec![],
            import_diagnostics: vec![],
            partial: false,
            tran: Some(TranConfig::default()),
            ac: None,
        }
    }

    #[test]
    fn project_compiles_to_schematic() {
        let p = demo_project();
        let sch = p.compile().unwrap();
        // 3 electrical components (ground excluded), 3 nets (top, mid, 0)
        assert_eq!(sch.components.len(), 3);
        assert_eq!(sch.nets.len(), 3);
        assert_eq!(sch.nets[0].name, "0");
    }

    #[test]
    fn project_json_roundtrip() {
        let p = demo_project();
        let j = p.to_json().unwrap();
        let p2 = Project::from_json(&j).unwrap();
        let s1 = p.compile().unwrap();
        let s2 = p2.compile().unwrap();
        assert_eq!(s1.components.len(), s2.components.len());
        assert_eq!(s1.nets.len(), s2.nets.len());
    }

    #[test]
    fn project_json_defaults_import_diagnostics() {
        let project =
            Project::from_json(r#"{"title":"legacy","components":[],"wires":[]}"#).unwrap();
        assert!(project.import_diagnostics.is_empty());
    }

    #[test]
    fn project_json_preserves_import_diagnostics() {
        let mut project = demo_project();
        project.import_diagnostics = vec!["model-substitution: FB1".into()];
        let restored = Project::from_json(&project.to_json().unwrap()).unwrap();
        assert_eq!(restored.import_diagnostics, project.import_diagnostics);
    }

    #[test]
    fn ground_forces_zero_net() {
        let p = demo_project();
        let mut sch = p.compile().unwrap();
        // the "mid" net must not be the ground (index 0)
        let mid_idx = sch.net_index("mid");
        assert_ne!(mid_idx, 0);
    }

    #[test]
    fn open_pins_compile_to_distinct_nets() {
        let mut p = Project::default();
        let mut c = pcomp("S1", ComponentKind::Switch, 0.0, &["", ""], 0.5);
        c.closed = true;
        p.components.push(c);
        let sch = p.compile().unwrap();
        let Component::Resistor { n1, n2, .. } = &sch.components[0] else {
            panic!("expected resistor");
        };
        assert_ne!(n1, n2);
        assert!(sch.nets[*n1].name.starts_with("__open__"));
        assert!(sch.nets[*n2].name.starts_with("__open__"));
    }

    #[test]
    fn missing_required_pin_is_an_error() {
        let mut p = Project::default();
        p.components
            .push(pcomp("R1", ComponentKind::Resistor, 1000.0, &["a"], 0.5));
        let error = p.compile().unwrap_err();
        assert!(error.contains("required electrical pin"), "{error}");
    }

    #[test]
    fn ground_alias_is_compiled_as_reference_net() {
        let mut p = Project::default();
        p.components.push(pcomp(
            "R1",
            ComponentKind::Resistor,
            1000.0,
            &["a", "RETURN"],
            0.5,
        ));
        p.components
            .push(pcomp("G1", ComponentKind::Ground, 0.0, &["RETURN"], 0.5));
        let sch = p.compile().unwrap();
        let Component::Resistor { n2, .. } = &sch.components[0] else {
            panic!("expected resistor");
        };
        assert_eq!(sch.nets[*n2].name, "0");
        assert!(!sch.nets.iter().any(|net| net.name == "RETURN"));
    }

    fn pcomp(
        id: &str,
        kind: ComponentKind,
        value: f64,
        nets: &[&str],
        wiper: f64,
    ) -> ProjectComponent {
        ProjectComponent {
            id: id.into(),
            kind,
            value,
            value_text: String::new(),
            ac_mag: 1.0,
            ac_phase: 0.0,
            params: std::collections::HashMap::new(),
            wave: if kind == ComponentKind::VoltageSource {
                Some(SourceWaveform::Dc)
            } else {
                None
            },
            sense: String::new(),
            nets: nets.iter().map(|s| s.to_string()).collect(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            pin_pts: vec![],
            pin_labels: vec![],
            shapes: vec![],
            wiper,
            closed: false,
            synthetic: false,
        }
    }

    #[test]
    fn potentiometer_expands_to_two_resistors() {
        let mut p = Project::default();
        p.components.push(pcomp(
            "RV1",
            ComponentKind::Potentiometer,
            10_000.0,
            &["a", "w", "b"],
            0.25,
        ));
        let sch = p.compile().unwrap();
        let mut ohms: Vec<f64> = sch
            .components
            .iter()
            .filter_map(|c| match c {
                Component::Resistor { ohms, .. } => Some(*ohms),
                _ => None,
            })
            .collect();
        ohms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(ohms.len(), 2);
        assert!((ohms[0] - 2_500.0).abs() < 1e-6, "{ohms:?}");
        assert!((ohms[1] - 7_500.0).abs() < 1e-6, "{ohms:?}");
    }

    /// A potentiometer must behave exactly like the resistor divider it models.
    #[test]
    fn potentiometer_matches_resistor_divider() {
        // 10 V across a 10 kΩ pot, wiper at the middle => 5 V.
        let mut pot = Project::default();
        pot.components.push(pcomp(
            "V1",
            ComponentKind::VoltageSource,
            10.0,
            &["in", "0"],
            0.5,
        ));
        pot.components.push(pcomp(
            "RV1",
            ComponentKind::Potentiometer,
            10_000.0,
            &["in", "w", "0"],
            0.5,
        ));
        let s1 = pot.compile().unwrap();
        let v1 = solve_dc_named(&s1, "w");

        // Equivalent: two 5 kΩ resistors.
        let mut req = Project::default();
        req.components.push(pcomp(
            "V1",
            ComponentKind::VoltageSource,
            10.0,
            &["in", "0"],
            0.5,
        ));
        req.components.push(pcomp(
            "R1",
            ComponentKind::Resistor,
            5_000.0,
            &["in", "w"],
            0.5,
        ));
        req.components.push(pcomp(
            "R2",
            ComponentKind::Resistor,
            5_000.0,
            &["w", "0"],
            0.5,
        ));
        let s2 = req.compile().unwrap();
        let v2 = solve_dc_named(&s2, "w");

        assert!((v1 - 5.0).abs() < 1e-6, "pot {v1}");
        assert!((v1 - v2).abs() < 1e-9, "pot {v1} vs resistors {v2}");

        // Moving the wiper changes the division ratio, as a resistor would.
        let mut pot2 = Project::default();
        pot2.components.push(pcomp(
            "V1",
            ComponentKind::VoltageSource,
            10.0,
            &["in", "0"],
            0.5,
        ));
        pot2.components.push(pcomp(
            "RV1",
            ComponentKind::Potentiometer,
            10_000.0,
            &["in", "w", "0"],
            0.1,
        ));
        let v3 = solve_dc_named(&pot2.compile().unwrap(), "w");
        assert!((v3 - 1.0).abs() < 1e-6, "wiper 0.1 => {v3} V");
    }

    fn solve_dc_named(sch: &Schematic, net: &str) -> f64 {
        let dc = crate::solver::solve_dc(sch).unwrap();
        let idx = sch.nets.iter().position(|n| n.name == net).unwrap();
        dc.node_voltages[idx]
    }
}
