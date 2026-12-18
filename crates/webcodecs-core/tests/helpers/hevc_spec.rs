//! H.265 のパラメーターセットをテストで組み立てる

use super::rbsp::{BitWriter, to_nal};

/// テストが指定する H.265 SPS
pub struct HevcSpsSpec {
    pub max_sub_layers_minus1: u8,
    /// sub-layer のプロファイルを書くか。レベルとは独立
    pub sub_layer_profile: bool,
    /// sub-layer のレベルを書くか。プロファイルとは独立
    pub sub_layer_level: bool,
    pub sps_id: u32,
    pub chroma_format_idc: u32,
    pub bit_depth_luma_minus8: u32,
    pub bit_depth_chroma_minus8: u32,
    pub width: u32,
    pub height: u32,
    pub crop: Option<[u32; 4]>,
    pub num_negative_pics: u32,
    /// 予測で POC 差が 0 になる短期参照を書き、次のセットがその個数を参照する
    pub predict_zero_delta: bool,
    /// 正方向の DeltaPoc と、 used が 0 の use_delta_flag を書く
    pub predict_positive_delta: bool,
    /// ordering を全 sub-layer に書く
    pub ordering_present: bool,
    /// PCM のサンプル深度とブロックサイズを書く
    pub pcm: bool,
    /// 長期参照を 1 つ書く 。 POC のビット幅は log2 が 0 なので 4
    pub long_term_ref: bool,
    /// aspect_ratio_idc 255 と、その 32 ビットの SAR を書く
    pub vui_extended_sar: bool,
    /// video signal の colour description 24 ビットを書く
    pub vui_colour_description: bool,
    /// default display window の ue を 4 つ書く
    pub vui_display_window: bool,
    /// Some のとき、その欄の途中で書くのをやめる
    pub vui_cut: Option<HevcVuiCut>,
    /// Some のとき VUI の timing info を書く。中身は (vui_num_units_in_tick, vui_time_scale)
    pub timing: Option<(u32, u32)>,
}

/// 途中で切る H.265 VUI の欄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HevcVuiCut {
    /// aspect_ratio_idc 255 の SAR
    ExtendedSar,
    /// colour description の 24 ビット
    ColourDescription,
    /// default display window の ue
    DisplayWindow,
    /// vui_time_scale を書かない
    TimeScale,
}

impl HevcSpsSpec {
    pub fn main() -> Self {
        Self {
            max_sub_layers_minus1: 0,
            sub_layer_profile: false,
            sub_layer_level: false,
            sps_id: 0,
            chroma_format_idc: 1,
            bit_depth_luma_minus8: 0,
            bit_depth_chroma_minus8: 0,
            width: 320,
            height: 240,
            crop: None,
            num_negative_pics: 0,
            predict_zero_delta: false,
            predict_positive_delta: false,
            ordering_present: false,
            pcm: false,
            long_term_ref: false,
            vui_extended_sar: false,
            vui_colour_description: false,
            vui_display_window: false,
            vui_cut: None,
            timing: None,
        }
    }
}

/// H.265 SPS の NAL ユニット (ヘッダー付き EBSP) を作る
pub fn hevc_sps(spec: &HevcSpsSpec) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(0, 4);
    writer.write_bits(u64::from(spec.max_sub_layers_minus1), 3);
    writer.write_bit(1);
    // general profile。profile_idc 1、level は 93
    writer.write_bits(0, 2);
    writer.write_bit(0);
    writer.write_bits(1, 5);
    writer.write_bits(0, 32);
    writer.write_bits(0, 32);
    writer.write_bits(0, 16);
    writer.write_bits(93, 8);
    let max_sub = spec.max_sub_layers_minus1;
    for _ in 0..max_sub {
        writer.write_bit(u8::from(spec.sub_layer_profile));
        writer.write_bit(u8::from(spec.sub_layer_level));
    }
    if max_sub > 0 {
        for _ in max_sub..8 {
            writer.write_bits(0, 2);
        }
    }
    for _ in 0..max_sub {
        // プロファイルは 88 ビット、レベルは 8 ビット。フラグが 1 の側だけ書く
        if spec.sub_layer_profile {
            writer.write_bits(0, 88);
        }
        if spec.sub_layer_level {
            writer.write_bits(93, 8);
        }
    }
    writer.write_ue(spec.sps_id);
    writer.write_ue(spec.chroma_format_idc);
    if spec.chroma_format_idc == 3 {
        writer.write_bit(0);
    }
    writer.write_ue(spec.width);
    writer.write_ue(spec.height);
    writer.write_bit(u8::from(spec.crop.is_some()));
    if let Some(crop) = spec.crop {
        for offset in crop {
            writer.write_ue(offset);
        }
    }
    writer.write_ue(spec.bit_depth_luma_minus8);
    writer.write_ue(spec.bit_depth_chroma_minus8);
    writer.write_ue(0);
    // フラグ 0 は最後の sub-layer だけ 。 1 は 0 から最後まで
    writer.write_bit(u8::from(spec.ordering_present));
    let ordering_start = if spec.ordering_present { 0 } else { max_sub };
    for _ in ordering_start..=max_sub {
        writer.write_ue(0);
        writer.write_ue(0);
        writer.write_ue(0);
    }
    for _ in 0..6 {
        writer.write_ue(0);
    }
    // scaling list は無効。amp と sample adaptive offset も 0
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    if spec.pcm {
        // サンプル深度は輝度 4 ビットと色差 4 ビット。そのあとブロックサイズ
        writer.write_bit(1);
        writer.write_bits(0, 8);
        writer.write_ue(0);
        writer.write_ue(0);
        writer.write_bit(0);
    } else {
        writer.write_bit(0);
    }
    // num_short_term_ref_pic_sets。予測ありのときは 3 セットを書く
    if spec.predict_zero_delta {
        write_predicted_zero_delta(&mut writer);
    } else if spec.predict_positive_delta {
        write_predicted_positive_delta(&mut writer);
    } else if spec.num_negative_pics == 0 {
        writer.write_ue(0);
    } else {
        writer.write_ue(1);
        writer.write_ue(spec.num_negative_pics);
        writer.write_ue(0);
        for _ in 0..spec.num_negative_pics {
            writer.write_ue(0);
            writer.write_bit(1);
        }
    }
    if spec.long_term_ref {
        writer.write_bit(1);
        writer.write_ue(1);
        writer.write_bits(0, 4);
        writer.write_bit(0);
    } else {
        writer.write_bit(0);
    }
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(u8::from(spec.timing.is_some()));
    if let Some((num_units, time_scale)) = spec.timing {
        write_hevc_vui(&mut writer, spec, num_units, time_scale);
    }
    // nal_unit_type 33、temporal id 0
    to_nal(&[0x42, 0x01], &writer.finish())
}

