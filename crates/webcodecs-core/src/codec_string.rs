//! codec 文字列のパース
//!
//! AV1 / AVC (H.264) / HEVC (H.265) / VP8 / VP9 の codec 文字列から、エンコーダーとデコーダーが使うパラメーターを取り出す。

// W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の 7.4 Codec String は、
// 有効な codec 文字列が各コーデックの仕様に照らして有効であることと、profile / level / constraint bits を
// 定めるコーデックではそれらが曖昧でないこと (unambiguous about codec profile, level, and constraint bits) を
// 求め (MUST)、書式を WebCodecs Codec Registry の各コーデックの登録
// (AV1 / AVC / HEVC / VP8 / VP9 の WebCodecs Registration) が示す資料に委ねる。
// 7.1 Check Configuration Support は、有効な codec 文字列でないか認識できない codec 文字列
// (not a valid codec string or is otherwise unrecognized) を「対応していない」として扱う。
// 書式と値の組み合わせの根拠は次の資料で、どれも今後の改訂で変わる可能性がある。
//
// - AV1: AV1 Codec ISO Media File Format Binding v1.3.0 の 5 Codecs Parameter String と、
//   AV1 Bitstream & Decoding Process Specification の 5.5.1 General sequence header OBU syntax、
//   5.5.2 Color config syntax、6.4.1 General sequence header OBU semantics、6.4.2 Color config semantics
// - AVC: RFC 6381 の 3.3 (各バイトの意味) と 3.4 (`avcoti` の書式)。avc3 は AVC の登録が参照する
//   ISO/IEC 14496-15 で avc1 と同じ書式を使うため、同じ書式で扱う
// - HEVC: ISO/IEC 14496-15 の Annex E.3。資料は有償のため、書式の読み方は Chromium の
//   `media/base/video_codec_string_parsers.cc` の `ParseHEVCCodecId` と突き合わせている。
//   HEVC の登録は接頭辞の後を「E.3 が定める '.' で区切った 4 つの要素」(a suffix of four dot-separated fields)
//   とするが、E.3 は constraint flags の 6 バイトを 1 バイトずつ '.' で区切って書き、末尾の 0 のバイトを
//   省略できるとする。そのため登録の文言と異なり、constraint flags をすべて省略した 3 要素から、
//   6 バイトすべてを書いた 9 要素までを受け付ける
// - VP9: VP Codec ISO Media File Format Binding v1.0 の Codecs Parameter String と、
//   VP Codec Configuration Box の Semantics にある profile の表と chromaSubsampling の表
// - VP8: VP8 の登録は codec 文字列を "vp8" と定めるため、"vp8" だけを受け付ける
//
// 仕様の範囲外の値と仕様が許さない値の組み合わせはエラーにするが、予約済みの値 (AV1 の level 24 から 30 など) と、
// AVC の profile_idc や HEVC の general_profile_idc が既知のプロファイルかどうかは確かめない。
// 将来の仕様で値が定められても、エンコーダーとデコーダーが対応を判断できるようにするため。
// ただし次の 2 つは予約済みの値でもエラーにする
//
// - AV1 の seq_profile の 3 から 7: AV1 の 6.4.1 は 2 を超えないことをビットストリームの適合の要件とし、
//   profile ごとのビット深度と色差の間引き方の組み合わせも 0 から 2 についてだけ定めるため
// - VP9 の chromaSubsampling の 4 から 7: profile との組み合わせを判定できないため
//
// エラーメッセージは、既存の Python のテストが照合しているメッセージ ("Invalid AV1 bit depth" など) に合わせて、
// 書式と値の誤りは "Invalid"、対応していない接頭辞は "Unsupported" から始める

use crate::error::Error;

/// codec 文字列から取り出したパラメーター
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecParameters {
    /// AV1
    Av1(Av1CodecParameters),
    /// AVC (H.264)
    Avc(AvcCodecParameters),
    /// HEVC (H.265)
    Hevc(HevcCodecParameters),
    /// VP8 (追加のパラメーターはない)
    Vp8,
    /// VP9
    Vp9(Vp9CodecParameters),
}

/// AV1 の tier
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Av1Tier {
    /// Main tier ("M")
    Main,
    /// High tier ("H")
    High,
}

