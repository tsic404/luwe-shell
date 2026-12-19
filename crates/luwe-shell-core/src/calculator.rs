//! Launcher inline arithmetic (C-62 / TC-tech-82).
//!
//! Only decimal numbers, whitespace, parentheses and `+ - * /` are accepted.
//! Evaluation uses exact rationals so ties-away-from-zero rounding to at most
//! eight decimals is deterministic.

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, Zero};

pub const MAX_INPUT_CHARS: usize = 128;
pub const MAX_PAREN_DEPTH: usize = 16;
pub const MAX_MAGNITUDE: i64 = 1_000_000_000_000;
pub const MAX_DECIMALS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalcError {
    Empty,
    Syntax,
    DivisionByZero,
    TooLong,
    TooDeep,
    OutOfRange,
}

impl CalcError {
    pub fn label(&self) -> &'static str {
        match self {
            CalcError::Empty => "请输入算术表达式",
            CalcError::Syntax => "表达式格式不正确",
            CalcError::DivisionByZero => "除数不能为零",
            CalcError::TooLong => "表达式过长（最多 128 个字符）",
            CalcError::TooDeep => "括号层级过深（最多 16 层）",
            CalcError::OutOfRange => "数值超出范围（绝对值不超过 10¹²）",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalcOutcome {
    /// Input is empty: show a hint, no result and no copy action.
    Hint(&'static str),
    /// Valid expression with a formatted result.
    Value(String),
    /// Invalid input: result and copy action are withdrawn.
    Error(CalcError),
}

impl CalcOutcome {
    pub fn value(&self) -> Option<&str> {
        match self {
            CalcOutcome::Value(value) => Some(value),
            _ => None,
        }
    }

    pub fn copyable(&self) -> bool {
        matches!(self, CalcOutcome::Value(_))
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            CalcOutcome::Hint(text) => Some(text),
            CalcOutcome::Error(error) => Some(error.label()),
            CalcOutcome::Value(_) => None,
        }
    }
}

pub fn evaluate(input: &str) -> CalcOutcome {
    if input.trim().is_empty() {
        return CalcOutcome::Hint("请输入算术表达式");
    }
    if input.chars().count() > MAX_INPUT_CHARS {
        return CalcOutcome::Error(CalcError::TooLong);
    }
    let mut parser = Parser {
        chars: input.chars().collect(),
        position: 0,
        depth: 0,
    };
    match parser.parse_expression().and_then(|value| {
        parser.skip_whitespace();
        if parser.position != parser.chars.len() {
            Err(CalcError::Syntax)
        } else {
            Ok(value)
        }
    }) {
        Ok(value) => CalcOutcome::Value(format_result(&value)),
        Err(error) => CalcOutcome::Error(error),
    }
}

struct Parser {
    chars: Vec<char>,
    position: usize,
    depth: usize,
}

impl Parser {
    fn skip_whitespace(&mut self) {
        while self
            .chars
            .get(self.position)
            .is_some_and(|c| c.is_whitespace())
        {
            self.position += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let value = self.peek();
        if value.is_some() {
            self.position += 1;
        }
        value
    }

    fn parse_expression(&mut self) -> Result<BigRational, CalcError> {
        let mut value = self.parse_term()?;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some('+') => {
                    self.bump();
                    let rhs = self.parse_term()?;
                    value = self.checked(value + rhs)?;
                }
                Some('-') => {
                    self.bump();
                    let rhs = self.parse_term()?;
                    value = self.checked(value - rhs)?;
                }
                _ => return Ok(value),
            }
        }
    }

    fn parse_term(&mut self) -> Result<BigRational, CalcError> {
        let mut value = self.parse_unary()?;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some('*') => {
                    self.bump();
                    let rhs = self.parse_unary()?;
                    value = self.checked(value * rhs)?;
                }
                Some('/') => {
                    self.bump();
                    let rhs = self.parse_unary()?;
                    if rhs.is_zero() {
                        return Err(CalcError::DivisionByZero);
                    }
                    value = self.checked(value / rhs)?;
                }
                _ => return Ok(value),
            }
        }
    }

    fn parse_unary(&mut self) -> Result<BigRational, CalcError> {
        self.skip_whitespace();
        match self.peek() {
            Some('+') => {
                self.bump();
                self.parse_unary()
            }
            Some('-') => {
                self.bump();
                Ok(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<BigRational, CalcError> {
        self.skip_whitespace();
        match self.peek() {
            Some('(') => {
                self.depth += 1;
                if self.depth > MAX_PAREN_DEPTH {
                    return Err(CalcError::TooDeep);
                }
                self.bump();
                let value = self.parse_expression()?;
                self.skip_whitespace();
                if self.bump() != Some(')') {
                    return Err(CalcError::Syntax);
                }
                self.depth -= 1;
                Ok(value)
            }
            Some(c) if c.is_ascii_digit() => self.parse_number(),
            _ => Err(CalcError::Syntax),
        }
    }

    fn parse_number(&mut self) -> Result<BigRational, CalcError> {
        let mut integer = String::new();
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            integer.push(self.bump().unwrap_or('0'));
        }
        let mut fraction = String::new();
        if self.peek() == Some('.') {
            self.bump();
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                fraction.push(self.bump().unwrap_or('0'));
            }
            if fraction.is_empty() {
                return Err(CalcError::Syntax);
            }
        }
        // Adjacent digits separated by whitespace must not merge into one
        // number, nor start a second number without an operator.
        if self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            return Err(CalcError::Syntax);
        }
        let mut numerator: BigInt = integer.parse().map_err(|_| CalcError::Syntax)?;
        let mut denominator = BigInt::from(1);
        if !fraction.is_empty() {
            let scale = BigInt::from(10).pow(fraction.len() as u32);
            let frac_value: BigInt = fraction.parse().map_err(|_| CalcError::Syntax)?;
            numerator = numerator * &scale + frac_value;
            denominator = scale;
        }
        let value = BigRational::new(numerator, denominator);
        self.checked(value)
    }

    fn checked(&self, value: BigRational) -> Result<BigRational, CalcError> {
        let magnitude = value.abs();
        if magnitude > BigRational::from_integer(BigInt::from(MAX_MAGNITUDE)) {
            return Err(CalcError::OutOfRange);
        }
        Ok(value)
    }
}

