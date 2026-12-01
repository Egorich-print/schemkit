//! Tiny expression language for behavioural (B) sources.
//!
//! Grammar (case-insensitive keywords):
//!
//! ```text
//! expr    := or
//! or      := and ('||' and)*
//! and     := cmp ('&&' cmp)*
//! cmp     := sum (('<' | '>' | '<=' | '>=' | '==' | '!=' | '<>') sum)?
//! sum     := product (('+' | '-') product)*
//! product := unary (('*' | '/') unary)*
//! unary   := ('-' | '+' | '!') unary | power
//! power   := atom ('^' unary)?
//! atom    := number | ident | ident '(' args ')' | '(' expr ')'
//! ```
//!
//! Supported leaves: engineering numbers (`2m`, `1k5`), `V(node)` / `V(a,b)`
//! (differential node voltage), `I(Vname)` (current through a voltage source),
//! `.param` names, and `pi`. Functions: `abs sqrt exp ln log sin cos tan asin
//! acos sinh cosh tanh atan atan2 db sgn pow pwr pwrs limit u u2 uramp buf inv
//! int nint floor ceil fabs fmod min max if ternary`. Comparisons and logical
//! operators evaluate to `0.0`/`1.0` so they can drive `if`.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use crate::unit::{format_value, parse_value};

/// Leaf/operator tree of a compiled expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    /// Differential voltage `V(a) - V(b)`.
    V(usize, usize),
    /// Current through the voltage source named `..` (resolved by the solver).
    I(String),
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    /// Comparison (`0 = <`, `1 = >`, `2 = <=`, `3 = >=`, `4 = ==`, `5 = !=`).
    ///
    /// `&&`, `||` and `!` are rewritten into these on parse: `!x` becomes
    /// `x != 0`, `a && b` becomes `(a != 0)*(b != 0)` and `a || b` becomes
    /// `max(a != 0, b != 0)`. Every one of those is an existing node with an
    /// existing renderer, so adding the operators did not add a variant that the
    /// solver, the measurement engine and the KiCAD importer would each have to
    /// learn about.
    Cmp(u8, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

/// Values an expression can read.
pub trait Ctx {
    fn node(&self, index: usize) -> f64;
    fn branch(&self, name: &str) -> f64;
}

/// A context that reads nothing, for expressions already known to be numeric.
struct ZeroCtx;

impl Ctx for ZeroCtx {
    fn node(&self, _index: usize) -> f64 {
        0.0
    }
    fn branch(&self, _name: &str) -> f64 {
        0.0
    }
}

fn checked_value(value: f64) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err("expression produced a non-finite value".into())
    }
}

/// Argument counts a function accepts, `(min, max)`; `max == None` means "any
/// number from `min` up", which is ngspice's `min`/`max` (backlog-02 O-22).
fn function_arity(name: &str) -> Option<(usize, Option<usize>)> {
    Some(match name {
        "if" | "ternary" => (3, Some(3)),
        "min" | "max" => (2, None),
        "limit" => (3, Some(3)),
        "pow" | "pwr" | "pwrs" | "fmod" | "atan2" => (2, Some(2)),
        "abs" | "asin" | "acos" | "atan" | "buf" | "ceil" | "cosh" | "db" | "exp" | "fabs"
        | "floor" | "int" | "inv" | "ln" | "log" | "nint" | "sin" | "sinh" | "sqrt" | "sgn"
        | "tan" | "tanh" | "u" | "u2" | "uramp" | "cos" => (1, Some(1)),
        _ => return None,
    })
}

/// Reject an unknown function or a wrong argument count, by name. Used by the
/// parser, the evaluator and the renderer so all three report alike.
fn check_arity(name: &str, got: usize) -> Result<(), String> {
    let Some((min, max)) = function_arity(name) else {
        return Err(format!("unknown function '{name}'"));
    };
    if got >= min && max.is_none_or(|m| got <= m) {
        return Ok(());
    }
    Err(match max {
        Some(m) if m == min => format!("{name}() takes {min} argument(s), got {got}"),
        Some(m) => format!("{name}() takes {min} to {m} argument(s), got {got}"),
        None => format!("{name}() takes at least {min} argument(s), got {got}"),
    })
}

/// Wording for a call the evaluator has no arm for. A tree that passed
/// [`check_arity`] never reaches it; it exists so that adding a function to the
/// evaluator and forgetting the parser reports the same thing as a wrong arity
/// rather than a bare `unreachable!()`.
fn call_error(name: &str, got: usize) -> String {
    match check_arity(name, got) {
        Ok(()) => format!("{name}() is recognised but not implemented"),
        Err(e) => e,
    }
}

impl Expr {
    /// Evaluate the expression.
    pub fn eval(&self, ctx: &dyn Ctx) -> f64 {
        self.try_eval(ctx).unwrap_or(f64::NAN)
    }

