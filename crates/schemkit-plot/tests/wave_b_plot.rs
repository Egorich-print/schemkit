//! Wave B / WB-09 regressions for `schemkit-plot`.
//!
//! Two of the three items are "a wrong answer on screen": a legend that runs
//! off the canvas reads as "there is no graph", and a non-finite coordinate
//! makes the SVG document unparseable. Both are pinned here with numbers read
//! back out of the rendered document, not by inspecting the source.

use schemkit_core::results::Series;
use schemkit_plot::Chart;

/// Canvas size as written into `viewBox` by `Chart::render`.
struct Canvas {
    w: f64,
    h: f64,
}

/// `width`/`height`/`viewBox` of the root `<svg>`.
fn canvas(svg: &str) -> Canvas {
    let vb = svg
        .split("viewBox=\"0 0 ")
        .nth(1)
        .expect("no viewBox")
        .split('"')
        .next()
        .expect("empty viewBox");
    let mut it = vb.split_whitespace().map(str::parse::<f64>);
    Canvas {
        w: it.next().expect("viewBox width").expect("width"),
        h: it.next().expect("viewBox height").expect("height"),
    }
}

fn attr(tag: &str, name: &str) -> Option<f64> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    rest[..end].parse().ok()
}

/// One legend entry: the 10x10 colour swatch and the label next to it. The
/// marker is the geometry itself — those are the only 10x10 rects and the only
/// 11pt texts the chart emits.
#[derive(Debug)]
struct Entry {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    label: String,
}

fn entries(svg: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for tag in svg.split('<').skip(1) {
        let tag = match tag.split_once('>') {
            Some((head, body)) => format!("{head}>{body}"),
            None => continue,
        };
        if tag.starts_with("rect") && tag.contains("width=\"10\" height=\"10\"") {
            out.push(Entry {
                x: attr(&tag, "x").expect("rect x"),
                y: attr(&tag, "y").expect("rect y"),
                w: 10.0,
                h: 10.0,
                label: String::new(),
            });
        } else if tag.starts_with("text") && tag.contains("font-size=\"11\"") {
            out.push(Entry {
                x: attr(&tag, "x").expect("text x"),
                y: attr(&tag, "y").expect("text y"),
                w: 0.0,
                h: 0.0,
                label: tag
                    .rsplit_once('>')
                    .expect("text body")
                    .1
                    .trim_end_matches("</text")
                    .to_string(),
            });
        }
    }
    out
}

/// The colour swatches, one per legend record (labels carry no geometry).
fn swatches(svg: &str) -> Vec<Entry> {
    entries(svg).into_iter().filter(|e| e.h > 0.0).collect()
}

fn assert_entry_inside(e: &Entry, c: &Canvas, what: &str) {
    assert!(
        e.x >= 0.0 && e.y >= 0.0 && e.x + e.w <= c.w && e.y + e.h <= c.h,
        "{what}: legend entry {:?} at ({}, {}) + ({}, {}) escapes the {}x{} canvas",
        e.label,
        e.x,
        e.y,
        e.w,
        e.h,
        c.w,
        c.h
    );
    assert!(
        e.x.is_finite() && e.y.is_finite(),
        "{what}: non-finite legend coordinate for {:?}",
        e.label
    );
}

/// One plotted net: `V(n7)`-style label over a pulse, as a transient report
/// would hand it to the chart.
fn net(i: usize) -> Series {
    Series {
        label: if i == 0 {
            "V(in)".into()
        } else {
            format!("V(n{i})")
        },
        x: (0..=40).map(|k| k as f64 * 1e-6).collect(),
        y: (0..=40)
            .map(|k| (k as f64 * 0.31).sin() * (1.0 - i as f64 * 0.02))
            .collect(),
    }
}

fn chart_of(rows: usize) -> (String, Canvas) {
    let mut chart = Chart::new("ladder", "time (s)", "voltage (V)");
    for i in 0..rows {
        chart = chart.with_series(net(i));
    }
    let svg = chart.render();
    let c = canvas(&svg);
    (svg, c)
}

/// WB-09 acceptance: the 31-row ladder deck must draw every record inside the
/// canvas. Before the fix the last eight records sat at y = 422…534 on a 420-tall
/// canvas, i.e. clipped by the SVG viewport and invisible.
#[test]
fn a_thirty_one_series_legend_stays_inside_the_canvas() {
    let (svg, c) = chart_of(31);
    let es = entries(&svg);
    assert_eq!(
        es.len(),
        62,
        "expected 31 swatches + 31 labels, got {}",
        es.len()
    );
    for e in &es {
        assert_entry_inside(e, &c, "31 rows");
    }
    let labels: Vec<&str> = es
        .iter()
        .filter(|e| !e.label.is_empty())
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(labels.first(), Some(&"V(in)"), "{labels:?}");
    assert_eq!(
        labels.last(),
        Some(&"V(n30)"),
        "the last net lost its record"
    );
    assert_eq!(labels.len(), 31, "a record was dropped: {labels:?}");
    // The x-axis sits at margin_t + (height - margin_t - margin_b); a legend row
    // below it collides with the tick labels. 21 rows used to reach y = 374 on a
    // 372 axis.
    let axis = c.h - 48.0;
    for e in es.iter().filter(|e| e.h > 0.0) {
        assert!(
            e.y + e.h <= axis,
            "legend record {:?} at y={} crosses the x-axis at y={axis}",
            es.iter()
                .find(|o| o.x == e.x && !o.label.is_empty())
                .map(|o| o.label.as_str())
                .unwrap_or("?"),
            e.y
        );
    }
}

