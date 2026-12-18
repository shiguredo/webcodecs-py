//! avc の単体テスト
//!
//! 固定のバイト列と、PBT では作りにくいエラーの経路を確かめる。

#[path = "helpers/avc_spec.rs"]
mod avc_spec;
#[path = "helpers/rbsp.rs"]
mod rbsp;

use avc_spec::{AvcSpsSpec, AvcVuiCut, avc_pps, avc_sps};
use webcodecs_core::avc::{
    build_avc_description, parse_avc_annexb, parse_avc_description, parse_avc_nal_unit_header,
    parse_avc_pps, parse_avc_sps,
};
use webcodecs_core::error::Error;
use webcodecs_core::nal::{LengthSize, annexb_nal_units};

// tests/test_avc_parser.py の AVC_SPS_BASELINE。
// Baseline Profile Level 3.0、1280x720、VUI の timing info から 25 fps
const AVC_SPS_BASELINE: &[u8] = &[
    0x67, 0x42, 0xC0, 0x1E, 0xDA, 0x01, 0x40, 0x16, 0xEC, 0x04, 0x40, 0x00, 0x00, 0x03, 0x00, 0x40,
    0x00, 0x00, 0x0C, 0x83, 0xC5, 0x8B, 0x65, 0x80,
];

const AVC_PPS: &[u8] = &[0x68, 0xCE, 0x3C, 0x80];

#[test]
fn baseline_sps_matches_the_fixed_vector() {
    let sps = parse_avc_sps(AVC_SPS_BASELINE).expect("基準の SPS は解析できる");
    assert_eq!(sps.profile_idc, 66, "プロファイル");
    assert_eq!(sps.level_idc, 30, "レベル");
    assert_eq!(sps.constraint_set_flags, 0xC0, "制約フラグ");
    assert_eq!(sps.width, 1280, "幅");
    assert_eq!(sps.height, 720, "高さ");
    assert_eq!(sps.bit_depth_luma, 8, "輝度のビット深度");
    assert_eq!(sps.bit_depth_chroma, 8, "色差のビット深度");
    assert_eq!(sps.chroma_format_idc, 1, "クロマフォーマット");
    assert_eq!(sps.sps_id, 0, "SPS ID");
    assert_eq!(sps.framerate, Some(25.0), "フレームレート");
}

#[test]
fn annexb_extracts_sps_and_pps() {
    let mut data = vec![0x00, 0x00, 0x00, 0x01];
    data.extend_from_slice(AVC_SPS_BASELINE);
    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    data.extend_from_slice(AVC_PPS);
    let info = parse_avc_annexb(&data).expect("Annex B は解析できる");
    assert_eq!(info.sps.expect("SPS がある").profile_idc, 66, "SPS の値");
    assert!(info.pps.is_some(), "PPS がある");
    assert_eq!(info.nal_units.len(), 2, "NAL ユニットは 2 個");
    assert_eq!(info.nal_units[0].nal_unit_type, 7, "先頭は SPS");
    assert!(info.nal_units[0].is_key_frame, "SPS はキーフレーム");
    assert_eq!(info.nal_units[1].nal_unit_type, 8, "次は PPS");
}

#[test]
fn empty_input_is_an_error() {
    assert!(parse_avc_annexb(&[]).is_err(), "空の Annex B");
    assert!(parse_avc_sps(&[]).is_err(), "空の SPS");
    assert!(parse_avc_pps(&[]).is_err(), "空の PPS");
    assert!(
        parse_avc_description(&[0; 6]).is_err(),
        "7 バイト未満の avcC"
    );
}

#[test]
fn data_without_a_start_code_has_no_nal_units() {
    let info =
        parse_avc_annexb(&[0x01, 0x02, 0x03, 0x04, 0x05]).expect("開始コードがなくても成功する");
    assert!(info.nal_units.is_empty(), "NAL ユニットは 0 個");
    assert!(
        annexb_nal_units(&[0x00, 0x00, 0x01]).is_empty(),
        "4 バイト未満は 0 個"
    );
}

#[test]
fn bytes_before_the_first_start_code_are_skipped() {
    let mut data = vec![0xFF, 0x00, 0x00, 0x00, 0x01];
    data.extend_from_slice(AVC_SPS_BASELINE);
    let info = parse_avc_annexb(&data).expect("先行バイトを飛ばして解析できる");
    assert_eq!(info.nal_units.len(), 1, "SPS だけ");
    assert_eq!(info.sps.expect("SPS がある").width, 1280, "幅");
}

