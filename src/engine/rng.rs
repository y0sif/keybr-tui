/// Simple deterministic PRNG (xorshift32) — no external rand crate needed.
pub struct SimpleRng {
    state: u32,
}

impl Default for SimpleRng {
    fn default() -> Self {
        Self::new()
    }
}

impl SimpleRng {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u32;
        Self { state: seed | 1 } // ensure non-zero
    }

    #[cfg(test)]
    pub fn with_seed(seed: u32) -> Self {
        Self { state: seed | 1 }
    }

    pub fn next_u32(&mut self) -> u32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        self.state
    }

    /// Return a random u32 in [0, bound).
    pub fn next_bounded(&mut self, bound: u32) -> u32 {
        self.next_u32() % bound
    }

    /// Return a random f64 in [0, 1): keybr.com's `random()`, which its
    /// lessons compare chances against and scale weighted samples by.
    pub fn next_f64(&mut self) -> f64 {
        f64::from(self.next_u32()) / 4_294_967_296.0
    }

    /// Pick one of `items` by weight as keybr.com's `weightedRandomSample`
    /// (packages/keybr-rand/lib/sample.ts) does: one draw scaled to the
    /// weights' sum, then walked down the list to the first item whose
    /// weight covers what is left. Rounding that walks off the end takes
    /// the last item, where keybr.com throws. `None` only for no items;
    /// the draw is taken either way.
    pub fn weighted_pick<T>(
        &mut self,
        items: impl IntoIterator<Item = (T, f64)> + Clone,
    ) -> Option<T> {
        let sum: f64 = items.clone().into_iter().map(|(_, weight)| weight).sum();
        let mut r = self.next_f64() * sum;
        let mut picked = None;
        for (item, weight) in items {
            if r <= weight {
                return Some(item);
            }
            r -= weight;
            picked = Some(item);
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_rng_produces_different_values() {
        let mut rng = SimpleRng::with_seed(42);
        let a = rng.next_u32();
        let b = rng.next_u32();
        let c = rng.next_u32();
        assert_ne!(a, b);
        assert_ne!(b, c);
    }
}
