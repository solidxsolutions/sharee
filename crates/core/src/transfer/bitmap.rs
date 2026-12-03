/// Fixed-size bit set recording which chunks of a file are on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    bits: Vec<u8>,
    len: u32,
}

impl Bitmap {
    pub fn new(len: u32) -> Self {
        Self {
            bits: vec![0; (len as usize).div_ceil(8)],
            len,
        }
    }

    /// Restores from bytes; returns None if the size does not match.
    pub fn from_bytes(bytes: Vec<u8>, len: u32) -> Option<Self> {
        (bytes.len() == (len as usize).div_ceil(8)).then_some(Self { bits: bytes, len })
    }

    pub fn full(len: u32) -> Self {
        let mut b = Self::new(len);
        for i in 0..len {
            b.set(i);
        }
        b
    }

    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, i: u32) -> bool {
        i < self.len && self.bits[(i / 8) as usize] & (1 << (i % 8)) != 0
    }

    pub fn set(&mut self, i: u32) {
        if i < self.len {
            self.bits[(i / 8) as usize] |= 1 << (i % 8);
        }
    }

    pub fn count(&self) -> u32 {
        self.bits.iter().map(|b| b.count_ones()).sum()
    }

    pub fn is_complete(&self) -> bool {
        self.count() == self.len
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_count() {
        let mut b = Bitmap::new(10);
        assert_eq!(b.as_bytes().len(), 2);
        b.set(0);
        b.set(9);
        b.set(9);
        b.set(42); // ignored
        assert!(b.get(0) && b.get(9) && !b.get(5) && !b.get(42));
        assert_eq!(b.count(), 2);
        assert!(!b.is_complete());
        assert!(Bitmap::full(10).is_complete());
        let r = Bitmap::from_bytes(b.as_bytes().to_vec(), 10).unwrap();
        assert_eq!(r, b);
        assert!(Bitmap::from_bytes(vec![0], 10).is_none());
    }
}