/// AV1 の codec 文字列 (`av01.P.LLT.DD[.M.CCC.cp.tc.mc.F]`) のパラメーター
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Av1CodecParameters {
    /// プロファイル (seq_profile。0: Main、1: High、2: Professional)
    pub profile: u8,
    /// レベル (seq_level_idx。0 から 31)
    pub level: u8,
    /// tier
    ///
    /// AV1 は level が 8 以上の場合だけ seq_tier を書けるため、7 以下は Main tier になる。
    pub tier: Av1Tier,
    /// ビット深度 (profile 0 と 1 は 8 / 10、profile 2 は 8 / 10 / 12)
    pub bit_depth: u8,
    /// 省略できる項目
    ///
    /// 仕様は省略できる項目を「すべて書くか、すべて省略する」と定めるため、まとめて 1 つの値にしている。
    /// 省略した場合に仕様が定める既定値は補わず、None のまま返す。仕様の既定値の色差の間引き方 (CCC 110、4:2:0) は
    /// 4:4:4 だけを許す profile 1 と、8 / 10 ビットでは 4:2:2 だけを許す profile 2 と両立しないため、
    /// 既定値を当てはめる側は profile に応じて扱う必要がある。
    pub color: Option<Av1ColorParameters>,
}

/// AV1 の codec 文字列の省略できる項目 (`M.CCC.cp.tc.mc.F`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Av1ColorParameters {
    /// モノクロかどうか (mono_chrome)
    ///
    /// profile が 1 の場合と、matrix_coefficients が 0 (Identity) の場合は false になる。
    pub monochrome: bool,
    /// 色差を横方向に間引くかどうか (subsampling_x。CCC の 1 桁目)
    pub subsampling_x: bool,
    /// 色差を縦方向に間引くかどうか (subsampling_y。CCC の 2 桁目)
    pub subsampling_y: bool,
    /// 色差の位置 (chroma_sample_position。CCC の 3 桁目で 0 から 3)
    ///
    /// subsampling_x と subsampling_y がどちらも true で、モノクロでない場合だけ 0 以外になる。
    pub chroma_sample_position: u8,
    /// 色域 (color_primaries)
    pub color_primaries: u8,
    /// 伝達特性 (transfer_characteristics)
    pub transfer_characteristics: u8,
    /// 行列係数 (matrix_coefficients)
    pub matrix_coefficients: u8,
    /// フルレンジかどうか (color_range)
    ///
    /// AV1 は sRGB (color_primaries 1、transfer_characteristics 13、matrix_coefficients 0) を常にフルレンジにするが、
    /// codec 文字列の値との一致は検証しない。
    pub video_full_range_flag: bool,
}

/// AVC の codec 文字列の接頭辞
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvcPrefix {
    /// "avc1"
    Avc1,
    /// "avc3"
    Avc3,
}

/// AVC の codec 文字列 (`avc1.PPCCLL` / `avc3.PPCCLL`) のパラメーター
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvcCodecParameters {
    /// 接頭辞
    pub prefix: AvcPrefix,
    /// profile_idc (例: 0x42 は Baseline)
    pub profile_idc: u8,
    /// constraint_set フラグを含むバイト
    pub constraint_set_flags: u8,
    /// level_idc (例: 0x1E は Level 3.0)
    pub level_idc: u8,
}

/// HEVC の codec 文字列の接頭辞
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HevcPrefix {
    /// "hvc1"
    Hvc1,
    /// "hev1"
    Hev1,
}

/// HEVC の tier
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HevcTier {
    /// Main tier ("L"。general_tier_flag が 0)
    Main,
    /// High tier ("H"。general_tier_flag が 1)
    High,
}

