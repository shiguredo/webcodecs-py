//! H.264 の SPS / PPS / avcC の PBT
//!
//! サンプリングした値からパラメーターセットを組み立て、解析結果と avcC のヘッダーが元の値と一致することを確かめる。

use std::cell::Cell;

use webcodecs_core::avc::{
    build_avc_description, parse_avc_description, parse_avc_pps, parse_avc_sps,
};
use webcodecs_core::nal::LengthSize;
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

#[path = "helpers/rbsp.rs"]
mod rbsp;

use rbsp::{BitWriter, to_nal};

struct Sps {
    profile_idc: u8,
    constraint_set_flags: u8,
    level_idc: u8,
    sps_id: u32,
    chroma_format_idc: u32,
    separate_colour_plane: bool,
    bit_depth_luma_minus8: u32,
    bit_depth_chroma_minus8: u32,
    frame_mbs_only: bool,
    width_mbs_minus1: u32,
    height_map_minus1: u32,
    crop: Option<[u32; 4]>,
    timing: Option<(u32, u32)>,
}

fn has_chroma(profile_idc: u8) -> bool {
    matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    )
}

fn sample_sps(ctx: &mut noprop::TestCaseContext) -> Sps {
    let profile_idc = if noprop::sample_bool(ctx) { 66 } else { 100 };
    let chroma_format_idc = if has_chroma(profile_idc) {
        noprop::sample_u32_in(ctx, 0..=3)
    } else {
        1
    };
    Sps {
        profile_idc,
        constraint_set_flags: noprop::sample_u8(ctx),
        level_idc: noprop::sample_u8(ctx),
        sps_id: noprop::sample_u32_in(ctx, 0..=31),
        chroma_format_idc,
        separate_colour_plane: chroma_format_idc == 3 && noprop::sample_bool(ctx),
        bit_depth_luma_minus8: noprop::sample_u32_in(ctx, 0..=6),
        bit_depth_chroma_minus8: noprop::sample_u32_in(ctx, 0..=6),
        frame_mbs_only: noprop::sample_bool(ctx),
        // 16 ピクセル以上。クロップのオフセットは 0 か 1 なので、符号化サイズを食いつぶさない
        width_mbs_minus1: noprop::sample_u32_in(ctx, 0..=8),
        height_map_minus1: noprop::sample_u32_in(ctx, 0..=8),
        crop: noprop::sample_bool(ctx).then(|| {
            [
                noprop::sample_u32_in(ctx, 0..=1),
                noprop::sample_u32_in(ctx, 0..=1),
                noprop::sample_u32_in(ctx, 0..=1),
                noprop::sample_u32_in(ctx, 0..=1),
            ]
        }),
        timing: noprop::sample_bool(ctx).then(|| {
            (
                noprop::sample_u32_in(ctx, 0..=40),
                noprop::sample_u32_in(ctx, 0..=4_000),
            )
        }),
    }
}

fn write_sps(sps: &Sps) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(u64::from(sps.profile_idc), 8);
    writer.write_bits(u64::from(sps.constraint_set_flags), 8);
    writer.write_bits(u64::from(sps.level_idc), 8);
    writer.write_ue(sps.sps_id);
    if has_chroma(sps.profile_idc) {
        writer.write_ue(sps.chroma_format_idc);
        if sps.chroma_format_idc == 3 {
            writer.write_bit(u8::from(sps.separate_colour_plane));
        }
        writer.write_ue(sps.bit_depth_luma_minus8);
        writer.write_ue(sps.bit_depth_chroma_minus8);
        writer.write_bit(0);
        writer.write_bit(0);
    }
    writer.write_ue(0);
    writer.write_ue(0);
    writer.write_ue(0);
    writer.write_ue(1);
    writer.write_bit(0);
    writer.write_ue(sps.width_mbs_minus1);
    writer.write_ue(sps.height_map_minus1);
    writer.write_bit(u8::from(sps.frame_mbs_only));
    if !sps.frame_mbs_only {
        writer.write_bit(0);
    }
    writer.write_bit(1);
    writer.write_bit(u8::from(sps.crop.is_some()));
    if let Some(crop) = sps.crop {
        for offset in crop {
            writer.write_ue(offset);
        }
    }
    writer.write_bit(u8::from(sps.timing.is_some()));
    if let Some((num_units, time_scale)) = sps.timing {
        for _ in 0..4 {
            writer.write_bit(0);
        }
        writer.write_bit(1);
        writer.write_bits(u64::from(num_units), 32);
        writer.write_bits(u64::from(time_scale), 32);
    }
    to_nal(&[0x67], &writer.finish())
}

