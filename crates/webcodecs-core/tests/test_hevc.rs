//! hevc の単体テスト
//!
//! 固定のバイト列と、PBT では作りにくいエラーの経路を確かめる。

#[path = "helpers/hevc_spec.rs"]
mod hevc_spec;
#[path = "helpers/rbsp.rs"]
mod rbsp;

use hevc_spec::{HevcSpsSpec, HevcVuiCut, hevc_pps, hevc_sps, hevc_vps};
use webcodecs_core::error::Error;
use webcodecs_core::hevc::{
    build_hevc_description, parse_hevc_annexb, parse_hevc_description, parse_hevc_nal_unit_header,
    parse_hevc_pps, parse_hevc_sps, parse_hevc_vps,
};
use webcodecs_core::nal::LengthSize;

// tests/test_hevc_parser.py のバイト列。1280x720、Main、level 93
const HEVC_VPS: &[u8] = &[
    0x40, 0x01, 0x0C, 0x01, 0xFF, 0xFF, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00,
    0x03, 0x00, 0x00, 0x03, 0x00, 0x5D, 0xAC, 0x59,
];

const HEVC_SPS: &[u8] = &[
    0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00,
    0x03, 0x00, 0x5D, 0xA0, 0x02, 0x80, 0x80, 0x2D, 0x16, 0x59, 0x59, 0xA4, 0x93, 0x2B, 0xC0, 0x40,
    0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x07, 0x82,
];

const HEVC_PPS: &[u8] = &[0x44, 0x01, 0xC1, 0x72, 0xB4, 0x62, 0x40];

#[test]
fn sps_matches_the_fixed_vector() {
    let sps = parse_hevc_sps(HEVC_SPS).expect("基準の SPS は解析できる");
    assert_eq!(sps.sps_id, 0, "SPS ID");
    assert_eq!(sps.vps_id, 0, "VPS ID");
    assert_eq!(sps.width, 1280, "幅");
    assert_eq!(sps.height, 720, "高さ");
    assert_eq!(sps.bit_depth_luma, 8, "輝度のビット深度");
    assert_eq!(sps.bit_depth_chroma, 8, "色差のビット深度");
    assert_eq!(sps.chroma_format_idc, 1, "クロマフォーマット");
    assert_eq!(sps.general_profile_idc, 1, "プロファイル");
    assert_eq!(sps.general_level_idc, 93, "レベル");
    assert_eq!(sps.general_tier_flag, 0, "ティア");
    assert_eq!(sps.framerate, None, "timing info はない");
}

#[test]
fn truncated_sps_is_an_error() {
    // ビット深度までで打ち切ると 1280x720 に見えてしまう位置
    let error = parse_hevc_sps(&HEVC_SPS[..25]).expect_err("途中で切れた SPS はエラー");
    assert!(
        matches!(error, Error::InvalidArgument(_)),
        "引数エラー: {error}"
    );
}

#[test]
fn annexb_extracts_vps_sps_pps() {
    let mut data = vec![0x00, 0x00, 0x00, 0x01];
    data.extend_from_slice(HEVC_VPS);
    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    data.extend_from_slice(HEVC_SPS);
    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    data.extend_from_slice(HEVC_PPS);
    let info = parse_hevc_annexb(&data).expect("Annex B は解析できる");
    assert_eq!(
        info.vps.expect("VPS がある").max_sub_layers_minus1,
        0,
        "VPS の値"
    );
    assert_eq!(info.sps.expect("SPS がある").width, 1280, "SPS の値");
    assert_eq!(info.pps.expect("PPS がある").pps_id, 0, "PPS の値");
    assert_eq!(
        info.nal_units
            .iter()
            .map(|nal| nal.nal_unit_type)
            .collect::<Vec<_>>(),
        vec![32, 33, 34],
        "NAL ユニットタイプ"
    );
    assert!(info.nal_units[0].is_key_frame, "VPS はキーフレーム");
    assert!(
        !info.nal_units[2].is_key_frame,
        "PPS はキーフレームではない"
    );
}

