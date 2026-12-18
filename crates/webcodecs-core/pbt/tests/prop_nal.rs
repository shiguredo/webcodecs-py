//! Annex B と長さ前置形式の PBT
//!
//! サンプリングした NAL ユニットの列を開始コードでつなぎ、分割と相互変換で元の列に戻ることを確かめる。

use std::cell::Cell;

use webcodecs_core::nal::{
    LengthSize, annexb_nal_units, annexb_to_length_prefixed, length_prefixed_to_annexb,
};
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

fn sample_nal(ctx: &mut noprop::TestCaseContext) -> Vec<u8> {
    let len = noprop::sample_usize_in(ctx, 1..=16);
    let mut nal = Vec::new();
    let mut previous = [0xFFu8, 0xFF];
    for index in 0..len {
        let mut byte = noprop::sample_u8(ctx);
        // バイト境界の 0x000000 / 0x000001 / 0x000002 は開始コードや防止バイトになるので避ける
        if previous[0] == 0 && previous[1] == 0 && byte <= 2 {
            byte = noprop::sample_u8_in(ctx, 3..=255);
        }
        if index + 1 == len && byte == 0 {
            byte = noprop::sample_u8_in(ctx, 1..=255);
            if previous[0] == 0 && previous[1] == 0 && byte <= 2 {
                byte = 3;
            }
        }
        nal.push(byte);
        previous = [previous[1], byte];
    }
    nal
}

#[test]
fn annexb_and_length_prefixed_roundtrip() -> noprop::TestResult {
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    let three_byte = Cell::new(0usize);
    let four_byte = Cell::new(0usize);
    let prefix = Cell::new(0usize);
    let padding = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let count = noprop::sample_usize_in(ctx, 1..=4);
        let nals: Vec<Vec<u8>> = (0..count).map(|_| sample_nal(ctx)).collect();
        let mut stream = Vec::new();
        if noprop::sample_bool(ctx) {
            // 最初の開始コードより前の 0 以外のバイトは読み飛ばされる
            stream.push(noprop::sample_u8_in(ctx, 0x80..=0xFF));
            prefix.set(prefix.get() + 1);
        }
        let mut saw_three = false;
        let mut saw_four = false;
        let mut saw_padding = false;
        for nal in &nals {
            let zeros = noprop::sample_usize_in(ctx, 0..=3);
            stream.extend(std::iter::repeat_n(0x00, zeros));
            if zeros > 0 {
                saw_padding = true;
            }
            if noprop::sample_bool(ctx) {
                stream.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
                saw_four = true;
            } else {
                stream.extend_from_slice(&[0x00, 0x00, 0x01]);
                saw_three = true;
            }
            stream.extend_from_slice(nal);
        }
        let split = annexb_nal_units(&stream);
        assert_eq!(
            split,
            nals.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            "開始コードでつないだ列が分割で戻る"
        );
        for length_size in [
            LengthSize::OneByte,
            LengthSize::TwoBytes,
            LengthSize::FourBytes,
        ] {
            let prefixed =
                annexb_to_length_prefixed(&stream, length_size).expect("長さ前置へ変換できる");
            let back = length_prefixed_to_annexb(&prefixed, length_size).expect("Annex B へ戻せる");
            assert_eq!(
                annexb_nal_units(&back),
                split,
                "長さ前置を経由しても NAL ユニットの列は戻る"
            );
        }
        if saw_three {
            three_byte.set(three_byte.get() + 1);
        }
        if saw_four {
            four_byte.set(four_byte.get() + 1);
        }
        if saw_padding {
            padding.set(padding.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&three_byte, "3 バイトの開始コード"),
            (&four_byte, "4 バイトの開始コード"),
            (&prefix, "最初の開始コードより前のバイト"),
            (&padding, "開始コードの前の 0"),
        ],
        &runner,
    );
    Ok(())
}
