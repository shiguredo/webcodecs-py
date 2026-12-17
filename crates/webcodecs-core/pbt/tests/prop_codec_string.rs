//! codec_string の PBT
//!
//! パラメーターをサンプリングして codec 文字列を組み立て、パースした結果が元のパラメーターと
//! 一致することを確かめる。文字列の組み立てはテストコードだけに置く。

use std::cell::Cell;

use webcodecs_core::codec_string::{
    Av1CodecParameters, Av1ColorParameters, Av1Tier, AvcCodecParameters, AvcPrefix,
    CodecParameters, HevcCodecParameters, HevcPrefix, HevcTier, Vp9CodecParameters,
    Vp9ColorParameters, parse_codec_string,
};
use webcodecs_core::error::Error;
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

/// VP9 の level として受け付ける値
///
/// VP binding の level の表のうち、level を表さない「Undefined」の 0 を除いた値
const VP9_LEVELS: [u8; 14] = [10, 11, 20, 21, 30, 31, 40, 41, 50, 51, 52, 60, 61, 62];

/// 両端の値を境界値として選ぶ、範囲内の u8
fn sample_u8_in_with_boundaries(
    ctx: &mut noprop::TestCaseContext,
    range: std::ops::RangeInclusive<u8>,
) -> u8 {
    let boundaries = [*range.start(), *range.end()];
    noprop::sample_with_boundaries(ctx, &boundaries, noprop::Ratio::one_nth(4), |ctx| {
        noprop::sample_u8_in(ctx, range.clone())
    })
}

/// 16 進数の文字列を、大文字か小文字のどちらかに無作為に揃える
fn random_case(ctx: &mut noprop::TestCaseContext, hex: String) -> String {
    if noprop::sample_bool(ctx) {
        hex.to_ascii_lowercase()
    } else {
        hex
    }
}

/// AV1 のパラメーターと codec 文字列を作る
///
/// 仕様のとおり、profile / monochrome / videoFullRangeFlag は 1 桁、chromaSubsampling は 3 桁、
/// それ以外は 2 桁の 10 進数で書く。
fn sample_av1(ctx: &mut noprop::TestCaseContext) -> (Av1CodecParameters, String) {
    // 仕様が許す組み合わせだけを作る。組み合わせの規則は src/codec_string.rs の check_av1_constraints と同じで、
    // AV1 の仕様の 5.5.1、5.5.2、6.4.1、6.4.2 から書き起こしたもの
    let profile = noprop::sample_u8_in(ctx, 0..=2);
    let level = sample_u8_in_with_boundaries(ctx, 0..=31);
    // High tier は level が 8 以上の場合だけ書ける
    let tier = if level >= 8 {
        noprop::sample_choice(ctx, &[Av1Tier::Main, Av1Tier::High])
    } else {
        Av1Tier::Main
    };
    // 12 ビットは profile 2 だけで使える
    let bit_depth = if profile == 2 {
        noprop::sample_choice(ctx, &[8u8, 10, 12])
    } else {
        noprop::sample_choice(ctx, &[8u8, 10])
    };
    let tier_text = match tier {
        Av1Tier::Main => "M",
        Av1Tier::High => "H",
    };
    let mut codec = format!("av01.{profile}.{level:02}{tier_text}.{bit_depth:02}");

    // 省略できる 6 項目は、すべて書くかすべて省略する
    let color = noprop::sample_bool(ctx).then(|| {
        // profile 1 はモノクロにできない
        let monochrome = profile != 1 && noprop::sample_bool(ctx);
        // モノクロは 4:2:0 で chroma_sample_position が 0。それ以外は profile とビット深度で間引き方が決まり、
        // chroma_sample_position は 4:2:0 の場合だけ 0 以外にできる
        let (subsampling_x, subsampling_y) = if monochrome {
            (true, true)
        } else {
            match (profile, bit_depth) {
                (0, _) => (true, true),
                (1, _) => (false, false),
                (2, 12) => {
                    noprop::sample_choice(ctx, &[(true, true), (true, false), (false, false)])
                }
                _ => (true, false),
            }
        };
        let chroma_sample_position = if subsampling_x && subsampling_y && !monochrome {
            noprop::sample_u8_in(ctx, 0..=3)
        } else {
            0
        };
        // matrix_coefficients が 0 (Identity) にできるのは、モノクロでない 4:4:4 の場合だけ
        let matrix_coefficients = if !subsampling_x && !subsampling_y {
            sample_u8_in_with_boundaries(ctx, 0..=99)
        } else {
            sample_u8_in_with_boundaries(ctx, 1..=99)
        };
        Av1ColorParameters {
            monochrome,
            subsampling_x,
            subsampling_y,
            chroma_sample_position,
            color_primaries: sample_u8_in_with_boundaries(ctx, 0..=99),
            transfer_characteristics: sample_u8_in_with_boundaries(ctx, 0..=99),
            matrix_coefficients,
            video_full_range_flag: noprop::sample_bool(ctx),
        }
    });
    if let Some(color) = &color {
        codec.push_str(&format!(
            ".{}.{}{}{}.{:02}.{:02}.{:02}.{}",
            u8::from(color.monochrome),
            u8::from(color.subsampling_x),
            u8::from(color.subsampling_y),
            color.chroma_sample_position,
            color.color_primaries,
            color.transfer_characteristics,
            color.matrix_coefficients,
            u8::from(color.video_full_range_flag),
        ));
    }
    (
        Av1CodecParameters {
            profile,
            level,
            tier,
            bit_depth,
            color,
        },
        codec,
    )
}

