//! H.264 の NAL ヘッダー、SPS / PPS、Annex B、avcC
//!
//! 構文と意味規定は ITU-T H.264 の 7.3 / 7.4 と Annex B、avcC は ISO/IEC 14496-15 の
//! 5.3.3.1.2。いずれも改訂で変わる可能性がある。
//! Python に返すフィールド名は、既存のパーサが返している名前に合わせる。

use crate::bitstream::{
    BitReader, in_range, in_range_u8, invalid, remove_emulation_prevention_bytes,
};
use crate::error::Error;
use crate::nal::{self, LengthSize};

/// SPS の NAL ユニットタイプ (ITU-T H.264 7.4.1 の nal_unit_type 7)
const NAL_SPS: u8 = 7;
/// PPS の NAL ユニットタイプ (nal_unit_type 8)
const NAL_PPS: u8 = 8;
/// IDR スライスの NAL ユニットタイプ (nal_unit_type 5)
const NAL_IDR: u8 = 5;

/// H.264 の SPS から取り出した値
///
/// 寸法はクロップ適用後。`framerate` は VUI の timing info があるときだけ持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvcSpsInfo {
    /// `profile_idc` (ITU-T H.264 7.4.2.1.1)
    pub profile_idc: u8,
    /// `level_idc`
    pub level_idc: u8,
    /// constraint_set フラグと reserved_zero_2bits を合わせた 1 バイト
    pub constraint_set_flags: u8,
    /// クロップ適用後の幅
    pub width: u32,
    /// クロップ適用後の高さ
    pub height: u32,
    /// 輝度のビット深度
    pub bit_depth_luma: u8,
    /// 色差のビット深度
    pub bit_depth_chroma: u8,
    /// `chroma_format_idc`。追加構文がないプロファイルでは不在時の 1
    pub chroma_format_idc: u8,
    /// `seq_parameter_set_id` (0 から 31)
    pub sps_id: u8,
    /// フレームレート。timing info がないとき、または `num_units_in_tick` が 0 のときは None
    ///
    /// 値は `time_scale / (2 * num_units_in_tick)`。H.264 の timing info の時計はフィールド単位なので、
    /// フレームレートはこの 2 で割った値になる。
    pub framerate: Option<f64>,
}

/// H.264 の PPS から取り出した値
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvcPpsInfo {
    /// `pic_parameter_set_id` (0 から 255)
    pub pps_id: u8,
    /// `seq_parameter_set_id` (0 から 31)
    pub sps_id: u8,
    /// `entropy_coding_mode_flag`
    pub entropy_coding_mode_flag: bool,
}

/// H.264 の NAL ヘッダー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvcNalUnitHeader {
    /// `nal_unit_type` (下位 5 ビット)
    pub nal_unit_type: u8,
    /// `nal_ref_idc` (0 から 3)
    pub nal_ref_idc: u8,
    /// IDR スライス (nal_unit_type 5) か
    pub is_idr: bool,
    /// IDR スライスまたは SPS か
    pub is_key_frame: bool,
}

/// Annex B の H.264 バイト列から集めたパラメーターセット
///
/// `sps` と `pps` は、解析に成功した最後のパラメーターセット。失敗したものは無視する。
#[derive(Debug, Clone, PartialEq)]
pub struct AvcAnnexBInfo {
    /// 最後に解析できた SPS
    pub sps: Option<AvcSpsInfo>,
    /// 最後に解析できた PPS
    pub pps: Option<AvcPpsInfo>,
    /// ヘッダーを読めた NAL ユニットのヘッダー
    pub nal_units: Vec<AvcNalUnitHeader>,
}

/// avcC から集めたパラメーターセット
#[derive(Debug, Clone, PartialEq)]
pub struct AvcDescriptionInfo {
    /// 最後に解析できた SPS
    pub sps: Option<AvcSpsInfo>,
    /// 最後に解析できた PPS
    pub pps: Option<AvcPpsInfo>,
    /// ヘッダーを読めた NAL ユニットのヘッダー
    pub nal_units: Vec<AvcNalUnitHeader>,
    /// `lengthSizeMinusOne + 1`。値域は検査しない (reserved の 3 もあり得る)
    pub length_size: u8,
}

