//! 确定性随机源：复刻 CPython `random.Random(seed)`（MT19937 + genrand_res53），
//! 只消费 `random()` 一个原语（below/choice/randint/shuffle/pick/chance/minute_slot）。

const N: usize = 624;
const M: usize = 397;
const MINUTE_SLOTS: [u32; 4] = [0, 15, 30, 45];

pub struct DetRng {
    mt: [u32; N],
    index: usize,
}

impl DetRng {
    /// Same as `random.Random(seed)` for 0 <= seed < 2**32 (CPython init_genrand).
    pub fn new(seed: i64) -> DetRng {
        let n = seed.unsigned_abs();
        let mut rng = DetRng {
            mt: [0; N],
            index: N + 1,
        };
        // CPython random_seed(int) always uses init_by_array with the absolute
        // value split into little-endian 32-bit chunks (key=[0] for seed 0).
        let mut key: Vec<u32> = Vec::new();
        let mut v = n;
        while v > 0 {
            key.push((v & 0xFFFF_FFFF) as u32);
            v >>= 32;
        }
        if key.is_empty() {
            key.push(0);
        }
        rng.init_by_array(&key);
        rng
    }

    fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.index = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19650218);
        let mut i = 1usize;
        let mut j = 0usize;
        let mut k = if N > key.len() { N } else { key.len() };
        while k > 0 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
            k -= 1;
        }
        k = N - 1;
        while k > 0 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            k -= 1;
        }
        self.mt[0] = 0x8000_0000;
    }

    fn genrand_uint32(&mut self) -> u32 {
        if self.index >= N {
            for kk in 0..N {
                let y = (self.mt[kk] & 0x8000_0000) | (self.mt[(kk + 1) % N] & 0x7FFF_FFFF);
                let mut mag = self.mt[(kk + M) % N] ^ (y >> 1);
                if y & 1 != 0 {
                    mag ^= 0x9908_B0DF;
                }
                self.mt[kk] = mag;
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^= y >> 18;
        y
    }

    /// Python `random.random()` (genrand_res53).
    pub fn random(&mut self) -> f64 {
        let a = self.genrand_uint32() >> 5;
        let b = self.genrand_uint32() >> 6;
        (a as f64 * 67_108_864.0 + b as f64) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `int(random() * n) % n`.
    pub fn below(&mut self, n: i64) -> i64 {
        assert!(n > 0, "below() 需要 n>0，收到 {}", n);
        ((self.random() * n as f64).trunc() as i64) % n
    }

    pub fn choice<T: Clone>(&mut self, seq: &[T]) -> T {
        let idx = self.below(seq.len() as i64) as usize;
        seq[idx].clone()
    }

    pub fn randint(&mut self, lo: i64, hi: i64) -> i64 {
        assert!(hi >= lo, "randint({}, {}) 上界小于下界", lo, hi);
        lo + self.below(hi - lo + 1)
    }

    pub fn shuffle<T>(&mut self, seq: &mut [T]) {
        if seq.len() < 2 {
            return;
        }
        for i in (1..seq.len()).rev() {
            let j = self.below(i as i64 + 1) as usize;
            seq.swap(i, j);
        }
    }

    pub fn pick<T: Clone>(&mut self, seq: &[T], k: usize) -> Vec<T> {
        assert!(k <= seq.len(), "pick({}) 超出池大小 {}", k, seq.len());
        let mut pool = seq.to_vec();
        self.shuffle(&mut pool);
        pool.truncate(k);
        pool
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.random() < p
    }

    pub fn minute_slot(&mut self) -> u32 {
        MINUTE_SLOTS[self.below(4) as usize]
    }
}
