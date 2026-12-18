//! H.265 の NAL ヘッダー、VPS / SPS / PPS、Annex B、hvcC
//!
//! 構文と意味規定は ITU-T H.265 の 7.3 / 7.4 と Annex B / Annex E、hvcC は
//! ISO/IEC 14496-15 の 8.3.2.1 と 8.4.1.1.1。いずれも改訂で変わる可能性がある。
//! Python に返すフィールド名は、既存のパーサが返している名前に合わせる。

use crate::bitstream::{
    BitReader, in_range, in_range_u8, invalid, remove_emulation_prevention_bytes,
};
use crate::error::Error;
use crate::nal::{self, LengthSize};

/// VPS の NAL ユニットタイプ (ITU-T H.265 7.4.2.2 の nal_unit_type 32)
const NAL_VPS: u8 = 32;
/// SPS の NAL ユニットタイプ (nal_unit_type 33)
const NAL_SPS: u8 = 33;
/// PPS の NAL ユニットタイプ (nal_unit_type 34)
const NAL_PPS: u8 = 34;
/// IRAP の最初の nal_unit_type (BLA_W_LP)
const IRAP_MIN: u8 = 16;
/// IRAP の最後の nal_unit_type (RSV_IRAP_VCL23)
const IRAP_MAX: u8 = 23;

/// H.265 の VPS から取り出した値
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcVpsInfo {
    /// `vps_video_parameter_set_id` (0 から 15)
    pub vps_id: u8,
    /// `vps_max_layers_minus1` (0 から 62)
    pub max_layers_minus1: u8,
    /// `vps_max_sub_layers_minus1` (0 から 6)
    pub max_sub_layers_minus1: u8,
}

/// H.265 の SPS から取り出した値
///
/// 寸法は conformance window 適用後。`framerate` は VUI の timing info があるときだけ持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HevcSpsInfo {
    /// `sps_seq_parameter_set_id` (0 から 15)
    pub sps_id: u8,
    /// `sps_video_parameter_set_id` (0 から 15)
    pub vps_id: u8,
    /// conformance window 適用後の幅
    pub width: u32,
    /// conformance window 適用後の高さ
    pub height: u32,
    /// 輝度のビット深度
    pub bit_depth_luma: u8,
    /// 色差のビット深度
    pub bit_depth_chroma: u8,
    /// `chroma_format_idc` (0 から 3)
    pub chroma_format_idc: u8,
    /// `general_profile_idc`
    pub general_profile_idc: u8,
    /// `general_level_idc`
    pub general_level_idc: u8,
    /// `general_tier_flag`
    pub general_tier_flag: u8,
    /// フレームレート。VUI または timing info がないときは None
    ///
    /// 値は `vui_time_scale / vui_num_units_in_tick` (ITU-T H.265 Annex E.2.1)。
    pub framerate: Option<f64>,
}

/// hvcC を書くために SPS から追加で読む値
struct HevcSps {
    info: HevcSpsInfo,
    general_profile_space: u8,
    general_profile_compatibility_flags: u32,
    general_constraint_indicator_flags: u64,
    sps_max_sub_layers_minus1: u8,
    sps_temporal_id_nesting_flag: u8,
    bit_depth_luma_minus8: u8,
    bit_depth_chroma_minus8: u8,
}

/// H.265 の PPS から取り出した値
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcPpsInfo {
    /// `pps_pic_parameter_set_id` (0 から 63)
    pub pps_id: u8,
    /// `pps_seq_parameter_set_id` (0 から 15)
    pub sps_id: u8,
}

/// H.265 の NAL ヘッダー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcNalUnitHeader {
    /// `nal_unit_type` (6 ビット)
    pub nal_unit_type: u8,
    /// `nuh_layer_id`
    pub nuh_layer_id: u8,
    /// `nuh_temporal_id_plus1`
    pub nuh_temporal_id_plus1: u8,
    /// nal_unit_type が 16 から 23 (BLA_W_LP から RSV_IRAP_VCL23) か
    pub is_irap: bool,
    /// IRAP、VPS、SPS のいずれか
    pub is_key_frame: bool,
}

/// Annex B の H.265 バイト列から集めたパラメーターセット
///
/// `vps` / `sps` / `pps` は、解析に成功した最後のパラメーターセット。失敗したものは無視する。
#[derive(Debug, Clone, PartialEq)]
pub struct HevcAnnexBInfo {
    /// 最後に解析できた VPS
    pub vps: Option<HevcVpsInfo>,
    /// 最後に解析できた SPS
    pub sps: Option<HevcSpsInfo>,
    /// 最後に解析できた PPS
    pub pps: Option<HevcPpsInfo>,
    /// 2 バイト以上の NAL ユニットのヘッダー
    pub nal_units: Vec<HevcNalUnitHeader>,
}

