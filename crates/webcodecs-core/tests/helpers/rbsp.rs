//! パラメーターセットの RBSP をテストで組み立てる
//!
//! 組み立ては公開 API に置かない。パーサが読む構文と同じ順でビットを書く。

/// RBSP を MSB から書く
pub struct BitWriter {
    bytes: Vec<u8>,
    current: u8,
    filled: u8,
}

impl BitWriter {
    pub fn new() -> Self {
        Self {
            bytes: Vec::new(),
            current: 0,
            filled: 0,
        }
    }

    pub fn write_bit(&mut self, bit: u8) {
        self.current = (self.current << 1) | (bit & 1);
        self.filled += 1;
        if self.filled == 8 {
            self.bytes.push(self.current);
            self.current = 0;
            self.filled = 0;
        }
    }

    pub fn write_bits(&mut self, value: u64, n: u32) {
        // 64 を超える幅の上位は 0。u64 のシフトは 64 以上で panic する
        for shift in (0..n).rev() {
            let bit = if shift >= 64 {
                0
            } else {
                ((value >> shift) & 1) as u8
            };
            self.write_bit(bit);
        }
    }

    pub fn write_ue(&mut self, value: u32) {
        let code = u64::from(value) + 1;
        let width = 64 - code.leading_zeros() - 1;
        self.write_bits(0, width);
        self.write_bits(code, width + 1);
    }

    pub fn finish(mut self) -> Vec<u8> {
        if self.filled != 0 {
            self.current <<= 8 - self.filled;
            self.bytes.push(self.current);
        }
        self.bytes
    }
}

/// NAL ヘッダーの後ろに、emulation prevention byte を挿入した RBSP を続ける
pub fn to_nal(header: &[u8], rbsp: &[u8]) -> Vec<u8> {
    let mut out = header.to_vec();
    let mut zeros = 0u32;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 0x03 {
            out.push(0x03);
            zeros = 0;
        }
        out.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    out
}
