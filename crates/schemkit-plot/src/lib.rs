//! Minimal dependency-free SVG line-chart renderer for simulation results.
//!
//! Renders one or more [`Series`](schemkit_core::results::Series) into a
//! self-contained SVG document. Supports linear and logarithmic x axes (useful
//! for AC frequency sweeps). Pure string generation — no canvas, no native deps.

use schemkit_core::results::Series;

/// Top of the first legend record, below the title band.
const LEGEND_TOP: f64 = 14.0;
/// Vertical distance between two legend records.
const LEGEND_ROW: f64 = 16.0;
/// Width of one legend column (swatch + label).
const LEGEND_COL: f64 = 150.0;
/// Side of the colour swatch.
const LEGEND_SWATCH: f64 = 10.0;
/// Largest magnitude an axis window may hold: two extremes this far apart still
/// have a finite distance, which the tick maths needs.
const WINDOW_LIMIT: f64 = f64::MAX / 4.0;

/// Chart configuration.
pub struct Chart {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    /// Use a base-10 logarithmic x axis (for frequency sweeps).
    pub log_x: bool,
    /// Width / height in SVG user units.
    pub width: f64,
    pub height: f64,
    series: Vec<Series>,
}

impl Chart {
    pub fn new(title: &str, x_label: &str, y_label: &str) -> Self {
        Chart {
            title: title.into(),
            x_label: x_label.into(),
            y_label: y_label.into(),
            log_x: false,
            width: 720.0,
            height: 420.0,
            series: Vec::new(),
        }
    }

    pub fn log_x(mut self) -> Self {
        self.log_x = true;
        self
    }

    pub fn with_series(mut self, s: Series) -> Self {
        self.series.push(s);
        self
    }

    fn x_to_data(&self, v: f64) -> f64 {
        if self.log_x {
            if v <= 0.0 {
                return f64::NEG_INFINITY;
            }
            v.log10()
        } else {
            v
        }
    }

    /// Points that can be drawn: both coordinates finite, and the y value inside
    /// the finite bounds. A gap in the record is skipped instead of poisoning the
    /// path with `NaN`, which would make the whole SVG unparseable.
    fn point(&self, s: &Series, i: usize) -> Option<(f64, f64)> {
        let x = s.x.get(i)?;
        let y = *s.y.get(i)?;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let xd = self.x_to_data(*x);
        if !xd.is_finite() {
            return None;
        }
        Some((xd, y))
    }

