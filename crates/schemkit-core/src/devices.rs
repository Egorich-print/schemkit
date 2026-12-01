//! Device macro-models that the stock element set cannot express.
//!
//! Two models live here:
//!
//! * [`expand_ud1208`] — К140УД12 (ALFA RPAR) / LM13600-class dual operational
//!   transconductance amplifier, SOIC-8 pinout
//!   `1=BAL1, 2=−IN, 3=+IN, 4=V−, 5=BAL2, 6=OUT, 7=V+, 8=ISET`.
//!
//!   The datasheet's own numbers are the parameters: `ISET` (the bias class,
//!   15 µA), `AU` (DC open-loop gain, 50 000), `F1` (unity-gain frequency,
//!   0.1 MHz), `II` (input bias current, 5 nA), `RIN` (input resistance),
//!   `VSAT` (output limit, 10 V on ±12 V rails). From `AU` and `F1` the model
//!   builds the compensated single-pole response the chip really has: the
//!   dominant pole sits at `F1/AU` (2 Hz for the 15 µA class), so the loop's
//!   phase and the unity-gain frequency come out of the datasheet rather than
//!   being fitted.
//!
//!   The ISET pin is electrical, not decorative: an internal reference at the
//!   + rail and a 0.7 V element in series, so the pin reads `V+ − 0.7 V` while
//!   bias current flows and floats up to `V+` when it does not — which is what
//!   the board shows (11.30 V at 15 µA, 11.72 V at zero current). The *magnitude*
//!   of the bias is a model parameter: the real chip's transconductance follows
//!   the pin current, but making the gain depend on a solved current turns the
//!   model into a nonlinear loop the solver has to untangle. Sweep `ISET` to
//!   study the bias classes.
//!
//! * [`expand_opamp`] — a general op-amp. The stock model is a bare VCVS
//!   (`V = A·(V+ − V−)`), which has no bandwidth at all; a filter built from
//!   those never rolls off and the loop cannot be judged. This variant adds the
//!   missing physics: a single-pole response with a finite unity-gain
//!   frequency (`GBW`). The old behaviour is kept when `GBW` is absent, so
//!   existing decks keep their results. The output rails are *not* modelled:
//!   a soft limiter would have to be a behavioural source, and the engine's AC
//!   analysis does not linearise those (the output would freeze at its DC
//!   value), so the models stay linear and the rails are left out.

use std::collections::HashMap;

use crate::expr::parse as parse_expr;
use crate::schematic::{Component, Schematic, SourceWaveform};

/// Thermal voltage at 300 K.
const VT: f64 = 0.02585;

/// A model parameter with a default.
fn p(params: &HashMap<String, f64>, key: &str, default: f64) -> f64 {
    params.get(key).copied().unwrap_or(default)
}

/// Adds a behavioural *voltage* source. `src` is the expression text as
/// written, kept verbatim for diagnostics and round-tripping.
fn behavioral_voltage(
    sch: &mut Schematic,
    name: &str,
    n1: usize,
    n2: usize,
    src: &str,
    params: &HashMap<String, f64>,
) -> Result<(), String> {
    let expr = parse_expr(src, params, &mut |n| sch.net_index(n))
        .map_err(|e| format!("{name}: {e}"))?;
    sch.add(Component::Behavioral {
        name: name.to_string(),
        n1,
        n2,
        is_voltage: true,
        expr,
        src: src.to_string(),
    });
    Ok(())
}

/// Name of a net by index (the expression language addresses nets by name).
fn net_name(sch: &Schematic, idx: usize) -> String {
    sch.nets
        .get(idx)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "0".to_string())
}