/// 正方向の DeltaPoc を足し、 used が 0 のとき use_delta_flag を書く
///
/// セット 0 の DeltaPocS1 は +1 。セット 1 は deltaRps +1 で、参照側を use_delta 1 のまま残し、
/// deltaRps 自身も残すので NumDeltaPocs は 2 。セット 2 はその 2 個に対するフラグを 3 つ書く。
/// 足し算を引き算にすると POC 差 0 が落ち、フラグが 1 つ余ってフレームレートがずれる。
fn write_predicted_positive_delta(writer: &mut BitWriter) {
    writer.write_ue(3);
    writer.write_ue(0);
    writer.write_ue(1);
    writer.write_ue(0);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bit(0);
    writer.write_ue(0);
    // used が 0 なので use_delta_flag を書く。パーサは 1 なら dPoc 2 を残す
    writer.write_bit(0);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bit(0);
    writer.write_ue(0);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bit(1);
}

/// VUI を timing info まで書く 。 `vui_cut` の欄は最後まで書かない
fn write_hevc_vui(writer: &mut BitWriter, spec: &HevcSpsSpec, num_units: u32, time_scale: u32) {
    if spec.vui_cut == Some(HevcVuiCut::ExtendedSar) {
        writer.write_bit(1);
        writer.write_bits(255, 8);
        writer.write_bits(0, 8);
        return;
    }
    if spec.vui_cut == Some(HevcVuiCut::ColourDescription) {
        writer.write_bit(0);
        writer.write_bit(0);
        writer.write_bit(1);
        writer.write_bits(0, 3);
        writer.write_bit(0);
        writer.write_bit(1);
        writer.write_bits(0, 8);
        return;
    }
    if spec.vui_extended_sar {
        writer.write_bit(1);
        writer.write_bits(255, 8);
        writer.write_bits(1, 16);
        writer.write_bits(1, 16);
    } else {
        writer.write_bit(0);
    }
    writer.write_bit(0);
    if spec.vui_colour_description {
        writer.write_bit(1);
        writer.write_bits(0, 3);
        writer.write_bit(0);
        writer.write_bit(1);
        writer.write_bits(1, 8);
        writer.write_bits(1, 8);
        writer.write_bits(1, 8);
    } else {
        writer.write_bit(0);
    }
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    if spec.vui_cut == Some(HevcVuiCut::DisplayWindow) {
        writer.write_bit(1);
        writer.write_ue(0);
        return;
    }
    if spec.vui_display_window {
        writer.write_bit(1);
        for _ in 0..4 {
            writer.write_ue(0);
        }
    } else {
        writer.write_bit(0);
    }
    writer.write_bit(1);
    writer.write_bits(u64::from(num_units), 32);
    if spec.vui_cut != Some(HevcVuiCut::TimeScale) {
        writer.write_bits(u64::from(time_scale), 32);
    }
}

/// POC 差 0 を落とす予測と、その個数を参照する次のセットを書く
fn write_predicted_zero_delta(writer: &mut BitWriter) {
    writer.write_ue(3);
    // セット 0: DeltaPocS0 は -1
    writer.write_ue(1);
    writer.write_ue(0);
    writer.write_ue(0);
    writer.write_bit(1);
    // セット 1: deltaRps は +1。-1 + 1 は 0 なので個数に入れない
    writer.write_bit(1);
    writer.write_bit(0);
    writer.write_ue(0);
    writer.write_bit(1);
    writer.write_bit(1);
    // セット 2: セット 1 の NumDeltaPocs (1) に対するフラグだけを読む
    writer.write_bit(1);
    writer.write_bit(0);
    writer.write_ue(0);
    writer.write_bit(1);
    writer.write_bit(1);
}

/// H.265 VPS の NAL ユニットを作る
pub fn hevc_vps(vps_id: u8, max_layers_minus1: u8, max_sub_layers_minus1: u8) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(u64::from(vps_id), 4);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bits(u64::from(max_layers_minus1), 6);
    writer.write_bits(u64::from(max_sub_layers_minus1), 3);
    to_nal(&[0x40, 0x01], &writer.finish())
}

/// H.265 PPS の NAL ユニットを作る
pub fn hevc_pps(pps_id: u32, sps_id: u32) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_ue(pps_id);
    writer.write_ue(sps_id);
    to_nal(&[0x44, 0x01], &writer.finish())
}