/// AVC のパラメーターと codec 文字列を作る
fn sample_avc(ctx: &mut noprop::TestCaseContext) -> (AvcCodecParameters, String) {
    let prefix = noprop::sample_choice(ctx, &[AvcPrefix::Avc1, AvcPrefix::Avc3]);
    let profile_idc = sample_u8_in_with_boundaries(ctx, 0..=255);
    let constraint_set_flags = sample_u8_in_with_boundaries(ctx, 0..=255);
    let level_idc = sample_u8_in_with_boundaries(ctx, 0..=255);
    let prefix_text = match prefix {
        AvcPrefix::Avc1 => "avc1",
        AvcPrefix::Avc3 => "avc3",
    };
    let hex = random_case(
        ctx,
        format!("{profile_idc:02X}{constraint_set_flags:02X}{level_idc:02X}"),
    );
    (
        AvcCodecParameters {
            prefix,
            profile_idc,
            constraint_set_flags,
            level_idc,
        },
        format!("{prefix_text}.{hex}"),
    )
}

/// HEVC のパラメーターと codec 文字列を作る
fn sample_hevc(ctx: &mut noprop::TestCaseContext) -> (HevcCodecParameters, String) {
    let prefix = noprop::sample_choice(ctx, &[HevcPrefix::Hvc1, HevcPrefix::Hev1]);
    let prefix_text = match prefix {
        HevcPrefix::Hvc1 => "hvc1",
        HevcPrefix::Hev1 => "hev1",
    };
    // profile_space は 0 なら文字なし、1 / 2 / 3 なら A / B / C
    let general_profile_space = noprop::sample_u8_in(ctx, 0..=3);
    let profile_space_text = match general_profile_space {
        0 => "",
        1 => "A",
        2 => "B",
        _ => "C",
    };
    let general_profile_idc = sample_u8_in_with_boundaries(ctx, 0..=31);
    // 互換フラグの 16 進数は先頭の 0 を省略しても書いてもよい
    let general_profile_compatibility_flags = noprop::sample_with_boundaries(
        ctx,
        &[0u32, u32::MAX],
        noprop::Ratio::one_nth(4),
        noprop::sample_u32,
    );
    let compatibility_text = if noprop::sample_bool(ctx) {
        format!("{general_profile_compatibility_flags:08X}")
    } else {
        format!("{general_profile_compatibility_flags:X}")
    };
    let compatibility_text = random_case(ctx, compatibility_text);
    let general_tier = noprop::sample_choice(ctx, &[HevcTier::Main, HevcTier::High]);
    let tier_text = match general_tier {
        HevcTier::Main => "L",
        HevcTier::High => "H",
    };
    let general_level_idc = sample_u8_in_with_boundaries(ctx, 0..=255);
    let mut codec = format!(
        "{prefix_text}.{profile_space_text}{general_profile_idc}.{compatibility_text}.{tier_text}{general_level_idc}"
    );

    // constraint flags は先頭から 0 から 6 バイトを書き、書かなかったバイトは 0 になる
    let written_bytes =
        noprop::sample_with_boundaries(ctx, &[0usize, 6], noprop::Ratio::one_nth(4), |ctx| {
            noprop::sample_usize_in(ctx, 0..=6)
        });
    let mut general_constraint_indicator_flags = [0u8; 6];
    for flag in general_constraint_indicator_flags
        .iter_mut()
        .take(written_bytes)
    {
        *flag = sample_u8_in_with_boundaries(ctx, 0..=255);
        // 各バイトは 1 桁か 2 桁の 16 進数で書ける
        let byte_text = if noprop::sample_bool(ctx) {
            format!("{flag:02X}")
        } else {
            format!("{flag:X}")
        };
        codec.push('.');
        codec.push_str(&random_case(ctx, byte_text));
    }
    (
        HevcCodecParameters {
            prefix,
            general_profile_space,
            general_profile_idc,
            general_profile_compatibility_flags,
            general_tier,
            general_level_idc,
            general_constraint_indicator_flags,
        },
        codec,
    )
}

