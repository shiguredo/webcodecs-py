//! RBSP のビット読み出しと emulation prevention byte の除去
//!
//! H.264 / H.265 のパラメーターセットは、NAL ヘッダーの後ろの EBSP から
//! emulation prevention byte を除いた RBSP を、ビット単位と Exp-Golomb で読む。
//! ITU-T H.264 と ITU-T H.265 は改訂で構文が変わる可能性がある。

use crate::error::Error;

/// 引数の不正を [`Error::InvalidArgument`] にする
pub(crate) fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidArgument(message.into())
}

/// EBSP から emulation prevention byte を除いて RBSP を得る
///
/// 入力は NAL ヘッダーを含まない。ヘッダーのバイト数は H.264 が 1、H.265 が 2 で、
/// 除去のループはヘッダーの直後から始まる (ITU-T H.264 7.3.1、ITU-T H.265 7.3.1.1)。
/// `0x000003` の 3 バイト目を捨て、直前の `0x0000` は残す。
pub(crate) fn remove_emulation_prevention_bytes(ebsp_after_header: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::new();
    let mut index = 0;
    while index < ebsp_after_header.len() {
        if index + 2 < ebsp_after_header.len()
            && ebsp_after_header[index] == 0x00
            && ebsp_after_header[index + 1] == 0x00
            && ebsp_after_header[index + 2] == 0x03
        {
            rbsp.push(0x00);
            rbsp.push(0x00);
            index += 3;
        } else {
            rbsp.push(ebsp_after_header[index]);
            index += 1;
        }
    }
    rbsp
}

/// RBSP を MSB から読む
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    /// 次に読むビットの位置
    bit_index: usize,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, bit_index: 0 }
    }

    /// `n` ビットを符号なし整数として読む
    ///
    /// `n` が 64 を超える場合はエラーにする。呼び出し側のビット幅は仕様の欄の幅で、64 を超えない。
    pub(crate) fn read_bits(&mut self, n: u32) -> Result<u64, Error> {
        if n > 64 {
            return Err(invalid("bit count exceeds 64"));
        }
        let mut value = 0u64;
        for _ in 0..n {
            value = (value << 1) | u64::from(self.read_bit()?);
        }
        Ok(value)
    }

    /// 32 ビット以内の欄を [`u32`] で読む
    pub(crate) fn read_bits_u32(&mut self, n: u32) -> Result<u32, Error> {
        if n > 32 {
            return Err(invalid("bit count exceeds 32"));
        }
        // n は 32 以下なので、読んだ値は u32 に収まる
        Ok(self.read_bits(n)? as u32)
    }

    /// 1 ビットを読む
    pub(crate) fn read_bit(&mut self) -> Result<u8, Error> {
        let Some(byte) = self.data.get(self.bit_index / 8) else {
            return Err(invalid("truncated bitstream"));
        };
        let shift = 7 - (self.bit_index % 8);
        let bit = (byte >> shift) & 1;
        self.bit_index += 1;
        Ok(bit)
    }

    /// `n` ビットを読まずに進める
    ///
    /// 残りのビットが足りない場合は、読んだことにせずエラーにする。
    pub(crate) fn skip_bits(&mut self, n: u32) -> Result<(), Error> {
        let Some(next) = self.bit_index.checked_add(n as usize) else {
            return Err(invalid("truncated bitstream"));
        };
        if next > self.data.len().saturating_mul(8) {
            return Err(invalid("truncated bitstream"));
        }
        self.bit_index = next;
        Ok(())
    }

    /// 符号なし Exp-Golomb (`ue(v)`) を読む
    ///
    /// 先頭の 0 が 32 個以上の符号は `u32` に収まらない (ITU-T H.264 9.1)。
    pub(crate) fn read_ue(&mut self) -> Result<u32, Error> {
        let mut leading_zeros = 0u32;
        while self.read_bit()? == 0 {
            leading_zeros += 1;
            if leading_zeros > 31 {
                return Err(invalid("exp-golomb code is too long"));
            }
        }
        if leading_zeros == 0 {
            return Ok(0);
        }
        let suffix = self.read_bits(leading_zeros)?;
        let base = (1u64 << leading_zeros) - 1;
        u32::try_from(base + suffix).map_err(|_| invalid("exp-golomb value does not fit in u32"))
    }

    /// 符号付き Exp-Golomb (`se(v)`) を読む
    ///
    /// 対応は ITU-T H.264 9.1.1。偶数の `ue(v)` が負、奇数が正。
    pub(crate) fn read_se(&mut self) -> Result<i32, Error> {
        let code = u64::from(self.read_ue()?);
        let magnitude = if code & 1 == 1 {
            code.div_ceil(2)
        } else {
            code / 2
        };
        let magnitude = i32::try_from(magnitude)
            .map_err(|_| invalid("exp-golomb value does not fit in i32"))?;
        if code & 1 == 1 {
            Ok(magnitude)
        } else {
            Ok(-magnitude)
        }
    }
}

/// 意味規定が定数で示す値域に入っているかを確かめる
pub(crate) fn in_range(value: u32, min: u32, max: u32, name: &str) -> Result<u32, Error> {
    if value < min || value > max {
        return Err(invalid(format!("{name} is out of range: {value}")));
    }
    Ok(value)
}

/// 値域を確かめてから [`u8`] にする
pub(crate) fn in_range_u8(value: u32, min: u32, max: u32, name: &str) -> Result<u8, Error> {
    let value = in_range(value, min, max, name)?;
    u8::try_from(value).map_err(|_| invalid(format!("{name} does not fit in u8")))
}