#[test]
fn empty_input_is_an_error() {
    assert!(parse_hevc_annexb(&[]).is_err(), "空の Annex B");
    assert!(parse_hevc_vps(&[]).is_err(), "空の VPS");
    assert!(parse_hevc_sps(&[]).is_err(), "空の SPS");
    assert!(parse_hevc_pps(&[]).is_err(), "空の PPS");
    assert!(
        parse_hevc_description(&[0; 22]).is_err(),
        "23 バイト未満の hvcC"
    );
    assert!(
        parse_hevc_nal_unit_header(&[0x40]).is_err(),
        "1 バイトのヘッダー"
    );
}

#[test]
fn irap_includes_nal_unit_types_22_and_23() {
    for nal_unit_type in 0..=63u8 {
        let header = [nal_unit_type << 1, 0x01];
        let parsed = parse_hevc_nal_unit_header(&header).expect("2 バイトのヘッダー");
        let irap = (16..=23).contains(&nal_unit_type);
        assert_eq!(parsed.is_irap, irap, "IRAP か {nal_unit_type}");
        assert_eq!(
            parsed.is_key_frame,
            irap || nal_unit_type == 32 || nal_unit_type == 33,
            "キーフレームか {nal_unit_type}"
        );
    }
}

#[test]
fn every_header_byte_pair_is_split_into_fields() {
    for b0 in 0..=u8::MAX {
        for b1 in 0..=u8::MAX {
            let parsed = parse_hevc_nal_unit_header(&[b0, b1]).expect("ヘッダー");
            assert_eq!(
                parsed.nal_unit_type,
                (b0 >> 1) & 0x3F,
                "NAL ユニットタイプ {b0:02x}{b1:02x}"
            );
            assert_eq!(
                parsed.nuh_layer_id,
                ((b0 & 1) << 5) | (b1 >> 3),
                "レイヤー {b0:02x}{b1:02x}"
            );
            assert_eq!(
                parsed.nuh_temporal_id_plus1,
                b1 & 0x07,
                "テンポラル ID {b0:02x}{b1:02x}"
            );
        }
    }
}

#[test]
fn nal_units_shorter_than_two_bytes_are_omitted() {
    let data = [0x00, 0x00, 0x00, 0x01, 0x40, 0x00, 0x00, 0x00, 0x01, 0x02];
    let info = parse_hevc_annexb(&data).expect("1 バイトの NAL ユニットは飛ばす");
    assert!(
        info.nal_units.is_empty(),
        "2 バイト未満は nal_units に入れない"
    );
}

#[test]
fn sub_layer_profile_is_skipped() {
    let mut spec = HevcSpsSpec::main();
    spec.max_sub_layers_minus1 = 1;
    spec.sub_layer_profile = true;
    spec.sub_layer_level = true;
    spec.width = 640;
    spec.height = 360;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("sub-layer のある SPS を解析できる");
    assert_eq!(sps.width, 640, "幅が sub-layer のビットにずれない");
    assert_eq!(sps.height, 360, "高さ");
}

#[test]
fn sub_layer_profile_without_level_does_not_shift_the_size() {
    // プロファイルだけ 88 ビット。レベルも飛ばすと幅の読み取りが 8 ビットずれる
    let mut spec = HevcSpsSpec::main();
    spec.max_sub_layers_minus1 = 2;
    spec.sub_layer_profile = true;
    spec.sub_layer_level = false;
    spec.width = 640;
    spec.height = 360;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("プロファイルだけの sub-layer を解析できる");
    assert_eq!(sps.width, 640, "幅");
    assert_eq!(sps.height, 360, "高さ");
}

#[test]
fn sub_layer_level_without_profile_does_not_shift_the_size() {
    // レベルだけ 8 ビット。プロファイルも飛ばすと幅の読み取りが 88 ビットずれる
    let mut spec = HevcSpsSpec::main();
    spec.max_sub_layers_minus1 = 2;
    spec.sub_layer_profile = false;
    spec.sub_layer_level = true;
    spec.width = 640;
    spec.height = 360;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("レベルだけの sub-layer を解析できる");
    assert_eq!(sps.width, 640, "幅");
    assert_eq!(sps.height, 360, "高さ");
}

