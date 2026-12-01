//! Simulation result containers + serialization (CSV / JSON) for plotting and
//! headless export. Wraps the solver outputs with net-name aware helpers so the
//! UI and CLI can address node voltages by name.

use crate::complex::Cx;
use crate::measure::{DB_FLOOR_DB, MeasResult};
use crate::schematic::Schematic;
use crate::solver::{AcResult, DcResult, TransientResult};

/// What an export writes where a reading does not exist: an AC node held at 0 V
/// has no angle, and `NaN` in a CSV or `null` in a JSON is read by the next tool
/// as a measurement (WA-02 / decision 04-D5).
pub const NO_RESPONSE: &str = "no response";

/// The `--meas-json` document: every measurement of a run together with the
/// reason of every failure.
///
/// The document is written whether the run failed or not (decision 04-D1/A), so a
/// script reads the reason of a failed measurement instead of scraping stderr —
/// which is the only way `error` in the JSON can ever be produced. Per
/// measurement the keys are `name`, `value`, `unit`, `ok`, `error`, with `error`
/// always present and `null` when the measurement succeeded; `error` at the top
/// level carries a failure that stopped the *whole* set (an unparsable `.meas`
/// line, for instance), which no individual row can hold.
///
/// `value` is a number only where the reading exists. A failed or absent
/// measurement carries [`NO_RESPONSE`] instead: `0.0` would be a measured zero
/// the tool never took, and `null` inside an array of numbers reads as a value.
#[derive(Debug, Clone, Copy)]
pub struct MeasReport<'a> {
    pub results: &'a [MeasResult],
    /// The `--psd` row of the same run, when it made one.
    pub psd: Option<&'a serde_json::Value>,
    /// Why the whole set could not be evaluated.
    pub error: Option<&'a str>,
}

impl MeasReport<'_> {
    pub fn to_json(&self) -> Result<String, String> {
        let rows: Vec<serde_json::Value> = self
            .results
            .iter()
            .map(|result| {
                let value = if result.ok && result.value.is_finite() {
                    serde_json::Value::from(result.value)
                } else {
                    serde_json::Value::from(NO_RESPONSE)
                };
                serde_json::json!({
                    "name": result.name,
                    "value": value,
                    "unit": result.unit,
                    "ok": result.ok,
                    "error": result.error,
                })
            })
            .collect();
        let document = serde_json::json!({
            "measurements": rows,
            "failed": self.results.iter().filter(|result| !result.ok).count(),
            "error": self.error,
            "psd": self.psd,
        });
        serde_json::to_string_pretty(&document).map_err(|error| error.to_string())
    }
}

/// A single (x, y) trace for plotting.
#[derive(Debug, Clone)]
pub struct Series {
    pub label: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

/// DC operating-point report with net-name indexing.
#[derive(Debug, Clone)]
pub struct DcReport {
    pub node_voltages: Vec<f64>,
    pub source_currents: Vec<f64>,
    pub net_names: Vec<String>,
}

impl DcReport {
    pub fn from(sch: &Schematic, r: &DcResult) -> Self {
        DcReport {
            node_voltages: r.node_voltages.clone(),
            source_currents: r.source_currents.clone(),
            net_names: sch.nets.iter().map(|n| n.name.clone()).collect(),
        }
    }

    pub fn voltage_of(&self, net: &str) -> Option<f64> {
        self.validate().ok()?;
        let i = self.net_names.iter().position(|n| n == net)?;
        self.node_voltages.get(i).copied()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.net_names.is_empty() {
            return Err("DC report has no nets".to_string());
        }
        if self.net_names.len() != self.node_voltages.len() {
            return Err(format!(
                "DC net/value length mismatch: {} != {}",
                self.net_names.len(),
                self.node_voltages.len()
            ));
        }
        if let Some(i) = self
            .node_voltages
            .iter()
            .position(|value| !value.is_finite())
        {
            return Err(format!("non-finite DC node voltage at index {i}"));
        }
        if let Some(i) = self
            .source_currents
            .iter()
            .position(|value| !value.is_finite())
        {
            return Err(format!("non-finite DC source current at index {i}"));
        }
        Ok(())
    }