/// HEVC の codec 文字列 (`hvc1.[A-C]P.CF.TL[.B0[.B1 ...]]` と、`hev1.` で始まる同じ書式) のパラメーター
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcCodecParameters {
    /// 接頭辞
    pub prefix: HevcPrefix,
    /// general_profile_space (0 から 3)
    ///
    /// 1 番目の要素の先頭の文字で表し、なし / "A" / "B" / "C" がそれぞれ 0 / 1 / 2 / 3 になる。
    pub general_profile_space: u8,
    /// general_profile_idc (0 から 31。1 番目の要素の 10 進数)
    pub general_profile_idc: u8,
    /// general_profile_compatibility_flags (2 番目の要素の 16 進数)
    ///
    /// 文字列に書かれた値をそのまま持つ。値のビット j が general_profile_compatibility_flag\[j\] に対応する。
    pub general_profile_compatibility_flags: u32,
    /// tier (general_tier_flag。3 番目の要素の先頭の "L" / "H")
    pub general_tier: HevcTier,
    /// general_level_idc (3 番目の要素の tier に続く 10 進数)
    pub general_level_idc: u8,
    /// constraint flags の 6 バイト (4 番目以降の要素の 16 進数)
    ///
    /// 仕様は末尾の 0 のバイトを省略できるとしており、省略したバイトは 0 になる。
    pub general_constraint_indicator_flags: [u8; 6],
}

/// VP9 の codec 文字列 (`vp09.PP.LL.DD[.CC.cp.tc.mc.FF]`) のパラメーター
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vp9CodecParameters {
    /// プロファイル (0 から 3)
    pub profile: u8,
    /// レベル (10 / 11 / 20 / 21 / 30 / 31 / 40 / 41 / 50 / 51 / 52 / 60 / 61 / 62)
    ///
    /// 仕様の表で「Undefined」とされる 0 は、W3C WebCodecs の 7.4 が求める level の曖昧でなさを満たさないため
    /// 受け付けない。
    pub level: u8,
    /// ビット深度 (profile 0 と 1 は 8、profile 2 と 3 は 10 / 12)
    pub bit_depth: u8,
    /// 省略できる項目
    ///
    /// 仕様は省略できる項目を「すべて書くか、すべて省略する」と定めるため、まとめて 1 つの値にしている。
    /// 省略した場合に仕様が定める既定値は補わず、None のまま返す。仕様は復号できるかどうかの判断に既定値を
    /// 使うことを求める (MUST) が、既定値の色差の間引き方 (1、4:2:0) は 4:2:2 / 4:4:4 だけを許す profile 1 / 3 と
    /// 両立しないため、既定値を当てはめる側は profile に応じて扱う必要がある。
    pub color: Option<Vp9ColorParameters>,
}

/// VP9 の codec 文字列の省略できる項目 (`CC.cp.tc.mc.FF`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vp9ColorParameters {
    /// 色差の間引き方 (0: 4:2:0 vertical、1: 4:2:0 colocated、2: 4:2:2、3: 4:4:4)
    ///
    /// profile 0 と 2 は 0 / 1 (4:2:0)、profile 1 と 3 は 2 / 3 になる。
    pub chroma_subsampling: u8,
    /// 色域 (colourPrimaries)
    pub color_primaries: u8,
    /// 伝達特性 (transferCharacteristics)
    pub transfer_characteristics: u8,
    /// 行列係数 (matrixCoefficients)
    ///
    /// 0 (RGB) の場合、chroma_subsampling は 3 (4:4:4) になる。
    pub matrix_coefficients: u8,
    /// フルレンジかどうか (videoFullRangeFlag)
    ///
    /// VP9 は RGB を常にフルレンジにするが、codec 文字列の値との一致は検証しない。
    pub video_full_range_flag: bool,
}

/// VP9 の level として受け付ける値
///
/// VP Codec ISO Media File Format Binding の VPCodecConfigurationRecord の level の表のうち、
/// 「Undefined」の 0 を除いた値。0 は level を表さず、W3C WebCodecs の 7.4 が求める
/// level の曖昧でなさ (MUST) を満たさないため除く。
const VP9_LEVELS: [u8; 14] = [10, 11, 20, 21, 30, 31, 40, 41, 50, 51, 52, 60, 61, 62];

/// 接頭辞より後を '.' で分けたときに読む要素の数の上限
///
/// どのコーデックも要素は 9 個までなので、10 個目があるかどうかが分かれば要素の数を判定できる。
/// '.' を極端に多く含む文字列から大きな Vec を作らないよう、それより後は読まない。
const MAX_PARTS: usize = 10;