/// VP9 のパラメーターと codec 文字列を作る
///
/// 仕様のとおり、すべての項目を 2 桁の 10 進数で書く。
fn sample_vp9(ctx: &mut noprop::TestCaseContext) -> (Vp9CodecParameters, String) {
    // 仕様が許す組み合わせだけを作る。VP Codec Configuration Box の profile の表のとおり、
    // profile 0 と 1 は 8 ビット、2 と 3 は 10 / 12 ビットで、0 と 2 は 4:2:0、1 と 3 は 4:2:2 / 4:4:4
    let profile = noprop::sample_u8_in(ctx, 0..=3);
    let level = noprop::sample_choice(ctx, &VP9_LEVELS);
    let bit_depth = if profile <= 1 {
        8
    } else {
        noprop::sample_choice(ctx, &[10u8, 12])
    };
    let mut codec = format!("vp09.{profile:02}.{level:02}.{bit_depth:02}");

    // 省略できる 5 項目は、すべて書くかすべて省略する
    let color = noprop::sample_bool(ctx).then(|| {
        let chroma_subsampling = if profile == 0 || profile == 2 {
            noprop::sample_u8_in(ctx, 0..=1)
        } else {
            noprop::sample_u8_in(ctx, 2..=3)
        };
        // matrixCoefficients が 0 (RGB) にできるのは chromaSubsampling が 3 (4:4:4) の場合だけ
        let matrix_coefficients = if chroma_subsampling == 3 {
            sample_u8_in_with_boundaries(ctx, 0..=99)
        } else {
            sample_u8_in_with_boundaries(ctx, 1..=99)
        };
        Vp9ColorParameters {
            chroma_subsampling,
            color_primaries: sample_u8_in_with_boundaries(ctx, 0..=99),
            transfer_characteristics: sample_u8_in_with_boundaries(ctx, 0..=99),
            matrix_coefficients,
            video_full_range_flag: noprop::sample_bool(ctx),
        }
    });
    if let Some(color) = &color {
        codec.push_str(&format!(
            ".{:02}.{:02}.{:02}.{:02}.{:02}",
            color.chroma_subsampling,
            color.color_primaries,
            color.transfer_characteristics,
            color.matrix_coefficients,
            u8::from(color.video_full_range_flag),
        ));
    }
    (
        Vp9CodecParameters {
            profile,
            level,
            bit_depth,
            color,
        },
        codec,
    )
}

/// コーデックの名前 ([`sample_codec_of`] に渡す番号の順)
const CODEC_NAMES: [&str; 5] = ["AV1", "AVC", "HEVC", "VP9", "VP8"];

/// 番号 `kind` のコーデックのパラメーターと codec 文字列を作る
///
/// 番号は [`CODEC_NAMES`] の順で、4 は VP8 になる。
fn sample_codec_of(ctx: &mut noprop::TestCaseContext, kind: usize) -> (CodecParameters, String) {
    match kind {
        0 => {
            let (parameters, codec) = sample_av1(ctx);
            (CodecParameters::Av1(parameters), codec)
        }
        1 => {
            let (parameters, codec) = sample_avc(ctx);
            (CodecParameters::Avc(parameters), codec)
        }
        2 => {
            let (parameters, codec) = sample_hevc(ctx);
            (CodecParameters::Hevc(parameters), codec)
        }
        3 => {
            let (parameters, codec) = sample_vp9(ctx);
            (CodecParameters::Vp9(parameters), codec)
        }
        _ => (CodecParameters::Vp8, "vp8".to_owned()),
    }
}