    pub fn try_eval(&self, ctx: &dyn Ctx) -> Result<f64, String> {
        let value = match self {
            Expr::Num(v) => checked_value(*v)?,
            Expr::V(a, b) => checked_value(ctx.node(*a) - ctx.node(*b))?,
            Expr::I(name) => checked_value(ctx.branch(name))?,
            Expr::Neg(e) => checked_value(-e.try_eval(ctx)?)?,
            Expr::Add(a, b) => checked_value(a.try_eval(ctx)? + b.try_eval(ctx)?)?,
            Expr::Sub(a, b) => checked_value(a.try_eval(ctx)? - b.try_eval(ctx)?)?,
            Expr::Mul(a, b) => checked_value(a.try_eval(ctx)? * b.try_eval(ctx)?)?,
            Expr::Div(a, b) => {
                let lhs = a.try_eval(ctx)?;
                let rhs = b.try_eval(ctx)?;
                if rhs == 0.0 {
                    return Err("division by zero".into());
                }
                checked_value(lhs / rhs)?
            }
            Expr::Pow(a, b) => checked_value(a.try_eval(ctx)?.powf(b.try_eval(ctx)?))?,
            Expr::Cmp(op, a, b) => {
                let (x, y) = (a.try_eval(ctx)?, b.try_eval(ctx)?);
                let same = x == y || (x - y).abs() < 1e-12;
                let t = match op {
                    0 => x < y,
                    1 => x > y,
                    2 => x <= y,
                    3 => x >= y,
                    4 => same,
                    5 => !same,
                    _ => return Err(format!("invalid comparison operator {op}")),
                };
                if t { 1.0 } else { 0.0 }
            }
            Expr::Call(name, args) => {
                check_arity(name, args.len())?;
                let a = args
                    .iter()
                    .map(|e| e.try_eval(ctx))
                    .collect::<Result<Vec<_>, _>>()?;
                match (name.as_str(), a.as_slice()) {
                    ("abs", [x]) => x.abs(),
                    ("fabs", [x]) => x.abs(),
                    ("sgn", [x]) => {
                        if *x > 0.0 {
                            1.0
                        } else if *x < 0.0 {
                            -1.0
                        } else {
                            0.0
                        }
                    }
                    ("sqrt", [x]) if *x < 0.0 => return Err("sqrt() domain error".into()),
                    ("sqrt", [x]) => x.sqrt(),
                    ("exp", [x]) => x.exp(),
                    ("ln", [x]) if *x <= 0.0 => return Err("ln() domain error".into()),
                    ("ln", [x]) => x.ln(),
                    ("log", [x]) if *x <= 0.0 => return Err("log() domain error".into()),
                    ("log", [x]) => x.log10(),
                    // ngspice's `db` is 20*log10 of the magnitude, so a negative
                    // input is not a domain error.
                    ("db", [x]) if *x == 0.0 => return Err("db() domain error".into()),
                    ("db", [x]) => 20.0 * x.abs().log10(),
                    ("sin", [x]) => x.sin(),
                    ("cos", [x]) => x.cos(),
                    ("tan", [x]) => x.tan(),
                    ("asin", [x]) if !(-1.0..=1.0).contains(x) => {
                        return Err("asin() domain error".into());
                    }
                    ("asin", [x]) => x.asin(),
                    ("acos", [x]) if !(-1.0..=1.0).contains(x) => {
                        return Err("acos() domain error".into());
                    }
                    ("acos", [x]) => x.acos(),
                    ("atan", [x]) => x.atan(),
                    ("atan2", [y, x]) => y.atan2(*x),
                    ("sinh", [x]) => x.sinh(),
                    ("cosh", [x]) => x.cosh(),
                    ("tanh", [x]) => x.tanh(),
                    ("pow", [x, y]) => x.powf(*y),
                    // SPICE's `pwr` drops the sign of the base, `pwrs` keeps it.
                    ("pwr", [x, y]) => x.abs().powf(*y),
                    ("pwrs", [x, y]) => {
                        let m = x.abs().powf(*y);
                        if *x < 0.0 { -m } else { m }
                    }
                    ("fmod", [x, y]) if *y == 0.0 => return Err("fmod() domain error".into()),
                    ("fmod", [x, y]) => x % y,
                    ("limit", [x, lo, hi]) => x.max(*lo).min(*hi),
                    // Unit step and ramps, in ngspice's definitions: `u` steps at
                    // zero, `u2` saturates at one, `uramp` is the ramp itself.
                    ("u", [x]) => f64::from(*x > 0.0),
                    ("u2", [x]) => x.clamp(0.0, 1.0),
                    ("uramp", [x]) => x.max(0.0),
                    ("buf", [x]) => f64::from(*x > 0.5),
                    ("inv", [x]) => f64::from(*x < 0.5),
                    ("int", [x]) => x.trunc(),
                    ("nint", [x]) => x.round(),
                    ("floor", [x]) => x.floor(),
                    ("ceil", [x]) => x.ceil(),
                    ("min", args) if args.len() >= 2 => {
                        args.iter().copied().fold(f64::INFINITY, f64::min)
                    }
                    ("max", args) if args.len() >= 2 => {
                        args.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    }
                    ("if", [condition, then, otherwise]) => {
                        if *condition != 0.0 {
                            *then
                        } else {
                            *otherwise
                        }
                    }
                    ("ternary", [condition, then, otherwise]) => {
                        if *condition != 0.0 {
                            *then
                        } else {
                            *otherwise
                        }
                    }
                    _ => return Err(call_error(name, a.len())),
                }
            }
        };
        checked_value(value)
    }

    /// Every node index the expression reads (for the Jacobian / AC).
    pub fn collect_nodes(&self, out: &mut BTreeSet<usize>) {
        match self {
            Expr::V(a, b) => {
                out.insert(*a);
                out.insert(*b);
            }
            Expr::Neg(e) => e.collect_nodes(out),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => {
                a.collect_nodes(out);
                b.collect_nodes(out);
            }
            Expr::Cmp(_, a, b) => {
                a.collect_nodes(out);
                b.collect_nodes(out);
            }
            Expr::Call(_, args) => {
                for e in args {
                    e.collect_nodes(out);
                }
            }
            Expr::Num(_) | Expr::I(_) => {}
        }
    }
    /// Voltage-source names referenced through `I(..)`.
    pub fn collect_branches(&self, out: &mut BTreeSet<String>) {
        match self {
            Expr::I(name) => {
                out.insert(name.clone());
            }
            Expr::Neg(e) => e.collect_branches(out),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => {
                a.collect_branches(out);
                b.collect_branches(out);
            }
            Expr::Cmp(_, a, b) => {
                a.collect_branches(out);
                b.collect_branches(out);
            }
            Expr::Call(_, args) => {
                for e in args {
                    e.collect_branches(out);
                }
            }
            Expr::Num(_) | Expr::V(_, _) => {}
        }
    }