/// The backlog's own criterion: 40 rows, no legend coordinate past `height`.
#[test]
fn a_forty_series_legend_never_reaches_below_the_canvas() {
    let (svg, c) = chart_of(40);
    for e in &entries(&svg) {
        assert_entry_inside(e, &c, "40 rows");
    }
    let ys: Vec<f64> = swatches(&svg).iter().map(|e| e.y).collect();
    assert!(
        ys.iter().all(|y| *y <= c.h),
        "legend y past the canvas: {ys:?} (h={})",
        c.h
    );
}

/// Rows in one column must not sit on top of each other (audit gap 17): the
/// records are spread over columns, so two records share an x only when they
/// share a row, and no x repeats with the same y.
#[test]
fn legend_records_never_share_a_row() {
    let (svg, _) = chart_of(31);
    let sw = swatches(&svg);
    assert_eq!(sw.len(), 31);
    let mut seen = std::collections::HashSet::new();
    for e in &sw {
        assert!(
            seen.insert((e.x.to_bits(), e.y.to_bits())),
            "two records at ({}, {})",
            e.x,
            e.y
        );
    }
}

/// Past the canvas the chart must say what it hides instead of pretending the
/// series does not exist.
#[test]
fn an_oversized_legend_reports_the_number_of_hidden_series() {
    let (svg, c) = chart_of(300);
    for e in &entries(&svg) {
        assert_entry_inside(e, &c, "300 rows");
    }
    let labels: Vec<String> = entries(&svg)
        .into_iter()
        .filter(|e| e.h == 0.0)
        .map(|e| e.label)
        .collect();
    let more: Vec<&String> = labels.iter().filter(|l| l.ends_with(" more")).collect();
    assert_eq!(
        more.len(),
        1,
        "exactly one overflow note expected: {labels:?}"
    );
    let hidden: usize = more[0][1..more[0].len() - 5].parse().expect("a number");
    assert!(hidden > 0, "300 series must not fit: {more:?}");
    assert_eq!(
        labels.len() - 1 + hidden,
        300,
        "the note must account for every series: {} records + {hidden} hidden",
        labels.len() - 1
    );
    assert_eq!(swatches(&svg).len(), labels.len() - 1);
}

/// Extreme-but-finite data (a ±1e308 ladder, an AC sweep whose decade ratio
/// overflows) must not push `NaN`/`inf` into the document: the SVG would not
/// open at all. Finite inputs are what makes this reachable — 04-04 only
/// filtered non-finite *samples*.
#[test]
fn extreme_finite_values_never_write_nan_or_inf_into_the_svg() {
    for (tag, x, y) in [
        (
            "symmetric-overflow",
            vec![0.0, 1.0, 2.0],
            vec![1e308, -1e308, 1e308],
        ),
        ("huge-span", vec![0.0, 1.0], vec![1e308, -1e307]),
        // The x axis leaks the same way: an `inf` span put `NaN` in the gridline
        // coordinates and "inf" in the labels.
        (
            "xspan-overflow",
            vec![-1e308, 0.0, 1e308],
            vec![1.0, 0.5, 0.0],
        ),
    ] {
        let s = Series {
            label: tag.into(),
            x,
            y,
        };
        let svg = Chart::new(tag, "t", "V").with_series(s).render();
        for bad in ["NaN", "inf", "-inf", "e999"] {
            assert!(!svg.contains(bad), "{tag}: {bad} reached the SVG");
        }
    }
    // The `WINDOW_LIMIT` clamp is a second line of defence behind the per-tick
    // `is_finite` skips, and it was held by nothing: deleting the whole block
    // left every test in this file green while the y-axis disappeared outright
    // — five gridlines instead of ten, because every tick landed outside a
    // window whose span was `inf`. So the axis has to actually be drawn.
    let big = Series {
        label: "axis-must-survive".into(),
        x: vec![0.0, 1.0, 2.0],
        y: vec![1e308, -1e308, 1e308],
    };
    let svg = Chart::new("huge", "t", "V").with_series(big).render();
    let gridlines = svg.matches("<line").count();
    assert!(
        gridlines >= 9,
        "the y-axis lost its ticks: {gridlines} gridlines for a symmetric overflow"
    );
    assert!(
        svg.contains("e307") || svg.contains("e308"),
        "the axis labels must name the clamped bounds: {svg}"
    );

    let x: Vec<f64> = vec![1e-300, 1.0, 1e300];
    let s = Series {
        label: "ratio-overflow".into(),
        x: x.clone(),
        y: vec![1.0, 0.5, 0.0],
    };
    let svg = Chart::new("AC", "frequency (Hz)", "|V| (V)")
        .log_x()
        .with_series(s)
        .render();
    for bad in ["NaN", "inf", "-inf"] {
        assert!(!svg.contains(bad), "log sweep: {bad} reached the SVG");
    }
    assert!(svg.contains("<path d=\"M"), "the sweep itself was dropped");
}