#[test]
fn parse_built_codec_string() -> noprop::TestResult {
    // サンプリングしたパラメーターから組み立てた codec 文字列をパースすると、元のパラメーターになる
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 各コーデックは p ≥ 1/9。AV1 / VP9 の省略できる項目を書くケースは p = 2/9 × 1/2 = 1/9
    let kind_cases = CODEC_NAMES.map(|_| Cell::new(0usize));
    let av1_with_color = Cell::new(0usize);
    let vp9_with_color = Cell::new(0usize);
    // AV1 のモノクロは、省略できる項目を書く 1/9 と profile 1 以外の 2/3 とモノクロの 1/2 で p = 1/27
    let av1_monochrome = Cell::new(0usize);
    // AV1 の matrix_coefficients が 0 になるのは、省略できる項目を書く 1/9 と、モノクロでない 4:4:4
    // (profile 1 の 1/3 と、profile 2 で 12 ビット、モノクロでない、4:4:4 を選ぶ 1/3 × 1/3 × 1/2 × 1/3 で約 0.35) と、
    // 0 を選ぶ (境界値の 1/4 × 1/2 と、それ以外の 3/4 × 1/100 で約 0.13) 場合で、p ≈ 1/193
    let av1_identity = Cell::new(0usize);
    // AV1 の High tier は、level が 8 以上 (境界値の 31 の 1/8 と、それ以外の 3/4 × 24/32 で約 0.69) で High を
    // 選ぶ 1/2 から p ≈ 2/9 × 0.34 ≈ 1/13
    let av1_high_tier = Cell::new(0usize);
    // AV1 の 12 ビットは profile 2 の 1/3 で 12 を選ぶ 1/3 から p = 2/9 × 1/9 = 2/81
    let av1_twelve_bit = Cell::new(0usize);
    // VP9 の 4:4:4 は、省略できる項目を書く 1/9 と profile 1 / 3 の 1/2 と 03 を選ぶ 1/2 から p = 1/36
    let vp9_full_chroma = Cell::new(0usize);
    // HEVC の constraint flags を 6 バイト書くケースは、境界値として 1/4 × 1/2 = 1/8、それ以外で
    // 3/4 × 1/7 の確率で 6 を選ぶため、2/9 × (1/8 + 3/28) で約 1/20 の確率で出る
    let hevc_with_all_constraint_bytes = Cell::new(0usize);
    // 最も小さい p ≈ 1/193 でも、4096 ケースで 1 度も選ばれない確率は (192/193)^4096 ≈ 5.8e-10 で無視できる
    let mut runner = noprop::Runner::new(seed);
    runner.run(4096, |ctx| {
        // AV1 / AVC / HEVC / VP9 を重み 2、文字列が 1 通りしかない VP8 を重み 1 で選ぶ
        let kind = noprop::sample_weighted_index(ctx, &[2, 2, 2, 2, 1]);
        let (expected, codec) = sample_codec_of(ctx, kind);
        assert_eq!(parse_codec_string(&codec)?, expected, "{codec}");

        let gates = [
            (true, &kind_cases[kind]),
            (
                matches!(expected, CodecParameters::Av1(parameters) if parameters.color.is_some()),
                &av1_with_color,
            ),
            (
                matches!(expected, CodecParameters::Vp9(parameters) if parameters.color.is_some()),
                &vp9_with_color,
            ),
            (
                matches!(expected, CodecParameters::Av1(Av1CodecParameters { color: Some(color), .. }) if color.monochrome),
                &av1_monochrome,
            ),
            (
                matches!(expected, CodecParameters::Av1(Av1CodecParameters { color: Some(color), .. }) if color.matrix_coefficients == 0),
                &av1_identity,
            ),
            (
                matches!(expected, CodecParameters::Av1(parameters) if parameters.tier == Av1Tier::High),
                &av1_high_tier,
            ),
            (
                matches!(expected, CodecParameters::Av1(parameters) if parameters.bit_depth == 12),
                &av1_twelve_bit,
            ),
            (
                matches!(expected, CodecParameters::Vp9(Vp9CodecParameters { color: Some(color), .. }) if color.chroma_subsampling == 3),
                &vp9_full_chroma,
            ),
            // constraint flags を 6 バイト書いた文字列は、接頭辞を含めて 10 要素になる
            (
                matches!(expected, CodecParameters::Hevc(_)) && codec.split('.').count() == 10,
                &hevc_with_all_constraint_bytes,
            ),
        ];
        for (reached, cases) in gates {
            if reached {
                cases.set(cases.get() + 1);
            }
        }
        Ok(())
    })?;
    let mut gates: Vec<(&Cell<usize>, &str)> = kind_cases.iter().zip(CODEC_NAMES).collect();
    gates.extend([
        (&av1_with_color, "AV1 の省略できる項目を書いた文字列"),
        (&vp9_with_color, "VP9 の省略できる項目を書いた文字列"),
        (&av1_monochrome, "AV1 のモノクロ"),
        (&av1_identity, "AV1 の matrix_coefficients が 0"),
        (&av1_high_tier, "AV1 の High tier"),
        (&av1_twelve_bit, "AV1 の 12 ビット"),
        (&vp9_full_chroma, "VP9 の 4:4:4"),
        (
            &hevc_with_all_constraint_bytes,
            "HEVC の constraint flags を 6 バイト書いた文字列",
        ),
    ]);
    assert_gates(&gates, &runner);
    Ok(())
}