    /// Export DC node voltages to CSV.
    pub fn to_csv(&self) -> String {
        if let Err(error) = self.validate() {
            return csv_error(&error);
        }
        let mut csv = String::from("net,voltage_V\n");
        for (name, value) in self.net_names.iter().zip(&self.node_voltages) {
            csv.push_str(&csv_field(name));
            csv.push(',');
            csv.push_str(&value.to_string());
            csv.push('\n');
        }
        csv
    }

    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        let mut values = serde_json::Map::new();
        for (name, value) in self.net_names.iter().zip(&self.node_voltages) {
            values.insert(name.clone(), serde_json::Value::from(*value));
        }
        serde_json::to_string_pretty(&serde_json::json!({
            "nets": self.net_names,
            "dc": values,
        }))
        .map_err(|error| error.to_string())
    }
}

/// Transient report with named node voltage traces.
#[derive(Debug, Clone)]
pub struct TransientReport {
    pub t: Vec<f64>,
    pub net_names: Vec<String>,
    /// node_voltages[step][net_index]
    pub node_voltages: Vec<Vec<f64>>,
}

impl TransientReport {
    pub fn from(sch: &Schematic, r: &TransientResult) -> Self {
        TransientReport {
            t: r.t.clone(),
            net_names: sch.nets.iter().map(|n| n.name.clone()).collect(),
            node_voltages: r.node_voltages.clone(),
        }
    }

    /// Build a plot series for a given net name.
    pub fn series(&self, net: &str) -> Option<Series> {
        self.validate().ok()?;
        let i = self.net_names.iter().position(|n| n == net)?;
        let y: Vec<f64> = self.node_voltages.iter().map(|row| row[i]).collect();
        Some(Series {
            label: format!("V({})", net),
            x: self.t.clone(),
            y,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_trace("transient", &self.t, &self.net_names, &self.node_voltages)?;
        if let Some((k, i, _)) = self
            .node_voltages
            .iter()
            .enumerate()
            .flat_map(|(k, row)| row.iter().enumerate().map(move |(i, value)| (k, i, *value)))
            .find(|(_, _, value)| !value.is_finite())
        {
            return Err(format!(
                "non-finite transient voltage at sample {k}, node {i}"
            ));
        }
        Ok(())
    }

    pub fn to_csv(&self) -> String {
        if let Err(error) = self.validate() {
            return csv_error(&error);
        }
        let mut csv = String::from("time_s");
        for name in &self.net_names {
            if name == "0" {
                continue;
            }
            csv.push(',');
            csv.push_str(&csv_field(&format!("V({name})")));
        }
        csv.push('\n');
        for (time, row) in self.t.iter().zip(&self.node_voltages) {
            csv.push_str(&time.to_string());
            for (i, name) in self.net_names.iter().enumerate() {
                if name == "0" {
                    continue;
                }
                csv.push(',');
                csv.push_str(&row[i].to_string());
            }
            csv.push('\n');
        }
        csv
    }

    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        let mut values = serde_json::Map::new();
        values.insert("time".to_string(), serde_json::Value::from(self.t.clone()));
        for (index, name) in self.net_names.iter().enumerate() {
            if name == "0" {
                continue;
            }
            let values_for_net: Vec<f64> =
                self.node_voltages.iter().map(|row| row[index]).collect();
            values.insert(
                format!("V({name})"),
                serde_json::Value::from(values_for_net),
            );
        }
        serde_json::to_string_pretty(&serde_json::json!({ "transient": values }))
            .map_err(|error| error.to_string())
    }
}

/// AC sweep report with named node complex voltages (magnitude/phase).
///
/// A net with no AC response (an ideal source holds it at 0 V) has a real
/// magnitude of 0 V but no phase and no dB reading. Exports mark those instead
/// of filling them in: an empty CSV cell, [`NO_RESPONSE`] in the JSON, no phase
/// series, and [`DB_FLOOR_DB`] for a level that is below the floor. See
/// `measure::DB_FLOOR_DB` — one floor, one answer (WA-02 / decision 04-D5).
#[derive(Debug, Clone)]
pub struct AcReport {
    pub freq: Vec<f64>,
    pub net_names: Vec<String>,
    /// node_voltage[step][net_index] = complex voltage
    pub node_voltages: Vec<Vec<Cx>>,
}

impl AcReport {
    pub fn from(sch: &Schematic, freqs: &[f64], results: &[AcResult]) -> Self {
        AcReport {
            freq: freqs.to_vec(),
            net_names: sch.nets.iter().map(|n| n.name.clone()).collect(),
            node_voltages: results.iter().map(|r| r.node_voltages.clone()).collect(),
        }
    }