/// codec 文字列を接頭辞で判別してパースする
///
/// 対応していない接頭辞と、各コーデックの仕様に照らして有効でない文字列は、どちらも [`Error::NotSupported`] を返す。
/// W3C WebCodecs は認識できない codec 文字列と、有効でない codec 文字列を区別せず「対応していない」として扱うため。
/// 有効でない文字列には、要素の数や桁数の違い、書式にない文字、空の要素、仕様が値の範囲を定める項目の範囲外の値、
/// AV1 / VP9 の profile とビット深度や色差の間引き方のように、仕様が許さない値の組み合わせを含む。
/// AVC / HEVC のプロファイルが既知のものかどうかと、予約済みの値は確かめない。ただし AV1 の profile の 3 から 7 と、
/// VP9 の chromaSubsampling の 4 から 7 は、profile との組み合わせを判定できないためエラーにする。
///
/// 接頭辞、AV1 / HEVC の tier の文字、HEVC の profile_space の文字は大文字と小文字を区別し、
/// AVC / HEVC の 16 進数の項目は大文字と小文字のどちらも受け付ける。
pub fn parse_codec_string(codec: &str) -> Result<CodecParameters, Error> {
    if codec == "vp8" {
        Ok(CodecParameters::Vp8)
    } else if let Some(rest) = codec.strip_prefix("av01.") {
        parse_av1(codec, rest).map(CodecParameters::Av1)
    } else if let Some(rest) = codec.strip_prefix("avc1.") {
        parse_avc(codec, AvcPrefix::Avc1, rest).map(CodecParameters::Avc)
    } else if let Some(rest) = codec.strip_prefix("avc3.") {
        parse_avc(codec, AvcPrefix::Avc3, rest).map(CodecParameters::Avc)
    } else if let Some(rest) = codec.strip_prefix("hvc1.") {
        parse_hevc(codec, HevcPrefix::Hvc1, rest).map(CodecParameters::Hevc)
    } else if let Some(rest) = codec.strip_prefix("hev1.") {
        parse_hevc(codec, HevcPrefix::Hev1, rest).map(CodecParameters::Hevc)
    } else if let Some(rest) = codec.strip_prefix("vp09.") {
        parse_vp9(codec, rest).map(CodecParameters::Vp9)
    } else {
        Err(Error::NotSupported(format!(
            "Unsupported codec string: {codec}"
        )))
    }
}

/// AV1 の codec 文字列の接頭辞より後 (`P.LLT.DD[.M.CCC.cp.tc.mc.F]`) をパースする
fn parse_av1(codec: &str, rest: &str) -> Result<Av1CodecParameters, Error> {
    // 必須の 3 要素と、すべて書くかすべて省略する 6 要素からなる
    let parts: Vec<&str> = rest.split('.').take(MAX_PARTS).collect();
    if parts.len() != 3 && parts.len() != 9 {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 codec string format: {codec}"
        )));
    }

    // 仕様は 4CC より後の項目を、別に定めがない限り 2 桁の 10 進数で書き、先頭や末尾の 0 を省略できないとする。
    // profile、monochrome、videoFullRangeFlag は 1 桁、chromaSubsampling は 3 桁と定められている。
    // また仕様は、'.'、数字、AV1 の 4CC、tier の値のいずれでもない文字に出会ったら、そこから後ろを無視して
    // 解釈する (SHALL) とする。WebCodecs は codec 文字列そのものが有効であることを求めるため、
    // 仕様と異なりそのような文字列はエラーにする
    let profile = parse_fixed_decimal(parts[0], 1, "AV1 profile")?;
    if profile > 2 {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 profile: {}",
            parts[0]
        )));
    }

    // LLT は 2 桁のレベルと 1 文字の tier。
    // 非 ASCII の文字を含む場合に文字の途中で切って panic しないよう、添字ではなく get で切り出す
    let level_tier = parts[1];
    let (level_text, tier_text) = match (level_tier.get(..2), level_tier.get(2..)) {
        (Some(level_text), Some(tier_text)) => (level_text, tier_text),
        _ => {
            return Err(Error::NotSupported(format!(
                "Invalid AV1 level/tier: {level_tier}"
            )));
        }
    };
    // seq_level_idx は 5 ビットのため 31 まで
    let level = parse_fixed_decimal(level_text, 2, "AV1 level")?;
    if level > 31 {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 level: {level_text}"
        )));
    }
    let tier = match tier_text {
        "M" => Av1Tier::Main,
        "H" => Av1Tier::High,
        _ => {
            return Err(Error::NotSupported(format!(
                "Invalid AV1 level/tier: {level_tier}"
            )));
        }
    };

    let bit_depth = parse_fixed_decimal(parts[2], 2, "AV1 bit depth")?;
    if !matches!(bit_depth, 8 | 10 | 12) {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 bit depth: {}",
            parts[2]
        )));
    }

    let color = if parts.len() == 9 {
        Some(parse_av1_color(&parts[3..])?)
    } else {
        None
    };
    let parameters = Av1CodecParameters {
        profile,
        level,
        tier,
        bit_depth,
        color,
    };
    check_av1_constraints(&parameters)?;
    Ok(parameters)
}