#[test]
fn character_outside_the_format_is_not_supported() -> noprop::TestResult {
    // 有効な codec 文字列の接頭辞より後の 1 文字を、そのコーデックの書式に現れない文字に置き換えると
    // NotSupported になる。どの書式にも現れる文字は 10 進数の数字、'.'、tier の 'L' / 'H' / 'M' と、
    // AVC / HEVC の 16 進数の英字だけ。AV1 と VP9 は接頭辞より後に 16 進数の英字が現れないため、
    // 10 進数の項目に 16 進数の英字が入った場合も置き換える文字に含める
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // VP8 は接頭辞より後がないため除く。AV1 / AVC / HEVC / VP9 はそれぞれ p = 1/4 で、
    // 1024 ケースで 1 度も選ばれない確率は (3/4)^1024 で無視できる
    let kind_cases = [(); 4].map(|_| Cell::new(0usize));
    // AV1 か VP9 (p = 1/2) で 16 進数の英字に置き換える (p = 12/28) のは p ≈ 0.21 で、
    // 1024 ケースで 1 度も到達しない確率は (1 - 0.21)^1024 で無視できる
    let hex_letter_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(1024, |ctx| {
        let kind = noprop::sample_usize_in(ctx, 0..=3);
        let (_, codec) = sample_codec_of(ctx, kind);
        // 接頭辞は 4 文字と '.' の 5 文字
        let chars: Vec<char> = codec.chars().collect();
        let index = noprop::sample_usize_in(ctx, 5..=chars.len() - 1);
        const OUTSIDE_EVERY_FORMAT: [char; 16] = [
            'G', 'g', 'h', 'l', 'm', 'x', 'Z', ' ', '+', '-', '_', ',', '\0', 'あ', '０', 'Ｍ',
        ];
        const HEX_LETTERS: [char; 12] =
            ['A', 'B', 'C', 'D', 'E', 'F', 'a', 'b', 'c', 'd', 'e', 'f'];
        // AV1 は 0、VP9 は 3 番目のコーデック
        let decimal_only = kind == 0 || kind == 3;
        let replacement = if decimal_only {
            let candidates: Vec<char> = OUTSIDE_EVERY_FORMAT
                .into_iter()
                .chain(HEX_LETTERS)
                .collect();
            noprop::sample_choice(ctx, &candidates)
        } else {
            noprop::sample_choice(ctx, &OUTSIDE_EVERY_FORMAT)
        };
        let mut mutated = chars;
        mutated[index] = replacement;
        let mutated: String = mutated.into_iter().collect();
        match parse_codec_string(&mutated) {
            Err(Error::NotSupported(_)) => {}
            other => panic!("{mutated:?} は NotSupported になるはずが {other:?} だった"),
        }

        kind_cases[kind].set(kind_cases[kind].get() + 1);
        if HEX_LETTERS.contains(&replacement) {
            hex_letter_cases.set(hex_letter_cases.get() + 1);
        }
        Ok(())
    })?;
    let mut gates: Vec<(&Cell<usize>, &str)> = kind_cases.iter().zip(CODEC_NAMES).collect();
    gates.push((
        &hex_letter_cases,
        "AV1 / VP9 の 10 進数の項目を 16 進数の英字に置き換えた文字列",
    ));
    assert_gates(&gates, &runner);
    Ok(())
}