    /// Rewrite every `I(name)` through `map` (keyed by lower-case name), so a
    /// deck that spells a source `Vsense` in one place and `vsense` in another
    /// still resolves. SPICE identifiers are case-insensitive.
    pub fn rename_branches(&mut self, map: &HashMap<String, String>) {
        match self {
            Expr::I(name) => {
                if let Some(real) = map.get(&name.to_ascii_lowercase()) {
                    *name = real.clone();
                }
            }
            Expr::Neg(e) => e.rename_branches(map),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => {
                a.rename_branches(map);
                b.rename_branches(map);
            }
            Expr::Cmp(_, a, b) => {
                a.rename_branches(map);
                b.rename_branches(map);
            }
            Expr::Call(_, args) => {
                for e in args {
                    e.rename_branches(map);
                }
            }
            Expr::Num(_) | Expr::V(_, _) => {}
        }
    }
}

impl Expr {
    /// Render the expression for a netlist, using net *names* (parameters are
    /// already substituted, so the output is self-contained and re-parsable).
    pub fn to_spice(&self, node: &dyn Fn(usize) -> String) -> String {
        self.try_to_spice(node)
            .unwrap_or_else(|_| "<invalid expression>".into())
    }

    pub fn try_to_spice(&self, node: &dyn Fn(usize) -> String) -> Result<String, String> {
        Ok(match self {
            Expr::Num(v) => {
                checked_value(*v)?;
                format_value(*v)
            }
            Expr::V(a, b) => {
                if a == b {
                    "0".to_string()
                } else if *b == 0 {
                    format!("V({})", node(*a))
                } else {
                    format!("V({},{})", node(*a), node(*b))
                }
            }
            Expr::I(name) => format!("I({name})"),
            Expr::Neg(e) => format!("-{}", e.try_to_spice(node)?),
            Expr::Add(a, b) => format!("({}+{})", a.try_to_spice(node)?, b.try_to_spice(node)?),
            Expr::Sub(a, b) => format!("({}-{})", a.try_to_spice(node)?, b.try_to_spice(node)?),
            Expr::Mul(a, b) => format!("({}*{})", a.try_to_spice(node)?, b.try_to_spice(node)?),
            Expr::Div(a, b) => format!("({}/{})", a.try_to_spice(node)?, b.try_to_spice(node)?),
            Expr::Pow(a, b) => format!("({}^{})", a.try_to_spice(node)?, b.try_to_spice(node)?),
            Expr::Cmp(op, a, b) => {
                let symbol = match op {
                    0 => "<",
                    1 => ">",
                    2 => "<=",
                    3 => ">=",
                    4 => "==",
                    5 => "!=",
                    _ => return Err(format!("invalid comparison operator {op}")),
                };
                format!(
                    "({}{}{})",
                    a.try_to_spice(node)?,
                    symbol,
                    b.try_to_spice(node)?
                )
            }
            Expr::Call(name, args) => {
                check_arity(name, args.len())?;
                let parts = args
                    .iter()
                    .map(|e| e.try_to_spice(node))
                    .collect::<Result<Vec<_>, _>>()?;
                format!("{name}({})", parts.join(","))
            }
        })
    }
}

impl fmt::Display for Expr {
    /// Re-render the expression (used when a netlist is written back).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self
            .try_to_spice(&|index| index.to_string())
            .unwrap_or_else(|_| "<invalid expression>".into());
        f.write_str(&text)
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    Cmp(u8),
    Not,
    And,
    Or,
    LParen,
    RParen,
    Comma,
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' {
            out.push(Tok::LParen);
            i += 1;
        } else if c == ')' {
            out.push(Tok::RParen);
            i += 1;
        } else if c == ',' {
            out.push(Tok::Comma);
            i += 1;
        } else if c == '!' && b.get(i + 1) == Some(&'=') {
            out.push(Tok::Cmp(5));
            i += 2;
        } else if c == '!' {
            out.push(Tok::Not);
            i += 1;
        } else if c == '&' {
            if b.get(i + 1) == Some(&'&') {
                out.push(Tok::And);
                i += 2;
            } else {
                return Err("'&' is not an operator here; logical and is '&&'".into());
            }
        } else if c == '|' {
            if b.get(i + 1) == Some(&'|') {
                out.push(Tok::Or);
                i += 2;
            } else {
                return Err("'|' is not an operator here; logical or is '||'".into());
            }
        } else if c == '<' || c == '>' || c == '=' {
            if c == '=' && i + 1 < b.len() && b[i + 1] == '=' {
                out.push(Tok::Cmp(4));
                i += 2;
            } else if c == '<' && i + 1 < b.len() && b[i + 1] == '=' {
                out.push(Tok::Cmp(2));
                i += 2;
            } else if c == '>' && i + 1 < b.len() && b[i + 1] == '=' {
                out.push(Tok::Cmp(3));
                i += 2;
            } else if c == '<' && b.get(i + 1) == Some(&'>') {
                // `<>` is SPICE's second spelling of `!=`.
                out.push(Tok::Cmp(5));
                i += 2;
            } else {
                out.push(Tok::Cmp(if c == '<' { 0 } else { 1 }));
                i += 1;
            }
        } else if "+-*/^".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < b.len()
                && (b[i].is_ascii_digit() || b[i] == '.' || b[i] == 'e' || b[i] == 'E')
            {
                // stop an exponent scan that is not followed by digits
                if (b[i] == 'e' || b[i] == 'E')
                    && !(i + 1 < b.len()
                        && (b[i + 1].is_ascii_digit() || b[i + 1] == '-' || b[i + 1] == '+'))
                {
                    break;
                }
                i += 1;
                if matches!(b[i - 1], 'e' | 'E') && i < b.len() && matches!(b[i], '+' | '-') {
                    i += 1;
                }
            }
            // engineering suffix (letters up to the next operator/space)
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_alphanumeric()) {
                j += 1;
            }
            let text: String = b[start..j].iter().collect();
            // `1k5` style: insert nothing, parse_value handles the prefix only,
            // so handle a digit-suffix-digit form by splitting it ourselves.
            let val = parse_eng(&text)?;
            out.push(Tok::Num(val));
            i = j;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(b[start..i].iter().collect()));
        } else {
            return Err(format!("unexpected character '{c}'"));
        }
    }
    Ok(out)
}