/// Rounds to at most eight decimal places, ties away from zero, and trims
/// trailing zeros.
pub fn format_result(value: &BigRational) -> String {
    let scale = BigInt::from(10).pow(MAX_DECIMALS as u32);
    let scaled = value * BigRational::from_integer(scale.clone());
    let numerator = scaled.numer();
    let denominator = scaled.denom();
    let negative = numerator.is_negative();
    let abs_numerator = numerator.abs();
    let quotient = &abs_numerator / denominator;
    let remainder = &abs_numerator % denominator;
    let rounded = if remainder * 2 >= *denominator {
        quotient + 1
    } else {
        quotient
    };
    let mut digits = rounded.to_string();
    if digits.len() <= MAX_DECIMALS {
        let padding = MAX_DECIMALS + 1 - digits.len();
        digits = format!("{}{}", "0".repeat(padding), digits);
    }
    let split = digits.len() - MAX_DECIMALS;
    let integer_part = &digits[..split];
    let fraction_part = digits[split..].trim_end_matches('0');
    let magnitude = if fraction_part.is_empty() {
        integer_part.to_string()
    } else {
        format!("{integer_part}.{fraction_part}")
    };
    let is_zero = rounded.is_zero();
    if negative && !is_zero {
        format!("-{magnitude}")
    } else {
        magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_design_examples() {
        assert_eq!(evaluate("2*(3+4)").value(), Some("14"));
        assert_eq!(evaluate("8/4/2").value(), Some("1"));
        assert_eq!(evaluate("-1/200000000").value(), Some("-0.00000001"));
    }

    #[test]
    fn precedence_unary_and_parentheses() {
        assert_eq!(evaluate("1 + 2 * 3").value(), Some("7"));
        assert_eq!(evaluate("(1 + 2) * 3").value(), Some("9"));
        assert_eq!(evaluate("10 - 3 - 2").value(), Some("5"));
        assert_eq!(evaluate("8 / 4 * 2").value(), Some("4"));
        assert_eq!(evaluate("-2 * -3").value(), Some("6"));
        assert_eq!(evaluate("--2").value(), Some("2"));
        assert_eq!(evaluate("+(-3)").value(), Some("-3"));
        assert_eq!(evaluate(" 2 * ( 3 + 4 ) ").value(), Some("14"));
    }

    #[test]
    fn decimal_arithmetic_is_exact() {
        assert_eq!(evaluate("0.1 + 0.2").value(), Some("0.3"));
        assert_eq!(evaluate("1.5 * 2").value(), Some("3"));
        assert_eq!(evaluate("2/3").value(), Some("0.66666667"));
        assert_eq!(evaluate("-2/3").value(), Some("-0.66666667"));
        assert_eq!(evaluate("1/200000000").value(), Some("0.00000001"));
        assert_eq!(evaluate("1/200000001").value(), Some("0"));
        assert_eq!(evaluate("0.000000001 * 0").value(), Some("0"));
    }

    #[test]
    fn rounds_ties_away_from_zero() {
        // 0.000000005 -> 0.00000001; -0.000000005 -> -0.00000001.
        assert_eq!(evaluate("5/1000000000").value(), Some("0.00000001"));
        assert_eq!(evaluate("-5/1000000000").value(), Some("-0.00000001"));
        // 0.000000004 -> 0.
        assert_eq!(evaluate("4/1000000000").value(), Some("0"));
    }

    #[test]
    fn empty_input_is_a_hint_not_a_value() {
        let outcome = evaluate("   ");
        assert_eq!(outcome, CalcOutcome::Hint("请输入算术表达式"));
        assert!(!outcome.copyable());
    }

    #[test]
    fn division_by_zero_withdraws_result() {
        let outcome = evaluate("8 / 0");
        assert_eq!(outcome, CalcOutcome::Error(CalcError::DivisionByZero));
        assert!(!outcome.copyable());
        assert_eq!(outcome.message(), Some("除数不能为零"));
    }

    #[test]
    fn rejects_non_arithmetic_text() {
        for input in [
            "2+x",
            "sqrt(4)",
            "/usr/bin/ls",
            "1.",
            ".5",
            "1.2.3",
            "12 34",
            "()",
            "2(3)",
            "2 ** 3",
            "1e3",
        ] {
            assert!(
                matches!(evaluate(input), CalcOutcome::Error(CalcError::Syntax)),
                "{input} should be a syntax error"
            );
        }
    }

    #[test]
    fn enforces_length_depth_and_magnitude_limits() {
        let long = "1".repeat(MAX_INPUT_CHARS + 1);
        assert_eq!(evaluate(&long), CalcOutcome::Error(CalcError::TooLong));

        let deep = format!(
            "{}1{}",
            "(".repeat(MAX_PAREN_DEPTH + 1),
            ")".repeat(MAX_PAREN_DEPTH + 1)
        );
        assert_eq!(evaluate(&deep), CalcOutcome::Error(CalcError::TooDeep));

        let exact_depth = format!(
            "{}1{}",
            "(".repeat(MAX_PAREN_DEPTH),
            ")".repeat(MAX_PAREN_DEPTH)
        );
        assert_eq!(evaluate(&exact_depth).value(), Some("1"));

        assert_eq!(
            evaluate("1000000000000 + 1"),
            CalcOutcome::Error(CalcError::OutOfRange)
        );
        assert_eq!(
            evaluate("1000000000000 * 2"),
            CalcOutcome::Error(CalcError::OutOfRange)
        );
        assert_eq!(evaluate("1000000000000").value(), Some("1000000000000"));
        assert_eq!(evaluate("-1000000000000").value(), Some("-1000000000000"));
    }
}