    /// Produce the SVG document string.
    pub fn render(&self) -> String {
        let margin_l = 64.0;
        let margin_r = 16.0;
        let margin_t = 40.0;
        let margin_b = 48.0;
        let plot_w = self.width - margin_l - margin_r;
        let plot_h = self.height - margin_t - margin_b;

        // Determine data bounds across all series. A mismatched x/y pair or a
        // non-finite sample contributes nothing: it must never reach the SVG.
        let mut xmin = f64::INFINITY;
        let mut xmax = f64::NEG_INFINITY;
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for s in &self.series {
            for i in 0..s.x.len() {
                if let Some((x, y)) = self.point(s, i) {
                    xmin = xmin.min(x);
                    xmax = xmax.max(x);
                    ymin = ymin.min(y);
                    ymax = ymax.max(y);
                }
            }
        }
        if !xmin.is_finite() || !xmax.is_finite() {
            xmin = 0.0;
            xmax = 1.0;
        }
        if !ymin.is_finite() || !ymax.is_finite() {
            ymin = 0.0;
            ymax = 1.0;
        }
        if (xmax - xmin).abs() < 1e-12 {
            xmax = xmin + 1.0;
        }
        if (ymax - ymin).abs() < 1e-12 {
            ymax = ymin + 1.0;
        }
        // `±1e308` is a representable pair whose *distance* is not: the span
        // becomes `inf`, every tick lands on `inf - inf`, and the SVG comes out
        // with `NaN` coordinates. A window with a finite span keeps the ticks
        // finite; off-window samples are clamped onto the plot border below.
        if !(xmax - xmin).is_finite() {
            xmin = xmin.clamp(-WINDOW_LIMIT, WINDOW_LIMIT);
            xmax = xmax.clamp(-WINDOW_LIMIT, WINDOW_LIMIT);
        }
        if !(ymax - ymin).is_finite() {
            ymin = ymin.clamp(-WINDOW_LIMIT, WINDOW_LIMIT);
            ymax = ymax.clamp(-WINDOW_LIMIT, WINDOW_LIMIT);
        }
        // pad y a little, without stepping outside the representable range
        let ypad = (ymax - ymin) * 0.05;
        if ymin - ypad > f64::MIN && ymax + ypad < f64::MAX {
            ymin -= ypad;
            ymax += ypad;
        }

        let sx = |x: f64| margin_l + (self.x_to_data(x) - xmin) / (xmax - xmin) * plot_w;
        let sy = |y: f64| margin_t + plot_h - (y - ymin) / (ymax - ymin) * plot_h;

        let mut svg = String::new();
        svg.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
            self.width, self.height, self.width, self.height
        ));
        // background
        svg.push_str(&format!(
            "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"#ffffff\"/>\n",
            self.width, self.height
        ));
        // title
        svg.push_str(&format!(
            "<text x=\"{}\" y=\"24\" font-family=\"sans-serif\" font-size=\"16\" text-anchor=\"middle\">{}</text>\n",
            self.width / 2.0,
            escape(&self.title)
        ));
        // axes
        svg.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#333\" stroke-width=\"1\"/>\n",
            margin_l,
            margin_t,
            margin_l,
            margin_t + plot_h
        ));
        svg.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#333\" stroke-width=\"1\"/>\n",
            margin_l,
            margin_t + plot_h,
            margin_l + plot_w,
            margin_t + plot_h
        ));
        // y gridlines + labels (5 ticks)
        for k in 0..=4 {
            let v = ymin + (ymax - ymin) * (k as f64 / 4.0);
            let y = sy(v);
            if !y.is_finite() || !v.is_finite() {
                continue;
            }
            svg.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#e0e0e0\" stroke-width=\"1\"/>\n",
                margin_l, y, margin_l + plot_w, y
            ));
            // fmt_tick, not a fixed {:.3}: a microvolt trace would print 0.000
            // five times and look like a flat line at zero.
            svg.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"10\" text-anchor=\"end\" fill=\"#555\">{}</text>\n",
                margin_l - 6.0,
                y + 3.0,
                escape(&fmt_tick(v))
            ));
        }
        // x gridlines + labels
        for k in 0..=4 {
            let xv = if self.log_x {
                let lo = 10f64.powf(xmin);
                let hi = 10f64.powf(xmax);
                (hi / lo).powf(k as f64 / 4.0) * lo
            } else {
                xmin + (xmax - xmin) * (k as f64 / 4.0)
            };
            let x = sx(xv);
            // A decade whose ratio overflows (`1e-300` … `1e300`) puts `inf` in
            // both the label and the line; such a tick is dropped instead.
            if !x.is_finite() || !xv.is_finite() {
                continue;
            }
            svg.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#e0e0e0\" stroke-width=\"1\"/>\n",
                x, margin_t, x, margin_t + plot_h
            ));
            svg.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"10\" text-anchor=\"middle\" fill=\"#555\">{}</text>\n",
                x, margin_t + plot_h + 16.0, fmt_tick(xv)
            ));
        }
        // axis labels
        svg.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"12\" text-anchor=\"middle\" fill=\"#333\">{}</text>\n",
            margin_l + plot_w / 2.0, self.height - 8.0, escape(&self.x_label)
        ));
        svg.push_str(&format!(
            "<text x=\"14\" y=\"{}\" font-family=\"sans-serif\" font-size=\"12\" text-anchor=\"middle\" fill=\"#333\" transform=\"rotate(-90 14 {})\">{}</text>\n",
            margin_t + plot_h / 2.0, margin_t + plot_h / 2.0, escape(&self.y_label)
        ));

        // series paths
        let colors = [
            "#1f77b4", "#d62728", "#2ca02c", "#ff7f0e", "#9467bd", "#8c564b",
        ];
        for (idx, s) in self.series.iter().enumerate() {
            let color = colors[idx % colors.len()];
            let mut d = String::new();
            let mut started = false;
            for i in 0..s.x.len().min(s.y.len()) {
                let Some((xd, y)) = self.point(s, i) else {
                    continue;
                };
                // Clamped, not dropped: a sample outside a clamped window belongs
                // on the border, and dropping it would cut the trace in half.
                let px = (margin_l + (xd - xmin) / (xmax - xmin) * plot_w)
                    .clamp(margin_l, margin_l + plot_w);
                let py = (margin_t + plot_h - (y - ymin) / (ymax - ymin) * plot_h)
                    .clamp(margin_t, margin_t + plot_h);
                if !px.is_finite() || !py.is_finite() {
                    continue;
                }
                if started {
                    d.push_str(&format!(" L {px:.2} {py:.2}"));
                } else {
                    d.push_str(&format!("M {px:.2} {py:.2}"));
                    started = true;
                }
            }
            svg.push_str(&format!(
                "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.6\"/>\n",
                d, color
            ));
        }

        // Legend. Records stack downwards and, when a column is full, continue
        // in the column to its left: a linear `y = top + 16 * idx` used to leave
        // the canvas from the 24th record on, and a clipped legend reads as
        // "there is no graph". What does not fit is announced, never dropped in
        // silence.
        let rows = self.series.len();
        let rows_per_col = (((plot_h - LEGEND_TOP) / LEGEND_ROW).floor() as usize + 1).max(1);
        let cols = (plot_w / LEGEND_COL).floor().max(1.0) as usize;
        let capacity = rows_per_col * cols;
        // The overflow note takes the last free slot, so a full canvas never
        // grows a row.
        let shown = if rows > capacity { capacity - 1 } else { rows };
        let hidden = rows - shown;
        for (idx, s) in self.series.iter().take(shown).enumerate() {
            let (col, row) = (idx / rows_per_col, idx % rows_per_col);
            let ly = (margin_t + LEGEND_TOP + row as f64 * LEGEND_ROW)
                .min(self.height - LEGEND_SWATCH - 2.0);
            let lx = (margin_l + plot_w - LEGEND_COL - col as f64 * LEGEND_COL)
                .clamp(0.0, (self.width - LEGEND_COL).max(0.0));
            let color = colors[idx % colors.len()];
            svg.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" fill=\"{}\"/>\n",
                lx, ly, color
            ));
            svg.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#333\">{}</text>\n",
                lx + 16.0,
                ly + 9.0,
                escape(&s.label)
            ));
        }
        if hidden > 0 {
            let (col, row) = (shown / rows_per_col, shown % rows_per_col);
            let ly = (margin_t + LEGEND_TOP + row as f64 * LEGEND_ROW)
                .min(self.height - LEGEND_SWATCH - 2.0);
            let lx = (margin_l + plot_w - LEGEND_COL - col as f64 * LEGEND_COL)
                .clamp(0.0, (self.width - LEGEND_COL).max(0.0));
            svg.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#555\">+{hidden} more</text>\n",
                lx, ly + 9.0
            ));
        }

        svg.push_str("</svg>\n");
        svg
    }
}

