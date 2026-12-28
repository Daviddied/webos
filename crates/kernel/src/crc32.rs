//! CRC32 (IEEE 8002, polynomial renversé 0xEDB88320) pour l'intégrité du
//! snapshot (§5.7.5). Table précalculée en `const` (pas de dépendance externe,
//! budget taille R-07).

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = crc32_table();

/// CRC32 IEEE de `data` (même résultat que `zlib.crc32` / `crc32fast`).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = TABLE[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// CRC32 en hexadécimal lowercase, 8 chiffres (§5.7.5 exemple `1a2b3c4d`).
#[must_use]
pub fn crc32_hex(data: &[u8]) -> String {
    format!("{:08x}", crc32(data))
}