/// hvcC から集めたパラメーターセット
#[derive(Debug, Clone, PartialEq)]
pub struct HevcDescriptionInfo {
    /// 最後に解析できた VPS
    pub vps: Option<HevcVpsInfo>,
    /// 最後に解析できた SPS
    pub sps: Option<HevcSpsInfo>,
    /// 最後に解析できた PPS
    pub pps: Option<HevcPpsInfo>,
    /// 2 バイト以上の NAL ユニットのヘッダー
    pub nal_units: Vec<HevcNalUnitHeader>,
    /// `lengthSizeMinusOne + 1`。値域は検査しない (reserved の 3 もあり得る)
    pub length_size: u8,
}

/// NAL ヘッダーの 2 バイトから欄を取り出す
///
/// 2 バイト未満はエラーにする。`forbidden_zero_bit` は検査しない。
pub fn parse_hevc_nal_unit_header(data: &[u8]) -> Result<HevcNalUnitHeader, Error> {
    let Some(bytes) = data.get(..2) else {
        return Err(invalid("HEVC NAL unit header is shorter than 2 bytes"));
    };
    let nal_unit_type = (bytes[0] >> 1) & 0x3F;
    let is_irap = (IRAP_MIN..=IRAP_MAX).contains(&nal_unit_type);
    Ok(HevcNalUnitHeader {
        nal_unit_type,
        nuh_layer_id: ((bytes[0] & 0x01) << 5) | (bytes[1] >> 3),
        nuh_temporal_id_plus1: bytes[1] & 0x07,
        is_irap,
        is_key_frame: is_irap || nal_unit_type == NAL_VPS || nal_unit_type == NAL_SPS,
    })
}

/// NAL ヘッダー付きの VPS を解析する
///
/// 返す欄 (`vps_max_sub_layers_minus1` まで) を読み切る前に切れたデータはエラーにする。
pub fn parse_hevc_vps(data: &[u8]) -> Result<HevcVpsInfo, Error> {
    if data.is_empty() {
        return Err(invalid("VPS data is empty"));
    }
    let rbsp = rbsp_after_header(data)?;
    let mut reader = BitReader::new(&rbsp);
    // vps_video_parameter_set_id は 4 ビットで 0 から 15 (7.4.3.1)
    let vps_id = reader.read_bits_u32(4)? as u8;
    let _vps_base_layer_internal_flag = reader.read_bit()?;
    let _vps_base_layer_available_flag = reader.read_bit()?;
    // vps_max_layers_minus1 は 0 から 62、vps_max_sub_layers_minus1 は 0 から 6
    let max_layers_minus1 = in_range_u8(reader.read_bits_u32(6)?, 0, 62, "vps_max_layers_minus1")?;
    let max_sub_layers_minus1 =
        in_range_u8(reader.read_bits_u32(3)?, 0, 6, "vps_max_sub_layers_minus1")?;
    Ok(HevcVpsInfo {
        vps_id,
        max_layers_minus1,
        max_sub_layers_minus1,
    })
}

/// NAL ヘッダー付きの SPS を解析する
///
/// VUI がある場合は timing info の `vui_time_scale` まで読む。途中で切れたデータはエラーにする。
/// sub-layer の profile_tier_level は 7.3.3 のとおり読み飛ばす。
pub fn parse_hevc_sps(data: &[u8]) -> Result<HevcSpsInfo, Error> {
    Ok(parse_hevc_sps_full(data)?.info)
}

/// NAL ヘッダー付きの PPS を解析する
///
/// `pps_seq_parameter_set_id` までを読み切る前に切れたデータはエラーにする。
pub fn parse_hevc_pps(data: &[u8]) -> Result<HevcPpsInfo, Error> {
    if data.is_empty() {
        return Err(invalid("PPS data is empty"));
    }
    let rbsp = rbsp_after_header(data)?;
    let mut reader = BitReader::new(&rbsp);
    // pps_pic_parameter_set_id は 0 から 63、pps_seq_parameter_set_id は 0 から 15 (7.4.3.3.1)
    let pps_id = in_range_u8(reader.read_ue()?, 0, 63, "pps_pic_parameter_set_id")?;
    let sps_id = in_range_u8(reader.read_ue()?, 0, 15, "pps_seq_parameter_set_id")?;
    Ok(HevcPpsInfo { pps_id, sps_id })
}

