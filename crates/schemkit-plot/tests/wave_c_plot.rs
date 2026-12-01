//! Wave C of `docs/PLAN-next-mission.md`, plot zone — WC-04 / 04-B5.
//!
//! The AC plot used to be linear `|V|` only (`Chart` had a `log_x` flag and no
//! dB anything), and `--plot` built exactly that. For a filter the whole
//! roll-off lives between roughly −60 and 0 dB, and on a linear `|V|` axis that
//! part of the curve is a few pixels tall at the bottom of the canvas: a
//! technically correct picture of nothing.
//!
//! `Chart` itself did not need a `log_y` field or a dB flag — the caller decides
//! what scale the series are in and labels it. What this file pins is the plot
//! side of that: a dB series (large negative values, all of them finite) has to
//! come out as a readable document with real tick labels, and the legend has to
//! stay inside the canvas on the way (04-A7, measured by `wave_b_plot.rs`).

use schemkit_core::results::Series;
use schemkit_plot::Chart;

/// An RC low-pass: −3 dB at 15.9 Hz, 20 dB/decade above it. Over 1 Hz … 1 MHz the
/// interesting part of the response is `0 … −40 dB`, which is the whole point of
/// the dB axis.
fn rc_db_points(per_decade: usize) -> (Vec<f64>, Vec<f64>) {
    let decades = 6.0;
    let count = per_decade * decades as usize + 1;
    let x: Vec<f64> = (0..count)
        .map(|k| 10f64.powf(decades * k as f64 / (count - 1) as f64))
        .collect();
    let y: Vec<f64> = x
        .iter()
        .map(|f| -10.0 * (2.0 * std::f64::consts::PI * f).log10())
        .collect();
    (x, y)
}

/// Every text node of the document, in order. The chart writes `<text …>label</text>`
/// on one line, so the tags are walked rather than split on `>`.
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

#[test]
fn a_db_axis_is_readable_and_the_same_documents_ticks_are_not_zero() {
    let (x, y) = rc_db_points(10);
    let chart = Chart::new("RC", "frequency (Hz)", "|V| (dB)")
        .log_x()
        .with_series(Series {
            label: "|V(out)| dB".into(),
            x: x.clone(),
            y: y.clone(),
        });
    let svg = chart.render();

    // The y axis label is the caller's, and it must survive escaping and layout.
    let texts = svg_texts(&svg);
    assert!(
        texts.iter().any(|t| t == "|V| (dB)"),
        "the y label must be in the document: {texts:?}"
    );

    // The five y ticks are numbers between the extremes of the series. A `fmt_tick`
    // that printed `{:.3}` — the state before 04-11 — would give `-0.000` five
    // times here and the chart would look like a flat line at zero.
    let y_min = y.iter().cloned().fold(f64::INFINITY, f64::min);
    let ticks: Vec<f64> = texts
        .iter()
        .filter_map(|t| t.parse::<f64>().ok())
        // The x ticks are positive frequencies; the y ticks are the negative ones.
        .filter(|v| *v <= 0.0)
        .collect();
    assert!(ticks.len() >= 5, "five y ticks expected: {ticks:?}");
    assert!(
        ticks.iter().all(|v| v.is_finite()),
        "a dB tick must never be inf/NaN: {ticks:?}"
    );
    let lowest = ticks.iter().cloned().fold(f64::INFINITY, f64::min);
    let highest = ticks.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        lowest <= y_min && highest >= 0.5 * y_min,
        "the y window must cover the data ({y_min} dB), got {ticks:?}"
    );
    assert!(
        ticks.iter().filter(|v| **v < -1.0).count() >= 3,
        "a dB axis of a filter is mostly negative: {ticks:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "-0.000" || t == "0.000"),
        "no tick may collapse to zero: {texts:?}"
    );
    // The document must stay parseable: 04-A1's lesson, applied to the axis.
    for bad in ["NaN", "inf", "-inf"] {
        assert!(!svg.contains(bad), "{bad} leaked into a dB chart");
    }
}

#[test]
fn the_documented_floor_keeps_a_silent_node_on_the_axis_instead_of_off_it() {
    // 04-D5: a node an ideal source holds at 0 V has no response, and its dB
    // reading is the tool-wide floor rather than `-inf`. The chain under test is
    // the real one — `AcReport::magnitude_series(net, true)` — because that is
    // where the floor is applied, and a chart built from a hand-written zero series
    // would not prove anything the CLI does not do.
    let floor = schemkit_core::measure::DB_FLOOR_DB;
    let (freq, _) = rc_db_points(4);
    let report = schemkit_core::results::AcReport {
        freq: freq.clone(),
        net_names: vec!["0".into(), "quiet".into()],
        node_voltages: freq
            .iter()
            .map(|_| vec![schemkit_core::Cx::ZERO, schemkit_core::Cx::ZERO])
            .collect(),
    };
    let series = report
        .magnitude_series("quiet", true)
        .expect("a node with no response still has a magnitude series");
    assert!(
        series.y.iter().all(|v| *v == floor),
        "every sample must read as the floor, got {:?}",
        series.y
    );
    let svg = Chart::new("quiet", "frequency (Hz)", "|V| (dB)")
        .log_x()
        .with_series(series)
        .render();
    assert!(svg.contains("quiet"), "the legend must name the node");
    for bad in ["NaN", "inf", "-inf"] {
        assert!(!svg.contains(bad), "{bad} reached the document: {svg}");
    }
    let text = svg_texts(&svg);
    assert!(
        text.iter()
            .any(|t| t.parse::<f64>().is_ok_and(|v| v <= floor + 1.0)),
        "a silent node must read as the floor, not as zero: {text:?}"
    );
    // The y ticks of this chart are all negative; the positive numbers in the
    // document are the x ticks (frequencies), which are no one's reading of the
    // signal. The property that matters is that none of them sits near 0 dB: a
    // `-inf` sample used to print as an axis of zeroes, i.e. "full scale" for a node
    // that carries nothing.
    assert!(
        text.iter()
            .filter_map(|t| t.parse::<f64>().ok())
            .filter(|v| *v < 0.0)
            .all(|v| v < -100.0),
        "and no tick may sit near 0 dB, which nobody measured: {text:?}"
    );
}