    /// Magnitude series (dB optional) for a net.
    ///
    /// In dB a response below [`DB_FLOOR_DB`] — and no response at all — reads as
    /// that floor, the same number `measure.rs` reports for `.meas … vdb`, so the
    /// tool never has two answers for "nothing there".
    pub fn magnitude_series(&self, net: &str, db: bool) -> Option<Series> {
        let samples = self.samples_of(net)?;
        let y: Vec<f64> = samples
            .into_iter()
            .map(|value| {
                let magnitude = magnitude(value);
                if db { db_of(value) } else { magnitude }
            })
            .collect();
        Some(Series {
            label: format!("|V({})|", net),
            x: self.freq.clone(),
            y,
        })
    }

    /// Phase of every sample in degrees, `None` where the node has no response.
    ///
    /// One entry per sweep point, so a caller that marks the gaps keeps the array
    /// aligned with `freq` (this is what `AcReport::to_json` and the CLI's
    /// combined `--json` document do).
    pub fn phase_degrees(&self, net: &str) -> Option<Vec<Option<f64>>> {
        let samples = self.samples_of(net)?;
        Some(samples.into_iter().map(phase_of).collect())
    }

    /// Phase samples as JSON values: a number where the net has a reading,
    /// [`NO_RESPONSE`] where it does not.
    ///
    /// One entry per sweep point, so a missing reading keeps its slot next to
    /// `freq` instead of shifting every later sample. Both JSON exports (this
    /// one and the CLI's combined document) go through here, so they cannot
    /// drift apart.
    pub fn phase_json(&self, net: &str) -> Option<Vec<serde_json::Value>> {
        let samples = self.samples_of(net)?;
        Some(phase_json_of(samples.into_iter()))
    }

