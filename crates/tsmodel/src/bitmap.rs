//! A packed validity bitmap: bit i set means sample i is valid. Kept beside a column only
//! when some sample is invalid (MDF invalidation bits, Parquet nulls).

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Bitmap {
    words: Vec<u64>,
    len: usize,
}

impl Bitmap {
    /// `len` bits, all set to `value`.
    pub fn new(len: usize, value: bool) -> Self {
        let fill = if value { u64::MAX } else { 0 };
        let mut b = Bitmap { words: vec![fill; len.div_ceil(64)], len };
        b.clear_tail();
        b
    }

    pub fn from_bools(bits: &[bool]) -> Self {
        let mut b = Bitmap::new(bits.len(), false);
        for (i, &v) in bits.iter().enumerate() {
            if v {
                b.words[i / 64] |= 1 << (i % 64);
            }
        }
        b
    }

    fn clear_tail(&mut self) {
        let rem = self.len % 64;
        if rem != 0 {
            if let Some(last) = self.words.last_mut() {
                *last &= (1u64 << rem) - 1;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, i: usize) -> bool {
        assert!(i < self.len, "bit {i} out of range {}", self.len);
        self.words[i / 64] >> (i % 64) & 1 == 1
    }

    pub fn set(&mut self, i: usize, value: bool) {
        assert!(i < self.len, "bit {i} out of range {}", self.len);
        if value {
            self.words[i / 64] |= 1 << (i % 64);
        } else {
            self.words[i / 64] &= !(1 << (i % 64));
        }
    }

    pub fn push(&mut self, value: bool) {
        if self.len.is_multiple_of(64) {
            self.words.push(0);
        }
        self.len += 1;
        self.set(self.len - 1, value);
    }

    pub fn count_set(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn all_set(&self) -> bool {
        self.count_set() == self.len
    }

    pub fn slice(&self, start: usize, end: usize) -> Bitmap {
        assert!(start <= end && end <= self.len);
        let mut out = Bitmap::new(end - start, false);
        for i in start..end {
            if self.get(i) {
                out.words[(i - start) / 64] |= 1 << ((i - start) % 64);
            }
        }
        out
    }

    pub fn iter(&self) -> impl Iterator<Item = bool> + '_ {
        (0..self.len).map(|i| self.get(i))
    }

    pub fn byte_size(&self) -> usize {
        self.words.len() * 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let mut b = Bitmap::new(130, true);
        assert_eq!(b.count_set(), 130);
        b.set(64, false);
        b.set(129, false);
        assert!(!b.get(64) && !b.get(129) && b.get(128));
        assert_eq!(b.count_set(), 128);
        let s = b.slice(60, 70);
        assert_eq!(s.iter().collect::<Vec<_>>(), (60..70).map(|i| i != 64).collect::<Vec<_>>());
        let mut p = Bitmap::default();
        for i in 0..200 {
            p.push(i % 3 == 0);
        }
        assert_eq!(p.count_set(), 67);
        assert_eq!(
            Bitmap::from_bools(&[true, false, true]).iter().collect::<Vec<_>>(),
            [true, false, true]
        );
    }
}
