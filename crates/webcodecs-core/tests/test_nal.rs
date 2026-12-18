//! nal の単体テスト
//!
//! 分割の端と、長さフィールドに収まらない変換を確かめる。

use webcodecs_core::error::Error;
use webcodecs_core::nal::{
    LengthSize, annexb_nal_units, annexb_to_length_prefixed, length_prefixed_to_annexb,
};

#[test]
fn length_size_rejects_the_reserved_width() {
    assert!(
        LengthSize::from_length_size_minus_one(2).is_err(),
        "予約値 2"
    );
    assert!(LengthSize::from_byte_width(3).is_err(), "幅 3");
    assert_eq!(
        LengthSize::from_byte_width(4).expect("幅 4 は有効"),
        LengthSize::FourBytes,
        "幅 4 バイト"
    );
    assert_eq!(
        LengthSize::FourBytes.length_size_minus_one(),
        3,
        "長さフィールドの幅から 1 を引いた値"
    );
}

#[test]
fn empty_conversion_has_no_nal_units() {
    let bytes = annexb_to_length_prefixed(&[], LengthSize::FourBytes).expect("空の Annex B");
    assert!(bytes.is_empty(), "出力も空");
    let bytes = length_prefixed_to_annexb(&[], LengthSize::OneByte).expect("空の長さ前置");
    assert!(bytes.is_empty(), "出力も空");
}

#[test]
fn nal_longer_than_the_length_field_is_an_error() {
    let annexb = vec![0x00, 0x00, 0x00, 0x01];
    let mut annexb = annexb;
    annexb.extend(std::iter::repeat_n(0x01, 256));
    let error = annexb_to_length_prefixed(&annexb, LengthSize::OneByte)
        .expect_err("256 バイトは 1 バイト長に入らない");
    assert!(
        matches!(error, Error::InvalidArgument(_)),
        "引数エラー: {error}"
    );
}

#[test]
fn zero_length_and_truncated_length_are_errors() {
    assert!(
        length_prefixed_to_annexb(&[0x00], LengthSize::OneByte).is_err(),
        "長さ 0"
    );
    assert!(
        length_prefixed_to_annexb(&[0x00, 0x05], LengthSize::FourBytes).is_err(),
        "長さフィールドの途中切れ"
    );
    assert!(
        length_prefixed_to_annexb(&[0x00, 0x02, 0x01], LengthSize::TwoBytes).is_err(),
        "宣言した長さが残りを超える"
    );
}

#[test]
fn three_and_four_byte_start_codes_roundtrip_as_nal_units() {
    let nals = annexb_nal_units(&[0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x00, 0x01, 0x68, 0x01]);
    assert_eq!(
        nals,
        vec![&[0x67, 0x42][..], &[0x68, 0x01][..]],
        "3 バイト開始コード"
    );
    let prefixed = annexb_to_length_prefixed(
        &[0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x00, 0x01, 0x68, 0x01],
        LengthSize::TwoBytes,
    )
    .expect("長さ前置へ");
    let back = length_prefixed_to_annexb(&prefixed, LengthSize::TwoBytes).expect("Annex B へ戻す");
    assert_eq!(
        annexb_nal_units(&back),
        vec![&[0x67, 0x42][..], &[0x68, 0x01][..]],
        "NAL ユニットの列が戻る"
    );
}