    /// Phase (degrees) series for a net.
    ///
    /// Samples with no response are left out instead of being drawn as an
    /// invented angle; a net without a single response has no series at all.
    pub fn phase_series(&self, net: &str) -> Option<Series> {
        let samples = self.samples_of(net)?;
        let (x, y): (Vec<f64>, Vec<f64>) = self
            .freq
            .iter()
            .copied()
            .zip(samples)
            .filter_map(|(f, value)| phase_of(value).map(|degrees| (f, degrees)))
            .unzip();
        if y.is_empty() {
            return None;
        }
        Some(Series {
            label: format!("phase(V({}))", net),
            x,
            y,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.freq.is_empty() {
            return Err("AC report has no samples".to_string());
        }
        if self
            .freq
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
            || self.freq.windows(2).any(|w| w[1] <= w[0])
        {
            return Err("AC frequencies must be finite, positive, and increasing".to_string());
        }
        validate_complex_trace("AC", &self.freq, &self.net_names, &self.node_voltages)
    }

    pub fn to_csv(&self) -> String {
        if let Err(error) = self.validate() {
            return csv_error(&error);
        }
        let mut csv = String::from("freq_Hz");
        for name in &self.net_names {
            if name == "0" {
                continue;
            }
            csv.push(',');
            csv.push_str(&csv_field(&format!("|V({name})|")));
            csv.push(',');
            csv.push_str(&csv_field(&format!("phase({name})_deg")));
        }
        csv.push('\n');
        for (frequency, row) in self.freq.iter().zip(&self.node_voltages) {
            csv.push_str(&frequency.to_string());
            for (i, name) in self.net_names.iter().enumerate() {
                if name == "0" {
                    continue;
                }
                csv.push(',');
                csv.push_str(&magnitude(row[i]).to_string());
                csv.push(',');
                // No response means no angle: an empty cell, never `NaN`.
                if let Some(degrees) = phase_of(row[i]) {
                    csv.push_str(&degrees.to_string());
                }
            }
            csv.push('\n');
        }
        csv
    }

    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        let mut values = serde_json::Map::new();
        values.insert(
            "freq".to_string(),
            serde_json::Value::from(self.freq.clone()),
        );
        // The dB scale travels with the data: a reader that needs a number for
        // "below the floor" takes it from here instead of inventing one.
        values.insert(
            "db_floor_db".to_string(),
            serde_json::Value::from(DB_FLOOR_DB),
        );
        for (i, name) in self.net_names.iter().enumerate() {
            if name == "0" {
                continue;
            }
            let magnitudes: Vec<f64> = self
                .node_voltages
                .iter()
                .map(|row| magnitude(row[i]))
                .collect();
            // A missing phase is marked in place: `null` in an array of numbers is
            // read as a measurement, and dropping the element would shift every
            // later sample against its frequency.
            let phases = phase_json_of(self.node_voltages.iter().map(|row| row[i]));
            values.insert(format!("|V({name})|"), serde_json::Value::from(magnitudes));
            values.insert(
                format!("phase({name})_deg"),
                serde_json::Value::Array(phases),
            );
        }
        serde_json::to_string_pretty(&serde_json::json!({ "ac": values }))
            .map_err(|error| error.to_string())
    }

    /// The sweep points of one net, after `validate()`.
    fn samples_of(&self, net: &str) -> Option<Vec<Cx>> {
        self.validate().ok()?;
        let i = self.net_names.iter().position(|n| n == net)?;
        Some(self.node_voltages.iter().map(|row| row[i]).collect())
    }
}

fn magnitude(value: Cx) -> f64 {
    value.re.hypot(value.im)
}

/// Level of one AC sample in dB, floored at [`DB_FLOOR_DB`].
///
/// A phasor of exactly zero gives `-inf` in dB, and a response far below the
/// floor is not measurable anyway: both read as the floor, which is the number
/// the exports publish as `db_floor_db`. One floor for the whole tool, so
/// `--csv`, `--json`, the plot series and `.meas … vdb` cannot disagree.
fn db_of(value: Cx) -> f64 {
    (20.0 * magnitude(value).log10()).max(DB_FLOOR_DB)
}

/// Phase of one AC sample in degrees, `None` where the node has no response.
///
/// A zero phasor has no angle: `Cx::phase` answers `NaN` there, and `NaN` in a
/// CSV cell becomes `null` in JSON — both are read as a measurement.
fn phase_of(value: Cx) -> Option<f64> {
    value.try_phase().ok().map(f64::to_degrees)
}

/// JSON values for a run of AC samples: a number where the sample has a phase,
/// the [`NO_RESPONSE`] marker where it does not.
fn phase_json_of(samples: impl Iterator<Item = Cx>) -> Vec<serde_json::Value> {
    samples
        .map(|value| match phase_of(value) {
            Some(degrees) => serde_json::Value::from(degrees),
            None => serde_json::Value::from(NO_RESPONSE),
        })
        .collect()
}

fn validate_trace(
    label: &str,
    x: &[f64],
    net_names: &[String],
    rows: &[Vec<f64>],
) -> Result<(), String> {
    if net_names.is_empty() {
        return Err(format!("{label} report has no nets"));
    }
    if x.len() != rows.len() {
        return Err(format!(
            "{label} x/data length mismatch: {} != {}",
            x.len(),
            rows.len()
        ));
    }
    if x.is_empty() {
        return Err(format!("{label} report has no samples"));
    }
    if x.iter().any(|value| !value.is_finite()) || x.windows(2).any(|w| w[1] <= w[0]) {
        return Err(format!("{label} x values must be finite and increasing"));
    }
    if rows.iter().any(|row| row.len() != net_names.len()) {
        let i = rows
            .iter()
            .position(|row| row.len() != net_names.len())
            .unwrap_or(0);
        return Err(format!("{label} row width mismatch at index {i}"));
    }
    Ok(())
}

fn validate_complex_trace(
    label: &str,
    x: &[f64],
    net_names: &[String],
    rows: &[Vec<Cx>],
) -> Result<(), String> {
    if net_names.is_empty() {
        return Err(format!("{label} report has no nets"));
    }
    if x.len() != rows.len() {
        return Err(format!(
            "{label} x/data length mismatch: {} != {}",
            x.len(),
            rows.len()
        ));
    }
    if rows.iter().any(|row| row.len() != net_names.len()) {
        let i = rows
            .iter()
            .position(|row| row.len() != net_names.len())
            .unwrap_or(0);
        return Err(format!("{label} row width mismatch at index {i}"));
    }
    if rows
        .iter()
        .flatten()
        .any(|value| !value.re.is_finite() || !value.im.is_finite())
    {
        return Err(format!("{label} report contains a non-finite component"));
    }
    Ok(())
}

fn csv_error(error: &str) -> String {
    format!("status,error\nerror,{}\n", csv_field(error))
}

/// Quote a text field for CSV and neutralise spreadsheet formula injection.
///
/// A net named `+3V3` or `-5V` (a power rail, very common) is a *number-like*
/// cell to Excel / LibreOffice / Sheets, which would evaluate it as a formula
/// and either show `#NAME?` or execute whatever the name evaluates to. RFC 4180
/// quoting does not help there, so such a field is prefixed with an apostrophe,
/// which those tools treat as "this cell is text". Only text goes through here;
/// numeric values are written with `f64::to_string`.
fn csv_field(value: &str) -> String {
    let quoted = if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    };
    let formula_like = matches!(
        value.chars().next(),
        Some('=' | '+' | '-' | '@' | '\t' | '\r')
    );
    if formula_like {
        format!("'{quoted}")
    } else {
        quoted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{Component, Schematic};
    use crate::solver::{solve_ac, solve_dc, solve_transient};

    fn rc() -> Schematic {
        let mut schematic = Schematic::new();
        let top = schematic.net_index("top");
        let middle = schematic.net_index("mid");
        schematic.add(Component::VoltageSource {
            name: "V1".into(),
            n1: top,
            n2: 0,
            dc: 0.0,
            ac_mag: 1.0,
            ac_phase: 0.0,
            wave: crate::schematic::SourceWaveform::Pulse {
                v1: 0.0,
                v2: 5.0,
                td: 0.0,
                tr: 1e-9,
                tf: 1e-9,
                pw: 1.0,
                period: 0.0,
            },
        });
        schematic.add(Component::Resistor {
            name: "R1".into(),
            n1: top,
            n2: middle,
            ohms: 1000.0,
        });
        schematic.add(Component::Capacitor {
            name: "C1".into(),
            n1: middle,
            n2: 0,
            farads: 10e-6,
        });
        schematic
    }

    /// The last sample of a 0 → 5 V step into `R1 = 1 kΩ` / `C1 = 10 µF`, taken
    /// by backward Euler.
    ///
    /// `dt = 1 ms`, so the discrete step is `v_k = (C·v_{k-1} + dt·V/R)/(C + dt/R)`,
    /// whose closed form is `v_k = V·(1 − (1 − h)^k)` with `h = dt/(RC + dt)`.
    /// That is an independent derivation, not a transcript of the solver: it is
    /// the reason the constant can carry a `1e-13` tolerance.
    ///
    /// The old form — a bare `3.072283552852` with a `1e-3` band — had a measured
    /// deviation of 3.4e-13 and a **2.2e6×** margin, which is why the onedata
    /// shift `3.072283552852 → 3.0722` survived: nothing in the file could tell
    /// the two apart.
    #[test]
    fn transient_report_csv_and_series() {
        let schematic = rc();
        let transient = solve_transient(&schematic, 0.001, 0.01).unwrap();
        let report = TransientReport::from(&schematic, &transient);
        let csv = report.to_csv();
        assert!(csv.starts_with("time_s"));
        let series = report.series("mid").unwrap();
        assert_eq!(series.x.len(), report.t.len());

        let dt = 0.001_f64;
        let h = dt / (1000.0 * 10e-6 + dt);
        let step = |k: u32| 5.0 * (1.0 - (1.0 - h).powi(k as i32));
        assert_eq!(report.t.len(), 11, "0.001 steps up to tstop = 0.01");
        for (index, want) in [(1usize, step(1)), (2, step(2)), (10, step(10))] {
            let got = series.y[index];
            assert!(
                (got - want).abs() < 1e-13,
                "v[{index}] = {got}, backward Euler says {want}"
            );
        }
        // The ground net is never a column: a 0 V "measurement" of the reference
        // is noise in every consumer of this CSV.
        let header = csv.lines().next().unwrap();
        assert_eq!(header, "time_s,V(top),V(mid)", "{header}");
        assert!(!header.contains("V(0)"), "{header}");
    }

    #[test]
    fn ac_report_magnitude() {
        let schematic = rc();
        let dc = solve_dc(&schematic).unwrap();
        let frequency = 100.0;
        let result = solve_ac(&schematic, frequency, &dc).unwrap();
        let report = AcReport::from(&schematic, &[frequency], &[result]);
        let magnitude = report.magnitude_series("mid", false).unwrap();
        let resistance = 1000.0;
        let capacitance = 10e-6;
        let expected = 1.0
            / (1.0 + (2.0 * std::f64::consts::PI * frequency * resistance * capacitance).powi(2))
                .sqrt();
        assert!(
            (magnitude.y[0] - expected).abs() < 1e-6,
            "got {}",
            magnitude.y[0]
        );
    }

    #[test]
    fn report_json_rejects_non_finite_values() {
        assert_eq!(serde_json::to_string(&f64::NAN).unwrap(), "null");
        let dc = DcReport {
            node_voltages: vec![f64::NAN],
            source_currents: vec![],
            net_names: vec!["0".into()],
        };
        // The *source current* column is the one the solver can make non-finite
        // on its own (a diverged Newton step leaves a finite node voltage and an
        // infinite branch current), and it used to be checked by no test at all:
        // `source_currents: vec![]` above is empty, and every other DC case in
        // the file is empty too, so `PUBFN-dc-validate` survived the audit.
        let currents = DcReport {
            node_voltages: vec![0.0],
            source_currents: vec![f64::NAN],
            net_names: vec!["0".into()],
        };
        let transient = TransientReport {
            t: vec![0.0],
            net_names: vec!["0".into()],
            node_voltages: vec![vec![f64::INFINITY]],
        };
        let ac = AcReport {
            freq: vec![1.0],
            net_names: vec!["0".into(), "out".into()],
            node_voltages: vec![vec![Cx::ZERO, Cx::new(f64::NAN, 0.0)]],
        };
        assert!(dc.to_json().unwrap_err().contains("non-finite"));
        assert!(
            currents
                .to_json()
                .unwrap_err()
                .contains("non-finite DC source current at index 0")
        );
        assert!(transient.to_json().unwrap_err().contains("non-finite"));
        assert!(ac.to_json().unwrap_err().contains("non-finite"));
        // A report that cannot be written says so in the CSV too, rather than
        // emitting a half-written file that parses as data.
        for csv in [currents.to_csv(), transient.to_csv()] {
            assert!(csv.starts_with("status,error\n"), "{csv}");
        }
    }

    #[test]
    fn invalid_csv_has_explicit_error_status() {
        let dc = DcReport {
            node_voltages: vec![f64::INFINITY],
            source_currents: vec![],
            net_names: vec!["0".into()],
        };
        let csv = dc.to_csv();
        assert!(csv.starts_with("status,error\nerror,"));
        assert!(!csv.contains("inf") && !csv.contains("NaN"));
        let transient = TransientReport {
            t: vec![0.0],
            net_names: vec!["0".into()],
            node_voltages: vec![vec![f64::INFINITY]],
        };
        let transient_csv = transient.to_csv();
        assert!(transient_csv.starts_with("status,error"), "{transient_csv}");
        assert!(!transient_csv.contains("inf") && !transient_csv.contains("NaN"));
        let ac = AcReport {
            freq: vec![1.0],
            net_names: vec!["0".into(), "out".into()],
            node_voltages: vec![vec![Cx::ZERO]],
        };
        assert!(ac.to_csv().starts_with("status,error"));
    }

    #[test]
    fn malformed_reports_fail_without_panics() {
        let dc = DcReport {
            node_voltages: vec![0.0],
            source_currents: vec![],
            net_names: vec!["0".into(), "a".into()],
        };
        assert!(dc.to_csv().starts_with("status,error"));
        let transient = TransientReport {
            t: vec![0.0],
            net_names: vec!["0".into(), "a".into()],
            node_voltages: vec![vec![0.0]],
        };
        assert!(transient.series("a").is_none());
        let ac = AcReport {
            freq: vec![1.0],
            net_names: vec!["0".into(), "a".into()],
            node_voltages: vec![vec![Cx::ZERO]],
        };
        assert!(ac.to_csv().starts_with("status,error"));
    }

    #[test]
    fn csv_escapes_report_names() {
        let dc = DcReport {
            node_voltages: vec![1.0, 2.0],
            source_currents: vec![],
            net_names: vec!["plain".into(), "a,b".into()],
        };
        let csv = dc.to_csv();
        assert!(csv.contains("\"a,b\",2"));
        let transient = TransientReport {
            t: vec![0.0],
            net_names: vec!["0".into(), "a,b".into()],
            node_voltages: vec![vec![0.0, 1.0]],
        };
        assert!(transient.to_csv().contains("\"V(a,b)\""));
    }

    #[test]
    fn csv_neutralises_formula_like_net_names() {
        // Power rails are the common case: Excel would read `+3V3` as a formula.
        let dc = DcReport {
            node_voltages: vec![0.0, 3.3, -5.0, 0.85],
            source_currents: vec![],
            net_names: vec![
                "0".into(),
                "+3V3".into(),
                "-5V".into(),
                "=cmd|'/c calc'!A0".into(),
            ],
        };
        let csv = dc.to_csv();
        assert!(csv.contains("'+3V3,3.3"), "{csv}");
        assert!(csv.contains("'-5V,-5"), "{csv}");
        assert!(csv.contains("'=cmd|'/c calc'!A0,0.85"), "{csv}");
        // An ordinary name and the numeric column stay untouched.
        assert!(csv.contains("\n0,0\n"), "{csv}");
        assert!(csv.starts_with("net,voltage_V\n"));
    }

    #[test]
    fn ac_magnitude_uses_scaled_hypot() {
        let report = AcReport {
            freq: vec![1.0],
            net_names: vec!["0".into(), "out".into()],
            node_voltages: vec![vec![Cx::ZERO, Cx::new(1e308, 1e308)]],
        };
        let series = report.magnitude_series("out", false).unwrap();
        assert!((series.y[0] - 1e308 * 2f64.sqrt()).abs() < 1e292);
        assert!(report.to_json().is_ok());
    }
}