#[test]
fn trailing_zeros_that_empty_a_nal_unit_are_discarded() {
    // 最初の開始コードの直後が次の開始コードなので、空の NAL ユニットは捨てる
    let mut data = vec![0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01];
    data.extend_from_slice(AVC_PPS);
    let nals = annexb_nal_units(&data);
    assert_eq!(nals, vec![AVC_PPS], "空になった NAL ユニットは残さない");
}

#[test]
fn trailing_zeros_are_not_part_of_the_nal_unit() {
    let data = [
        0x00, 0x00, 0x00, 0x01, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x01, 0x68,
    ];
    let nals = annexb_nal_units(&data);
    assert_eq!(nals[0], &[0x05, 0x01], "末尾の 0 は NAL ユニットに含めない");
    assert_eq!(nals[1], &[0x68], "次の NAL ユニット");
}

#[test]
fn every_header_byte_is_split_into_fields() {
    for byte in 0..=u8::MAX {
        let header = parse_avc_nal_unit_header(byte);
        assert_eq!(
            header.nal_unit_type,
            byte & 0x1F,
            "NAL ユニットタイプ {byte}"
        );
        assert_eq!(header.nal_ref_idc, (byte >> 5) & 0x03, "参照指標 {byte}");
        assert_eq!(header.is_idr, header.nal_unit_type == 5, "IDR か {byte}");
        assert_eq!(
            header.is_key_frame,
            header.is_idr || header.nal_unit_type == 7,
            "キーフレームか {byte}"
        );
    }
}

#[test]
fn failed_parameter_set_is_ignored() {
    // タイプは SPS だが、中身は切れている。ヘッダーだけ残し、SPS は None のまま
    let data = [0x00, 0x00, 0x00, 0x01, 0x67];
    let info = parse_avc_annexb(&data).expect("壊れた SPS でも Annex B 自体は成功する");
    assert!(info.sps.is_none(), "SPS は無視する");
    assert_eq!(info.nal_units.len(), 1, "ヘッダーは残す");
}

#[test]
fn broken_sps_does_not_hide_the_following_pps() {
    let mut data = vec![0x00, 0x00, 0x00, 0x01, 0x67];
    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    data.extend_from_slice(AVC_PPS);
    let info = parse_avc_annexb(&data).expect("壊れた SPS の後ろも読む");
    assert!(info.sps.is_none(), "壊れた SPS は無視する");
    assert!(info.pps.is_some(), "後ろの PPS は残す");
    assert_eq!(info.nal_units.len(), 2, "両方のヘッダーを残す");
}

#[test]
fn truncated_vui_is_an_error() {
    let mut spec = AvcSpsSpec::baseline();
    spec.timing = Some((100, 5_000));
    let sps = avc_sps(&spec);
    assert!(
        parse_avc_sps(&sps).is_ok(),
        "切る前の timing info は解析できる"
    );
    // 末尾には time_scale の下位ビットがある。そこを欠くと VUI の途中切れになる
    let error = parse_avc_sps(&sps[..sps.len() - 1]).expect_err("VUI の途中切れはエラー");
    assert!(
        matches!(error, Error::InvalidArgument(_)),
        "引数エラー: {error}"
    );
}

#[test]
fn extended_vui_still_reaches_the_frame_rate() {
    let mut spec = AvcSpsSpec::baseline();
    spec.timing = Some((100, 5_000));
    spec.vui_extended_sar = true;
    spec.vui_colour_description = true;
    let sps = parse_avc_sps(&avc_sps(&spec)).expect("拡張 SAR と colour description のある SPS");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(
        sps.framerate,
        Some(25.0),
        "途中の欄を読んでもフレームレートはずれない"
    );
}

#[test]
fn truncated_conditional_vui_is_an_error() {
    let mut spec = AvcSpsSpec::baseline();
    spec.timing = Some((100, 5_000));
    spec.vui_cut = Some(AvcVuiCut::ExtendedSar);
    assert!(parse_avc_sps(&avc_sps(&spec)).is_err(), "SAR の途中切れ");
    spec.vui_cut = Some(AvcVuiCut::ColourDescription);
    assert!(
        parse_avc_sps(&avc_sps(&spec)).is_err(),
        "colour description の途中切れ"
    );
    spec.vui_cut = Some(AvcVuiCut::TimeScale);
    assert!(parse_avc_sps(&avc_sps(&spec)).is_err(), "time_scale が無い");
}

