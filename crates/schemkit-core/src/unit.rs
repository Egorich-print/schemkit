//! SPICE-style engineering value suffix parsing.
//!
//! Accepts standard SPICE suffixes: `T` (1e12), `G` (1e9), `MEG`/`Meg` (1e6),
//! `k` (1e3), `m` (1e-3), `u` (1e-6), `n` (1e-9), `p` (1e-12), `f` (1e-15),
//! `mil` (25.4 µm, a PCB unit) and `%` (1e-2). A bare number (no suffix) is taken
//! as its literal base unit. The European infix form (`4k7`, `1u5`) is accepted as
//! well: the suffix letter carries the multiplier and the digits after it the
//! mantissa.

/// Parse a SPICE-style value string into a `f64` base-unit quantity.
pub fn parse_value(s: &str) -> Result<f64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("empty value".into());
    }
    // Split mantissa from suffix by scanning for the first non-[0-9.eE+-] char.
    let idx = t.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')));

    let (num, suffix) = match idx {
        Some(i) => (&t[..i], &t[i..]),
        None => (t, ""),
    };

    let mantissa: f64 = match num.parse() {
        Ok(v) => v,
        // A deck that wrote arithmetic where SPICE wants braces got
        // `unknown suffix: '*3'` or `invalid number: '1+1'` before, which sends
        // the reader looking for a typo instead of at the real mistake.
        Err(_) if is_arithmetic(t) => return Err(needs_braces(t)),
        Err(_) => return Err(format!("invalid number: '{}'", num)),
    };

    // Infix notation: `4k7` = 4.7k, `1u5` = 1.5u (used by Micro-Cap decks).
    let up_infix = suffix.trim().to_uppercase();
    if !up_infix.is_empty() {
        let letters: String = up_infix
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        let rest = &up_infix[letters.len()..];
        if !letters.is_empty() && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            let mult = suffix_multiplier(&letters)?;
            let frac: f64 = format!("0.{rest}")
                .parse()
                .map_err(|_| format!("invalid number: '{}'", t))?;
            // The sign belongs to the whole number: `-4k7` is -4.7k, not -4 + 0.7.
            return checked_value(mantissa.signum() * (mantissa.abs() + frac) * mult, t);
        }
    }

    let up = suffix.trim().to_uppercase();
    let mult = match suffix_multiplier(&up) {
        Ok(m) => m,
        Err(_) if is_arithmetic(suffix) => return Err(needs_braces(t)),
        Err(e) => return Err(e),
    };
    checked_value(mantissa * mult, t)
}

fn checked_value(value: f64, input: &str) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("value must be finite: '{input}'"))
    }
}

/// Characters that can never be part of a SPICE number or suffix, so their
/// presence means the deck wrote arithmetic. `-` is deliberately absent: it is a
/// sign in `-4k7` and in `1e-3`, and both parse.
fn is_arithmetic(s: &str) -> bool {
    s.contains(['+', '*', '/', '^', '{', '}'])
}

fn needs_braces(t: &str) -> String {
    format!(
        "'{t}' looks like an expression: SPICE arithmetic in a value slot is braced, as {{{t}}}"
    )
}

fn suffix_multiplier(up: &str) -> Result<f64, String> {
    Ok(match up {
        "" => 1.0,
        "T" => 1e12,
        "G" => 1e9,
        "MEG" => 1e6,
        "K" => 1e3,
        "M" => 1e-3, // SPICE: M = milli, MEG = mega
        "U" => 1e-6,
        "N" => 1e-9,
        "P" => 1e-12,
        "F" => 1e-15,
        "MIL" => 25.4e-6, // 0.001 inch, the unit a PCB footprint is drawn in
        "%" => 1e-2,      // SPICE reads a percentage as a fraction
        other => return Err(format!("unknown suffix: '{}'", other)),
    })
}