/// AV1 のパラメーターの組み合わせが AV1 の仕様で許されることを確かめる
///
/// 各項目の値の範囲はパースで確かめた後に呼び出す。
fn check_av1_constraints(parameters: &Av1CodecParameters) -> Result<(), Error> {
    let Av1CodecParameters {
        profile,
        level,
        tier,
        bit_depth,
        color,
    } = *parameters;

    // 6.4.1 の seq_profile の表のとおり、12 ビットは profile 2 だけで使える
    if bit_depth == 12 && profile != 2 {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 bit depth for profile {profile}: {bit_depth:02}"
        )));
    }
    // 5.5.1 は seq_level_idx が 7 より大きい場合だけ seq_tier を読み、それ以外は 0 (Main) にする
    if tier == Av1Tier::High && level <= 7 {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 tier for level {level:02}: H"
        )));
    }

    let Some(color) = color else {
        return Ok(());
    };
    let chroma = (
        color.subsampling_x,
        color.subsampling_y,
        color.chroma_sample_position,
    );
    // エラーメッセージに使う CCC の表記
    let chroma_text = || {
        format!(
            "{}{}{}",
            u8::from(color.subsampling_x),
            u8::from(color.subsampling_y),
            color.chroma_sample_position
        )
    };
    // 5.5.2 の color_config は profile 1 では mono_chrome を読まずに 0 にする
    if color.monochrome && profile == 1 {
        return Err(Error::NotSupported(
            "Invalid AV1 monochrome for profile 1: 1".to_owned(),
        ));
    }
    // 6.4.2 は matrix_coefficients が 0 (Identity) の場合、subsampling_x と subsampling_y を 0 にすることを求める。
    // モノクロは subsampling_x と subsampling_y を 1 にするため、CCC が 000 のモノクロは次のモノクロの検査で拒否する
    if color.matrix_coefficients == 0 && chroma != (false, false, 0) {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 chroma subsampling for identity matrix coefficients: {}",
            chroma_text()
        )));
    }
    // 5.5.2 の color_config はモノクロの場合、subsampling_x と subsampling_y を 1、chroma_sample_position を 0 にする。
    // sRGB (color_primaries 1、transfer_characteristics 13、matrix_coefficients 0) の場合は profile に関係なく
    // 4:4:4 にするが、6.4.1 の seq_profile の表は profile 0 と、profile 2 の 8 / 10 ビットに 4:4:4 を許さない。
    // それ以外は profile とビット深度から間引き方を決め、間引き方が 4:2:0 の場合だけ chroma_sample_position を読む
    let chroma_allowed = if color.monochrome {
        chroma == (true, true, 0)
    } else {
        match (profile, bit_depth) {
            (0, _) => matches!(chroma, (true, true, _)),
            (1, _) => chroma == (false, false, 0),
            (2, 12) => matches!(
                chroma,
                (true, true, _) | (true, false, 0) | (false, false, 0)
            ),
            _ => chroma == (true, false, 0),
        }
    };
    if !chroma_allowed {
        return Err(Error::NotSupported(format!(
            "Invalid AV1 chroma subsampling for profile {profile}, bit depth {bit_depth:02} and monochrome {}: {}",
            u8::from(color.monochrome),
            chroma_text()
        )));
    }
    Ok(())
}

