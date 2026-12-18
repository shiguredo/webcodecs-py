//! Annex B と長さ前置形式の NAL ユニット境界
//!
//! H.264 と H.265 で共通の、NAL ヘッダーを解釈しないフレーミングだけを扱う。
//! 開始コードと長さフィールドの根拠は ITU-T H.264 Annex B と ISO/IEC 14496-15 で、
//! どちらも改訂で変わる可能性がある。

use crate::bitstream::invalid;
use crate::error::Error;

/// 長さ前置形式の長さフィールドの幅
///
/// ISO/IEC 14496-15 の `lengthSizeMinusOne` は 0 / 1 / 3 が有効で、2 (幅 3 バイト) は reserved。
/// AVC は 5.3.3.1.2、HEVC は 8.3.2.1.2 の `lengthSizeMinusOne`。この型は有効な幅だけを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LengthSize {
    /// 1 バイト (`lengthSizeMinusOne` が 0)
    OneByte,
    /// 2 バイト (`lengthSizeMinusOne` が 1)
    TwoBytes,
    /// 4 バイト (`lengthSizeMinusOne` が 3)
    FourBytes,
}

impl LengthSize {
    /// バイト幅 (1 / 2 / 4) を返す
    pub fn bytes(self) -> usize {
        match self {
            Self::OneByte => 1,
            Self::TwoBytes => 2,
            Self::FourBytes => 4,
        }
    }

    /// `lengthSizeMinusOne` の値 (0 / 1 / 3) を返す
    pub fn length_size_minus_one(self) -> u8 {
        match self {
            Self::OneByte => 0,
            Self::TwoBytes => 1,
            Self::FourBytes => 3,
        }
    }

    /// `lengthSizeMinusOne` (0 / 1 / 3) から作る
    ///
    /// 2 は reserved。それ以外の値も 2 ビット欄の範囲外なのでエラーにする。
    pub fn from_length_size_minus_one(value: u8) -> Result<Self, Error> {
        match value {
            0 => Ok(Self::OneByte),
            1 => Ok(Self::TwoBytes),
            3 => Ok(Self::FourBytes),
            _ => Err(invalid(
                "lengthSizeMinusOne must be 0, 1, or 3 (2 is reserved)",
            )),
        }
    }

    /// バイト幅 (1 / 2 / 4) から作る
    ///
    /// 3 は `lengthSizeMinusOne` の 2 に相当し、reserved なのでエラーにする。
    pub fn from_byte_width(width: u8) -> Result<Self, Error> {
        match width {
            1 => Ok(Self::OneByte),
            2 => Ok(Self::TwoBytes),
            4 => Ok(Self::FourBytes),
            _ => Err(invalid(
                "NAL length field width must be 1, 2, or 4 bytes (3 is reserved)",
            )),
        }
    }
}

/// Annex B のバイト列を、開始コードを含まない NAL ユニットの列に分ける
///
/// 返す本体には、開始コードの前の `leading_zero_8bits` と、NAL ユニットの後ろの
/// `trailing_zero_8bits` を含めない (ITU-T H.264 Annex B B.1.1、H.265 Annex B の同じ構文)。
///
/// 次はエラーにせず、NAL ユニット 0 個、または該当する NAL ユニットを捨てた列を返す。
///
/// - 4 バイト未満
/// - 開始コードがない
/// - 最初の開始コードより前のバイト (0 以外を含む)
/// - 末尾の 0 を除くと空になる NAL ユニット
pub fn annexb_nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut nals = Vec::new();
    if data.len() < 4 {
        return nals;
    }
    let Some((mut start_code_at, mut start_code_len)) = find_start_code(data, 0) else {
        return nals;
    };
    loop {
        let nal_start = start_code_at + start_code_len;
        let next = find_start_code(data, nal_start);
        let nal_end = next.map(|(position, _)| position).unwrap_or(data.len());
        let mut end = nal_end;
        while end > nal_start && data[end - 1] == 0x00 {
            end -= 1;
        }
        if end > nal_start {
            nals.push(&data[nal_start..end]);
        }
        let Some((next_at, next_len)) = next else {
            break;
        };
        start_code_at = next_at;
        start_code_len = next_len;
    }
    nals
}

/// Annex B を長さ前置形式に変換する
///
/// 分割は [`annexb_nal_units`] と同じ。NAL ユニットが長さフィールドに収まらない場合はエラーにする。
pub fn annexb_to_length_prefixed(data: &[u8], length_size: LengthSize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    for nal in annexb_nal_units(data) {
        if !length_fits(nal.len(), length_size) {
            return Err(invalid("NAL unit is too long for the length field"));
        }
        write_length(nal.len(), length_size, &mut out);
        out.extend_from_slice(nal);
    }
    Ok(out)
}

/// 長さ前置形式を Annex B に変換する
///
/// 各 NAL ユニットの前に 4 バイトの開始コード (`0x00000001`) を付ける。
/// 空の入力は NAL ユニット 0 個として成功する。長さ 0、長さフィールドの途中切れ、
/// 宣言した長さが残りを超える場合はエラーにする。
pub fn length_prefixed_to_annexb(data: &[u8], length_size: LengthSize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut offset = 0;
    let width = length_size.bytes();
    while offset < data.len() {
        let Some(field_end) = offset.checked_add(width) else {
            return Err(invalid("length field exceeds the end of the input"));
        };
        let Some(field) = data.get(offset..field_end) else {
            return Err(invalid("length field exceeds the end of the input"));
        };
        let len = read_length(field);
        offset = field_end;
        if len == 0 {
            return Err(invalid("NAL unit length is 0"));
        }
        let Some(nal_end) = offset.checked_add(len as usize) else {
            return Err(invalid("declared NAL length exceeds the remaining input"));
        };
        let Some(nal) = data.get(offset..nal_end) else {
            return Err(invalid("declared NAL length exceeds the remaining input"));
        };
        offset = nal_end;
        out.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
        out.extend_from_slice(nal);
    }
    Ok(out)
}

/// `from` 以降で最初の開始コードの位置と長さ (3 または 4) を返す
///
/// 4 バイトの開始コードを、3 バイトの開始コードと先行する 0 に分けないよう、4 バイトを先に見る。
fn find_start_code(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut index = from;
    while index + 3 <= data.len() {
        if index + 4 <= data.len() && data[index..index + 4] == [0x00, 0x00, 0x00, 0x01] {
            return Some((index, 4));
        }
        if data[index..index + 3] == [0x00, 0x00, 0x01] {
            return Some((index, 3));
        }
        index += 1;
    }
    None
}

fn length_fits(len: usize, length_size: LengthSize) -> bool {
    match length_size {
        LengthSize::OneByte => len <= usize::from(u8::MAX),
        LengthSize::TwoBytes => len <= usize::from(u16::MAX),
        LengthSize::FourBytes => len <= u32::MAX as usize,
    }
}

fn write_length(len: usize, length_size: LengthSize, out: &mut Vec<u8>) {
    match length_size {
        LengthSize::OneByte => out.push(len as u8),
        LengthSize::TwoBytes => out.extend_from_slice(&(len as u16).to_be_bytes()),
        LengthSize::FourBytes => out.extend_from_slice(&(len as u32).to_be_bytes()),
    }
}

fn read_length(field: &[u8]) -> u32 {
    let mut value = 0u32;
    for &byte in field {
        value = (value << 8) | u32::from(byte);
    }
    value
}