/// Write `v` for a netlist: the shortest text that reads back as the very same
/// double, switching to the exponential form once the positional one stops being
/// text. Rust's `Display` for `f64` is round-trip exact and shortest, but always
/// positional, so `1e-300` came out as a 317-character line and `5e-324` as 379
/// (backlog-02 O-19).
pub fn format_value(v: f64) -> String {
    let plain = format!("{v}");
    if plain.len() <= 24 {
        return plain;
    }
    // `{:e}` is round-trip exact for `f64` in Rust, and `1e-300` is a shape
    // `parse_value` reads back unchanged.
    let exp = format!("{v:e}");
    if exp.len() < plain.len() { exp } else { plain }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        assert!((parse_value("1k").unwrap() - 1e3).abs() < 1e-9);
        assert!((parse_value("5m").unwrap() - 5e-3).abs() < 1e-12);
        assert!((parse_value("10u").unwrap() - 10e-6).abs() < 1e-15);
        assert!((parse_value("2n").unwrap() - 2e-9).abs() < 1e-15);
        assert!((parse_value("3p").unwrap() - 3e-12).abs() < 1e-15);
        assert!((parse_value("1Meg").unwrap() - 1e6).abs() < 1e-6);
        assert!((parse_value("1000").unwrap() - 1000.0).abs() < 1e-9);
        assert!((parse_value("4.7k").unwrap() - 4700.0).abs() < 1e-9);
    }

    #[test]
    fn infix_suffixes() {
        assert!((parse_value("4k7").unwrap() - 4700.0).abs() < 1e-9);
        assert!((parse_value("1u5").unwrap() - 1.5e-6).abs() < 1e-18);
        assert!((parse_value("2M2").unwrap() - 2.2e-3).abs() < 1e-15);
    }

    #[test]
    fn infix_suffixes_keep_the_sign_of_the_number() {
        // The sign belongs to the whole number, so `-4k7` is -4.7k. Adding the
        // fraction to a negative mantissa gave -3.3k.
        for (text, want) in [
            ("-4k7", -4700.0),
            ("-1u5", -1.5e-6),
            ("-1p5", -1.5e-12),
            ("-4K7", -4700.0),
            ("-1.5k5", -2000.0),
        ] {
            assert!(
                (parse_value(text).unwrap() - want).abs() <= want.abs() * 1e-12,
                "{text}"
            );
        }
    }

    #[test]
    fn mega_and_milli_stay_distinct() {
        // The classic SPICE trap: `1M` is milli, `1MEG` is mega.
        assert_eq!(parse_value("1M").unwrap(), 1e-3);
        assert_eq!(parse_value("1m").unwrap(), 1e-3);
        assert_eq!(parse_value("1MEG").unwrap(), 1e6);
        assert_eq!(parse_value("1meg").unwrap(), 1e6);
        assert_eq!(parse_value("1Meg").unwrap(), 1e6);
    }

    #[test]
    fn the_whole_spice_suffix_table_is_case_insensitive() {
        for (text, want) in [
            ("1T", 1e12),
            ("1t", 1e12),
            ("1G", 1e9),
            ("1g", 1e9),
            ("1K", 1e3),
            ("1k", 1e3),
            ("1U", 1e-6),
            ("1u", 1e-6),
            ("1N", 1e-9),
            ("1n", 1e-9),
            ("1P", 1e-12),
            ("1p", 1e-12),
            ("1F", 1e-15),
            ("1f", 1e-15),
        ] {
            assert!(
                (parse_value(text).unwrap() - want).abs() <= want * 1e-12,
                "{text}"
            );
        }
    }

    #[test]
    fn a_bare_number_keeps_its_exponent_form() {
        for (text, want) in [
            ("1000", 1000.0),
            ("1e3", 1000.0),
            ("1.5e-3", 1.5e-3),
            ("-1.5", -1.5),
            ("1.5", 1.5),
            ("0", 0.0),
        ] {
            assert_eq!(parse_value(text).unwrap(), want, "{text}");
        }
    }

    #[test]
    fn an_unknown_suffix_is_named_not_swallowed() {
        for (text, want) in [("1a", "A"), ("2r", "R"), ("1x", "X"), ("1ohm", "OHM")] {
            let err = parse_value(text).unwrap_err();
            assert!(
                err.contains(&format!("unknown suffix: '{want}'")),
                "{text}: {err}"
            );
        }
    }

    #[test]
    fn arithmetic_in_a_value_slot_asks_for_braces() {
        // `.param x=2*3` used to come back as `unknown suffix: '*3'`, which sends
        // the reader looking for a typo instead of at the real mistake.
        for text in ["2*3", "1+1", "3/2", "2^3", "{2*3}", "-4+1"] {
            let err = parse_value(text).unwrap_err();
            assert!(
                err.contains("looks like an expression") && err.contains('{'),
                "{text}: {err}"
            );
        }
    }

    #[test]
    fn the_pcb_and_percentage_suffixes_are_spice_accurate() {
        for (text, want) in [
            ("1mil", 2.54e-5),
            ("2MIL", 5.08e-5),
            ("10mil", 2.54e-4),
            ("1%", 1e-2),
            ("50%", 0.5),
            ("100%", 1.0),
            ("-50%", -0.5),
        ] {
            assert!(
                (parse_value(text).unwrap() - want).abs() <= want.abs() * 1e-12,
                "{text}"
            );
        }
    }

    #[test]
    fn an_extreme_value_is_written_short() {
        // Rust's `Display` for `f64` is round-trip exact but always positional:
        // `1e-300` came out as 317 characters.
        assert_eq!(format_value(1e-300), "1e-300");
        assert_eq!(format_value(5e-324), "5e-324");
        assert_eq!(format_value(1e300), "1e300");
        assert_eq!(
            format_value(1.7976931348623157e-5),
            "0.000017976931348623157"
        );
        // ... and ordinary values keep their plain spelling.
        for (v, want) in [
            (1000.0, "1000"),
            (1e-6, "0.000001"),
            (5.0, "5"),
            (-2.5, "-2.5"),
        ] {
            assert_eq!(format_value(v), want);
        }
        // Round trip either way.
        for v in [1e-300, 5e-324, 1e300, 1000.0, 1e-6, -2.5, 0.0] {
            let text = format_value(v);
            assert_eq!(parse_value(&text).unwrap(), v, "{text}");
            assert_eq!(v, format!("{v}").parse::<f64>().unwrap());
        }
    }

    #[test]
    fn rejects_non_finite_values() {
        for input in ["1e309", "-1e309", "4e307k7"] {
            let error = parse_value(input).unwrap_err();
            assert!(error.contains("finite"), "{input}: {error}");
        }
        assert!(parse_value("NaN").is_err());
    }
}
