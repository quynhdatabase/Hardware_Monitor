//! Fixed-length time series storage for the charts.

use std::collections::{HashMap, VecDeque};

/// Number of samples kept per series (1 sample/s => 60 seconds).
pub const HISTORY_LEN: usize = 60;

pub type Series = VecDeque<f64>;

#[derive(Default)]
pub struct History {
    series: HashMap<String, Series>,
}

impl History {
    pub fn push(&mut self, key: impl Into<String>, value: f64) {
        let s = self
            .series
            .entry(key.into())
            .or_insert_with(|| VecDeque::with_capacity(HISTORY_LEN + 1));
        s.push_back(value);
        while s.len() > HISTORY_LEN {
            s.pop_front();
        }
    }

    pub fn get(&self, key: &str) -> Option<&Series> {
        self.series.get(key)
    }

    /// Maximum value across several series (for auto-scaling charts).
    pub fn max_of(&self, keys: &[&str]) -> f64 {
        keys.iter()
            .filter_map(|k| self.get(k))
            .flat_map(|s| s.iter().copied())
            .fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_last_samples() {
        let mut h = History::default();
        for i in 0..(HISTORY_LEN + 10) {
            h.push("a", i as f64);
        }
        let s = h.get("a").unwrap();
        assert_eq!(s.len(), HISTORY_LEN);
        assert_eq!(*s.front().unwrap(), 10.0);
        assert_eq!(h.max_of(&["a", "missing"]), (HISTORY_LEN + 9) as f64);
    }
}
