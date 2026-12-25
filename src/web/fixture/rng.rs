//! the generator every made-up number comes from

use sha2::{Digest, Sha256};

/// mulberry32, the prototype's generator
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// a generator that draws the same numbers for the same `label`
    pub fn of(label: &str) -> Self {
        let digest = Sha256::digest(label.as_bytes());
        Self(u32::from_be_bytes([
            digest[0], digest[1], digest[2], digest[3],
        ]))
    }

    /// from 0 up to 1
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    /// a whole number from `low` to `high`, both included
    pub fn between(&mut self, low: u32, high: u32) -> u32 {
        low + (self.next() * f64::from(high - low + 1)) as u32
    }

    /// a number from `low` up to `high`
    pub fn within(&mut self, low: f64, high: f64) -> f64 {
        low + self.next() * (high - low)
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() * items.len() as f64) as usize]
    }

    /// the hash part of a store path
    pub fn hash(&mut self) -> String {
        const DIGITS: &[u8] = b"0123456789abcdfghijklmnpqrsvwxyz";
        (0..32).map(|_| char::from(*self.pick(DIGITS))).collect()
    }
}