#[test]
fn conformance_window_that_consumes_the_coded_size_is_an_error() {
    let mut spec = HevcSpsSpec::main();
    spec.width = 16;
    spec.height = 16;
    // 4:2:0 の SubWidthC は 2。左右の和 8 でクロップが幅に達する
    spec.crop = Some([8, 0, 0, 0]);
    assert!(
        parse_hevc_sps(&hevc_sps(&spec)).is_err(),
        "クロップが幅以上"
    );
}

#[test]
fn predicted_ref_pic_set_drops_zero_delta_poc() {
    // 2 つ目のセットで導出した POC 差が 0 になる。個数を多く数えると、3 つ目の読み取りがずれて
    // 後ろの timing info がフレームレートにならない
    let mut spec = HevcSpsSpec::main();
    spec.predict_zero_delta = true;
    spec.timing = Some((100, 6_000));
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("POC 差 0 を落としても解析できる");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレートがずれていない");
}

#[test]
fn many_negative_reference_pictures_still_parse() {
    let mut spec = HevcSpsSpec::main();
    spec.num_negative_pics = 20;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("参照ピクチャが多くても解析できる");
    assert_eq!(sps.width, 320, "幅");
}

#[test]
fn timing_info_is_the_ratio_of_the_clock() {
    let mut spec = HevcSpsSpec::main();
    spec.timing = Some((100, 6_000));
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("timing info のある SPS");
    assert_eq!(sps.framerate, Some(60.0), "時間スケールを単位数で割った値");
}

#[test]
fn extended_vui_still_reaches_the_frame_rate() {
    let mut spec = HevcSpsSpec::main();
    spec.timing = Some((100, 6_000));
    spec.vui_extended_sar = true;
    spec.vui_colour_description = true;
    spec.vui_display_window = true;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("条件付きの VUI がある SPS");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレート");
}

#[test]
fn truncated_conditional_vui_is_an_error() {
    let mut spec = HevcSpsSpec::main();
    spec.timing = Some((100, 6_000));
    spec.vui_cut = Some(HevcVuiCut::ExtendedSar);
    assert!(parse_hevc_sps(&hevc_sps(&spec)).is_err(), "SAR の途中切れ");
    spec.vui_cut = Some(HevcVuiCut::ColourDescription);
    assert!(
        parse_hevc_sps(&hevc_sps(&spec)).is_err(),
        "colour description の途中切れ"
    );
    spec.vui_cut = Some(HevcVuiCut::DisplayWindow);
    assert!(
        parse_hevc_sps(&hevc_sps(&spec)).is_err(),
        "default display window の途中切れ"
    );
    spec.vui_cut = Some(HevcVuiCut::TimeScale);
    assert!(
        parse_hevc_sps(&hevc_sps(&spec)).is_err(),
        "vui_time_scale が無い"
    );
}

