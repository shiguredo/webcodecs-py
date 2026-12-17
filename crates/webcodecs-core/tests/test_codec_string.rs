//! codec_string の単体テスト
//!
//! 組み立てた文字列のパースは PBT で検証する。PBT は組み立てとパースが同じ読み違いをしていると
//! 検出できないため、ここでは仕様書や既存のテストにある具体的な文字列で各項目の意味を固定し、
//! あわせて書式の誤りがエラーになる経路を検証する。

use webcodecs_core::codec_string::{
    Av1CodecParameters, Av1ColorParameters, Av1Tier, AvcCodecParameters, AvcPrefix,
    CodecParameters, HevcCodecParameters, HevcPrefix, HevcTier, Vp9CodecParameters,
    Vp9ColorParameters, parse_codec_string,
};
use webcodecs_core::error::Error;

/// パースに失敗し、NotSupported を返すことを確かめる
fn assert_not_supported(codec: &str) {
    match parse_codec_string(codec) {
        Err(Error::NotSupported(_)) => {}
        other => panic!("{codec} は NotSupported になるはずが {other:?} だった"),
    }
}

#[test]
fn av1_examples() {
    // Profile 0 (Main)、Level 3.0 (seq_level_idx 4)、Main tier、8 ビット
    assert_eq!(
        parse_codec_string("av01.0.04M.08").expect("パースが成功すること"),
        CodecParameters::Av1(Av1CodecParameters {
            profile: 0,
            level: 4,
            tier: Av1Tier::Main,
            bit_depth: 8,
            color: None,
        })
    );
    // AV1 Codec ISO Media File Format Binding の 5 節の例にある、省略できる項目をすべて含む文字列
    // CCC の 112 は subsampling_x = 1、subsampling_y = 1、chroma_sample_position = 2
    assert_eq!(
        parse_codec_string("av01.0.04M.10.0.112.09.16.09.0").expect("パースが成功すること"),
        CodecParameters::Av1(Av1CodecParameters {
            profile: 0,
            level: 4,
            tier: Av1Tier::Main,
            bit_depth: 10,
            color: Some(Av1ColorParameters {
                monochrome: false,
                subsampling_x: true,
                subsampling_y: true,
                chroma_sample_position: 2,
                color_primaries: 9,
                transfer_characteristics: 16,
                matrix_coefficients: 9,
                video_full_range_flag: false,
            }),
        })
    );
    // Professional profile、High tier、12 ビット、4:4:4 (CCC が 000) の sRGB (cp 01、tc 13、mc 00)、フルレンジ
    assert_eq!(
        parse_codec_string("av01.2.13H.12.0.000.01.13.00.1").expect("パースが成功すること"),
        CodecParameters::Av1(Av1CodecParameters {
            profile: 2,
            level: 13,
            tier: Av1Tier::High,
            bit_depth: 12,
            color: Some(Av1ColorParameters {
                monochrome: false,
                subsampling_x: false,
                subsampling_y: false,
                chroma_sample_position: 0,
                color_primaries: 1,
                transfer_characteristics: 13,
                matrix_coefficients: 0,
                video_full_range_flag: true,
            }),
        })
    );
    // モノクロは CCC が 110 になる
    assert_eq!(
        parse_codec_string("av01.0.04M.08.1.110.01.01.01.0").expect("パースが成功すること"),
        CodecParameters::Av1(Av1CodecParameters {
            profile: 0,
            level: 4,
            tier: Av1Tier::Main,
            bit_depth: 8,
            color: Some(Av1ColorParameters {
                monochrome: true,
                subsampling_x: true,
                subsampling_y: true,
                chroma_sample_position: 0,
                color_primaries: 1,
                transfer_characteristics: 1,
                matrix_coefficients: 1,
                video_full_range_flag: false,
            }),
        })
    );
}

#[test]
fn avc_examples() {
    // RFC 6381 の 3.3 節のとおり、PP / CC / LL は profile_idc、constraint_set フラグ、level_idc の 16 進数
    // 大文字と小文字のどちらも読む
    assert_eq!(
        parse_codec_string("avc1.42E01E").expect("パースが成功すること"),
        CodecParameters::Avc(AvcCodecParameters {
            prefix: AvcPrefix::Avc1,
            profile_idc: 0x42,
            constraint_set_flags: 0xE0,
            level_idc: 0x1E,
        })
    );
    assert_eq!(
        parse_codec_string("avc3.64001f").expect("パースが成功すること"),
        CodecParameters::Avc(AvcCodecParameters {
            prefix: AvcPrefix::Avc3,
            profile_idc: 0x64,
            constraint_set_flags: 0x00,
            level_idc: 0x1F,
        })
    );
}