/// AV1 の codec 文字列の省略できる 6 要素 (`M.CCC.cp.tc.mc.F`) をパースする
fn parse_av1_color(parts: &[&str]) -> Result<Av1ColorParameters, Error> {
    let monochrome = parse_flag(parts[0], 1, "AV1 monochrome")?;

    // CCC は subsampling_x、subsampling_y、chroma_sample_position の 3 桁の 10 進数。
    // subsampling_x と subsampling_y は 1 ビット、chroma_sample_position は 2 ビットのため 3 まで。
    // chroma_sample_position を 0 以外にできる組み合わせは check_av1_constraints で確かめる
    let chroma = parts[1];
    let (subsampling_x, subsampling_y, chroma_sample_position) = match chroma.as_bytes() {
        &[x @ b'0'..=b'1', y @ b'0'..=b'1', position @ b'0'..=b'3'] => {
            (x - b'0', y - b'0', position - b'0')
        }
        _ => {
            return Err(Error::NotSupported(format!(
                "Invalid AV1 chroma subsampling: {chroma}"
            )));
        }
    };

    Ok(Av1ColorParameters {
        monochrome,
        subsampling_x: subsampling_x == 1,
        subsampling_y: subsampling_y == 1,
        chroma_sample_position,
        color_primaries: parse_fixed_decimal(parts[2], 2, "AV1 color primaries")?,
        transfer_characteristics: parse_fixed_decimal(parts[3], 2, "AV1 transfer characteristics")?,
        matrix_coefficients: parse_fixed_decimal(parts[4], 2, "AV1 matrix coefficients")?,
        video_full_range_flag: parse_flag(parts[5], 1, "AV1 video full range flag")?,
    })
}

/// AVC の codec 文字列の接頭辞より後 (`PPCCLL`) をパースする
///
/// PP / CC / LL はそれぞれ 2 桁の 16 進数で、大文字と小文字のどちらも受け付ける。
fn parse_avc(codec: &str, prefix: AvcPrefix, hex: &str) -> Result<AvcCodecParameters, Error> {
    // RFC 6381 の 3.4 節は avcoti を 6 桁の 16 進数と定める
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::NotSupported(format!(
            "Invalid AVC codec string: {codec}"
        )));
    }
    // 6 桁の ASCII の 16 進数であることを確かめたので、2 桁ずつ必ず u8 になる
    let byte_at = |index: usize| {
        u8::from_str_radix(&hex[index..index + 2], 16).expect("two ASCII hex digits must fit in u8")
    };
    Ok(AvcCodecParameters {
        prefix,
        profile_idc: byte_at(0),
        constraint_set_flags: byte_at(2),
        level_idc: byte_at(4),
    })
}