/// Annex B の H.265 バイト列を解析する
///
/// 空のデータはエラーにする。2 バイト未満の NAL ユニットは `nal_units` に含めない。
/// パラメーターセットの解析に失敗しても、その NAL ユニットは無視して続ける。
pub fn parse_hevc_annexb(data: &[u8]) -> Result<HevcAnnexBInfo, Error> {
    if data.is_empty() {
        return Err(invalid("Annex B data is empty"));
    }
    let mut info = HevcAnnexBInfo {
        vps: None,
        sps: None,
        pps: None,
        nal_units: Vec::new(),
    };
    for nal in nal::annexb_nal_units(data) {
        if nal.len() < 2 {
            continue;
        }
        let header = parse_hevc_nal_unit_header(nal)?;
        info.nal_units.push(header);
        match header.nal_unit_type {
            NAL_VPS => {
                if let Ok(vps) = parse_hevc_vps(nal) {
                    info.vps = Some(vps);
                }
            }
            NAL_SPS => {
                if let Ok(sps) = parse_hevc_sps(nal) {
                    info.sps = Some(sps);
                }
            }
            NAL_PPS => {
                if let Ok(pps) = parse_hevc_pps(nal) {
                    info.pps = Some(pps);
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

/// hvcC (HEVCDecoderConfigurationRecord) を解析する
///
/// 23 バイト未満はエラーにする。配列や NAL ユニットが途中で切れたら、その位置でやめて
/// そこまでの結果を返す。切れた NAL ユニットの中身を次の配列として読み直さない。
/// 2 バイト未満の NAL ユニットは `nal_units` に含めない。
/// どのパラメーターセットとして解析するかは、配列ヘッダーの NAL ユニットタイプで決める。
pub fn parse_hevc_description(data: &[u8]) -> Result<HevcDescriptionInfo, Error> {
    if data.len() < 23 {
        return Err(invalid("hvcC data is shorter than 23 bytes"));
    }
    let mut info = HevcDescriptionInfo {
        vps: None,
        sps: None,
        pps: None,
        nal_units: Vec::new(),
        // 8.3.2.1.2 の lengthSizeMinusOne は 21 バイト目の下位 2 ビット
        length_size: (data[21] & 0x03) + 1,
    };
    let num_arrays = data[22];
    let mut offset: usize = 23;
    for _ in 0..num_arrays {
        let Some(header_end) = offset.checked_add(3) else {
            return Ok(info);
        };
        let Some(header_bytes) = data.get(offset..header_end) else {
            return Ok(info);
        };
        let array_type = header_bytes[0] & 0x3F;
        let num_nalus = u16::from_be_bytes([header_bytes[1], header_bytes[2]]);
        offset += 3;
        for _ in 0..num_nalus {
            let Some(nal) = read_counted_nal(data, &mut offset) else {
                return Ok(info);
            };
            if nal.len() < 2 {
                continue;
            }
            info.nal_units.push(parse_hevc_nal_unit_header(nal)?);
            match array_type {
                NAL_VPS => {
                    if let Ok(vps) = parse_hevc_vps(nal) {
                        info.vps = Some(vps);
                    }
                }
                NAL_SPS => {
                    if let Ok(sps) = parse_hevc_sps(nal) {
                        info.sps = Some(sps);
                    }
                }
                NAL_PPS => {
                    if let Ok(pps) = parse_hevc_pps(nal) {
                        info.pps = Some(pps);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(info)
}

/// VPS / SPS / PPS のリストから hvcC を作る
///
/// リストの要素は開始コードを含まない EBSP。どれかが空、NAL ユニットタイプがリストと違う、
/// 先頭の SPS の解析に失敗した場合はエラーにする。プロファイルと寸法の欄は先頭の SPS から取る。
///
/// 固定する欄は、ISO/IEC 14496-15:2022 の次の規定による。
///
/// - `min_spatial_segmentation_idc` は 0 (8.3.2.1.1。0 は空間分割の下限)
/// - `parallelismType` は 0 (8.3.2.1.3。混合または不明なら 0)
/// - `avgFrameRate` と `constantFrameRate` は 0 (8.3.2.1.3。平均フレームレートの指定なし、一定かどうか不明)
/// - 配列の `array_completeness` は 1 (8.4.1.1.1 の hvc1)
pub fn build_hevc_description(
    vps_list: &[&[u8]],
    sps_list: &[&[u8]],
    pps_list: &[&[u8]],
    length_size: LengthSize,
) -> Result<Vec<u8>, Error> {
    let Some(first_sps) = sps_list.first() else {
        return Err(invalid("SPS list is empty"));
    };
    if vps_list.is_empty() {
        return Err(invalid("VPS list is empty"));
    }
    if pps_list.is_empty() {
        return Err(invalid("PPS list is empty"));
    }
    check_parameter_sets(vps_list, NAL_VPS)?;
    check_parameter_sets(sps_list, NAL_SPS)?;
    check_parameter_sets(pps_list, NAL_PPS)?;
    let sps = parse_hevc_sps_full(first_sps)?;
    // bitDepthLumaMinus8 / bitDepthChromaMinus8 は unsigned int(3) (8.3.2.1.2)
    if sps.bit_depth_luma_minus8 > 7 {
        return Err(invalid("bit_depth_luma_minus8 does not fit in hvcC"));
    }
    if sps.bit_depth_chroma_minus8 > 7 {
        return Err(invalid("bit_depth_chroma_minus8 does not fit in hvcC"));
    }

    let mut out = Vec::new();
    out.push(1);
    out.push(
        (sps.general_profile_space << 6)
            | (sps.info.general_tier_flag << 5)
            | sps.info.general_profile_idc,
    );
    out.extend_from_slice(&sps.general_profile_compatibility_flags.to_be_bytes());
    push_u48(&mut out, sps.general_constraint_indicator_flags);
    out.push(sps.info.general_level_idc);
    // 上位 4 ビットは 1111、min_spatial_segmentation_idc は 0
    out.extend_from_slice(&0xF000u16.to_be_bytes());
    // 上位 6 ビットは 111111、parallelismType は 0
    out.push(0xFC);
    out.push(0xFC | sps.info.chroma_format_idc);
    out.push(0xF8 | sps.bit_depth_luma_minus8);
    out.push(0xF8 | sps.bit_depth_chroma_minus8);
    // avgFrameRate は 0
    out.extend_from_slice(&0u16.to_be_bytes());
    // constantFrameRate 0、numTemporalLayers、temporalIdNested、lengthSizeMinusOne
    let num_temporal_layers = sps.sps_max_sub_layers_minus1 + 1;
    out.push(
        (num_temporal_layers << 3)
            | (sps.sps_temporal_id_nesting_flag << 2)
            | length_size.length_size_minus_one(),
    );
    out.push(3);
    push_nal_array(&mut out, NAL_VPS, vps_list)?;
    push_nal_array(&mut out, NAL_SPS, sps_list)?;
    push_nal_array(&mut out, NAL_PPS, pps_list)?;
    Ok(out)
}

fn parse_hevc_sps_full(data: &[u8]) -> Result<HevcSps, Error> {
    if data.is_empty() {
        return Err(invalid("SPS data is empty"));
    }
    let rbsp = rbsp_after_header(data)?;
    let mut reader = BitReader::new(&rbsp);

    let vps_id = reader.read_bits_u32(4)? as u8;
    // sps_max_sub_layers_minus1 は 0 から 6。profile_tier_level の繰り返し回数になる (7.4.3.2.1)
    let sps_max_sub_layers_minus1 =
        in_range_u8(reader.read_bits_u32(3)?, 0, 6, "sps_max_sub_layers_minus1")?;
    let sps_temporal_id_nesting_flag = reader.read_bit()?;
    let profile = read_profile_tier_level(&mut reader, sps_max_sub_layers_minus1)?;

    // sps_seq_parameter_set_id は 0 から 15
    let sps_id = in_range_u8(reader.read_ue()?, 0, 15, "sps_seq_parameter_set_id")?;
    // chroma_format_idc は 0 から 3。3 のときだけ separate_colour_plane_flag がある
    let chroma_format_idc = in_range(reader.read_ue()?, 0, 3, "chroma_format_idc")?;
    if chroma_format_idc == 3 {
        let _separate_colour_plane_flag = reader.read_bit()?;
    }
    let pic_width_in_luma_samples = reader.read_ue()?;
    let pic_height_in_luma_samples = reader.read_ue()?;
    if pic_width_in_luma_samples == 0 || pic_height_in_luma_samples == 0 {
        return Err(invalid("coded width and height must be non-zero"));
    }
    let conformance_window_flag = reader.read_bit()?;
    let crop = if conformance_window_flag != 0 {
        Some(Crop {
            left: reader.read_ue()?,
            right: reader.read_ue()?,
            top: reader.read_ue()?,
            bottom: reader.read_ue()?,
        })
    } else {
        None
    };
    // bit_depth_*_minus8 は 0 から 8 (7.4.3.2.1)。hvcC の 3 ビット欄に入るかは生成のときに見る
    let bit_depth_luma_minus8 = in_range_u8(reader.read_ue()?, 0, 8, "bit_depth_luma_minus8")?;
    let bit_depth_chroma_minus8 = in_range_u8(reader.read_ue()?, 0, 8, "bit_depth_chroma_minus8")?;
    let (width, height) = cropped_dimensions(
        pic_width_in_luma_samples,
        pic_height_in_luma_samples,
        chroma_format_idc,
        crop,
    )?;

    // ここから VUI の timing info まで、値は使わなくても 7.3.2.2.1 のとおり読む
    let log2_max_pic_order_cnt_lsb_minus4 = in_range(
        reader.read_ue()?,
        0,
        12,
        "log2_max_pic_order_cnt_lsb_minus4",
    )?;
    read_sub_layer_ordering(&mut reader, sps_max_sub_layers_minus1)?;
    let _log2_min_luma_coding_block_size_minus3 = reader.read_ue()?;
    let _log2_diff_max_min_luma_coding_block_size = reader.read_ue()?;
    let _log2_min_luma_transform_block_size_minus2 = reader.read_ue()?;
    let _log2_diff_max_min_luma_transform_block_size = reader.read_ue()?;
    let _max_transform_hierarchy_depth_inter = reader.read_ue()?;
    let _max_transform_hierarchy_depth_intra = reader.read_ue()?;
    if reader.read_bit()? != 0 && reader.read_bit()? != 0 {
        read_scaling_list_data(&mut reader)?;
    }
    let _amp_enabled_flag = reader.read_bit()?;
    let _sample_adaptive_offset_enabled_flag = reader.read_bit()?;
    if reader.read_bit()? != 0 {
        reader.skip_bits(8)?;
        let _log2_min_pcm_luma_coding_block_size_minus3 = reader.read_ue()?;
        let _log2_diff_max_min_pcm_luma_coding_block_size = reader.read_ue()?;
        let _pcm_loop_filter_disabled_flag = reader.read_bit()?;
    }
    // num_short_term_ref_pic_sets は 0 から 64。続く st_ref_pic_set の個数になる
    let num_short_term_ref_pic_sets =
        in_range(reader.read_ue()?, 0, 64, "num_short_term_ref_pic_sets")?;
    let mut ref_pic_sets = Vec::new();
    for index in 0..num_short_term_ref_pic_sets {
        let set = read_st_ref_pic_set(&mut reader, index, &ref_pic_sets)?;
        ref_pic_sets.push(set);
    }
    if reader.read_bit()? != 0 {
        // num_long_term_ref_pics_sps は 0 から 32。POC のビット幅は log2_max_pic_order_cnt_lsb
        let num_long_term_ref_pics_sps =
            in_range(reader.read_ue()?, 0, 32, "num_long_term_ref_pics_sps")?;
        let poc_bits = log2_max_pic_order_cnt_lsb_minus4 + 4;
        for _ in 0..num_long_term_ref_pics_sps {
            reader.skip_bits(poc_bits)?;
            let _used_by_curr_pic_lt_sps_flag = reader.read_bit()?;
        }
    }
    let _sps_temporal_mvp_enabled_flag = reader.read_bit()?;
    let _strong_intra_smoothing_enabled_flag = reader.read_bit()?;
    let framerate = if reader.read_bit()? != 0 {
        read_vui_framerate(&mut reader)?
    } else {
        None
    };

    Ok(HevcSps {
        info: HevcSpsInfo {
            sps_id,
            vps_id,
            width,
            height,
            bit_depth_luma: bit_depth_luma_minus8 + 8,
            bit_depth_chroma: bit_depth_chroma_minus8 + 8,
            chroma_format_idc: chroma_format_idc as u8,
            general_profile_idc: profile.general_profile_idc,
            general_level_idc: profile.general_level_idc,
            general_tier_flag: profile.general_tier_flag,
            framerate,
        },
        general_profile_space: profile.general_profile_space,
        general_profile_compatibility_flags: profile.general_profile_compatibility_flags,
        general_constraint_indicator_flags: profile.general_constraint_indicator_flags,
        sps_max_sub_layers_minus1,
        sps_temporal_id_nesting_flag,
        bit_depth_luma_minus8,
        bit_depth_chroma_minus8,
    })
}

struct ProfileTierLevel {
    general_profile_space: u8,
    general_tier_flag: u8,
    general_profile_idc: u8,
    general_profile_compatibility_flags: u32,
    general_constraint_indicator_flags: u64,
    general_level_idc: u8,
}

/// `profile_tier_level(1, max_sub_layers_minus1)` を読む (7.3.3)
///
/// sub-layer のプロファイルは 88 ビット、レベルは 8 ビット。フラグが 1 のときだけ読み飛ばす。
fn read_profile_tier_level(
    reader: &mut BitReader<'_>,
    max_sub_layers_minus1: u8,
) -> Result<ProfileTierLevel, Error> {
    let general_profile_space = reader.read_bits_u32(2)? as u8;
    let general_tier_flag = reader.read_bit()?;
    let general_profile_idc = reader.read_bits_u32(5)? as u8;
    let general_profile_compatibility_flags = reader.read_bits_u32(32)?;
    let general_constraint_indicator_flags = reader.read_bits(48)?;
    let general_level_idc = reader.read_bits_u32(8)? as u8;

    let mut sub_layer_profile_present = [0u8; 7];
    let mut sub_layer_level_present = [0u8; 7];
    for index in 0..usize::from(max_sub_layers_minus1) {
        sub_layer_profile_present[index] = reader.read_bit()?;
        sub_layer_level_present[index] = reader.read_bit()?;
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            reader.skip_bits(2)?;
        }
    }
    for index in 0..usize::from(max_sub_layers_minus1) {
        if sub_layer_profile_present[index] != 0 {
            // sub_layer_profile_space から constraint までが 2 + 1 + 5 + 32 + 48 = 88 ビット
            reader.skip_bits(88)?;
        }
        if sub_layer_level_present[index] != 0 {
            reader.skip_bits(8)?;
        }
    }
    Ok(ProfileTierLevel {
        general_profile_space,
        general_tier_flag,
        general_profile_idc,
        general_profile_compatibility_flags,
        general_constraint_indicator_flags,
        general_level_idc,
    })
}

fn read_sub_layer_ordering(
    reader: &mut BitReader<'_>,
    max_sub_layers_minus1: u8,
) -> Result<(), Error> {
    let present = reader.read_bit()?;
    let start = if present != 0 {
        0
    } else {
        max_sub_layers_minus1
    };
    for _ in start..=max_sub_layers_minus1 {
        // 上限はレベルや他の構文要素から決まるので検査しない
        let _sps_max_dec_pic_buffering_minus1 = reader.read_ue()?;
        let _sps_max_num_reorder_pics = reader.read_ue()?;
        let _sps_max_latency_increase_plus1 = reader.read_ue()?;
    }
    Ok(())
}

/// `scaling_list_data` を読み飛ばす (7.3.4)
///
/// 係数の値は後続のビット数を変えない。sizeId 3 の行列は 3 つおき。
fn read_scaling_list_data(reader: &mut BitReader<'_>) -> Result<(), Error> {
    for size_id in 0..4 {
        let mut matrix_id = 0;
        while matrix_id < 6 {
            if reader.read_bit()? == 0 {
                let _scaling_list_pred_matrix_id_delta = reader.read_ue()?;
            } else {
                // coefNum = Min(64, 1 << (4 + sizeId * 2))。sizeId 0 だけ 16 で、それ以外は 64
                let coef_num = if size_id == 0 { 16 } else { 64 };
                if size_id > 1 {
                    let _scaling_list_dc_coef_minus8 = reader.read_se()?;
                }
                for _ in 0..coef_num {
                    let _scaling_list_delta_coef = reader.read_se()?;
                }
            }
            matrix_id += if size_id == 3 { 3 } else { 1 };
        }
    }
    Ok(())
}

/// 短期参照ピクチャセットの POC 差
///
/// 次のセットを予測するときのループ回数は、ここから導く NumDeltaPocs になる。
struct ShortTermRefPicSet {
    delta_poc_s0: Vec<i32>,
    delta_poc_s1: Vec<i32>,
}

/// `st_ref_pic_set` を読む (7.3.7 / 7.4.8)
///
/// SPS の中では `stRpsIdx == num_short_term_ref_pic_sets` にならないので、`delta_idx_minus1` は読まない。
/// 予測元は直前のセット。`num_negative_pics` と `num_positive_pics` の上限は他の構文要素から決まるので検査しない。
/// 予測で導出した POC 差が 0 のエントリは NumNegativePics にも NumPositivePics にも入れない (7.4.8)。
fn read_st_ref_pic_set(
    reader: &mut BitReader<'_>,
    index: u32,
    sets: &[ShortTermRefPicSet],
) -> Result<ShortTermRefPicSet, Error> {
    let predict = index != 0 && reader.read_bit()? != 0;
    if predict {
        let delta_rps_sign = reader.read_bit()?;
        let abs_delta_rps = i64::from(reader.read_ue()?)
            .checked_add(1)
            .ok_or_else(|| invalid("delta POC does not fit in i64"))?;
        // deltaRps = (1 - 2 * delta_rps_sign) * (abs_delta_rps_minus1 + 1)
        let delta_rps = if delta_rps_sign == 0 {
            abs_delta_rps
        } else {
            -abs_delta_rps
        };
        let reference = &sets[(index - 1) as usize];
        let num_negative = reference.delta_poc_s0.len();
        let num_delta = reference
            .delta_poc_s0
            .len()
            .checked_add(reference.delta_poc_s1.len())
            .ok_or_else(|| invalid("NumDeltaPocs does not fit in usize"))?;
        let mut use_delta = Vec::new();
        let mut delta_index = 0usize;
        loop {
            let used = reader.read_bit()?;
            // used_by_curr_pic_flag が 1 のとき use_delta_flag は存在せず、1 とみなす
            use_delta.push(if used == 0 { reader.read_bit()? } else { 1 });
            if delta_index == num_delta {
                break;
            }
            delta_index += 1;
        }
        return derive_predicted_ref_pic_set(reference, delta_rps, &use_delta, num_negative);
    }

    let num_negative_pics = reader.read_ue()?;
    let num_positive_pics = reader.read_ue()?;
    let mut delta_poc_s0 = Vec::new();
    let mut previous = 0i64;
    let mut index = 0u32;
    while index < num_negative_pics {
        let step = i64::from(reader.read_ue()?)
            .checked_add(1)
            .ok_or_else(|| invalid("delta POC does not fit in i64"))?;
        let poc = if delta_poc_s0.is_empty() {
            step.checked_neg()
                .ok_or_else(|| invalid("delta POC does not fit in i64"))?
        } else {
            previous
                .checked_sub(step)
                .ok_or_else(|| invalid("delta POC does not fit in i64"))?
        };
        delta_poc_s0.push(poc_i32(poc)?);
        previous = poc;
        let _used_by_curr_pic_s0_flag = reader.read_bit()?;
        index += 1;
    }
    let mut delta_poc_s1 = Vec::new();
    previous = 0;
    index = 0;
    while index < num_positive_pics {
        let step = i64::from(reader.read_ue()?)
            .checked_add(1)
            .ok_or_else(|| invalid("delta POC does not fit in i64"))?;
        let poc = if delta_poc_s1.is_empty() {
            step
        } else {
            previous
                .checked_add(step)
                .ok_or_else(|| invalid("delta POC does not fit in i64"))?
        };
        delta_poc_s1.push(poc_i32(poc)?);
        previous = poc;
        let _used_by_curr_pic_s1_flag = reader.read_bit()?;
        index += 1;
    }
    Ok(ShortTermRefPicSet {
        delta_poc_s0,
        delta_poc_s1,
    })
}

/// 予測した短期参照ピクチャセットの POC 差を導く (7.4.8)
///
/// `dPoc` が 0 のエントリはどちらのリストにも入れない。
fn derive_predicted_ref_pic_set(
    reference: &ShortTermRefPicSet,
    delta_rps: i64,
    use_delta: &[u8],
    num_negative: usize,
) -> Result<ShortTermRefPicSet, Error> {
    let mut delta_poc_s0 = Vec::new();
    let mut positive_index = reference.delta_poc_s1.len();
    while positive_index > 0 {
        positive_index -= 1;
        let d_poc = add_delta(reference.delta_poc_s1[positive_index], delta_rps)?;
        let flag_index = num_negative + positive_index;
        if d_poc < 0 && use_delta[flag_index] != 0 {
            delta_poc_s0.push(poc_i32(d_poc)?);
        }
    }
    if delta_rps < 0 && use_delta[use_delta.len() - 1] != 0 {
        delta_poc_s0.push(poc_i32(delta_rps)?);
    }
    for (index, delta_poc) in reference.delta_poc_s0.iter().enumerate() {
        let d_poc = add_delta(*delta_poc, delta_rps)?;
        if d_poc < 0 && use_delta[index] != 0 {
            delta_poc_s0.push(poc_i32(d_poc)?);
        }
    }

    let mut delta_poc_s1 = Vec::new();
    let mut negative_index = reference.delta_poc_s0.len();
    while negative_index > 0 {
        negative_index -= 1;
        let d_poc = add_delta(reference.delta_poc_s0[negative_index], delta_rps)?;
        if d_poc > 0 && use_delta[negative_index] != 0 {
            delta_poc_s1.push(poc_i32(d_poc)?);
        }
    }
    if delta_rps > 0 && use_delta[use_delta.len() - 1] != 0 {
        delta_poc_s1.push(poc_i32(delta_rps)?);
    }
    for (index, delta_poc) in reference.delta_poc_s1.iter().enumerate() {
        let d_poc = add_delta(*delta_poc, delta_rps)?;
        let flag_index = num_negative + index;
        if d_poc > 0 && use_delta[flag_index] != 0 {
            delta_poc_s1.push(poc_i32(d_poc)?);
        }
    }
    Ok(ShortTermRefPicSet {
        delta_poc_s0,
        delta_poc_s1,
    })
}

fn add_delta(base: i32, delta: i64) -> Result<i64, Error> {
    i64::from(base)
        .checked_add(delta)
        .ok_or_else(|| invalid("delta POC does not fit in i64"))
}

fn poc_i32(value: i64) -> Result<i32, Error> {
    i32::try_from(value).map_err(|_| invalid("delta POC does not fit in i32"))
}

struct Crop {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

/// conformance window 適用後の寸法 (7.4.3.2.1 と Table 6-1)
///
/// クロップが符号化サイズ以上の場合と、結果が `u32` に収まらない場合はエラーにする。
fn cropped_dimensions(
    pic_width: u32,
    pic_height: u32,
    chroma_format_idc: u32,
    crop: Option<Crop>,
) -> Result<(u32, u32), Error> {
    let (sub_width_c, sub_height_c) = match chroma_format_idc {
        1 => (2u64, 2u64),
        2 => (2, 1),
        _ => (1, 1),
    };
    let Some(crop) = crop else {
        return Ok((pic_width, pic_height));
    };
    let crop_x = sub_width_c * (u64::from(crop.left) + u64::from(crop.right));
    let crop_y = sub_height_c * (u64::from(crop.top) + u64::from(crop.bottom));
    if crop_x >= u64::from(pic_width) {
        return Err(invalid(
            "conformance window is greater than or equal to the coded width",
        ));
    }
    if crop_y >= u64::from(pic_height) {
        return Err(invalid(
            "conformance window is greater than or equal to the coded height",
        ));
    }
    let width = u32::try_from(u64::from(pic_width) - crop_x)
        .map_err(|_| invalid("frame width does not fit in u32"))?;
    let height = u32::try_from(u64::from(pic_height) - crop_y)
        .map_err(|_| invalid("frame height does not fit in u32"))?;
    Ok((width, height))
}

/// VUI を timing info の 2 つの時計欄まで読み、フレームレートを返す (Annex E.2)
///
/// `vui_num_units_in_tick` と `vui_time_scale` は 0 より大きい (E.2.1)。
/// フレームレートは `vui_time_scale / vui_num_units_in_tick` で決まるので、
/// その後ろの `vui_poc_proportional_to_timing_flag` と HRD は読まない。
fn read_vui_framerate(reader: &mut BitReader<'_>) -> Result<Option<f64>, Error> {
    if reader.read_bit()? != 0 {
        let aspect_ratio_idc = reader.read_bits_u32(8)?;
        if aspect_ratio_idc == 255 {
            reader.skip_bits(32)?;
        }
    }
    if reader.read_bit()? != 0 {
        let _overscan_appropriate_flag = reader.read_bit()?;
    }
    if reader.read_bit()? != 0 {
        let _video_format = reader.read_bits_u32(3)?;
        let _video_full_range_flag = reader.read_bit()?;
        if reader.read_bit()? != 0 {
            reader.skip_bits(24)?;
        }
    }
    if reader.read_bit()? != 0 {
        let _chroma_sample_loc_type_top_field = reader.read_ue()?;
        let _chroma_sample_loc_type_bottom_field = reader.read_ue()?;
    }
    let _neutral_chroma_indication_flag = reader.read_bit()?;
    let _field_seq_flag = reader.read_bit()?;
    let _frame_field_info_present_flag = reader.read_bit()?;
    if reader.read_bit()? != 0 {
        let _def_disp_win_left_offset = reader.read_ue()?;
        let _def_disp_win_right_offset = reader.read_ue()?;
        let _def_disp_win_top_offset = reader.read_ue()?;
        let _def_disp_win_bottom_offset = reader.read_ue()?;
    }
    if reader.read_bit()? == 0 {
        return Ok(None);
    }
    let num_units_in_tick = reader.read_bits_u32(32)?;
    let time_scale = reader.read_bits_u32(32)?;
    if num_units_in_tick == 0 {
        return Err(invalid("vui_num_units_in_tick must be greater than 0"));
    }
    if time_scale == 0 {
        return Err(invalid("vui_time_scale must be greater than 0"));
    }
    Ok(Some(f64::from(time_scale) / f64::from(num_units_in_tick)))
}

fn rbsp_after_header(data: &[u8]) -> Result<Vec<u8>, Error> {
    let Some(payload) = data.get(2..) else {
        return Err(invalid("NAL unit is shorter than the header"));
    };
    Ok(remove_emulation_prevention_bytes(payload))
}

/// 16 ビット長の NAL ユニットを 1 つ読む
///
/// 長さ欄か本体が途中で切れていたら None。長さ 0 は空のスライスを返す。
fn read_counted_nal<'a>(data: &'a [u8], offset: &mut usize) -> Option<&'a [u8]> {
    let len_end = offset.checked_add(2)?;
    let len_bytes = data.get(*offset..len_end)?;
    let len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
    *offset = len_end;
    let nal_end = offset.checked_add(len)?;
    let nal = data.get(*offset..nal_end)?;
    *offset = nal_end;
    Some(nal)
}

fn check_parameter_sets(list: &[&[u8]], nal_unit_type: u8) -> Result<(), Error> {
    for nal in list {
        if nal.is_empty() {
            return Err(invalid("parameter set is empty"));
        }
        if nal.len() > usize::from(u16::MAX) {
            return Err(invalid("parameter set is longer than 65535 bytes"));
        }
        let header = parse_hevc_nal_unit_header(nal)?;
        if header.nal_unit_type != nal_unit_type {
            return Err(invalid(
                "parameter set NAL unit type does not match the list",
            ));
        }
    }
    Ok(())
}

fn push_u48(out: &mut Vec<u8>, value: u64) {
    for shift in [40, 32, 24, 16, 8, 0] {
        out.push((value >> shift) as u8);
    }
}

fn push_nal_array(out: &mut Vec<u8>, nal_unit_type: u8, list: &[&[u8]]) -> Result<(), Error> {
    let count =
        u16::try_from(list.len()).map_err(|_| invalid("too many parameter sets for hvcC"))?;
    // array_completeness 1、reserved 0、NAL ユニットタイプ
    out.push(0x80 | nal_unit_type);
    out.extend_from_slice(&count.to_be_bytes());
    for nal in list {
        let len = u16::try_from(nal.len())
            .map_err(|_| invalid("parameter set is longer than 65535 bytes"))?;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(nal);
    }
    Ok(())
}