#[test]
fn hevc_examples() {
    // Python のテスト (tests/test_nvidia_video_codec.py など) で使っている文字列:
    // Main profile、互換フラグ 0x6、Main tier、Level 3.1 (93)、
    // constraint flags の 1 バイト目が 0xB0 で残りは省略
    assert_eq!(
        parse_codec_string("hvc1.1.6.L93.B0").expect("パースが成功すること"),
        CodecParameters::Hevc(HevcCodecParameters {
            prefix: HevcPrefix::Hvc1,
            general_profile_space: 0,
            general_profile_idc: 1,
            general_profile_compatibility_flags: 0x6,
            general_tier: HevcTier::Main,
            general_level_idc: 93,
            general_constraint_indicator_flags: [0xB0, 0, 0, 0, 0, 0],
        })
    );
    // profile_idc と level_idc は桁数を定めない 10 進数のため、先頭の 0 も読む
    assert_eq!(
        parse_codec_string("hvc1.01.6.L093").expect("パースが成功すること"),
        parse_codec_string("hvc1.1.6.L93").expect("パースが成功すること")
    );
    // profile_space の文字 (A は 1)、High tier、constraint flags の省略
    assert_eq!(
        parse_codec_string("hev1.A4.10.H120").expect("パースが成功すること"),
        CodecParameters::Hevc(HevcCodecParameters {
            prefix: HevcPrefix::Hev1,
            general_profile_space: 1,
            general_profile_idc: 4,
            general_profile_compatibility_flags: 0x10,
            general_tier: HevcTier::High,
            general_level_idc: 120,
            general_constraint_indicator_flags: [0; 6],
        })
    );
    // profile_space の C は 3。互換フラグは 8 桁、constraint flags は 6 バイトまで書ける
    assert_eq!(
        parse_codec_string("hvc1.C31.ffffffff.L255.1.23.45.67.89.AB")
            .expect("パースが成功すること"),
        CodecParameters::Hevc(HevcCodecParameters {
            prefix: HevcPrefix::Hvc1,
            general_profile_space: 3,
            general_profile_idc: 31,
            general_profile_compatibility_flags: 0xFFFF_FFFF,
            general_tier: HevcTier::Main,
            general_level_idc: 255,
            general_constraint_indicator_flags: [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB],
        })
    );
}

#[test]
fn vp8_and_vp9_examples() {
    assert_eq!(
        parse_codec_string("vp8").expect("パースが成功すること"),
        CodecParameters::Vp8
    );
    // Profile 0、Level 1 (10)、8 ビット
    assert_eq!(
        parse_codec_string("vp09.00.10.08").expect("パースが成功すること"),
        CodecParameters::Vp9(Vp9CodecParameters {
            profile: 0,
            level: 10,
            bit_depth: 8,
            color: None,
        })
    );
    // VP Codec ISO Media File Format Binding の Codecs Parameter String の例にある、省略できる項目をすべて含む文字列。
    // 4:2:0 colocated (01)、BT.2020 の色域 (09)、SMPTE ST 2084 の伝達特性 (16)、BT.2020 NCL の行列係数 (09)、フルレンジ
    assert_eq!(
        parse_codec_string("vp09.02.10.10.01.09.16.09.01").expect("パースが成功すること"),
        CodecParameters::Vp9(Vp9CodecParameters {
            profile: 2,
            level: 10,
            bit_depth: 10,
            color: Some(Vp9ColorParameters {
                chroma_subsampling: 1,
                color_primaries: 9,
                transfer_characteristics: 16,
                matrix_coefficients: 9,
                video_full_range_flag: true,
            }),
        })
    );
    // matrixCoefficients が 0 (RGB) の場合は 4:4:4 (03) にする
    assert_eq!(
        parse_codec_string("vp09.03.62.12.03.01.13.00.01").expect("パースが成功すること"),
        CodecParameters::Vp9(Vp9CodecParameters {
            profile: 3,
            level: 62,
            bit_depth: 12,
            color: Some(Vp9ColorParameters {
                chroma_subsampling: 3,
                color_primaries: 1,
                transfer_characteristics: 13,
                matrix_coefficients: 0,
                video_full_range_flag: true,
            }),
        })
    );
}