fn write_pps(pps_id: u32, sps_id: u32, cabac: bool) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_ue(pps_id);
    writer.write_ue(sps_id);
    writer.write_bit(u8::from(cabac));
    to_nal(&[0x68], &writer.finish())
}

fn expected_size(sps: &Sps) -> (u32, u32) {
    let chroma = if has_chroma(sps.profile_idc) {
        sps.chroma_format_idc
    } else {
        1
    };
    let separate = has_chroma(sps.profile_idc) && sps.separate_colour_plane;
    let chroma_array = if separate { 0 } else { chroma };
    let coded_width = (u64::from(sps.width_mbs_minus1) + 1) * 16;
    let rows = if sps.frame_mbs_only { 1 } else { 2 };
    let coded_height = rows * (u64::from(sps.height_map_minus1) + 1) * 16;
    let (unit_x, unit_y) = if chroma_array == 0 {
        (1, rows)
    } else {
        let (sub_width, sub_height) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        (sub_width, sub_height * rows)
    };
    let (width, height) = if let Some(crop) = sps.crop {
        (
            coded_width - unit_x * (u64::from(crop[0]) + u64::from(crop[1])),
            coded_height - unit_y * (u64::from(crop[2]) + u64::from(crop[3])),
        )
    } else {
        (coded_width, coded_height)
    };
    (width as u32, height as u32)
}

fn expected_framerate(timing: Option<(u32, u32)>) -> Option<f64> {
    match timing {
        Some((num_units, time_scale)) if num_units > 0 => {
            Some(f64::from(time_scale) / (2.0 * f64::from(num_units)))
        }
        _ => None,
    }
}

fn assert_sps(parsed: &webcodecs_core::avc::AvcSpsInfo, sps: &Sps) {
    let (width, height) = expected_size(sps);
    assert_eq!(parsed.profile_idc, sps.profile_idc, "プロファイル");
    assert_eq!(
        parsed.constraint_set_flags, sps.constraint_set_flags,
        "制約フラグ"
    );
    assert_eq!(parsed.level_idc, sps.level_idc, "レベル");
    assert_eq!(u32::from(parsed.sps_id), sps.sps_id, "SPS ID");
    assert_eq!(parsed.width, width, "幅");
    assert_eq!(parsed.height, height, "高さ");
    let chroma = if has_chroma(sps.profile_idc) {
        sps.chroma_format_idc as u8
    } else {
        1
    };
    assert_eq!(parsed.chroma_format_idc, chroma, "クロマフォーマット");
    let (luma, chroma_depth) = if has_chroma(sps.profile_idc) {
        (
            sps.bit_depth_luma_minus8 as u8 + 8,
            sps.bit_depth_chroma_minus8 as u8 + 8,
        )
    } else {
        (8, 8)
    };
    assert_eq!(parsed.bit_depth_luma, luma, "輝度のビット深度");
    assert_eq!(parsed.bit_depth_chroma, chroma_depth, "色差のビット深度");
    match (parsed.framerate, expected_framerate(sps.timing)) {
        (None, None) => {}
        (Some(got), Some(expected)) => {
            assert!(
                (got - expected).abs() < 1e-6,
                "フレームレート {got} {expected}"
            );
        }
        (got, expected) => panic!("フレームレートが一致しない: {got:?} {expected:?}"),
    }
}

