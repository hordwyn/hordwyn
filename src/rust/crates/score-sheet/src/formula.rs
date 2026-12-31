//! The formula language of a sheet (DEC-952 S3, DEC-977): a small, safe expression language
//! of our own. Numbers, references to other parts of the sheet by key, `+ - * /`,
//! comparisons, `and`, `or`, `not`, and the functions `min`, `max`, `sum`, `abs`, `round`,
//! `floor`, `ceil` and `if`. No loops, no recursion of formulas (cycles are refused when a
//! sheet is saved), no calls out; the text, the nesting and the arguments are limited, so a
//! formula always ends quickly.
//!
//! ```text
//! formula    = or
//! or         = and { "or" and }
//! and        = not { "and" not }
//! not        = "not" not | comparison
//! comparison = sum [ ("<" | "<=" | ">" | ">=" | "==" | "!=") sum ]
//! sum        = product { ("+" | "-") product }
//! product    = unary { ("*" | "/") unary }
//! unary      = "-" unary | primary
//! primary    = number | name [ "(" [ formula { "," formula } ] ")" ] | "(" formula ")"
//! name       = key [ ".points" ]
//! ```

use serde::{Deserialize, Serialize};

use crate::num::{ArithError, Num};

/// Characters a formula may have.
pub const MAX_LEN: usize = 300;
/// Nesting of brackets, calls, signs and `not` (a chain of `+` is not nesting: the
/// tokens limit it).
pub const MAX_DEPTH: usize = 24;
/// Tokens of one formula.
pub const MAX_TOKENS: usize = 150;
/// Arguments of one call.
pub const MAX_ARGS: usize = 20;

/// Why a formula was refused or could not be computed; the builder names it next to the
/// formula, with `at` (a character offset) and `name` where they apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Empty,
    TooLong,
    TooDeep,
    Syntax,
    UnknownName,
    UnknownFunction,
    Arguments,
    DivisionByZero,
    Overflow,
    Cycle,
    /// A formula of the table refers to a value of each player.
    Scope,
}

impl ErrorCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong => "too_long",
            Self::TooDeep => "too_deep",
            Self::Syntax => "syntax",
            Self::UnknownName => "unknown_name",
            Self::UnknownFunction => "unknown_function",
            Self::Arguments => "arguments",
            Self::DivisionByZero => "division_by_zero",
            Self::Overflow => "overflow",
            Self::Cycle => "cycle",
            Self::Scope => "scope",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormulaError {
    pub code: ErrorCode,
    /// Character offset in the formula.
    pub at: usize,
    /// The name or function the error is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl FormulaError {
    #[must_use]
    pub const fn new(code: ErrorCode, at: usize) -> Self {
        Self {
            code,
            at,
            name: None,
        }
    }

    #[must_use]
    pub fn named(code: ErrorCode, at: usize, name: &str) -> Self {
        Self {
            code,
            at,
            name: Some(name.to_string()),
        }
    }

    fn arith(e: ArithError, at: usize) -> Self {
        Self::new(
            match e {
                ArithError::DivisionByZero => ErrorCode::DivisionByZero,
                ArithError::Overflow => ErrorCode::Overflow,
            },
            at,
        )
    }
}

impl std::fmt::Display for FormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.code.as_str(), self.at)?;
        if let Some(n) = &self.name {
            write!(f, " ({n})")?;
        }
        Ok(())
    }
}