/// HEVC の codec 文字列の接頭辞より後 (`[A-C]P.CF.TL[.B0[.B1 ...]]`) をパースする
fn parse_hevc(codec: &str, prefix: HevcPrefix, rest: &str) -> Result<HevcCodecParameters, Error> {
    // 必須の 3 要素と、省略できる最大 6 個の constraint flags のバイトからなる
    let parts: Vec<&str> = rest.split('.').take(MAX_PARTS).collect();
    if !(3..=9).contains(&parts.len()) {
        return Err(Error::NotSupported(format!(
            "Invalid HEVC codec string format: {codec}"
        )));
    }

    // 1 番目の要素は general_profile_space を表す文字 (なし / A / B / C) と、10 進数の general_profile_idc
    let (general_profile_space, profile_idc_text) = match parts[0].as_bytes().first() {
        Some(letter @ b'A'..=b'C') => (letter - b'A' + 1, &parts[0][1..]),
        _ => (0, parts[0]),
    };
    // E.3 は general_profile_idc と general_level_idc を 10 進数で書くとし、桁数を定めないため、
    // 先頭の 0 を含む任意の桁数を受け付ける。general_profile_idc は 5 ビットのため 31 まで
    let general_profile_idc = parse_decimal_u8(profile_idc_text)
        .filter(|&value| value <= 31)
        .ok_or_else(|| Error::NotSupported(format!("Invalid HEVC profile: {}", parts[0])))?;

    // 2 番目の要素は 32 ビットの general_profile_compatibility_flags の 16 進数で、32 ビットを表せる 8 桁までにする
    let general_profile_compatibility_flags =
        parse_hex(parts[1], 8, "HEVC profile compatibility flags")?;

    // 3 番目の要素は tier を表す文字 (L / H) と、10 進数の general_level_idc
    let (general_tier, level_text) = match parts[2].as_bytes().first() {
        Some(b'L') => (HevcTier::Main, &parts[2][1..]),
        Some(b'H') => (HevcTier::High, &parts[2][1..]),
        _ => {
            return Err(Error::NotSupported(format!(
                "Invalid HEVC tier: {}",
                parts[2]
            )));
        }
    };
    let general_level_idc = parse_decimal_u8(level_text)
        .ok_or_else(|| Error::NotSupported(format!("Invalid HEVC level: {}", parts[2])))?;

    // 4 番目以降の要素は constraint flags の各バイトの 16 進数で、末尾の 0 のバイトは省略できる。
    // E.3 は各バイトの 16 進数の桁数を定めないため、1 桁も受け付ける。上限は 1 バイトを表せる 2 桁にし、
    // 先頭に 0 を足した 3 桁以上はエラーにする (Chromium は値が 0xFF 以下なら桁数を問わない)。
    // 10 進数の項目は値の幅を桁数で表せないため、先頭の 0 を含む任意の桁数を受け付ける
    let mut general_constraint_indicator_flags = [0u8; 6];
    for (flag, text) in general_constraint_indicator_flags
        .iter_mut()
        .zip(&parts[3..])
    {
        let value = parse_hex(text, 2, "HEVC constraint flags")?;
        *flag = u8::try_from(value).expect("two hex digits must fit in u8");
    }

    Ok(HevcCodecParameters {
        prefix,
        general_profile_space,
        general_profile_idc,
        general_profile_compatibility_flags,
        general_tier,
        general_level_idc,
        general_constraint_indicator_flags,
    })
}

/// VP9 の codec 文字列の接頭辞より後 (`PP.LL.DD[.CC.cp.tc.mc.FF]`) をパースする
fn parse_vp9(codec: &str, rest: &str) -> Result<Vp9CodecParameters, Error> {
    // 必須の 3 要素と、すべて書くかすべて省略する 5 要素からなる
    let parts: Vec<&str> = rest.split('.').take(MAX_PARTS).collect();
    if parts.len() != 3 && parts.len() != 8 {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 codec string format: {codec}"
        )));
    }

    // 仕様はすべての項目を 2 桁の 10 進数で書くとし、必須の項目が空か範囲外の場合はエラーとして扱うと定める
    let profile = parse_fixed_decimal(parts[0], 2, "VP9 profile")?;
    if profile > 3 {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 profile: {}",
            parts[0]
        )));
    }
    let level = parse_fixed_decimal(parts[1], 2, "VP9 level")?;
    if !VP9_LEVELS.contains(&level) {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 level: {}",
            parts[1]
        )));
    }
    let bit_depth = parse_fixed_decimal(parts[2], 2, "VP9 bit depth")?;
    if !matches!(bit_depth, 8 | 10 | 12) {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 bit depth: {}",
            parts[2]
        )));
    }

    let color = if parts.len() == 8 {
        Some(parse_vp9_color(&parts[3..])?)
    } else {
        None
    };
    let parameters = Vp9CodecParameters {
        profile,
        level,
        bit_depth,
        color,
    };
    check_vp9_constraints(&parameters)?;
    Ok(parameters)
}

/// VP9 のパラメーターの組み合わせが VP9 の仕様で許されることを確かめる
///
/// 各項目の値の範囲はパースで確かめた後に呼び出す。
fn check_vp9_constraints(parameters: &Vp9CodecParameters) -> Result<(), Error> {
    let Vp9CodecParameters {
        profile,
        bit_depth,
        color,
        ..
    } = *parameters;

    // VP Codec Configuration Box の profile の表は、0 と 1 を 8 ビット、2 と 3 を 10 / 12 ビットと定める
    let bit_depth_allowed = match profile {
        0 | 1 => bit_depth == 8,
        _ => bit_depth != 8,
    };
    if !bit_depth_allowed {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 bit depth for profile {profile:02}: {bit_depth:02}"
        )));
    }

    let Some(color) = color else {
        return Ok(());
    };
    // VP Codec Configuration Box の profile の表は、0 と 2 を 4:2:0、1 と 3 を 4:2:2 / 4:4:4 と定める。
    // chromaSubsampling の 00 / 01 は 4:2:0、02 は 4:2:2、03 は 4:4:4 を表す
    let chroma_allowed = match profile {
        0 | 2 => color.chroma_subsampling <= 1,
        _ => color.chroma_subsampling >= 2,
    };
    if !chroma_allowed {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 chroma subsampling for profile {profile:02}: {:02}",
            color.chroma_subsampling
        )));
    }
    // 仕様は matrixCoefficients が 0 (RGB) の場合、chromaSubsampling を 3 (4:4:4) にしなければならない (MUST) とする
    if color.matrix_coefficients == 0 && color.chroma_subsampling != 3 {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 chroma subsampling for RGB matrix coefficients: {:02}",
            color.chroma_subsampling
        )));
    }
    Ok(())
}