/// NAL ヘッダーの 1 バイト目から欄を取り出す
///
/// `forbidden_zero_bit` は検査しない。すべてのバイト値で欄を返す。
pub fn parse_avc_nal_unit_header(first_byte: u8) -> AvcNalUnitHeader {
    let nal_unit_type = first_byte & 0x1F;
    let is_idr = nal_unit_type == NAL_IDR;
    AvcNalUnitHeader {
        nal_unit_type,
        nal_ref_idc: (first_byte >> 5) & 0x03,
        is_idr,
        is_key_frame: is_idr || nal_unit_type == NAL_SPS,
    }
}

/// NAL ヘッダー付きの SPS を解析する
///
/// 空のデータと、VUI がある場合に timing info までを読み切る前に切れたデータはエラーにする。
/// `ue(v)` は、Python に返す値と、後続の構文の読み方を決める値だけ、意味規定の定数の値域を検査する。
/// レベルから決まる上限 (MaxDpbFrames など) は検査しない。
pub fn parse_avc_sps(data: &[u8]) -> Result<AvcSpsInfo, Error> {
    if data.is_empty() {
        return Err(invalid("SPS data is empty"));
    }
    let rbsp = remove_emulation_prevention_bytes(
        data.get(1..)
            .ok_or_else(|| invalid("NAL unit is shorter than the header"))?,
    );
    let mut reader = BitReader::new(&rbsp);

    // profile_idc / constraint フラグ 1 バイト / level_idc (7.3.2.1.1)
    let profile_idc = reader.read_bits_u32(8)? as u8;
    let constraint_set_flags = reader.read_bits_u32(8)? as u8;
    let level_idc = reader.read_bits_u32(8)? as u8;
    // seq_parameter_set_id は 0 から 31 (7.4.2.1.1)
    let sps_id = in_range_u8(reader.read_ue()?, 0, 31, "seq_parameter_set_id")?;

    // 不在時の chroma_format_idc は 1、bit_depth_*_minus8 は 0 (7.4.2.1.1)。
    // 同じ節は profile_idc が 183 のときの不在時推定を 0 とする。183 は追加構文の条件に入らず、
    // 既存のパーサも 1 を返すので、ここも 1 にする。
    let mut chroma_format_idc = 1u32;
    let mut bit_depth_luma_minus8 = 0u32;
    let mut bit_depth_chroma_minus8 = 0u32;
    let mut separate_colour_plane_flag = 0u8;
    // 追加構文を読む profile_idc は 7.3.2.1.1 の条件のとおり。後の版で増える可能性がある
    if sps_has_chroma_syntax(profile_idc) {
        // chroma_format_idc は 0 から 3
        chroma_format_idc = in_range(reader.read_ue()?, 0, 3, "chroma_format_idc")?;
        if chroma_format_idc == 3 {
            separate_colour_plane_flag = reader.read_bit()?;
        }
        // bit_depth_*_minus8 は 0 から 6
        bit_depth_luma_minus8 = in_range(reader.read_ue()?, 0, 6, "bit_depth_luma_minus8")?;
        bit_depth_chroma_minus8 = in_range(reader.read_ue()?, 0, 6, "bit_depth_chroma_minus8")?;
        let _qpprime_y_zero_transform_bypass_flag = reader.read_bit()?;
        if reader.read_bit()? != 0 {
            let list_count = if chroma_format_idc != 3 { 8 } else { 12 };
            for index in 0..list_count {
                if reader.read_bit()? != 0 {
                    let size = if index < 6 { 16 } else { 64 };
                    read_scaling_list(&mut reader, size)?;
                }
            }
        }
    }

    let _log2_max_frame_num_minus4 = reader.read_ue()?;
    // pic_order_cnt_type は 0 から 2。後続の構文が分岐する
    let pic_order_cnt_type = in_range(reader.read_ue()?, 0, 2, "pic_order_cnt_type")?;
    if pic_order_cnt_type == 0 {
        // log2_max_pic_order_cnt_lsb_minus4 は 0 から 12。スライスの POC のビット幅になる
        let _log2_max_pic_order_cnt_lsb_minus4 = in_range(
            reader.read_ue()?,
            0,
            12,
            "log2_max_pic_order_cnt_lsb_minus4",
        )?;
    } else if pic_order_cnt_type == 1 {
        let _delta_pic_order_always_zero_flag = reader.read_bit()?;
        let _offset_for_non_ref_pic = reader.read_se()?;
        let _offset_for_top_to_bottom_field = reader.read_se()?;
        // 0 から 255。続く offset_for_ref_frame の個数になる (7.4.2.1.1)
        let num_ref_frames_in_pic_order_cnt_cycle = in_range(
            reader.read_ue()?,
            0,
            255,
            "num_ref_frames_in_pic_order_cnt_cycle",
        )?;
        for _ in 0..num_ref_frames_in_pic_order_cnt_cycle {
            let _offset_for_ref_frame = reader.read_se()?;
        }
    }
    // max_num_ref_frames の上限はレベルごとの MaxDpbFrames なので検査しない
    let _max_num_ref_frames = reader.read_ue()?;
    let _gaps_in_frame_num_value_allowed_flag = reader.read_bit()?;

    let pic_width_in_mbs_minus1 = reader.read_ue()?;
    let pic_height_in_map_units_minus1 = reader.read_ue()?;
    let frame_mbs_only_flag = reader.read_bit()?;
    if frame_mbs_only_flag == 0 {
        let _mb_adaptive_frame_field_flag = reader.read_bit()?;
    }
    let _direct_8x8_inference_flag = reader.read_bit()?;
    let frame_cropping_flag = reader.read_bit()?;
    let (crop_left, crop_right, crop_top, crop_bottom) = if frame_cropping_flag != 0 {
        (
            reader.read_ue()?,
            reader.read_ue()?,
            reader.read_ue()?,
            reader.read_ue()?,
        )
    } else {
        (0, 0, 0, 0)
    };

    let (width, height) = cropped_dimensions(
        FrameSize {
            pic_width_in_mbs_minus1,
            pic_height_in_map_units_minus1,
            frame_mbs_only_flag,
            chroma_format_idc,
            separate_colour_plane_flag,
        },
        (frame_cropping_flag != 0).then_some(Crop {
            left: crop_left,
            right: crop_right,
            top: crop_top,
            bottom: crop_bottom,
        }),
    )?;

    let framerate = if reader.read_bit()? != 0 {
        read_vui_framerate(&mut reader)?
    } else {
        None
    };

    Ok(AvcSpsInfo {
        profile_idc,
        level_idc,
        constraint_set_flags,
        width,
        height,
        bit_depth_luma: (bit_depth_luma_minus8 + 8) as u8,
        bit_depth_chroma: (bit_depth_chroma_minus8 + 8) as u8,
        chroma_format_idc: chroma_format_idc as u8,
        sps_id,
        framerate,
    })
}