/// Words a key may not be: the operators and the functions.
pub const RESERVED: &[&str] = &[
    "and", "or", "not", "if", "min", "max", "sum", "abs", "round", "floor", "ceil", "points",
    "true", "false",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Func {
    Min,
    Max,
    Sum,
    Abs,
    Round,
    Floor,
    Ceil,
    If,
}

impl Func {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "min" => Self::Min,
            "max" => Self::Max,
            "sum" => Self::Sum,
            "abs" => Self::Abs,
            "round" => Self::Round,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "if" => Self::If,
            _ => return None,
        })
    }

    /// Fewest and most arguments.
    const fn arity(self) -> (usize, usize) {
        match self {
            Self::Min | Self::Max | Self::Sum => (1, MAX_ARGS),
            Self::Abs | Self::Floor | Self::Ceil => (1, 1),
            Self::Round => (1, 2),
            Self::If => (3, 3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Num(Num),
    Ref {
        key: String,
        points: bool,
        at: usize,
    },
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>, usize),
    Call(Func, Vec<Expr>, usize),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Num),
    Name(String),
    Open,
    Close,
    Comma,
    Op(Op),
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, FormulaError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at = i;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if out.len() >= MAX_TOKENS {
            return Err(FormulaError::new(ErrorCode::TooLong, at));
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let n = Num::parse(&text).ok_or_else(|| FormulaError::new(ErrorCode::Syntax, at))?;
            out.push((Tok::Num(n), at));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect::<String>().to_lowercase();
            out.push((
                match text.as_str() {
                    "and" => Tok::Op(Op::And),
                    "or" => Tok::Op(Op::Or),
                    _ => Tok::Name(text),
                },
                at,
            ));
            continue;
        }
        let next = chars.get(i + 1).copied();
        let (tok, len) = match (c, next) {
            ('(', _) => (Tok::Open, 1),
            (')', _) => (Tok::Close, 1),
            (',' | ';', _) => (Tok::Comma, 1),
            ('+', _) => (Tok::Op(Op::Add), 1),
            ('-', _) => (Tok::Op(Op::Sub), 1),
            ('*', _) => (Tok::Op(Op::Mul), 1),
            ('/', _) => (Tok::Op(Op::Div), 1),
            ('<', Some('=')) => (Tok::Op(Op::Le), 2),
            ('>', Some('=')) => (Tok::Op(Op::Ge), 2),
            ('=', Some('=')) => (Tok::Op(Op::Eq), 2),
            ('!', Some('=')) | ('<', Some('>')) => (Tok::Op(Op::Ne), 2),
            ('<', _) => (Tok::Op(Op::Lt), 1),
            ('>', _) => (Tok::Op(Op::Gt), 1),
            ('=', _) => (Tok::Op(Op::Eq), 1),
            _ => return Err(FormulaError::new(ErrorCode::Syntax, at)),
        };
        out.push((tok, at));
        i += len;
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
    end: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|(t, _)| t)
    }

    fn at(&self) -> usize {
        self.toks.get(self.pos).map_or(self.end, |(_, a)| *a)
    }

    fn deeper(&mut self) -> Result<(), FormulaError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(FormulaError::new(ErrorCode::TooDeep, self.at()));
        }
        Ok(())
    }

    fn eat_op(&mut self, ops: &[Op]) -> Option<(Op, usize)> {
        match self.toks.get(self.pos) {
            Some((Tok::Op(o), at)) if ops.contains(o) => {
                let r = (*o, *at);
                self.pos += 1;
                Some(r)
            }
            _ => None,
        }
    }

    fn binary(
        &mut self,
        ops: &[Op],
        next: fn(&mut Self) -> Result<Expr, FormulaError>,
        chain: bool,
    ) -> Result<Expr, FormulaError> {
        let mut left = next(self)?;
        while let Some((op, at)) = self.eat_op(ops) {
            let right = next(self)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right), at);
            if !chain {
                break;
            }
        }
        Ok(left)
    }

    fn or(&mut self) -> Result<Expr, FormulaError> {
        self.binary(&[Op::Or], Self::and, true)
    }

    fn and(&mut self) -> Result<Expr, FormulaError> {
        self.binary(&[Op::And], Self::not, true)
    }

    fn not(&mut self) -> Result<Expr, FormulaError> {
        if matches!(self.peek(), Some(Tok::Name(n)) if n == "not") {
            self.pos += 1;
            self.deeper()?;
            let e = self.not()?;
            self.depth -= 1;
            return Ok(Expr::Not(Box::new(e)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Expr, FormulaError> {
        self.binary(
            &[Op::Lt, Op::Le, Op::Gt, Op::Ge, Op::Eq, Op::Ne],
            Self::sum,
            false,
        )
    }

    fn sum(&mut self) -> Result<Expr, FormulaError> {
        self.binary(&[Op::Add, Op::Sub], Self::product, true)
    }

    fn product(&mut self) -> Result<Expr, FormulaError> {
        self.binary(&[Op::Mul, Op::Div], Self::unary, true)
    }

    fn unary(&mut self) -> Result<Expr, FormulaError> {
        if self.eat_op(&[Op::Sub]).is_some() {
            self.deeper()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Neg(Box::new(e)));
        }
        if self.eat_op(&[Op::Add]).is_some() {
            return self.unary();
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, FormulaError> {
        let at = self.at();
        let Some((tok, _)) = self.toks.get(self.pos).cloned() else {
            return Err(FormulaError::new(ErrorCode::Syntax, at));
        };
        self.pos += 1;
        match tok {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Open => {
                self.deeper()?;
                let e = self.or()?;
                self.depth -= 1;
                self.expect_close()?;
                Ok(e)
            }
            Tok::Name(name) => {
                if self.peek() == Some(&Tok::Open) {
                    self.pos += 1;
                    let f = Func::of(&name).ok_or_else(|| {
                        FormulaError::named(ErrorCode::UnknownFunction, at, &name)
                    })?;
                    self.deeper()?;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::Close) {
                        loop {
                            args.push(self.or()?);
                            if self.peek() == Some(&Tok::Comma) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    self.depth -= 1;
                    self.expect_close()?;
                    let (lo, hi) = f.arity();
                    if args.len() < lo || args.len() > hi {
                        return Err(FormulaError::named(ErrorCode::Arguments, at, &name));
                    }
                    return Ok(Expr::Call(f, args, at));
                }
                let (key, points) = match name.split_once('.') {
                    Some((k, "points")) => (k.to_string(), true),
                    Some(_) => return Err(FormulaError::named(ErrorCode::Syntax, at, &name)),
                    None => (name, false),
                };
                if key.is_empty() || RESERVED.contains(&key.as_str()) {
                    return Err(FormulaError::named(ErrorCode::Syntax, at, &key));
                }
                Ok(Expr::Ref { key, points, at })
            }
            _ => Err(FormulaError::new(ErrorCode::Syntax, at)),
        }
    }

    fn expect_close(&mut self) -> Result<(), FormulaError> {
        if self.peek() == Some(&Tok::Close) {
            self.pos += 1;
            Ok(())
        } else {
            Err(FormulaError::new(ErrorCode::Syntax, self.at()))
        }
    }
}

/// A reference of a formula: a key, and whether it asks for the points (`key.points`)
/// rather than the value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reference {
    pub key: String,
    pub points: bool,
    pub at: usize,
}

/// A parsed formula.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    expr: Expr,
}

impl Formula {
    /// # Errors
    /// An empty, too long, too deep or malformed formula, an unknown function or a call with
    /// the wrong number of arguments.
    pub fn parse(src: &str) -> Result<Self, FormulaError> {
        if src.chars().count() > MAX_LEN {
            return Err(FormulaError::new(ErrorCode::TooLong, MAX_LEN));
        }
        let toks = lex(src)?;
        if toks.is_empty() {
            return Err(FormulaError::new(ErrorCode::Empty, 0));
        }
        let mut p = Parser {
            toks,
            pos: 0,
            depth: 0,
            end: src.chars().count(),
        };
        let expr = p.or()?;
        if p.pos < p.toks.len() {
            return Err(FormulaError::new(ErrorCode::Syntax, p.at()));
        }
        Ok(Self { expr })
    }

    /// Every reference, in the order written.
    #[must_use]
    pub fn references(&self) -> Vec<Reference> {
        fn walk(e: &Expr, out: &mut Vec<Reference>) {
            match e {
                Expr::Num(_) => {}
                Expr::Ref { key, points, at } => out.push(Reference {
                    key: key.clone(),
                    points: *points,
                    at: *at,
                }),
                Expr::Neg(x) | Expr::Not(x) => walk(x, out),
                Expr::Bin(_, a, b, _) => {
                    walk(a, out);
                    walk(b, out);
                }
                Expr::Call(_, args, _) => args.iter().for_each(|a| walk(a, out)),
            }
        }
        let mut out = Vec::new();
        walk(&self.expr, &mut out);
        out
    }

    /// The value, reading each reference through `lookup(key, points)`.
    ///
    /// # Errors
    /// Division by zero, a result beyond the limits, or an error of `lookup`.
    pub fn eval(
        &self,
        lookup: &mut dyn FnMut(&str, bool) -> Result<Num, FormulaError>,
    ) -> Result<Num, FormulaError> {
        eval(&self.expr, lookup)
    }
}

fn eval(
    e: &Expr,
    lookup: &mut dyn FnMut(&str, bool) -> Result<Num, FormulaError>,
) -> Result<Num, FormulaError> {
    Ok(match e {
        Expr::Num(n) => *n,
        Expr::Ref { key, points, at } => lookup(key, *points).map_err(|mut err| {
            if err.at == 0 {
                err.at = *at;
            }
            err
        })?,
        Expr::Neg(x) => eval(x, lookup)?.neg(),
        Expr::Not(x) => Num::truth(eval(x, lookup)?.is_zero()),
        Expr::Bin(op, a, b, at) => {
            let a = eval(a, lookup)?;
            // `and` and `or` look at the right side only when they need it
            match op {
                Op::And if a.is_zero() => return Ok(Num::ZERO),
                Op::Or if !a.is_zero() => return Ok(Num::ONE),
                _ => {}
            }
            let b = eval(b, lookup)?;
            let r = match op {
                Op::Add => a.checked_add(b),
                Op::Sub => a.checked_sub(b),
                Op::Mul => a.checked_mul(b),
                Op::Div => a.checked_div(b),
                Op::Lt => Ok(Num::truth(a < b)),
                Op::Le => Ok(Num::truth(a <= b)),
                Op::Gt => Ok(Num::truth(a > b)),
                Op::Ge => Ok(Num::truth(a >= b)),
                Op::Eq => Ok(Num::truth(a == b)),
                Op::Ne => Ok(Num::truth(a != b)),
                Op::And | Op::Or => Ok(Num::truth(!b.is_zero())),
            };
            r.map_err(|x| FormulaError::arith(x, *at))?
        }
        Expr::Call(f, args, at) => {
            if *f == Func::If {
                let c = eval(&args[0], lookup)?;
                return eval(if c.is_zero() { &args[2] } else { &args[1] }, lookup);
            }
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(eval(a, lookup)?);
            }
            match f {
                Func::Min => vals.iter().copied().min().unwrap_or_default(),
                Func::Max => vals.iter().copied().max().unwrap_or_default(),
                Func::Sum => {
                    let mut s = Num::ZERO;
                    for v in vals {
                        s = s.checked_add(v).map_err(|x| FormulaError::arith(x, *at))?;
                    }
                    s
                }
                Func::Abs => vals[0].abs(),
                Func::Floor => vals[0].floor(),
                Func::Ceil => vals[0].ceil(),
                Func::Round => {
                    let places = vals.get(1).copied().unwrap_or_default();
                    if !places.is_whole()
                        || places.is_negative()
                        || places > Num::int(4).unwrap_or_default()
                    {
                        return Err(FormulaError::named(ErrorCode::Arguments, *at, "round"));
                    }
                    let p = u32::try_from(places.units()).unwrap_or(0);
                    vals[0].round(p)
                }
                Func::If => unreachable!("handled above"),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn n(s: &str) -> Num {
        Num::parse(s).unwrap()
    }

    fn run(src: &str, vars: &[(&str, &str)]) -> Result<Num, FormulaError> {
        let vars: BTreeMap<String, Num> =
            vars.iter().map(|(k, v)| ((*k).to_string(), n(v))).collect();
        Formula::parse(src)?.eval(&mut |k, points| {
            let key = if points {
                format!("{k}.points")
            } else {
                k.to_string()
            };
            vars.get(&key)
                .copied()
                .ok_or_else(|| FormulaError::named(ErrorCode::UnknownName, 0, k))
        })
    }

    #[test]
    fn arithmetic_follows_the_usual_order() {
        assert_eq!(run("1 + 2 * 3", &[]).unwrap(), n("7"));
        assert_eq!(run("(1 + 2) * 3", &[]).unwrap(), n("9"));
        assert_eq!(run("10 - 4 - 3", &[]).unwrap(), n("3"));
        assert_eq!(run("-2 * -3", &[]).unwrap(), n("6"));
        assert_eq!(run("7 / 2", &[]).unwrap(), n("3.5"));
        assert_eq!(run("1.5 * 2", &[]).unwrap(), n("3"));
    }

    /// The owner's examples (DEC-952 S3): "railway length minus 2, at least 0" and "if all
    /// tasks done, plus 10".
    #[test]
    fn the_owners_examples_compute() {
        assert_eq!(
            run("max(length - 2, 0)", &[("length", "14")]).unwrap(),
            n("12")
        );
        assert_eq!(
            run("max(length - 2, 0)", &[("length", "1")]).unwrap(),
            n("0")
        );
        assert_eq!(
            run("if(all_done, 10, 0)", &[("all_done", "1")]).unwrap(),
            n("10")
        );
        assert_eq!(
            run("if(all_done, 10, 0)", &[("all_done", "0")]).unwrap(),
            n("0")
        );
        assert_eq!(
            run("tasks.points + 2", &[("tasks.points", "40")]).unwrap(),
            n("42")
        );
    }

    #[test]
    fn comparisons_and_logic_give_one_or_zero() {
        assert_eq!(run("3 > 2", &[]).unwrap(), Num::ONE);
        assert_eq!(run("3 <= 2", &[]).unwrap(), Num::ZERO);
        assert_eq!(run("2 == 2 and 1 != 2", &[]).unwrap(), Num::ONE);
        assert_eq!(run("0 or 0", &[]).unwrap(), Num::ZERO);
        assert_eq!(run("not 0", &[]).unwrap(), Num::ONE);
        assert_eq!(run("if(a >= 7, 7, 0)", &[("a", "9")]).unwrap(), n("7"));
        // `and` does not read its right side when the left is false: no division error
        assert_eq!(run("0 and 1 / 0", &[]).unwrap(), Num::ZERO);
        assert_eq!(run("if(1, 2, 1 / 0)", &[]).unwrap(), n("2"));
    }

    #[test]
    fn functions_round_and_bound() {
        assert_eq!(run("round(2.5)", &[]).unwrap(), n("3"));
        assert_eq!(run("round(2.345, 2)", &[]).unwrap(), n("2.35"));
        assert_eq!(run("floor(7 / 2)", &[]).unwrap(), n("3"));
        assert_eq!(run("ceil(7 / 2)", &[]).unwrap(), n("4"));
        assert_eq!(run("abs(-4)", &[]).unwrap(), n("4"));
        assert_eq!(run("min(4, 2, 9)", &[]).unwrap(), n("2"));
        assert_eq!(run("sum(1, 2, 3)", &[]).unwrap(), n("6"));
        assert_eq!(run("MAX(1, 2)", &[]).unwrap(), n("2"), "names ignore case");
        assert_eq!(
            run("round(1, 9)", &[]).unwrap_err().code,
            ErrorCode::Arguments
        );
    }

    #[test]
    fn division_by_zero_is_an_error_with_its_place() {
        let e = run("a / (b - 2)", &[("a", "4"), ("b", "2")]).unwrap_err();
        assert_eq!(e.code, ErrorCode::DivisionByZero);
        assert_eq!(e.at, 2);
        assert_eq!(
            run("999999999 * 10", &[]).unwrap_err().code,
            ErrorCode::Overflow
        );
    }

    #[test]
    fn malformed_formulas_are_refused() {
        for (src, code) in [
            ("", ErrorCode::Empty),
            ("   ", ErrorCode::Empty),
            ("1 +", ErrorCode::Syntax),
            ("(1", ErrorCode::Syntax),
            ("1 2", ErrorCode::Syntax),
            ("a.value", ErrorCode::Syntax),
            ("max()", ErrorCode::Arguments),
            ("if(1, 2)", ErrorCode::Arguments),
            ("pow(2, 3)", ErrorCode::UnknownFunction),
            ("2 $ 3", ErrorCode::Syntax),
            ("1 < 2 < 3", ErrorCode::Syntax),
            ("min + 1", ErrorCode::Syntax),
        ] {
            assert_eq!(Formula::parse(src).unwrap_err().code, code, "{src:?}");
        }
    }

    /// No recursion bomb: nesting, length and tokens are limited before anything runs.
    #[test]
    fn deep_or_long_formulas_are_refused() {
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(Formula::parse(&deep).unwrap_err().code, ErrorCode::TooDeep);
        let negs = format!("{}1", "-".repeat(60));
        assert_eq!(Formula::parse(&negs).unwrap_err().code, ErrorCode::TooDeep);
        let nots = format!("{}1", "not ".repeat(30));
        assert_eq!(Formula::parse(&nots).unwrap_err().code, ErrorCode::TooDeep);
        let long = "1+".repeat(200) + "1";
        assert_eq!(Formula::parse(&long).unwrap_err().code, ErrorCode::TooLong);
        let many = "1+".repeat(100) + "1";
        assert_eq!(Formula::parse(&many).unwrap_err().code, ErrorCode::TooLong);
        let ok = format!("{}1{}", "(".repeat(5), ")".repeat(5));
        assert!(Formula::parse(&ok).is_ok());
    }

    #[test]
    fn references_are_listed_in_order() {
        let f = Formula::parse("a + max(b.points, c) * a").unwrap();
        let refs: Vec<(String, bool)> = f
            .references()
            .into_iter()
            .map(|r| (r.key, r.points))
            .collect();
        assert_eq!(
            refs,
            [
                ("a".to_string(), false),
                ("b".to_string(), true),
                ("c".to_string(), false),
                ("a".to_string(), false)
            ]
        );
    }
}