#[test]
fn sampled_parameter_sets_roundtrip() -> noprop::TestResult {
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    let high = Cell::new(0usize);
    let crop = Cell::new(0usize);
    let timing = Cell::new(0usize);
    let interlaced = Cell::new(0usize);
    let second_sps = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let sps = sample_sps(ctx);
        let bytes = write_sps(&sps);
        let parsed = parse_avc_sps(&bytes).expect("組み立てた SPS は解析できる");
        assert_sps(&parsed, &sps);

        let pps_id = noprop::sample_u32_in(ctx, 0..=255);
        let cabac = noprop::sample_bool(ctx);
        let pps = write_pps(pps_id, sps.sps_id, cabac);
        let parsed_pps = parse_avc_pps(&pps).expect("組み立てた PPS は解析できる");
        assert_eq!(u32::from(parsed_pps.pps_id), pps_id, "PPS ID");
        assert_eq!(
            u32::from(parsed_pps.sps_id),
            sps.sps_id,
            "PPS が参照する SPS ID"
        );
        assert_eq!(parsed_pps.entropy_coding_mode_flag, cabac, "CABAC の有無");

        let another = noprop::sample_bool(ctx).then(|| {
            let mut another = sample_sps(ctx);
            another.profile_idc = if sps.profile_idc == 66 { 100 } else { 66 };
            another.sps_id = (sps.sps_id + 1) % 32;
            another
        });
        let another_bytes = another.as_ref().map(write_sps);
        let last = another.as_ref().unwrap_or(&sps);
        let sps_list: Vec<&[u8]> = if let Some(extra) = another_bytes.as_deref() {
            vec![&bytes, extra]
        } else {
            vec![&bytes]
        };
        let length_size = noprop::sample_choice(
            ctx,
            &[
                LengthSize::OneByte,
                LengthSize::TwoBytes,
                LengthSize::FourBytes,
            ],
        );
        let description =
            build_avc_description(&sps_list, &[&pps], length_size).expect("avcC を作れる");
        assert_eq!(
            description[1], sps.profile_idc,
            "ヘッダーのプロファイルは先頭の SPS"
        );
        assert_eq!(
            description[2], sps.constraint_set_flags,
            "ヘッダーの制約フラグ"
        );
        assert_eq!(description[3], sps.level_idc, "ヘッダーのレベル");
        assert_eq!(
            description[4] & 0x03,
            length_size.length_size_minus_one(),
            "長さの幅"
        );
        if has_chroma(sps.profile_idc) {
            let end = description.len();
            assert_eq!(
                description[end - 4],
                0xFC | sps.chroma_format_idc as u8,
                "クロマフォーマット"
            );
            assert_eq!(
                description[end - 3],
                0xF8 | sps.bit_depth_luma_minus8 as u8,
                "輝度のビット深度"
            );
            assert_eq!(
                description[end - 2],
                0xF8 | sps.bit_depth_chroma_minus8 as u8,
                "色差のビット深度"
            );
            assert_eq!(description[end - 1], 0, "SPS ext は 0 個");
        }
        let info = parse_avc_description(&description).expect("作った avcC を解析できる");
        assert_eq!(
            info.length_size,
            length_size.bytes() as u8,
            "解析した長さの幅"
        );
        assert_sps(info.sps.as_ref().expect("SPS がある"), last);
        assert_eq!(
            info.pps.as_ref().expect("PPS がある").pps_id,
            parsed_pps.pps_id,
            "PPS の値"
        );

        if sps.profile_idc == 100 {
            high.set(high.get() + 1);
        }
        if sps.crop.is_some() {
            crop.set(crop.get() + 1);
        }
        if sps.timing.is_some() {
            timing.set(timing.get() + 1);
        }
        if !sps.frame_mbs_only {
            interlaced.set(interlaced.get() + 1);
        }
        if another.is_some() {
            second_sps.set(second_sps.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&high, "High プロファイル"),
            (&crop, "クロップ"),
            (&timing, "タイミング情報"),
            (&interlaced, "フレームとフィールド"),
            (&second_sps, "SPS が 2 個"),
        ],
        &runner,
    );
    Ok(())
}
