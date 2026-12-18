//! H.264 のパラメーターセットをテストで組み立てる

use super::rbsp::{BitWriter, to_nal};

/// 追加構文を持つ profile_idc か (ITU-T H.264 7.3.2.1.1)
pub fn sps_has_chroma_syntax(profile_idc: u8) -> bool {
    matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    )
}

/// テストが指定する H.264 SPS
pub struct AvcSpsSpec {
    pub profile_idc: u8,
    pub constraint_set_flags: u8,
    pub level_idc: u8,
    pub sps_id: u32,
    pub chroma_format_idc: u32,
    pub separate_colour_plane: bool,
    pub bit_depth_luma_minus8: u32,
    pub bit_depth_chroma_minus8: u32,
    pub pic_order_cnt_type: u32,
    pub log2_max_pic_order_cnt_lsb_minus4: u32,
    pub max_num_ref_frames: u32,
    pub pic_width_in_mbs_minus1: u32,
    pub pic_height_in_map_units_minus1: u32,
    pub frame_mbs_only: bool,
    pub crop: Option<[u32; 4]>,
    /// Some のとき VUI の timing info を書く。中身は (num_units_in_tick, time_scale)
    pub timing: Option<(u32, u32)>,
    /// aspect_ratio_idc 255 と、その 32 ビットの SAR を書く
    pub vui_extended_sar: bool,
    /// video signal の colour description 24 ビットを書く
    pub vui_colour_description: bool,
    /// 最初の scaling list で nextScale を 0 にする。追加構文のあるプロファイルだけで効く
    pub scaling_list_zero_scale: bool,
    /// Some のとき、その欄の途中で書くのをやめる
    pub vui_cut: Option<AvcVuiCut>,
}

/// 途中で切る H.264 VUI の欄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvcVuiCut {
    /// aspect_ratio_idc 255 の SAR
    ExtendedSar,
    /// colour description の 24 ビット
    ColourDescription,
    /// time_scale を書かない
    TimeScale,
}

impl AvcSpsSpec {
    pub fn baseline() -> Self {
        Self {
            profile_idc: 66,
            constraint_set_flags: 0,
            level_idc: 30,
            sps_id: 0,
            chroma_format_idc: 1,
            separate_colour_plane: false,
            bit_depth_luma_minus8: 0,
            bit_depth_chroma_minus8: 0,
            pic_order_cnt_type: 0,
            log2_max_pic_order_cnt_lsb_minus4: 0,
            max_num_ref_frames: 1,
            pic_width_in_mbs_minus1: 19,
            pic_height_in_map_units_minus1: 14,
            frame_mbs_only: true,
            crop: None,
            timing: None,
            vui_extended_sar: false,
            vui_colour_description: false,
            scaling_list_zero_scale: false,
            vui_cut: None,
        }
    }
}

/// H.264 SPS の NAL ユニット (ヘッダー付き EBSP) を作る
pub fn avc_sps(spec: &AvcSpsSpec) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(u64::from(spec.profile_idc), 8);
    writer.write_bits(u64::from(spec.constraint_set_flags), 8);
    writer.write_bits(u64::from(spec.level_idc), 8);
    writer.write_ue(spec.sps_id);
    if sps_has_chroma_syntax(spec.profile_idc) {
        writer.write_ue(spec.chroma_format_idc);
        if spec.chroma_format_idc == 3 {
            writer.write_bit(u8::from(spec.separate_colour_plane));
        }
        writer.write_ue(spec.bit_depth_luma_minus8);
        writer.write_ue(spec.bit_depth_chroma_minus8);
        writer.write_bit(0);
        if spec.scaling_list_zero_scale {
            // se(-8) は codeNum 16 。 (8 + (-8) + 256) の剰余が 0 になり、残りの係数は無い
            writer.write_bit(1);
            let list_count = if spec.chroma_format_idc == 3 { 12 } else { 8 };
            writer.write_bit(1);
            writer.write_ue(16);
            for _ in 1..list_count {
                writer.write_bit(0);
            }
        } else {
            writer.write_bit(0);
        }
    }
    writer.write_ue(0);
    writer.write_ue(spec.pic_order_cnt_type);
    if spec.pic_order_cnt_type == 0 {
        writer.write_ue(spec.log2_max_pic_order_cnt_lsb_minus4);
    }
    writer.write_ue(spec.max_num_ref_frames);
    writer.write_bit(0);
    writer.write_ue(spec.pic_width_in_mbs_minus1);
    writer.write_ue(spec.pic_height_in_map_units_minus1);
    writer.write_bit(u8::from(spec.frame_mbs_only));
    if !spec.frame_mbs_only {
        writer.write_bit(0);
    }
    writer.write_bit(1);
    writer.write_bit(u8::from(spec.crop.is_some()));
    if let Some(crop) = spec.crop {
        for offset in crop {
            writer.write_ue(offset);
        }
    }
    writer.write_bit(u8::from(spec.timing.is_some()));
    if let Some((num_units, time_scale)) = spec.timing {
        write_avc_vui(&mut writer, spec, num_units, time_scale);
    }
    to_nal(&[0x67], &writer.finish())
}

/// VUI を timing info まで書く 。 `vui_cut` の欄は最後まで書かない
fn write_avc_vui(writer: &mut BitWriter, spec: &AvcSpsSpec, num_units: u32, time_scale: u32) {
    if spec.vui_cut == Some(AvcVuiCut::ExtendedSar) {
        writer.write_bit(1);
        writer.write_bits(255, 8);
        writer.write_bits(0, 8);
        return;
    }
    if spec.vui_cut == Some(AvcVuiCut::ColourDescription) {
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
    writer.write_bit(1);
    writer.write_bits(u64::from(num_units), 32);
    if spec.vui_cut != Some(AvcVuiCut::TimeScale) {
        writer.write_bits(u64::from(time_scale), 32);
    }
}

/// H.264 PPS の NAL ユニットを作る
pub fn avc_pps(pps_id: u32, sps_id: u32, cabac: bool) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_ue(pps_id);
    writer.write_ue(sps_id);
    writer.write_bit(u8::from(cabac));
    to_nal(&[0x68], &writer.finish())
}
