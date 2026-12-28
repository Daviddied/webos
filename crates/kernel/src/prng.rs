//! PRNG déterministe (§5.0.6 : le noyau ne lit jamais le hasard plateforme).
//! Ensemencé au boot depuis `seed_b64` (16 octets). splitmix64 (amorçage) +
//! xorshift64* (flux). Déterminisme garanti pour les tests et `sys_random`.

/// Générateur pseudo-aléatoire déterministe.
#[derive(Debug, Clone)]
pub struct Prng(u64);

const SPLITMIX_GAMMA: u64 = 0x9E3779B97F4A7C15;
const XS_SHIFT_GAMMA: u64 = 0x2545F4914F6CDD1D;

impl Prng {
    /// Construit un PRNG à partir d'une graine (16 octets attendus, sinon
    /// mélange défensif). Déterministe pour une graine donnée.
    #[must_use]
    pub fn from_seed(seed: &[u8]) -> Self {
        let mut h = if seed.len() >= 8 {
            let mut a = [0u8; 8];
            a.copy_from_slice(&seed[..8]);
            u64::from_le_bytes(a)
        } else {
            SPLITMIX_GAMMA
        };
        // splitmix64 sur les octets restants (mélange défensif).
        for &b in seed.iter().skip(8) {
            h = (h ^ u64::from(b)).wrapping_mul(0xFF51AFD7ED558CCD);
            h = h.rotate_left(32);
        }
        // amorçage splitmix64
        h = h.wrapping_add(SPLITMIX_GAMMA);
        let mut z = h;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        if z == 0 {
            z = SPLITMIX_GAMMA;
        }
        Self(z)
    }

    /// Prochain u64 du flux (xorshift64*).
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(XS_SHIFT_GAMMA)
    }

    /// Prochain u32.
    #[must_use]
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Remplit `out` avec des octets du flux (petit à petit).
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut i = 0;
        while i < out.len() {
            let v = self.next_u64().to_le_bytes();
            let n = (out.len() - i).min(8);
            out[i..i + n].copy_from_slice(&v[..n]);
            i += n;
        }
    }
}