#[test]
fn scaling_list_that_stops_does_not_shift_the_frame_rate() {
    // nextScale が 0 のあと係数を読み続けると、幅とフレームレートがずれる
    let mut spec = AvcSpsSpec::baseline();
    spec.profile_idc = 100;
    spec.timing = Some((100, 5_000));
    spec.scaling_list_zero_scale = true;
    let sps = parse_avc_sps(&avc_sps(&spec)).expect("nextScale が 0 になる scaling list");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(25.0), "フレームレート");
}

#[test]
fn length_zero_pps_is_skipped_and_the_next_pps_is_read() {
    let sps = avc_sps(&AvcSpsSpec::baseline());
    let pps = avc_pps(3, 0, true);
    let mut description = vec![1, 66, 0, 30, 0xFF, 0xE1];
    description
        .extend_from_slice(&(u16::try_from(sps.len()).expect("SPS の長さは u16")).to_be_bytes());
    description.extend_from_slice(&sps);
    description.push(2);
    description.extend_from_slice(&[0x00, 0x00]);
    description
        .extend_from_slice(&(u16::try_from(pps.len()).expect("PPS の長さは u16")).to_be_bytes());
    description.extend_from_slice(&pps);
    let info = parse_avc_description(&description).expect("長さ 0 の PPS を飛ばして読める");
    assert_eq!(info.pps.expect("PPS がある").pps_id, 3, "次の PPS");
    assert_eq!(info.nal_units.len(), 2, "長さ 0 は nal_units に入れない");
}

#[test]
fn reserved_length_size_is_returned_without_checking() {
    // lengthSizeMinusOne の 2 は reserved。SPS も PPS も 0 個なら、幅 3 のまま成功する
    let description = [1, 66, 0, 30, 0xFE, 0xE0, 0];
    let info =
        parse_avc_description(&description).expect("lengthSizeMinusOne が 2 でも解析は成功する");
    assert_eq!(info.length_size, 3, "reserved の幅もそのまま返す");
    assert!(info.sps.is_none(), "SPS はない");
    assert!(info.pps.is_none(), "PPS はない");
}

#[test]
fn length_zero_sps_is_skipped_and_the_next_sps_is_read() {
    let mut description = vec![
        1, 66, 0, 30, 0xFF, // lengthSizeMinusOne = 3
        0xE2, // SPS が 2 個
        0x00, 0x00, // 長さ 0 の SPS
    ];
    description.extend_from_slice(&(AVC_SPS_BASELINE.len() as u16).to_be_bytes());
    description.extend_from_slice(AVC_SPS_BASELINE);
    description.push(1);
    description.extend_from_slice(&(AVC_PPS.len() as u16).to_be_bytes());
    description.extend_from_slice(AVC_PPS);
    let info = parse_avc_description(&description).expect("長さ 0 の SPS を飛ばして読める");
    assert_eq!(info.length_size, 4, "長さの幅");
    assert_eq!(info.sps.expect("SPS がある").width, 1280, "次の SPS");
    assert!(info.pps.is_some(), "PPS がある");
    assert_eq!(info.nal_units.len(), 2, "長さ 0 は nal_units に入れない");
}

#[test]
fn truncated_description_stops_without_rereading() {
    // SPS の長さが残りより長い。切れた位置でやめ、後ろを PPS の個数として読まない
    let description = [1, 66, 0, 30, 0xFF, 0xE1, 0x00, 0x10, 0x67, 0x42];
    let info = parse_avc_description(&description).expect("途中で切れた avcC はそこまでの成功");
    assert!(info.sps.is_none(), "途中の SPS は採用しない");
    assert!(info.pps.is_none(), "切れた位置を PPS の個数にしない");
    assert!(info.nal_units.is_empty(), "途中の NAL ユニットは入れない");
}

