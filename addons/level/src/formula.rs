//! The `level-calc` formula: a small evaluator for sums such as
//! `3 * sqrt(blocks / level_cost)`, after Java Level's `EquationEvaluator`.
//!
//! It knows `+ - * / ^`, brackets, numbers and the functions `sqrt`, `sin`, `cos`, `tan`
//! (in degrees) and `log` (natural). The names `blocks`, `level_cost` and
//! `island_members` are swapped for their numbers before the sum is worked out.

/// The formula of a config that does not give one.
pub const DEFAULT: &str = "blocks / level_cost";

/// A formula with its names swapped for numbers, worked out. `island_members` is never
/// less than one, so that dividing by it is safe.
pub fn level(formula: &str, blocks: i64, level_cost: i64, island_members: usize) -> Result<f64, String> {
    // The order Java swaps them in.
    let sum = formula
        .replace("island_members", &island_members.max(1).to_string())
        .replace("blocks", &blocks.to_string())
        .replace("level_cost", &level_cost.to_string());
    eval(&sum)
}

/// Works out a sum that has only numbers in it.
pub fn eval(sum: &str) -> Result<f64, String> {
    let mut parser = Parser { input: sum.as_bytes(), pos: 0, depth: 0 };
    let result = parser.expression()?;
    parser.spaces();
    match parser.input.get(parser.pos) {
        None => Ok(result),
        Some(c) => Err(format!("unexpected '{}' at {}", *c as char, parser.pos + 1)),
    }
}

/// Brackets and signs nested deeper than this are refused, so that a silly formula
/// cannot use up the stack.
const MAX_DEPTH: u32 = 64;

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
    depth: u32,
}

impl Parser<'_> {
    fn spaces(&mut self) {
        while self.input.get(self.pos) == Some(&b' ') {
            self.pos += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.spaces();
        let found = self.input.get(self.pos) == Some(&c);
        if found {
            self.pos += 1;
        }
        found
    }

    fn take_while(&mut self, wanted: impl Fn(u8) -> bool) -> &str {
        let start = self.pos;
        while self.input.get(self.pos).is_some_and(|c| wanted(*c)) {
            self.pos += 1;
        }
        // Only ASCII is taken, so this cannot fail.
        std::str::from_utf8(&self.input[start..self.pos]).unwrap_or("")
    }

    fn expression(&mut self) -> Result<f64, String> {
        let mut result = self.term()?;
        loop {
            if self.eat(b'+') {
                result += self.term()?;
            } else if self.eat(b'-') {
                result -= self.term()?;
            } else {
                return Ok(result);
            }
        }
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut result = self.factor()?;
        loop {
            if self.eat(b'*') {
                result *= self.factor()?;
            } else if self.eat(b'/') {
                result /= self.factor()?;
            } else {
                return Ok(result);
            }
        }
    }

    fn factor(&mut self) -> Result<f64, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the formula is nested too deeply".to_string());
        }
        let result = self.factor_inner();
        self.depth -= 1;
        result
    }

    fn factor_inner(&mut self) -> Result<f64, String> {
        if self.eat(b'+') {
            return self.factor();
        }
        if self.eat(b'-') {
            return Ok(-self.factor()?);
        }
        let start = self.pos;
        let mut x = if self.eat(b'(') {
            let inner = self.expression()?;
            if !self.eat(b')') {
                return Err(format!("the bracket at {} is not closed", start + 1));
            }
            inner
        } else {
            match self.input.get(self.pos).copied() {
                Some(c) if c.is_ascii_digit() || c == b'.' => {
                    let number = self.take_while(|c| c.is_ascii_digit() || c == b'.');
                    number.parse::<f64>().map_err(|_| format!("'{number}' is not a number"))?
                }
                Some(c) if c.is_ascii_lowercase() => {
                    let name = self.take_while(|c| c.is_ascii_lowercase() || c == b'_').to_string();
                    let x = self.factor()?;
                    match name.as_str() {
                        "sqrt" => x.sqrt(),
                        "sin" => x.to_radians().sin(),
                        "cos" => x.to_radians().cos(),
                        "tan" => x.to_radians().tan(),
                        "log" => x.ln(),
                        _ => return Err(format!("unknown function or name '{name}'")),
                    }
                }
                Some(c) => return Err(format!("unexpected '{}' at {}", c as char, start + 1)),
                None => return Err("the formula ends too soon".to_string()),
            }
        };
        if self.eat(b'^') {
            x = x.powf(self.factor()?);
        }
        Ok(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_worked_out_in_the_usual_order() {
        assert_eq!(eval("1 + 2 * 3"), Ok(7.0));
        assert_eq!(eval("(1 + 2) * 3"), Ok(9.0));
        assert_eq!(eval("-4 + 10 / 4"), Ok(-1.5));
        assert_eq!(eval("2 ^ 3 ^ 2"), Ok(512.0));
        assert_eq!(eval("3 * sqrt(16)"), Ok(12.0));
        assert_eq!(eval("sqrt 4 + 1"), Ok(3.0));
        assert!((eval("sin(30)").unwrap() - 0.5).abs() < 1e-9);
        assert!((eval("log(2.718281828459045)").unwrap() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn names_are_swapped_for_their_numbers() {
        assert_eq!(level(DEFAULT, 2100, 100, 1), Ok(21.0));
        assert_eq!(level("blocks / level_cost / island_members", 2100, 100, 3), Ok(7.0));
        // No members is counted as one, and points below zero still parse.
        assert_eq!(level("blocks / level_cost / island_members", -200, 100, 0), Ok(-2.0));
        assert_eq!(level("3 * sqrt(blocks / level_cost)", 1600, 100, 1), Ok(12.0));
    }

    #[test]
    fn mistakes_are_refused() {
        for bad in ["", "1 +", "(1 + 2", "1 2", "bloks / 2", "2 * * 3", "1 + 2)", "4 $ 2"] {
            assert!(eval(bad).is_err(), "{bad}");
        }
        assert!(eval(&"(".repeat(500)).is_err());
    }
}