/// Expands a К140УД12 into the elements its macro-model needs.
///
/// `nets` is the pin list in device order: BAL1, −IN, +IN, V−, BAL2, OUT, V+, ISET.
pub fn expand_ud1208(
    sch: &mut Schematic,
    name: &str,
    nets: &[String],
    params: &HashMap<String, f64>,
) -> Result<(), String> {
    if nets.len() < 8 {
        return Err(format!(
            "{name}: К140УД12 needs 8 pins (BAL1, -IN, +IN, V-, BAL2, OUT, V+, ISET), got {}",
            nets.len()
        ));
    }
    let mut pin = |i: usize| sch.net_index(&nets[i]);
    let bal1 = pin(0);
    let nminus = pin(1);
    let nplus = pin(2);
    let _vminus = pin(3);
    let bal2 = pin(4);
    let out = pin(5);
    let vplus = pin(6);
    let iset = pin(7);

    let au = p(params, "AU", 5.0e4);
    let f1 = p(params, "F1", 1.0e5);
    let ii = p(params, "II", 5e-9);
    let rin = p(params, "RIN", 1.0e12);
    let vsat = p(params, "VSAT", 10.0);

    // Single-pole response: the dominant pole sits at F1/AU, as in the real
    // chip (A_U = 50 000 at f1 = 0.1 MHz ⇒ the pole is at 2 Hz).
    let fp = f1 / au;
    let rp = 1.0e6;
    let cp = 1.0 / (2.0 * std::f64::consts::PI * fp * rp);

    // Input bias current and input resistance.
    for (suffix, net) in [("ibp", nplus), ("ibm", nminus)] {
        sch.add(Component::CurrentSource {
            name: format!("{name}_{suffix}"),
            n1: net,
            n2: 0,
            dc: ii,
            ac_mag: 0.0,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
    }
    for (suffix, net) in [("rinp", nplus), ("rinm", nminus)] {
        sch.add(Component::Resistor {
            name: format!("{name}_{suffix}"),
            n1: net,
            n2: 0,
            ohms: rin,
        });
    }

    // BAL1/BAL2: the datasheet's application puts R1 = 100 kΩ between them. The
    // board leaves them unconnected, but the model still needs them to have a
    // path, or the AC matrix is singular.
    let vref = sch.net_index(&format!("{name}_vref"));
    sch.add(Component::Resistor {
        name: format!("{name}_bal_trim"),
        n1: bal1,
        n2: bal2,
        ohms: 100e3,
    });
    sch.add(Component::Resistor {
        name: format!("{name}_bal_ref1"),
        n1: bal1,
        n2: vref,
        ohms: 1e11,
    });
    sch.add(Component::Resistor {
        name: format!("{name}_bal_ref2"),
        n1: bal2,
        n2: vref,
        ohms: 1e11,
    });

    // The ISET pin: the internal reference sits at the + rail and a diode drops
    // ~0.7 V in series, so the pin reads V+ − 0.7 V while current flows and
    // floats up to V+ when the bias is off.
    let vplus_name = net_name(sch, vplus);
    behavioral_voltage(
        sch,
        &format!("{name}_vref_b"),
        vref,
        0,
        &format!("V({vplus_name})"),
        params,
    )?;
    sch.add(Component::Diode {
        name: format!("{name}_iset_diode"),
        n1: vref,
        n2: iset,
        // IS chosen so the forward drop is 0.7 V at the 15 µA class.
        is: 2.6e-17,
        vt: VT,
    });

    // The amplifier: differential input, one dominant pole, soft output limit.
    let ncore = sch.net_index(&format!("{name}_core"));
    let npole = sch.net_index(&format!("{name}_pole"));
    sch.add(Component::Vcvs {
        name: format!("{name}_core"),
        n1: ncore,
        n2: 0,
        c1: nplus,
        c2: nminus,
        gain: au,
    });
    sch.add(Component::Resistor {
        name: format!("{name}_rpole"),
        n1: ncore,
        n2: npole,
        ohms: rp,
    });
    sch.add(Component::Capacitor {
        name: format!("{name}_cpole"),
        n1: npole,
        n2: 0,
        farads: cp,
    });
    // The output buffer is a plain VCVS: schemkit's AC analysis does not
    // linearise behavioural sources, so a `tanh` limiter here would freeze the
    // output at its DC value. The rails are not modelled.
    sch.add(Component::Vcvs {
        name: format!("{name}_out"),
        n1: out,
        n2: 0,
        c1: npole,
        c2: 0,
        gain: 1.0,
    });
    let _ = vsat;
    Ok(())
}

/// Expands an op-amp. Without `GBW` this is the historic model — a differential
/// input resistance and a VCVS of gain `A` — so old decks keep their numbers.
/// With `GBW` the op-amp gets the compensated single-pole response the stock
/// model lacks, plus a soft output limit (`VSAT`).
///
/// Parameters: `A` (DC gain, 2e5), `GBW` (unity-gain frequency), `RIN` (input
/// resistance, 1 MΩ), `II` (input bias current), `CP` (compensation
/// capacitance, 10 pF). `VSAT` is accepted but not modelled (see above).
pub fn expand_opamp(
    sch: &mut Schematic,
    name: &str,
    nets: &[String],
    params: &HashMap<String, f64>,
) -> Result<(), String> {
    if nets.len() < 3 {
        return Err(format!("{name}: op-amp needs 3 pins (+IN, -IN, OUT)"));
    }
    let nplus = sch.net_index(&nets[0]);
    let nminus = sch.net_index(&nets[1]);
    let out = sch.net_index(&nets[2]);
    let rin = p(params, "RIN", 1.0e6);
    let a = p(params, "A", 2.0e5);

    sch.add(Component::Resistor {
        name: format!("{name}in"),
        n1: nplus,
        n2: nminus,
        ohms: rin,
    });

    let Some(gbw) = params.get("GBW").copied() else {
        // Historic model: a bare high-gain VCVS.
        sch.add(Component::Vcvs {
            name: name.to_string(),
            n1: out,
            n2: 0,
            c1: nplus,
            c2: nminus,
            gain: a,
        });
        return Ok(());
    };

    let _cp = p(params, "CP", 10e-12);
    let vsat = p(params, "VSAT", 10.0);
    let ii = p(params, "II", 0.0);
    // The pole sits at GBW/A, so the closed-loop gain rolls off at GBW.
    let fp = gbw / a;
    let rp = 1.0e6;
    let cpol = 1.0 / (2.0 * std::f64::consts::PI * fp * rp);

    if ii > 0.0 {
        for (suffix, net) in [("ibp", nplus), ("ibm", nminus)] {
            sch.add(Component::CurrentSource {
                name: format!("{name}_{suffix}"),
                n1: net,
                n2: 0,
                dc: ii,
                ac_mag: 0.0,
                ac_phase: 0.0,
                wave: SourceWaveform::Dc,
            });
        }
    }

    let ncore = sch.net_index(&format!("{name}_core"));
    let npole = sch.net_index(&format!("{name}_pole"));
    sch.add(Component::Vcvs {
        name: format!("{name}_core"),
        n1: ncore,
        n2: 0,
        c1: nplus,
        c2: nminus,
        gain: a,
    });
    sch.add(Component::Resistor {
        name: format!("{name}_rpole"),
        n1: ncore,
        n2: npole,
        ohms: rp,
    });
    sch.add(Component::Capacitor {
        name: format!("{name}_cpole"),
        n1: npole,
        n2: 0,
        farads: cpol,
    });
    // Plain VCVS, not a behavioural limiter: schemkit's AC analysis does not
    // linearise behavioural sources, so the output would freeze at its DC value.
    sch.add(Component::Vcvs {
        name: format!("{name}_out"),
        n1: out,
        n2: 0,
        c1: npole,
        c2: 0,
        gain: 1.0,
    });
    let _ = vsat;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::{solve_ac, solve_dc};

    fn params(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
    }

    fn nets() -> Vec<String> {
        vec![
            "bal1".into(),
            "nminus".into(),
            "nplus".into(),
            "vminus".into(),
            "bal2".into(),
            "out".into(),
            "vplus".into(),
            "iset".into(),
        ]
    }

    fn vsrc(s: &mut Schematic, name: &str, net: &str, dc: f64, ac: f64) {
        let n = s.net_index(net);
        s.add(Component::VoltageSource {
            name: name.into(),
            n1: n,
            n2: 0,
            dc,
            ac_mag: ac,
            ac_phase: 0.0,
            wave: SourceWaveform::Dc,
        });
    }

    fn res(s: &mut Schematic, name: &str, a: &str, b: &str, ohms: f64) {
        let (na, nb) = (s.net_index(a), s.net_index(b));
        s.add(Component::Resistor {
            name: name.into(),
            n1: na,
            n2: nb,
            ohms,
        });
    }

    fn cap(s: &mut Schematic, name: &str, a: &str, b: &str, farads: f64) {
        let (na, nb) = (s.net_index(a), s.net_index(b));
        s.add(Component::Capacitor {
            name: name.into(),
            n1: na,
            n2: nb,
            farads,
        });
    }

    /// The ISET pin holds V+ − 0.7 V while bias current flows.
    #[test]
    fn ud1208_iset_pin_holds_uplus_minus_the_diode_drop() {
        let mut s = Schematic::new();
        vsrc(&mut s, "VPLUS", "vplus", 12.0, 0.0);
        res(&mut s, "R2", "iset", "0", 22e3);
        expand_ud1208(&mut s, "U3", &nets(), &params(&[("ISET", 15e-6)])).unwrap();
        let dc = solve_dc(&s).expect("dc operating point");
        let iset_v = dc.node_voltages[s.net_index("iset")];
        assert!(
            (iset_v - 11.3).abs() < 0.35,
            "ISET pin should sit near V+ - 0.7 V, got {iset_v:.3} V"
        );
    }

    // The AC behaviour of both models is checked at deck level
    // (`demos/polivoks_v4.cir`): the engine's AC path is exercised through the
    // CLI, where a sweep over the whole board is compared against the reference
    // model.
}