fn fmt_tick(v: f64) -> String {
    // Last line of defence: `format!("{:.2e}", inf)` is "inf" and NaN prints as
    // "NaN", either of which makes the document unparseable.
    if !v.is_finite() {
        return String::new();
    }
    if v == 0.0 {
        "0".into()
    } else if v.abs() >= 1000.0 || v.abs() < 0.01 {
        format!("{:.2e}", v)
    } else {
        format!("{}", (v * 1000.0).round() / 1000.0)
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_svg_with_series() {
        let s = Series {
            label: "V(mid)".into(),
            x: vec![0.0, 1.0, 2.0, 3.0],
            y: vec![0.0, 1.0, 4.0, 9.0],
        };
        let svg = Chart::new("RC", "time", "V").with_series(s).render();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path"));
        assert!(svg.contains("RC"));
        // invalid XML-ish: must contain the legend label
        assert!(svg.contains("V(mid)"));
    }

    #[test]
    fn non_finite_and_mismatched_series_never_reach_the_svg() {
        for (tag, x, y) in [
            ("case-nan", vec![0.0, 1.0, 2.0], vec![0.0, f64::NAN, 1.0]),
            (
                "case-overflow",
                vec![0.0, 1.0, 2.0],
                vec![0.0, f64::INFINITY, 1.0],
            ),
            ("case-short", vec![0.0, 1.0, 2.0, 3.0], vec![0.0, 1.0]),
            ("case-empty", vec![0.0, 1.0, 2.0], vec![]),
            ("case-flat-bad", vec![0.0, 1.0], vec![f64::NAN, f64::NAN]),
        ] {
            let s = Series {
                label: tag.into(),
                x,
                y,
            };
            let svg = Chart::new(tag, "x", "y").with_series(s).render();
            for bad in ["NaN", "inf", "-inf"] {
                assert!(!svg.contains(bad), "{tag}: {bad} leaked into the SVG");
            }
            assert!(
                svg.contains("<path d=\"\"") || svg.contains("<path d=\"M"),
                "{tag}"
            );
        }
    }

    #[test]
    fn tiny_signals_keep_readable_y_ticks() {
        let s = Series {
            label: "uV".into(),
            x: vec![0.0, 1.0, 2.0],
            y: vec![1e-6, 2e-6, 1.5e-6],
        };
        let svg = Chart::new("tiny", "t", "V").with_series(s).render();
        assert!(!svg.contains(">0.000<"), "all ticks read zero: {svg}");
        assert!(svg.contains("e-6"), "expected an exponent tick: {svg}");
    }

    #[test]
    fn renders_log_x() {
        let s = Series {
            label: "mag".into(),
            x: vec![1.0, 10.0, 100.0, 1000.0],
            y: vec![1.0, 0.7, 0.1, 0.01],
        };
        let svg = Chart::new("AC", "freq", "|V|")
            .log_x()
            .with_series(s)
            .render();
        assert!(svg.contains("<svg"));
    }
}