#[test]
fn av1_format_errors() {
    // AV1 Codec ISO Media File Format Binding の 5 節の書式 (各項目の桁数、文字、要素の数) に合わない文字列と、
    // 各項目の値の範囲の外にある文字列は NotSupported になる。
    // 範囲の検査だけで拒否されることを確かめるため、範囲外の値以外は profile との組み合わせが許される値にする
    for codec in [
        // profile は 1 桁で 2 まで
        "av01.3.04M.08",
        "av01.9.04M.08",
        "av01.00.04M.08",
        // level は 2 桁で 31 まで。先頭の 0 は省略できない
        "av01.0.32M.08",
        "av01.0.4M.08",
        "av01.0.004M.08",
        // tier は M か H
        "av01.0.04X.08",
        "av01.0.04m.08",
        "av01.0.04.08",
        "av01.0.04MM.08",
        // bit depth は 2 桁で 08 / 10 / 12
        "av01.0.04M.09",
        "av01.2.04M.11",
        "av01.0.04M.16",
        "av01.0.04M.8",
        "av01.0.04M.008",
        // 必須の項目が足りない
        "av01.0.04M",
        // 省略できる項目は、すべて書くかすべて省略する
        "av01.0.04M.08.0",
        "av01.0.04M.08.0.112.09.16.09",
        // 定義されていない要素がある
        "av01.0.04M.08.0.112.09.16.09.0.0",
        // monochrome と videoFullRangeFlag は 0 か 1。モノクロの CCC は 110
        "av01.0.04M.08.2.110.01.01.01.0",
        "av01.0.04M.08.0.112.09.16.09.2",
        // CCC は 3 桁で、1 桁目と 2 桁目は 0 か 1、3 桁目は 3 まで。
        // profile 1 は 4:4:4 (CCC 000) だけを許すため、1 桁目と 2 桁目の範囲外は profile 1 で確かめる
        "av01.1.04M.08.0.200.01.01.01.0",
        "av01.1.04M.08.0.020.01.01.01.0",
        "av01.0.04M.08.0.114.09.16.09.0",
        "av01.0.04M.08.0.12.09.16.09.0",
        // cp / tc / mc は 2 桁
        "av01.0.04M.08.0.112.9.16.09.0",
        "av01.0.04M.08.0.112.09.160.09.0",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn av1_constraint_errors() {
    // AV1 の仕様の 5.5.1、5.5.2、6.4.1、6.4.2 が許さない値の組み合わせは NotSupported になる
    for codec in [
        // 12 ビットは profile 2 だけ
        "av01.0.04M.12",
        "av01.1.04M.12",
        // High tier は level 08 以上だけ
        "av01.0.00H.08",
        "av01.0.07H.08",
        // profile 1 はモノクロにできない
        "av01.1.04M.08.1.110.01.01.01.0",
        // モノクロの CCC は 110
        "av01.0.04M.08.1.111.01.01.01.0",
        "av01.2.04M.12.1.000.01.01.01.0",
        // profile 0 は 4:2:0 (11x)
        "av01.0.04M.08.0.100.01.01.01.0",
        "av01.0.04M.08.0.000.01.01.01.0",
        // profile 1 は 4:4:4 (000)
        "av01.1.04M.08.0.110.01.01.01.0",
        "av01.1.04M.08.0.001.01.01.01.0",
        // profile 2 の 8 / 10 ビットは 4:2:2 (100)。chroma_sample_position (3 桁目) は 0 だけ
        "av01.2.04M.10.0.110.01.01.01.0",
        "av01.2.04M.08.0.000.01.01.01.0",
        "av01.2.04M.10.0.101.09.16.09.0",
        "av01.2.04M.08.0.103.09.16.09.0",
        // profile 2 の 12 ビットは 11x / 100 / 000 で、chroma_sample_position は 4:2:0 の場合だけ 0 以外にできる
        "av01.2.04M.12.0.101.09.16.09.0",
        "av01.2.04M.12.0.001.09.16.09.0",
        "av01.2.04M.12.0.010.09.16.09.0",
        // matrix_coefficients が 00 (Identity) の場合は、モノクロでない 4:4:4 (000) だけ
        "av01.0.04M.08.0.110.01.13.00.0",
        "av01.2.04M.12.0.110.01.13.00.1",
        "av01.2.04M.12.1.110.01.13.00.1",
    ] {
        assert_not_supported(codec);
    }

    // 仕様の表から書き起こした、許される組み合わせの境界
    for codec in [
        "av01.0.08H.08",
        "av01.2.31H.12",
        "av01.1.04M.10.0.000.01.13.00.1",
        "av01.2.04M.10.0.100.09.16.09.0",
        "av01.2.04M.12.0.113.09.16.09.0",
        "av01.2.04M.12.0.100.09.16.09.0",
        "av01.2.04M.12.1.110.09.16.09.0",
    ] {
        assert!(parse_codec_string(codec).is_ok(), "{codec} のパース");
    }
}

#[test]
fn avc_format_errors() {
    // RFC 6381 の 3.4 節の avcoti はちょうど 6 桁の 16 進数
    for codec in [
        "avc1.42",
        "avc1.42E01E0",
        "avc1.42E01G",
        "avc3.",
        "avc1.0x42E0",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn hevc_format_errors() {
    // ISO/IEC 14496-15 の Annex E.3 の書式に合わない文字列と、値の範囲の外にある文字列は NotSupported になる
    for codec in [
        // 必須の項目が足りない、または空
        "hvc1.1.6",
        "hvc1...",
        "hvc1.1.6.",
        "hvc1..6.L93",
        "hvc1.1..L93",
        // profile_space の文字は A / B / C で、その後に 10 進数の profile_idc が続く
        "hvc1.D1.6.L93",
        "hvc1.A.6.L93",
        "hvc1.a1.6.L93",
        // profile_idc は 31 まで
        "hvc1.32.6.L93",
        // 互換フラグは 8 桁までの 16 進数
        "hvc1.1.123456789.L93",
        "hvc1.1.6G.L93",
        // tier は L か H で、その後に 10 進数の level_idc が続く
        "hvc1.1.6.93",
        "hvc1.1.6.M93",
        "hvc1.1.6.l93",
        "hvc1.1.6.h93",
        "hvc1.1.6.L",
        "hvc1.1.6.LA",
        // constraint flags の各バイトは 2 桁までの 16 進数で、6 バイトまで。
        // 0B0 は値が 0xFF 以下でも 3 桁あるためエラーになる
        "hvc1.1.6.L93.0B0",
        "hvc1.1.6.L93.",
        "hvc1.1.6.L93.0.0.0.0.0.0.0",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn vp9_format_errors() {
    // VP Codec ISO Media File Format Binding の Codecs Parameter String の書式に合わない文字列と、
    // 各項目の値の範囲の外にある文字列は NotSupported になる。
    // 範囲の検査だけで拒否されることを確かめるため、範囲外の値以外は profile との組み合わせが許される値にする
    for codec in [
        // profile は 2 桁で 3 まで
        "vp09.04.10.10",
        "vp09.0.10.08",
        // level は仕様の表にある値だけ
        "vp09.00.12.08",
        "vp09.00.63.08",
        "vp09.00.1.08",
        // 表の「Undefined」の 0 は level を表さず、7.4 が求める level の曖昧でなさを満たさない
        "vp09.00.00.08",
        // bit depth は 2 桁で 08 / 10 / 12
        "vp09.02.10.11",
        "vp09.00.10.8",
        // 必須の項目が足りない
        "vp09.00.10",
        // 省略できる項目は、すべて書くかすべて省略する
        "vp09.00.10.08.01",
        "vp09.00.10.08.01.01.01.01",
        // 定義されていない要素がある
        "vp09.00.10.08.01.01.01.01.00.00",
        // chromaSubsampling の 04 から 07 は予約済み
        "vp09.01.10.08.04.01.01.01.00",
        "vp09.03.10.10.07.01.01.01.00",
        // videoFullRangeFlag は 00 か 01
        "vp09.00.10.08.01.01.01.01.02",
        // cp / tc / mc は 2 桁
        "vp09.00.10.08.01.1.01.01.00",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn vp9_constraint_errors() {
    // VP Codec Configuration Box の profile の表が許さない値の組み合わせは NotSupported になる
    for codec in [
        // profile 00 と 01 は 8 ビット、02 と 03 は 10 / 12 ビット
        "vp09.00.10.10",
        "vp09.01.10.12",
        "vp09.02.10.08",
        "vp09.03.10.08",
        // profile 00 と 02 は 4:2:0 (00 / 01)、01 と 03 は 4:2:2 / 4:4:4 (02 / 03)
        "vp09.00.10.08.02.01.01.01.00",
        "vp09.00.10.08.03.01.13.00.01",
        "vp09.02.10.10.03.01.01.01.00",
        "vp09.01.10.08.01.01.01.01.00",
        "vp09.03.10.10.00.01.01.01.00",
        // matrixCoefficients が 00 (RGB) の場合は chromaSubsampling が 03 でなければならない
        "vp09.00.10.08.01.01.01.00.00",
        "vp09.01.10.08.02.01.13.00.01",
    ] {
        assert_not_supported(codec);
    }

    // 仕様の表から書き起こした、許される組み合わせの境界
    for codec in [
        "vp09.01.10.08.02.01.01.01.00",
        "vp09.01.10.08.03.01.13.00.01",
        "vp09.02.10.12.00.01.01.01.00",
        "vp09.03.10.12.02.01.01.01.00",
    ] {
        assert!(parse_codec_string(codec).is_ok(), "{codec} のパース");
    }
}

#[test]
fn error_messages() {
    // メッセージは "Invalid" と項目の名前で始まり、文字列に書かれた要素を示す。
    // 値の範囲の誤りを組み合わせの誤りより先に検出するため、両方を含む文字列は範囲の誤りを報告する
    for (codec, expected) in [
        ("av01.0.04M.16", "Invalid AV1 bit depth: 16"),
        ("av01.0.07H.16", "Invalid AV1 bit depth: 16"),
        (
            "vp09.00.10.08.01.01.01.00.02",
            "Invalid VP9 video full range flag: 02",
        ),
        // HEVC の profile と level は、profile_space や tier の文字を含む要素全体を示す
        ("hvc1.A.6.L93", "Invalid HEVC profile: A"),
        ("hvc1.A32.6.L93", "Invalid HEVC profile: A32"),
        ("hvc1.1.6.L", "Invalid HEVC level: L"),
        ("av01.0.04M.12", "Invalid AV1 bit depth for profile 0: 12"),
        ("av01.0.07H.08", "Invalid AV1 tier for level 07: H"),
        (
            "av01.0.04M.08.0.100.01.01.01.0",
            "Invalid AV1 chroma subsampling for profile 0, bit depth 08 and monochrome 0: 100",
        ),
        // モノクロは CCC を 110 にするため、Identity の行列係数の 000 と両立しない
        (
            "av01.2.04M.12.1.000.01.13.00.1",
            "Invalid AV1 chroma subsampling for profile 2, bit depth 12 and monochrome 1: 000",
        ),
        ("vp09.00.10.10", "Invalid VP9 bit depth for profile 00: 10"),
        (
            "vp09.00.10.08.02.01.01.01.00",
            "Invalid VP9 chroma subsampling for profile 00: 02",
        ),
        (
            "vp09.00.10.08.01.01.01.00.00",
            "Invalid VP9 chroma subsampling for RGB matrix coefficients: 01",
        ),
    ] {
        match parse_codec_string(codec) {
            Err(Error::NotSupported(message)) => assert_eq!(message, expected, "{codec}"),
            other => panic!("{codec} は NotSupported になるはずが {other:?} だった"),
        }
    }
}

#[test]
fn values_over_255_are_errors() {
    // 255 を超える数値は u8 に切り詰めずにエラーにする
    for codec in [
        "av01.256.04M.08",
        "vp09.00.256.08",
        "hvc1.256.6.L93",
        "hvc1.1.6.L256",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn characters_outside_the_format_are_errors() {
    // 数値は ASCII の数字だけを受け付け、符号、後ろの余分な文字、末尾の '.'、ASCII 以外の文字はエラーにする。
    // 1 文字を置き換えた文字列は PBT が生成するため、ここでは PBT が作らない文字の挿入と末尾への追加と、
    // 文字の途中で切ると panic する経路 (LLT の 2 文字目が ASCII 以外) を固定する
    for codec in [
        // 符号の挿入。HEVC の profile_idc は Rust の u8 の parse が '+' を受け付けるため、数字だけかを先に確かめる
        "av01.-0.04M.08",
        "hvc1.+1.6.L93",
        // 末尾への追加
        "av01.0.04M.08abc",
        "av01.0.04M.08.",
        "hvc1.1.6.L93 ",
        "vp09.00.10.08.",
        // LLT の 2 バイト目が全角数字の途中にあたる
        "av01.0.0４M.08",
    ] {
        assert_not_supported(codec);
    }
}

#[test]
fn unsupported_codec_is_error() {
    // 対応していない接頭辞は NotSupported になり、メッセージに codec 文字列を含む
    for codec in ["vp9.0", "vp8.0", "opus", "", "av01", "avc1", "hvc1", "vp09"] {
        match parse_codec_string(codec) {
            Err(Error::NotSupported(message)) => {
                assert_eq!(message, format!("Unsupported codec string: {codec}"));
            }
            other => panic!("{codec} は NotSupported になるはずが {other:?} だった"),
        }
    }
}