#[test]
fn out_of_range_values_are_errors() {
    let mut spec = AvcSpsSpec::baseline();
    spec.sps_id = 32;
    assert!(parse_avc_sps(&avc_sps(&spec)).is_err(), "sps_id 32");

    spec = AvcSpsSpec::baseline();
    spec.profile_idc = 100;
    spec.chroma_format_idc = 4;
    assert!(
        parse_avc_sps(&avc_sps(&spec)).is_err(),
        "chroma_format_idc 4"
    );

    spec = AvcSpsSpec::baseline();
    spec.pic_order_cnt_type = 3;
    assert!(
        parse_avc_sps(&avc_sps(&spec)).is_err(),
        "pic_order_cnt_type 3"
    );
}

#[test]
fn cropping_that_consumes_the_coded_size_is_an_error() {
    let mut spec = AvcSpsSpec::baseline();
    spec.pic_width_in_mbs_minus1 = 0;
    spec.pic_height_in_map_units_minus1 = 0;
    // 4:2:0 の CropUnitX は 2。左右の和 8 でクロップが幅 16 に達する
    spec.crop = Some([8, 0, 0, 0]);
    assert!(parse_avc_sps(&avc_sps(&spec)).is_err(), "クロップが幅以上");
}

#[test]
fn width_that_does_not_fit_in_u32_is_an_error() {
    let mut spec = AvcSpsSpec::baseline();
    // (0x0FFF_FFFF + 1) * 16 = 2^32
    spec.pic_width_in_mbs_minus1 = 0x0FFF_FFFF;
    let error = parse_avc_sps(&avc_sps(&spec)).expect_err("幅が u32 に収まらない");
    assert!(
        matches!(error, Error::InvalidArgument(_)),
        "引数エラー: {error}"
    );
}

#[test]
fn reference_frame_count_above_a_low_level_still_parses() {
    let mut spec = AvcSpsSpec::baseline();
    spec.level_idc = 10;
    spec.max_num_ref_frames = 100;
    let sps = parse_avc_sps(&avc_sps(&spec)).expect("レベルより多い参照フレームでも解析できる");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.height, 240, "高さ");
}

#[test]
fn timing_info_uses_the_field_clock() {
    let mut spec = AvcSpsSpec::baseline();
    spec.timing = Some((100, 5_000));
    let sps = parse_avc_sps(&avc_sps(&spec)).expect("timing info のある SPS");
    assert_eq!(
        sps.framerate,
        Some(25.0),
        "フィールド時計から求めたフレームレート"
    );
}

#[test]
fn zero_num_units_in_tick_has_no_framerate() {
    let mut spec = AvcSpsSpec::baseline();
    spec.timing = Some((0, 50));
    let sps = parse_avc_sps(&avc_sps(&spec)).expect("num_units_in_tick が 0 でも解析は成功する");
    assert_eq!(sps.framerate, None, "フレームレートは付けない");
}

#[test]
fn description_roundtrip_uses_the_first_sps_for_the_header() {
    let sps = avc_sps(&AvcSpsSpec::baseline());
    let pps = avc_pps(0, 0, true);
    let description =
        build_avc_description(&[&sps], &[&pps], LengthSize::FourBytes).expect("avcC を作れる");
    assert_eq!(description[1], 66, "プロファイル");
    assert_eq!(description[3], 30, "レベル");
    assert_eq!(description[4] & 0x03, 3, "長さの幅");
    let info = parse_avc_description(&description).expect("作った avcC を解析できる");
    assert_eq!(info.length_size, 4, "長さの幅");
    assert_eq!(info.sps.expect("SPS がある").width, 320, "SPS の値");
    assert!(
        info.pps.expect("PPS がある").entropy_coding_mode_flag,
        "CABAC の有無"
    );
    assert_eq!(
        info.nal_units
            .iter()
            .map(|nal| nal.nal_unit_type)
            .collect::<Vec<_>>(),
        vec![7, 8],
        "NAL ユニットタイプ"
    );
}

#[test]
fn build_rejects_an_empty_list_and_a_wrong_nal_type() {
    let sps = avc_sps(&AvcSpsSpec::baseline());
    let pps = avc_pps(0, 0, false);
    assert!(
        build_avc_description(&[], &[&pps], LengthSize::OneByte).is_err(),
        "SPS が空"
    );
    assert!(
        build_avc_description(&[&sps], &[], LengthSize::OneByte).is_err(),
        "PPS が空"
    );
    assert!(
        build_avc_description(&[&pps], &[&pps], LengthSize::OneByte).is_err(),
        "SPS リストのタイプが違う"
    );
}
