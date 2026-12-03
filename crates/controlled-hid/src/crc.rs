//! CRC-32 (IEEE 802.3, reflected, poly `0xEDB88320`) as used by Sony controllers
//! over Bluetooth.
//!
//! DualSense and DualShock 4 Bluetooth reports carry a little-endian CRC32 in
//! their last 4 bytes. The CRC is computed over a one-byte HID transaction
//! header "seed" followed by the report bytes (excluding the CRC itself):
//!
//! * `0xA1` — input reports (DATA | INPUT)
//! * `0xA2` — output reports (DATA | OUTPUT)
//! * `0xA3` — feature reports (SET_REPORT | FEATURE)

/// Seed byte for Bluetooth input reports.
pub const BT_CRC_SEED_INPUT: u8 = 0xA1;
/// Seed byte for Bluetooth output reports.
pub const BT_CRC_SEED_OUTPUT: u8 = 0xA2;
/// Seed byte for Bluetooth feature reports.
pub const BT_CRC_SEED_FEATURE: u8 = 0xA3;

const fn make_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = make_table();

#[inline]
fn update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc = TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

/// Standard CRC-32 of `data` (init `0xFFFFFFFF`, final XOR `0xFFFFFFFF`).
pub fn crc32(data: &[u8]) -> u32 {
    !update(0xFFFF_FFFF, data)
}

/// CRC-32 of `seed || data`, the checksum Sony Bluetooth reports carry.
pub fn bt_crc32(seed: u8, data: &[u8]) -> u32 {
    !update(update(0xFFFF_FFFF, &[seed]), data)
}

/// Writes the Bluetooth CRC trailer into the last 4 bytes of `report`.
///
/// # Panics
/// Panics if `report.len() < 4`.
pub fn write_bt_crc(seed: u8, report: &mut [u8]) {
    let n = report.len() - 4;
    let crc = bt_crc32(seed, &report[..n]);
    report[n..].copy_from_slice(&crc.to_le_bytes());
}

/// Checks the Bluetooth CRC trailer in the last 4 bytes of `report`.
///
/// Returns `(stored, computed)` on mismatch.
pub fn verify_bt_crc(seed: u8, report: &[u8]) -> Result<(), (u32, u32)> {
    if report.len() < 4 {
        return Err((0, 0));
    }
    let n = report.len() - 4;
    let stored = u32::from_le_bytes([report[n], report[n + 1], report[n + 2], report[n + 3]]);
    let computed = bt_crc32(seed, &report[..n]);
    if stored == computed {
        Ok(())
    } else {
        Err((stored, computed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_check_value() {
        // The canonical CRC-32 check value.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn seeded_equals_concatenation() {
        let data = [0x31u8, 0x10, 0x20, 0x30];
        let mut cat = vec![0xA2];
        cat.extend_from_slice(&data);
        assert_eq!(bt_crc32(0xA2, &data), crc32(&cat));
    }

    #[test]
    fn write_then_verify_roundtrip() {
        let mut r = vec![0u8; 78];
        r[0] = 0x31;
        r[5] = 0x7F;
        write_bt_crc(BT_CRC_SEED_OUTPUT, &mut r);
        assert!(verify_bt_crc(BT_CRC_SEED_OUTPUT, &r).is_ok());
        assert!(verify_bt_crc(BT_CRC_SEED_INPUT, &r).is_err());
        r[10] ^= 1;
        assert!(verify_bt_crc(BT_CRC_SEED_OUTPUT, &r).is_err());
    }
}