/// `1k5` -> 1500, `2.2m` -> 2.2e-3, `10MEG` -> 1e7.
fn parse_eng(text: &str) -> Result<f64, String> {
    let direct = parse_value(text);
    if direct.is_ok() {
        return direct;
    }
    // digit-suffix-digit
    let Some(idx) = text.find(|c: char| c.is_ascii_alphabetic()) else {
        return direct;
    };
    let (head, tail) = text.split_at(idx);
    let Some(j) = tail.find(|c: char| c.is_ascii_digit() || c == '.') else {
        return direct;
    };
    let (suffix, rest) = tail.split_at(j);
    let Ok(head) = head.parse::<f64>() else {
        return direct;
    };
    let Ok(frac) = format!("0.{rest}").parse::<f64>() else {
        return direct;
    };
    parse_value(&format!("{}{}", head + frac, suffix)).or(direct)
}

const MAX_DEPTH: usize = 64;

/// `x` read as a boolean: `1` when it is non-zero, `0` otherwise. This is how
/// `&&` and `||` are built out of the comparison node, and `!` out of its
/// opposite, so that a deck's logical operators need no new tree shape for the
/// solver, the measurement engine or the serializer to understand.
fn truthy(e: Expr) -> Expr {
    Expr::Cmp(5, Box::new(e), Box::new(Expr::Num(0.0)))
}

/// `!x`: `x` read as "is zero".
fn falsy(e: Expr) -> Expr {
    Expr::Cmp(4, Box::new(e), Box::new(Expr::Num(0.0)))
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
    params: HashMap<String, f64>,
    net: &'a mut dyn FnMut(&str) -> usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == Some(t) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        if self.depth == MAX_DEPTH {
            return Err("expression nested too deeply".into());
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }

    fn expr(&mut self) -> Result<Expr, String> {
        self.or_expr()
    }

    /// `a || b` — looser than `&&`, which is looser than a comparison.
    fn or_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.and_expr()?;
        while self.eat(&Tok::Or) {
            let rhs = self.and_expr()?;
            lhs = Expr::Call("max".into(), vec![truthy(lhs), truthy(rhs)]);
        }
        Ok(lhs)
    }

    fn and_expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.cmp()?;
        while self.eat(&Tok::And) {
            let rhs = self.cmp()?;
            lhs = Expr::Mul(Box::new(truthy(lhs)), Box::new(truthy(rhs)));
        }
        Ok(lhs)
    }

    fn cmp(&mut self) -> Result<Expr, String> {
        let lhs = self.sum()?;
        let Some(Tok::Cmp(op)) = self.peek().cloned() else {
            return Ok(lhs);
        };
        self.pos += 1;
        let rhs = self.sum()?;
        if matches!(self.peek(), Some(Tok::Cmp(_))) {
            return Err("comparison operators cannot be chained".into());
        }
        Ok(Expr::Cmp(op, Box::new(lhs), Box::new(rhs)))
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut lhs = self.product()?;
        loop {
            match self.peek().cloned() {
                Some(Tok::Op('+')) => {
                    self.pos += 1;
                    lhs = Expr::Add(Box::new(lhs), Box::new(self.product()?));
                }
                Some(Tok::Op('-')) => {
                    self.pos += 1;
                    lhs = Expr::Sub(Box::new(lhs), Box::new(self.product()?));
                }
                _ => return Ok(lhs),
            }
        }
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut lhs = self.unary()?;
        loop {
            match self.peek().cloned() {
                Some(Tok::Op('*')) => {
                    self.pos += 1;
                    lhs = Expr::Mul(Box::new(lhs), Box::new(self.unary()?));
                }
                Some(Tok::Op('/')) => {
                    self.pos += 1;
                    lhs = Expr::Div(Box::new(lhs), Box::new(self.unary()?));
                }
                _ => return Ok(lhs),
            }
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Op('-')) => {
                self.pos += 1;
                let e = self.nested(|p| p.unary())?;
                Ok(Expr::Neg(Box::new(e)))
            }
            Some(Tok::Op('+')) => {
                self.pos += 1;
                self.nested(|p| p.unary())
            }
            Some(Tok::Not) => {
                self.pos += 1;
                let e = self.nested(|p| p.unary())?;
                Ok(falsy(e))
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Expr, String> {
        let base = self.atom()?;
        if self.eat(&Tok::Op('^')) {
            let exp = self.nested(|p| p.unary())?;
            return Ok(Expr::Pow(Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Tok::Num(v)) => Ok(Expr::Num(v)),
            Some(Tok::LParen) => {
                let e = self.nested(|p| p.expr())?;
                if !self.eat(&Tok::RParen) {
                    return Err("missing ')'".into());
                }
                Ok(e)
            }
            Some(Tok::Ident(name)) => {
                let lower = name.to_ascii_lowercase();
                if self.peek() == Some(&Tok::LParen) {
                    self.pos += 1;
                    // `V(a)`, `V(a,b)` and `I(Vname)` take names, not expressions.
                    if lower == "v" || lower == "i" {
                        let mut names: Vec<String> = Vec::new();
                        if self.peek() != Some(&Tok::RParen) {
                            loop {
                                match self.next() {
                                    Some(Tok::Ident(n)) => names.push(n),
                                    Some(Tok::Num(v)) => names.push(format!("{v}")),
                                    other => {
                                        return Err(format!(
                                            "bad argument {other:?} in {name}(...)"
                                        ));
                                    }
                                }
                                if !self.eat(&Tok::Comma) {
                                    break;
                                }
                            }
                        }
                        if !self.eat(&Tok::RParen) {
                            return Err(format!("missing ')' after {name}("));
                        }
                        if lower == "v" {
                            if names.is_empty() || names.len() > 2 {
                                return Err("V() takes one or two nodes".into());
                            }
                            let a = (self.net)(&names[0]);
                            let b = names.get(1).map(|n| (self.net)(n)).unwrap_or(0);
                            return Ok(Expr::V(a, b));
                        }
                        if names.len() != 1 {
                            return Err("I() takes a voltage-source name".into());
                        }
                        return Ok(Expr::I(names[0].clone()));
                    }
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            args.push(self.nested(|p| p.expr())?);
                            if !self.eat(&Tok::Comma) {
                                break;
                            }
                        }
                    }
                    if !self.eat(&Tok::RParen) {
                        return Err(format!("missing ')' after {name}("));
                    }
                    return self.call(&lower, args);
                }
                if lower == "pi" {
                    return Ok(Expr::Num(std::f64::consts::PI));
                }
                match self.params.get(&lower) {
                    Some(v) if v.is_finite() => Ok(Expr::Num(*v)),
                    Some(_) => Err(format!("parameter '{name}' must be finite")),
                    None => Err(format!("unknown name '{name}'")),
                }
            }
            Some(t) => Err(format!("unexpected token {t:?}")),
            None => Err("unexpected end of expression".into()),
        }
    }

    fn call(&mut self, lower: &str, args: Vec<Expr>) -> Result<Expr, String> {
        // Same wording as the evaluation-time and rendering-time error, so a deck
        // that gets this far and one that is evaluated by hand report alike.
        check_arity(lower, args.len())?;
        Ok(Expr::Call(lower.to_string(), args))
    }
}