#[test]
fn ordering_present_for_every_sub_layer_still_reaches_the_frame_rate() {
    // sub-layer が 2 つあるとき、フラグ 0 だと 1 回しか読まない。全 sub-layer 分を読むと回数が増える
    let mut spec = HevcSpsSpec::main();
    spec.max_sub_layers_minus1 = 1;
    spec.ordering_present = true;
    spec.timing = Some((100, 6_000));
    spec.width = 640;
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("全 sub-layer の ordering を解析できる");
    assert_eq!(sps.width, 640, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレート");
}

#[test]
fn pcm_enabled_still_reaches_the_frame_rate() {
    let mut spec = HevcSpsSpec::main();
    spec.pcm = true;
    spec.timing = Some((100, 6_000));
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("PCM のある SPS を解析できる");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレート");
}

#[test]
fn long_term_reference_still_reaches_the_frame_rate() {
    let mut spec = HevcSpsSpec::main();
    spec.long_term_ref = true;
    spec.timing = Some((100, 6_000));
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("長期参照のある SPS を解析できる");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレート");
}

#[test]
fn predicted_positive_delta_reads_use_delta_flag() {
    // 正方向を足し、 used が 0 の use_delta_flag を読む。個数を間違えるとフレームレートがずれる
    let mut spec = HevcSpsSpec::main();
    spec.predict_positive_delta = true;
    spec.timing = Some((100, 6_000));
    let sps = parse_hevc_sps(&hevc_sps(&spec)).expect("正方向の予測を解析できる");
    assert_eq!(sps.width, 320, "幅");
    assert_eq!(sps.framerate, Some(60.0), "フレームレートがずれていない");
}

#[test]
fn length_zero_nal_is_skipped_and_the_next_pps_is_read() {
    let pps = hevc_pps(4, 0);
    let mut description = vec![0u8; 23];
    description[21] = 3;
    description[22] = 1;
    description.push(0x80 | 34);
    description.extend_from_slice(&2u16.to_be_bytes());
    description.extend_from_slice(&[0x00, 0x00]);
    description.extend_from_slice(
        &u16::try_from(pps.len())
            .expect("PPS の長さは u16")
            .to_be_bytes(),
    );
    description.extend_from_slice(&pps);
    let info = parse_hevc_description(&description).expect("長さ 0 の NAL を飛ばして読める");
    assert_eq!(info.pps.expect("PPS がある").pps_id, 4, "次の PPS");
    assert_eq!(info.nal_units.len(), 1, "長さ 0 は nal_units に入れない");
    assert_eq!(info.nal_units[0].nal_unit_type, 34, "PPS");
}

#[test]
fn zero_vui_num_units_in_tick_is_an_error() {
    let mut spec = HevcSpsSpec::main();
    spec.timing = Some((0, 60));
    assert!(
        parse_hevc_sps(&hevc_sps(&spec)).is_err(),
        "vui_num_units_in_tick が 0"
    );
}

#[test]
fn sixteen_bit_sps_parses_but_does_not_fit_in_hvcc() {
    let mut spec = HevcSpsSpec::main();
    spec.bit_depth_luma_minus8 = 8;
    let sps_nal = hevc_sps(&spec);
    let sps = parse_hevc_sps(&sps_nal).expect("16 ビットの SPS は解析できる");
    assert_eq!(sps.bit_depth_luma, 16, "ビット深度");
    let vps = hevc_vps(0, 0, 0);
    let pps = hevc_pps(0, 0);
    assert!(
        build_hevc_description(&[&vps], &[&sps_nal], &[&pps], LengthSize::FourBytes).is_err(),
        "hvcC の 3 ビット欄には入らない"
    );
}

#[test]
fn description_roundtrip_uses_the_first_sps() {
    let vps = hevc_vps(0, 0, 0);
    let sps = hevc_sps(&HevcSpsSpec::main());
    let pps = hevc_pps(1, 0);
    let description = build_hevc_description(&[&vps], &[&sps], &[&pps], LengthSize::TwoBytes)
        .expect("hvcC を作れる");
    assert_eq!(description[0], 1, "構成バージョン");
    assert_eq!(description[1] & 0x1F, 1, "プロファイル");
    assert_eq!(description[12], 93, "レベル");
    assert_eq!(description[16] & 0x03, 1, "クロマフォーマット");
    assert_eq!(description[17] & 0x07, 0, "輝度のビット深度");
    // numTemporalLayers は 1、lengthSizeMinusOne は 1
    assert_eq!(
        description[21],
        (1 << 3) | (1 << 2) | 1,
        "時間レイヤーと長さの幅"
    );
    let info = parse_hevc_description(&description).expect("作った hvcC を解析できる");
    assert_eq!(info.length_size, 2, "長さの幅");
    assert_eq!(info.sps.expect("SPS がある").width, 320, "SPS の値");
    assert_eq!(info.pps.expect("PPS がある").pps_id, 1, "PPS の値");
    assert_eq!(info.vps.expect("VPS がある").vps_id, 0, "VPS の値");
}

#[test]
fn truncated_description_does_not_resume_inside_a_nal_unit() {
    // 23 バイトのヘッダーの直後に、長さが足りない配列ヘッダーだけがある
    let mut description = vec![0; 23];
    description[0] = 1;
    description[21] = 0x03;
    description[22] = 1;
    description.push(0x80 | 33);
    let info = parse_hevc_description(&description).expect("途中で切れた hvcC はそこまでの成功");
    assert!(info.sps.is_none(), "SPS はない");
    assert!(info.nal_units.is_empty(), "NAL ユニットはない");
    assert_eq!(info.length_size, 4, "長さの幅はヘッダーから取れている");
}

#[test]
fn build_rejects_an_empty_list_and_a_wrong_nal_type() {
    let vps = hevc_vps(0, 0, 0);
    let sps = hevc_sps(&HevcSpsSpec::main());
    let pps = hevc_pps(0, 0);
    assert!(
        build_hevc_description(&[], &[&sps], &[&pps], LengthSize::OneByte).is_err(),
        "VPS が空"
    );
    assert!(
        build_hevc_description(&[&vps], &[], &[&pps], LengthSize::OneByte).is_err(),
        "SPS が空"
    );
    assert!(
        build_hevc_description(&[&vps], &[&sps], &[], LengthSize::OneByte).is_err(),
        "PPS が空"
    );
    assert!(
        build_hevc_description(&[&sps], &[&sps], &[&pps], LengthSize::OneByte).is_err(),
        "VPS リストのタイプが違う"
    );
    assert!(
        build_hevc_description(&[&vps], &[&vps], &[&pps], LengthSize::OneByte).is_err(),
        "SPS リストのタイプが違う"
    );
    assert!(
        build_hevc_description(&[&vps], &[&sps], &[&vps], LengthSize::OneByte).is_err(),
        "PPS リストのタイプが違う"
    );
}

#[test]
fn broken_sps_does_not_hide_the_following_pps() {
    // ヘッダーは SPS だが、RBSP が空で解析できない。後ろの PPS は残す
    let mut data = vec![0x00, 0x00, 0x00, 0x01, 0x42, 0x01];
    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    data.extend_from_slice(HEVC_PPS);
    let info = parse_hevc_annexb(&data).expect("壊れた SPS の後ろも読む");
    assert!(info.sps.is_none(), "壊れた SPS は無視する");
    assert_eq!(info.pps.expect("PPS がある").pps_id, 0, "後ろの PPS");
    assert_eq!(info.nal_units.len(), 2, "両方のヘッダーを残す");
}

#[test]
fn truncated_nal_inside_an_array_is_not_the_next_array() {
    // 宣言した長さが残りより長い。直後に VPS の配列へ見えるバイトを置いても、次の配列として読まない
    let vps = hevc_vps(0, 0, 0);
    let mut description = vec![0u8; 23];
    description[21] = 3;
    description[22] = 2;
    description.push(0x80 | 33);
    description.extend_from_slice(&1u16.to_be_bytes());
    description.extend_from_slice(&100u16.to_be_bytes());
    description.push(0x80 | 32);
    description.extend_from_slice(&1u16.to_be_bytes());
    description
        .extend_from_slice(&(u16::try_from(vps.len()).expect("VPS の長さは u16")).to_be_bytes());
    description.extend_from_slice(&vps);
    let info = parse_hevc_description(&description).expect("途中で切れた NAL の位置でやめる");
    assert!(info.sps.is_none(), "途中の SPS は採用しない");
    assert!(info.vps.is_none(), "切れた NAL の中身を次の配列にしない");
    assert!(info.pps.is_none(), "PPS はない");
    assert!(info.nal_units.is_empty(), "途中の NAL ユニットは入れない");
}

#[test]
fn reserved_length_size_is_returned_without_checking() {
    // lengthSizeMinusOne の 2 は reserved。配列が無ければ、幅 3 のまま成功する
    let mut description = vec![0u8; 23];
    description[21] = 2;
    description[22] = 0;
    let info =
        parse_hevc_description(&description).expect("lengthSizeMinusOne が 2 でも解析は成功する");
    assert_eq!(info.length_size, 3, "reserved の幅もそのまま返す");
    assert!(info.vps.is_none(), "VPS はない");
    assert!(info.sps.is_none(), "SPS はない");
    assert!(info.pps.is_none(), "PPS はない");
}

#[test]
fn vps_out_of_range_is_an_error() {
    let vps = hevc_vps(0, 63, 0);
    assert!(parse_hevc_vps(&vps).is_err(), "vps_max_layers_minus1 が 63");
    let vps = hevc_vps(0, 0, 7);
    assert!(
        parse_hevc_vps(&vps).is_err(),
        "vps_max_sub_layers_minus1 が 7"
    );
}