/// NAL ヘッダー付きの PPS を解析する
///
/// `entropy_coding_mode_flag` までを読み切る前に切れたデータはエラーにする。
pub fn parse_avc_pps(data: &[u8]) -> Result<AvcPpsInfo, Error> {
    if data.is_empty() {
        return Err(invalid("PPS data is empty"));
    }
    let rbsp = remove_emulation_prevention_bytes(
        data.get(1..)
            .ok_or_else(|| invalid("NAL unit is shorter than the header"))?,
    );
    let mut reader = BitReader::new(&rbsp);
    // pic_parameter_set_id は 0 から 255、seq_parameter_set_id は 0 から 31 (7.4.2.2)
    let pps_id = in_range_u8(reader.read_ue()?, 0, 255, "pic_parameter_set_id")?;
    let sps_id = in_range_u8(reader.read_ue()?, 0, 31, "seq_parameter_set_id")?;
    let entropy_coding_mode_flag = reader.read_bit()? != 0;
    Ok(AvcPpsInfo {
        pps_id,
        sps_id,
        entropy_coding_mode_flag,
    })
}

/// Annex B の H.264 バイト列を解析する
///
/// 空のデータはエラーにする。パラメーターセットの解析に失敗しても、その NAL ユニットは無視して続ける。
pub fn parse_avc_annexb(data: &[u8]) -> Result<AvcAnnexBInfo, Error> {
    if data.is_empty() {
        return Err(invalid("Annex B data is empty"));
    }
    let mut info = AvcAnnexBInfo {
        sps: None,
        pps: None,
        nal_units: Vec::new(),
    };
    for nal in nal::annexb_nal_units(data) {
        // annexb_nal_units は空のスライスを返さない
        let header = parse_avc_nal_unit_header(nal[0]);
        info.nal_units.push(header);
        match header.nal_unit_type {
            NAL_SPS => {
                if let Ok(sps) = parse_avc_sps(nal) {
                    info.sps = Some(sps);
                }
            }
            NAL_PPS => {
                if let Ok(pps) = parse_avc_pps(nal) {
                    info.pps = Some(pps);
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

/// avcC (AVCDecoderConfigurationRecord) を解析する
///
/// 7 バイト未満はエラーにする。配列の要素が途中で切れたら、その位置でやめてそこまでの結果を返す。
/// 切れた位置のバイトを次の欄として読み直さない。長さ 0 の SPS / PPS は飛ばして次の要素を読む。
/// PPS の配列より後ろ (High プロファイルの chroma 欄など) は読まない。
/// `length_size` は `lengthSizeMinusOne + 1` を検査せずに返す。
pub fn parse_avc_description(data: &[u8]) -> Result<AvcDescriptionInfo, Error> {
    if data.len() < 7 {
        return Err(invalid("avcC data is shorter than 7 bytes"));
    }
    let mut info = AvcDescriptionInfo {
        sps: None,
        pps: None,
        nal_units: Vec::new(),
        // 5.3.3.1.2 の lengthSizeMinusOne は下位 2 ビット。reserved の 2 もそのまま返す
        length_size: (data[4] & 0x03) + 1,
    };
    // numOfSequenceParameterSets は下位 5 ビット
    let num_sps = data[5] & 0x1F;
    let mut offset = 6;
    for _ in 0..num_sps {
        let Some(nal) = read_counted_nal(data, &mut offset) else {
            return Ok(info);
        };
        let Some(nal) = nal else {
            continue;
        };
        info.nal_units.push(parse_avc_nal_unit_header(nal[0]));
        if let Ok(sps) = parse_avc_sps(nal) {
            info.sps = Some(sps);
        }
    }
    let Some(&num_pps) = data.get(offset) else {
        return Ok(info);
    };
    offset += 1;
    for _ in 0..num_pps {
        let Some(nal) = read_counted_nal(data, &mut offset) else {
            return Ok(info);
        };
        let Some(nal) = nal else {
            continue;
        };
        info.nal_units.push(parse_avc_nal_unit_header(nal[0]));
        if let Ok(pps) = parse_avc_pps(nal) {
            info.pps = Some(pps);
        }
    }
    Ok(info)
}

/// SPS と PPS のリストから avcC を作る
///
/// リストの要素は開始コードを含まない EBSP。どれかが空、NAL ユニットタイプがリストと違う、
/// 先頭の SPS の解析に失敗した場合はエラーにする。欄の値は先頭の SPS から取る。
/// `profile_idc` が 66 / 77 / 88 以外のときは、chroma_format と bit depth も書き、
/// `numOfSequenceParameterSetExt` は 0 にする (ISO/IEC 14496-15 5.3.3.1.2)。
pub fn build_avc_description(
    sps_list: &[&[u8]],
    pps_list: &[&[u8]],
    length_size: LengthSize,
) -> Result<Vec<u8>, Error> {
    let Some(first_sps) = sps_list.first() else {
        return Err(invalid("SPS list is empty"));
    };
    if pps_list.is_empty() {
        return Err(invalid("PPS list is empty"));
    }
    // numOfSequenceParameterSets は 5 ビット、numOfPictureParameterSets は 8 ビット
    if sps_list.len() > 31 {
        return Err(invalid("too many SPS NAL units for avcC"));
    }
    if pps_list.len() > usize::from(u8::MAX) {
        return Err(invalid("too many PPS NAL units for avcC"));
    }
    check_parameter_sets(sps_list, NAL_SPS)?;
    check_parameter_sets(pps_list, NAL_PPS)?;
    let sps = parse_avc_sps(first_sps)?;
    // 31 個以下は上で確かめてある
    let num_sps = u8::try_from(sps_list.len()).expect("SPS count fits in u8");
    let num_pps = u8::try_from(pps_list.len()).expect("PPS count fits in u8");

    let mut out = vec![
        1,
        sps.profile_idc,
        sps.constraint_set_flags,
        sps.level_idc,
        // 上位 6 ビットは 111111
        0xFC | length_size.length_size_minus_one(),
        // 上位 3 ビットは 111
        0xE0 | num_sps,
    ];
    for nal in sps_list {
        push_counted_nal(&mut out, nal)?;
    }
    out.push(num_pps);
    for nal in pps_list {
        push_counted_nal(&mut out, nal)?;
    }
    if !matches!(sps.profile_idc, 66 | 77 | 88) {
        // 上位の reserved ビットは 1。bit depth は minus8 なので 8 を引く
        out.push(0xFC | sps.chroma_format_idc);
        out.push(0xF8 | (sps.bit_depth_luma - 8));
        out.push(0xF8 | (sps.bit_depth_chroma - 8));
        out.push(0);
    }
    Ok(out)
}

/// 7.3.2.1.1 が chroma_format_idc 以降の追加構文を置く profile_idc か
fn sps_has_chroma_syntax(profile_idc: u8) -> bool {
    matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    )
}

/// `scaling_list` を読み飛ばす (7.3.2.1.1.1)
///
/// `nextScale` が 0 になると、残りの係数では `delta_scale` を読まない。
fn read_scaling_list(reader: &mut BitReader<'_>, size: u32) -> Result<(), Error> {
    let mut last_scale = 8i64;
    let mut next_scale = 8i64;
    for _ in 0..size {
        if next_scale != 0 {
            let delta_scale = i64::from(reader.read_se()?);
            // 意味規定の式は (lastScale + delta_scale + 256) % 256。負の余りにならないよう正の剰余にする
            next_scale = (last_scale + delta_scale + 256).rem_euclid(256);
        }
        last_scale = if next_scale == 0 {
            last_scale
        } else {
            next_scale
        };
    }
    Ok(())
}

struct FrameSize {
    pic_width_in_mbs_minus1: u32,
    pic_height_in_map_units_minus1: u32,
    frame_mbs_only_flag: u8,
    chroma_format_idc: u32,
    separate_colour_plane_flag: u8,
}

struct Crop {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

/// クロップ適用後の寸法を、桁あふれせずに求める (7.4.2.1.1)
fn cropped_dimensions(frame: FrameSize, crop: Option<Crop>) -> Result<(u32, u32), Error> {
    let coded_width = (u64::from(frame.pic_width_in_mbs_minus1) + 1) * 16;
    let frame_height_in_mbs = (2 - u64::from(frame.frame_mbs_only_flag))
        * (u64::from(frame.pic_height_in_map_units_minus1) + 1);
    let coded_height = frame_height_in_mbs * 16;

    // separate_colour_plane_flag が 1 のとき ChromaArrayType は 0
    let chroma_array_type = if frame.separate_colour_plane_flag == 1 {
        0
    } else {
        frame.chroma_format_idc
    };
    // CropUnitX / CropUnitY。Table 6-1 の SubWidthC / SubHeightC
    let (crop_unit_x, crop_unit_y) = if chroma_array_type == 0 {
        (1u64, 2 - u64::from(frame.frame_mbs_only_flag))
    } else {
        let (sub_width_c, sub_height_c) = match chroma_array_type {
            1 => (2u64, 2u64),
            2 => (2, 1),
            _ => (1, 1),
        };
        (
            sub_width_c,
            sub_height_c * (2 - u64::from(frame.frame_mbs_only_flag)),
        )
    };

    let width = if let Some(crop) = &crop {
        let cropped = crop_unit_x * (u64::from(crop.left) + u64::from(crop.right));
        if cropped >= coded_width {
            return Err(invalid(
                "frame cropping is greater than or equal to the coded width",
            ));
        }
        coded_width - cropped
    } else {
        coded_width
    };
    let height = if let Some(crop) = &crop {
        let cropped = crop_unit_y * (u64::from(crop.top) + u64::from(crop.bottom));
        if cropped >= coded_height {
            return Err(invalid(
                "frame cropping is greater than or equal to the coded height",
            ));
        }
        coded_height - cropped
    } else {
        coded_height
    };
    let width = u32::try_from(width).map_err(|_| invalid("frame width does not fit in u32"))?;
    let height = u32::try_from(height).map_err(|_| invalid("frame height does not fit in u32"))?;
    Ok((width, height))
}

/// VUI を timing info まで読み、フレームレートを返す
///
/// `vui_parameters_present_flag` が 1 のときに呼ぶ。timing info より前が切れていても、
/// そこまでのフラグを飛ばさずにエラーにする (Annex E.1.1)。
/// `fixed_frame_rate_flag` はフレームレートの式に使わないので読まない。
fn read_vui_framerate(reader: &mut BitReader<'_>) -> Result<Option<f64>, Error> {
    if reader.read_bit()? != 0 {
        let aspect_ratio_idc = reader.read_bits_u32(8)?;
        // Extended_SAR は 255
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
    if reader.read_bit()? == 0 {
        return Ok(None);
    }
    let num_units_in_tick = reader.read_bits_u32(32)?;
    let time_scale = reader.read_bits_u32(32)?;
    if num_units_in_tick == 0 {
        return Ok(None);
    }
    Ok(Some(
        f64::from(time_scale) / (2.0 * f64::from(num_units_in_tick)),
    ))
}

/// 16 ビット長の NAL ユニットを 1 つ読む
///
/// 長さ欄か本体が途中で切れていたら None。長さ 0 は Some(None) で、呼び側は飛ばす。
fn read_counted_nal<'a>(data: &'a [u8], offset: &mut usize) -> Option<Option<&'a [u8]>> {
    let len_end = offset.checked_add(2)?;
    let len_bytes = data.get(*offset..len_end)?;
    let len = u16::from_be_bytes([len_bytes[0], len_bytes[1]]);
    *offset = len_end;
    if len == 0 {
        return Some(None);
    }
    let nal_end = offset.checked_add(usize::from(len))?;
    let nal = data.get(*offset..nal_end)?;
    *offset = nal_end;
    Some(Some(nal))
}

fn check_parameter_sets(list: &[&[u8]], nal_unit_type: u8) -> Result<(), Error> {
    for nal in list {
        let Some(&header) = nal.first() else {
            return Err(invalid("parameter set is empty"));
        };
        if header & 0x1F != nal_unit_type {
            return Err(invalid(
                "parameter set NAL unit type does not match the list",
            ));
        }
        if nal.len() > usize::from(u16::MAX) {
            return Err(invalid("parameter set is longer than 65535 bytes"));
        }
    }
    Ok(())
}

fn push_counted_nal(out: &mut Vec<u8>, nal: &[u8]) -> Result<(), Error> {
    let len = u16::try_from(nal.len())
        .map_err(|_| invalid("parameter set is longer than 65535 bytes"))?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(nal);
    Ok(())
}