/// Compile `src`. `net` maps a node name to its index (creating it if needed).
pub fn parse(
    src: &str,
    params: &HashMap<String, f64>,
    net: &mut dyn FnMut(&str) -> usize,
) -> Result<Expr, String> {
    let toks = lex(src)?;
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
        params: params.clone(),
        net,
    };
    let e = p.expr()?;
    if p.pos != p.toks.len() {
        return Err(format!("trailing tokens in '{src}'"));
    }
    Ok(e)
}

/// Evaluate a braced value — SPICE's `{…}`, e.g. `R1 a 0 {2*rl}` or
/// `.model DM D(IS={1e-14*2})` (backlog-02 O-29).
///
/// A `.param` may be named in it, a net or a source current may not: a value slot
/// is a number, and resolving `V(out)` there to ground would invent a circuit the
/// deck never wrote.
pub fn parse_numeric(src: &str, params: &HashMap<String, f64>) -> Result<f64, String> {
    let mut looked_up_a_net = false;
    let expr = parse(src, params, &mut |_| {
        looked_up_a_net = true;
        0
    })?;
    let mut branches = BTreeSet::new();
    expr.collect_branches(&mut branches);
    let mut nodes = BTreeSet::new();
    expr.collect_nodes(&mut nodes);
    if looked_up_a_net || !branches.is_empty() || !nodes.is_empty() {
        return Err(format!(
            "'{src}' reads the circuit (a net or a source current); a braced value has to be \
             a number"
        ));
    }
    expr.try_eval(&ZeroCtx)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Vec<f64>, HashMap<String, f64>);
    impl Ctx for Fixed {
        fn node(&self, i: usize) -> f64 {
            self.0[i]
        }
        fn branch(&self, n: &str) -> f64 {
            *self.1.get(n).unwrap_or(&0.0)
        }
    }

    fn parse_result(src: &str) -> Result<Expr, String> {
        let mut names = HashMap::new();
        let mut net = |name: &str| {
            if let Some(index) = names.get(name) {
                return *index;
            }
            let index = names.len() + 1;
            names.insert(name.to_string(), index);
            index
        };
        parse(src, &HashMap::new(), &mut net)
    }

    fn compile(src: &str) -> Expr {
        parse_result(src).unwrap()
    }

    #[test]
    fn arithmetic_and_nodes() {
        let e = compile("2*(V(a)-V(b)) + 1k");
        let ctx = Fixed(vec![0.0, 3.0, 1.0], HashMap::new());
        assert_eq!(e.eval(&ctx), 2.0 * (3.0 - 1.0) + 1000.0);
    }

    #[test]
    fn engineering_numbers_and_power() {
        let e = compile("1k5 + 2m + 2^3");
        let ctx = Fixed(vec![0.0], HashMap::new());
        assert!((e.eval(&ctx) - (1500.0 + 2e-3 + 8.0)).abs() < 1e-9);
    }

    #[test]
    fn functions_and_conditionals() {
        let ctx = Fixed(vec![0.0, 2.0], HashMap::new());
        assert_eq!(compile("if(V(a)>1,5,0)").eval(&ctx), 5.0);
        assert_eq!(compile("max(V(a),10)").eval(&ctx), 10.0);
        assert!((compile("sqrt(V(a))").eval(&ctx) - 2f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn branch_currents() {
        let mut cur = HashMap::new();
        cur.insert("Vsense".to_string(), 1e-3);
        let ctx = Fixed(vec![0.0], cur);
        assert!((compile("100*I(Vsense)").eval(&ctx) - 0.1).abs() < 1e-12);
    }

    #[test]
    fn rejects_numeric_overflow() {
        for src in ["1e309", "1e400", "1e+400"] {
            let error = parse_result(src).unwrap_err();
            assert!(error.contains("finite"), "{src}: {error}");
        }
        let params = HashMap::from([("x".to_string(), f64::INFINITY)]);
        assert!(parse("x", &params, &mut |_| 0).is_err());
        assert_eq!(
            parse_result("1<2<3").unwrap_err(),
            "comparison operators cannot be chained"
        );
    }

    #[test]
    fn limits_recursive_nesting() {
        let nested = |depth| format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
        let unary = |depth| format!("{}1", "-".repeat(depth));
        for source in [nested(64), unary(64)] {
            assert!(parse_result(&source).is_ok(), "{source}");
        }
        for source in [nested(65), unary(65), nested(5000), unary(5000)] {
            let error = parse_result(&source).unwrap_err();
            assert_eq!(error, "expression nested too deeply");
        }
    }

    #[test]
    fn malformed_public_calls_and_comparisons_return_errors() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        let calls = [
            Expr::Call("abs".into(), vec![]),
            Expr::Call("min".into(), vec![Expr::Num(1.0)]),
            Expr::Call("max".into(), vec![Expr::Num(1.0)]),
            Expr::Call("if".into(), vec![Expr::Num(1.0), Expr::Num(2.0)]),
            Expr::Call("unknown".into(), vec![]),
        ];
        for expr in calls {
            assert!(expr.try_eval(&ctx).is_err());
            assert!(expr.eval(&ctx).is_nan());
            assert!(expr.try_to_spice(&|_| "n1".into()).is_err());
            assert_eq!(expr.to_spice(&|_| "n1".into()), "<invalid expression>");
            assert_eq!(expr.to_string(), "<invalid expression>");
        }
        let bad_cmp = Expr::Cmp(6, Box::new(Expr::Num(1.0)), Box::new(Expr::Num(1.0)));
        assert!(bad_cmp.try_eval(&ctx).is_err());
        assert!(bad_cmp.try_to_spice(&|_| "n1".into()).is_err());
        assert_eq!(bad_cmp.to_string(), "<invalid expression>");
    }

    #[test]
    fn runtime_domain_and_overflow_are_errors() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for src in [
            "sqrt(-1)",
            "ln(0)",
            "log(-1)",
            "exp(1000)",
            "1/0",
            "0/0",
            "min(0/0,2)",
            "if(0/0,7,8)",
            "2^1024",
            "1e308*10",
        ] {
            let expr = compile(src);
            assert!(expr.try_eval(&ctx).is_err(), "{src}");
            assert!(expr.eval(&ctx).is_nan(), "{src}");
        }
        let nan_node = compile("V(a)");
        assert!(
            nan_node
                .try_eval(&Fixed(vec![0.0, f64::NAN], HashMap::new()))
                .is_err()
        );
    }

    #[test]
    fn finite_function_semantics() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for (src, expected) in [
            ("abs(-3)", 3.0),
            ("sqrt(4)", 2.0),
            ("exp(1)", std::f64::consts::E),
            ("ln(1)", 0.0),
            ("log(10)", 1.0),
            ("sin(0)", 0.0),
            ("cos(0)", 1.0),
            ("tanh(0)", 0.0),
            ("min(2,3)", 2.0),
            ("max(2,3)", 3.0),
            ("if(-1,7,8)", 7.0),
            ("if(0,7,8)", 8.0),
            ("1==1.0000000000005", 1.0),
        ] {
            assert_eq!(compile(src).try_eval(&ctx).unwrap(), expected, "{src}");
        }
        for (name, points) in [
            ("sqrt", [0.0, 0.25, 1.0, 4.0, 9.0]),
            ("exp", [-2.0, -1.0, 0.0, 1.0, 2.0]),
            ("ln", [0.25, 0.5, 1.0, 2.0, 4.0]),
            ("log", [0.1, 0.5, 1.0, 2.0, 10.0]),
        ] {
            let values = points.map(|x| compile(&format!("{name}({x})")).try_eval(&ctx).unwrap());
            assert!(
                values.windows(2).all(|w| w[0] <= w[1]),
                "{name}: {values:?}"
            );
        }
    }

    #[test]
    fn supported_forms_round_trip() {
        for src in [
            "1k5+2n2",
            "pi",
            "V(n1)",
            "V(n1,n2)",
            "I(Vsrc)",
            "if(V(n1)>0.5,1m,0)",
            "-2^2+V(n1,n2)",
            "1<2",
            "1==1",
            "max(V(n1),2)",
        ] {
            let first = compile(src);
            let rendered = first.try_to_spice(&|index| format!("n{index}")).unwrap();
            let second = parse_result(&rendered).unwrap();
            assert_eq!(first, second, "{src}: {rendered}");
        }
    }

    // -------------------------------------------------------------------
    // Regression tests for the 2026-09-29 netlist-frontend audit.
    // -------------------------------------------------------------------

    #[test]
    fn operator_precedence_matches_c_and_spice() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for (src, want) in [
            ("-2^2", -4.0),   // unary minus binds looser than `^`
            ("2^3^2", 512.0), // `^` is right-associative
            ("-1^2", -1.0),
            ("2^-2", 0.25),
            ("-2*3", -6.0),
            ("2*3^2", 18.0),
            ("1-2-3", -4.0), // `+`/`-` are left-associative
            ("3-2+1", 2.0),
            ("2/3/4", 2.0 / 12.0),
            ("(1+2)*3", 9.0),
            ("1-2+3", 2.0),
        ] {
            assert_eq!(compile(src).try_eval(&ctx).unwrap(), want, "{src}");
        }
    }

    #[test]
    fn integer_arithmetic_is_float_and_overflow_is_an_error() {
        // SPICE B-source arithmetic is double precision: `1/3` is 0.333..., and
        // there is no integer division or integer overflow to worry about.
        let ctx = Fixed(vec![0.0], HashMap::new());
        assert!((compile("1/3").try_eval(&ctx).unwrap() - 1.0 / 3.0).abs() < 1e-15);
        assert!((compile("2*3^2").try_eval(&ctx).unwrap() - 18.0).abs() < 1e-12);
        // A fractional power of a negative base has no real value; saying so is
        // better than feeding NaN into the Jacobian.
        for src in ["(-8)^(1/3)", "0^(-1)", "(-1)^0.5"] {
            assert!(compile(src).try_eval(&ctx).is_err(), "{src}");
        }
    }

    #[test]
    fn every_spice_function_the_engine_lacks_is_named_in_the_error() {
        // A silent gap here would be a B source that quietly does nothing; the
        // contract is a loud "unknown function" for each of them. The eight that
        // need the solver's time, state or random source cannot be evaluated by a
        // tree evaluator at all, so they stay on this list forever.
        for name in [
            "time", "temper", "ddt", "sdt", "table", "gauss", "agauss", "unif",
        ] {
            let err = parse_result(&format!("{name}(1)")).unwrap_err();
            assert_eq!(err, format!("unknown function '{name}'"), "{name}");
        }
        // And the arity of a supported one is checked, not guessed.
        assert_eq!(
            parse_result("if(1,2)").unwrap_err(),
            "if() takes 3 argument(s), got 2"
        );
        assert_eq!(
            parse_result("min(1)").unwrap_err(),
            "min() takes at least 2 argument(s), got 1"
        );
    }

    #[test]
    fn a_rendering_of_a_node_read_is_pinned() {
        // The only caller of `try_to_spice` used to be B-source serialization, and
        // the three shapes of `V(..)` were never checked. Mutation `"0" -> "MUT"`
        // and "drop the `a == b` case" both survived that.
        let n = |i: usize| format!("n{i}");
        assert_eq!(Expr::V(1, 1).try_to_spice(&n).unwrap(), "0");
        assert_eq!(Expr::V(1, 0).try_to_spice(&n).unwrap(), "V(n1)");
        assert_eq!(Expr::V(1, 2).try_to_spice(&n).unwrap(), "V(n1,n2)");
        assert_eq!(Expr::V(0, 1).try_to_spice(&n).unwrap(), "V(n0,n1)");
        // A differential read of a net against itself is exactly zero, so the
        // rendering must not name a net at all — the closure must not even run.
        let called = std::cell::Cell::new(false);
        assert_eq!(
            Expr::V(1, 1).try_to_spice(&|_| {
                called.set(true);
                "x".into()
            }),
            Ok("0".to_string())
        );
        assert!(!called.get(), "V(a,a) must not look a name up");
        // ... and it stays the same after a round trip.
        assert_eq!(compile("V(n1)"), Expr::V(1, 0));
    }

    #[test]
    fn min_and_max_take_any_arity() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for (src, want) in [
            ("min(1,2)", 1.0),
            ("min(1,2,3)", 1.0),
            ("min(3,2,1)", 1.0),
            ("max(1,2,3,4)", 4.0),
            ("max(-1,-2,-3)", -1.0),
            ("min(2,2,2)", 2.0),
        ] {
            assert_eq!(compile(src).try_eval(&ctx).unwrap(), want, "{src}");
            // Re-rendering a variadic call keeps every argument.
            let rendered = compile(src).try_to_spice(&|i| format!("n{i}")).unwrap();
            assert_eq!(rendered, src, "{src}");
            assert_eq!(parse_result(&rendered).unwrap(), compile(src), "{src}");
        }
        // One argument is still an error: `min(x)` has no second side to compare.
        assert_eq!(
            parse_result("max(1)").unwrap_err(),
            "max() takes at least 2 argument(s), got 1"
        );
    }

    #[test]
    fn logical_operators_follow_spice() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for (src, want) in [
            ("!0", 1.0),
            ("!1", 0.0),
            ("!(-1)", 0.0),
            ("!0.0", 1.0),
            ("1!=2", 1.0),
            ("1!=1", 0.0),
            ("1<>2", 1.0),
            ("1<2 && 2<3", 1.0),
            ("1>2 && 2<3", 0.0),
            ("1>2 || 2>1", 1.0),
            ("1>2 || 2<3", 1.0),
            ("1>2 || 3<2", 0.0),
            // `&&` binds looser than a comparison, `!` tighter.
            ("!1 && !0", 0.0),
            ("!0 && !0", 1.0),
            ("!(1>2)", 1.0),
            ("!(1<2)", 0.0),
            // ... and the whole thing is a boolean 0/1, not a leftover product.
            ("3 && 4", 1.0),
            ("0 || 0", 0.0),
        ] {
            let e = compile(src);
            assert_eq!(e.try_eval(&ctx).unwrap(), want, "{src}");
            // The rewritten form must survive a round trip: it is what
            // `to_netlist` writes into a deck.
            let rendered = e.try_to_spice(&|i| format!("n{i}")).unwrap();
            assert_eq!(parse_result(&rendered).unwrap(), e, "{src}: {rendered}");
        }
        // A lone `&`/`|` is a typo, and the message names the operator.
        assert_eq!(
            parse_result("1 & 2").unwrap_err(),
            "'&' is not an operator here; logical and is '&&'"
        );
        assert_eq!(
            parse_result("1 | 2").unwrap_err(),
            "'|' is not an operator here; logical or is '||'"
        );
    }

    #[test]
    fn the_spice_functions_have_spice_values() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for (src, want) in [
            ("db(100)", 40.0),
            ("db(0.01)", -40.0),
            ("db(-100)", 40.0),
            ("sgn(-3)", -1.0),
            ("sgn(0)", 0.0),
            ("sgn(2)", 1.0),
            ("pow(2,10)", 1024.0),
            ("pwr(-2,3)", 8.0),
            ("pwrs(-2,3)", -8.0),
            ("pwrs(2,3)", 8.0),
            ("limit(5,0,3)", 3.0),
            ("limit(-5,0,3)", 0.0),
            ("limit(2,0,3)", 2.0),
            ("u(1)", 1.0),
            ("u(-1)", 0.0),
            ("u(0)", 0.0),
            ("uramp(2)", 2.0),
            ("uramp(-2)", 0.0),
            ("u2(3)", 1.0),
            ("u2(0.25)", 0.25),
            ("u2(-1)", 0.0),
            ("buf(0.9)", 1.0),
            ("buf(0.1)", 0.0),
            ("inv(0.1)", 1.0),
            ("inv(0.9)", 0.0),
            ("int(-1.7)", -1.0),
            ("int(1.7)", 1.0),
            ("nint(1.6)", 2.0),
            ("nint(-1.6)", -2.0),
            ("floor(-1.2)", -2.0),
            ("ceil(-1.2)", -1.0),
            ("fabs(-2)", 2.0),
            ("fmod(7,3)", 1.0),
            ("fmod(-7,3)", -1.0),
            ("ternary(1,5,6)", 5.0),
            ("ternary(0,5,6)", 6.0),
            ("tan(0)", 0.0),
            ("atan(1)", std::f64::consts::FRAC_PI_4),
            ("atan2(1,1)", std::f64::consts::FRAC_PI_4),
            ("atan2(0,0)", 0.0),
            ("asin(1)", std::f64::consts::FRAC_PI_2),
            ("acos(1)", 0.0),
            ("sinh(0)", 0.0),
            ("cosh(0)", 1.0),
        ] {
            let got = compile(src).try_eval(&ctx).unwrap();
            assert!((got - want).abs() < 1e-12, "{src}: {got} != {want}");
            let rendered = compile(src).try_to_spice(&|i| format!("n{i}")).unwrap();
            assert_eq!(
                parse_result(&rendered).unwrap(),
                compile(src),
                "{src}: {rendered}"
            );
        }
    }

    #[test]
    fn a_function_domain_error_is_an_error_not_a_number() {
        let ctx = Fixed(vec![0.0], HashMap::new());
        for src in [
            "db(0)",
            "log(0)",
            "ln(0)",
            "asin(2)",
            "acos(2)",
            "fmod(1,0)",
            "pow(-8,0.5)",
            "pwr(0,-1)",
            "pwrs(0,-1)",
        ] {
            assert!(parse_result(src).is_ok(), "{src} must compile");
            assert!(compile(src).try_eval(&ctx).is_err(), "{src}");
            assert!(compile(src).eval(&ctx).is_nan(), "{src}");
        }
    }

    #[test]
    fn a_braced_number_is_evaluated_without_touching_the_circuit() {
        let params = HashMap::from([("k".to_string(), 2.0)]);
        assert_eq!(parse_numeric("2*3", &params).unwrap(), 6.0);
        assert_eq!(parse_numeric("1k*2", &params).unwrap(), 2000.0);
        assert_eq!(parse_numeric("k+1", &params).unwrap(), 3.0);
        // A net or a branch has no meaning in a number: refused, not resolved to
        // ground.
        for src in ["V(a)", "V(a,b)", "I(V1)", "2*V(a)"] {
            let err = parse_numeric(src, &params).unwrap_err();
            assert!(err.contains("net"), "{src}: {err}");
        }
        assert!(parse_numeric("2*", &params).is_err());
        assert!(parse_numeric("nosuchname", &params).is_err());
    }

    #[test]
    fn comparison_and_conditional_semantics() {
        let ctx = Fixed(vec![0.0, 2.0], HashMap::new());
        for (src, want) in [
            ("if(1>0,5,0)", 5.0),
            ("if(1<0,5,0)", 0.0),
            ("if(1>=1,5,0)", 5.0),
            ("if(1<=0,5,0)", 0.0),
            ("if(-1,7,8)", 7.0),   // any non-zero condition is true
            ("if(-0.0,7,8)", 8.0), // ... and -0.0 is zero
            ("1==1.0000000000005", 1.0),
        ] {
            assert_eq!(compile(src).try_eval(&ctx).unwrap(), want, "{src}");
        }
        // Chained comparisons are a parse error, not a silent left-to-right read.
        assert!(parse_result("1<2<3").is_err());
    }

    #[test]
    fn branch_names_are_case_insensitive_when_resolved_by_the_loader() {
        use std::collections::HashMap as Map;
        let mut known: Map<String, String> = Map::new();
        known.insert("vsense".into(), "Vsense".into());
        let mut e = compile("I(VSENSE)+I(vsense)");
        e.rename_branches(&known);
        let mut names = BTreeSet::new();
        e.collect_branches(&mut names);
        assert_eq!(names.iter().collect::<Vec<_>>(), vec!["Vsense"]);
    }
}