/// VP9 の codec 文字列の省略できる 5 要素 (`CC.cp.tc.mc.FF`) をパースする
fn parse_vp9_color(parts: &[&str]) -> Result<Vp9ColorParameters, Error> {
    // chromaSubsampling の 4 から 7 は予約済みの値
    let chroma_subsampling = parse_fixed_decimal(parts[0], 2, "VP9 chroma subsampling")?;
    if chroma_subsampling > 3 {
        return Err(Error::NotSupported(format!(
            "Invalid VP9 chroma subsampling: {}",
            parts[0]
        )));
    }
    let color_primaries = parse_fixed_decimal(parts[1], 2, "VP9 color primaries")?;
    let transfer_characteristics =
        parse_fixed_decimal(parts[2], 2, "VP9 transfer characteristics")?;
    let matrix_coefficients = parse_fixed_decimal(parts[3], 2, "VP9 matrix coefficients")?;
    let video_full_range_flag = parse_flag(parts[4], 2, "VP9 video full range flag")?;
    Ok(Vp9ColorParameters {
        chroma_subsampling,
        color_primaries,
        transfer_characteristics,
        matrix_coefficients,
        video_full_range_flag,
    })
}

/// ちょうど `digits` 桁 (1 か 2) の 10 進数の ASCII 数字を u8 として読む
///
/// 桁数が違う場合と、数字以外の文字を含む場合はエラーを返す。
fn parse_fixed_decimal(text: &str, digits: usize, name: &str) -> Result<u8, Error> {
    if text.len() != digits || !is_decimal(text) {
        return Err(Error::NotSupported(format!("Invalid {name}: {text}")));
    }
    // 2 桁までの 10 進数は必ず u8 に収まる
    Ok(text
        .parse::<u8>()
        .expect("up to two ASCII digits must fit in u8"))
}

/// ちょうど `digits` 桁 (1 か 2) の 10 進数の 0 / 1 を bool として読む
fn parse_flag(text: &str, digits: usize, name: &str) -> Result<bool, Error> {
    match parse_fixed_decimal(text, digits, name)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::NotSupported(format!("Invalid {name}: {text}"))),
    }
}

/// 桁数を定めない 10 進数の ASCII 数字を u8 として読む
///
/// 空文字列、数字以外の文字、255 を超える値は None を返す。
fn parse_decimal_u8(text: &str) -> Option<u8> {
    // u8 の parse は先頭の '+' を受け付けるため、数字だけからなることを先に確かめる
    if !is_decimal(text) {
        return None;
    }
    text.parse::<u8>().ok()
}

/// 1 から `max_digits` 桁 (8 以下) の 16 進数の ASCII 文字を u32 として読む
///
/// 大文字と小文字のどちらも受け付ける。空文字列、桁数の超過、16 進数以外の文字はエラーを返す。
fn parse_hex(text: &str, max_digits: usize, name: &str) -> Result<u32, Error> {
    if text.is_empty()
        || text.len() > max_digits
        || !text.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Error::NotSupported(format!("Invalid {name}: {text}")));
    }
    // 8 桁までの 16 進数は必ず u32 に収まる
    Ok(u32::from_str_radix(text, 16).expect("up to eight ASCII hex digits must fit in u32"))
}

/// 空でなく、10 進数の ASCII 数字だけからなるかどうか
fn is_decimal(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
