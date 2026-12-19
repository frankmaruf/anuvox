//! What paid translation costs in this run of Anuvox (FR-ENG-005): the tokens each answer
//! reports, at the prices the user gave for the model (prices change, so none is in the code),
//! and the minutes of film they translated, for a cost per hour. A cap pauses the dub when it
//! is reached, as a used-up plan does.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};

/// Tokens of one answer, as the service counts them: what it read and what it wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

/// A meter: one for this run of Anuvox, or one of its own for a test.
#[derive(Debug, Default)]
pub struct Meter {
    input: AtomicU64,
    output: AtomicU64,
    /// Millionths of a dollar, for the answers whose model has a price.
    micro_dollars: AtomicU64,
    /// Tokens of answers whose model has no price.
    unpriced: AtomicU64,
    /// Thousandths of a second of film translated.
    film_ms: AtomicU64,
}

/// What a meter shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spent {
    pub tokens: Tokens,
    pub dollars: f64,
    /// Some answers came from a model with no price: `dollars` leaves them out.
    pub unpriced: bool,
    pub film_seconds: f64,
}

impl Spent {
    /// Dollars per hour of film, once a minute of it has been translated.
    pub fn per_hour(&self) -> Option<f64> {
        (self.film_seconds >= 60.0 && self.dollars > 0.0).then(|| self.dollars / self.film_seconds * 3600.0)
    }

    /// "52,300 tokens in, 9,800 out · about $0.04 · about $0.12 per hour of film".
    pub fn words(&self) -> String {
        if self.tokens == Tokens::default() {
            return "Nothing yet".into();
        }
        let mut text = format!("{} tokens in, {} out", thousands(self.tokens.input), thousands(self.tokens.output));
        if self.dollars > 0.0 {
            text += &format!(" · about ${:.2}", self.dollars);
            if let Some(h) = self.per_hour() {
                text += &format!(" · about ${h:.2} per hour of film");
            }
        }
        if self.unpriced {
            text += " · some at no price given";
        }
        text
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Meter {
    /// Counts an answer. `price`: dollars per million tokens read and written, if known.
    pub fn add(&self, tokens: Tokens, price: Option<(f64, f64)>, film_seconds: f64) {
        self.input.fetch_add(tokens.input, Ordering::Relaxed);
        self.output.fetch_add(tokens.output, Ordering::Relaxed);
        match price {
            Some((i, o)) => {
                let micro = (tokens.input as f64 * i + tokens.output as f64 * o).max(0.0).round() as u64;
                self.micro_dollars.fetch_add(micro, Ordering::Relaxed);
            }
            None => drop(self.unpriced.fetch_add(tokens.input + tokens.output, Ordering::Relaxed)),
        }
        self.film_ms.fetch_add((film_seconds.max(0.0) * 1000.0) as u64, Ordering::Relaxed);
    }

    pub fn now(&self) -> Spent {
        Spent {
            tokens: Tokens { input: self.input.load(Ordering::Relaxed), output: self.output.load(Ordering::Relaxed) },
            dollars: self.micro_dollars.load(Ordering::Relaxed) as f64 / 1e6,
            unpriced: self.unpriced.load(Ordering::Relaxed) > 0,
            film_seconds: self.film_ms.load(Ordering::Relaxed) as f64 / 1000.0,
        }
    }
}

/// The meter of this run of Anuvox.
pub fn session() -> Arc<Meter> {
    static SESSION: OnceLock<Arc<Meter>> = OnceLock::new();
    SESSION.get_or_init(Arc::default).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_tokens_dollars_and_film() {
        let m = Meter::default();
        assert_eq!(m.now().words(), "Nothing yet");
        m.add(Tokens { input: 40_000, output: 10_000 }, Some((0.40, 2.00)), 1800.0);
        m.add(Tokens { input: 12_300, output: 0 }, Some((0.40, 2.00)), 0.0);
        let s = m.now();
        assert!((s.dollars - (52_300.0 * 0.40 + 10_000.0 * 2.0) / 1e6).abs() < 1e-6, "{s:?}");
        assert_eq!(s.words(), "52,300 tokens in, 10,000 out · about $0.04 · about $0.08 per hour of film");
        m.add(Tokens { input: 5, output: 5 }, None, 0.0);
        assert!(m.now().unpriced && m.now().words().ends_with("some at no price given"));
    }
}
