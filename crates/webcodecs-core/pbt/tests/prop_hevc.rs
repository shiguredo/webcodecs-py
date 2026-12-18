//! H.265 の VPS / SPS / PPS / hvcC の PBT
//!
//! sub-layer の profile_tier_level、クロップ、VUI の timing info を含む入力で、
//! 解析結果と hvcC のヘッダーが元の値と一致することを確かめる。

use std::cell::Cell;

use webcodecs_core::hevc::{
    build_hevc_description, parse_hevc_description, parse_hevc_pps, parse_hevc_sps, parse_hevc_vps,
};
use webcodecs_core::nal::LengthSize;
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

#[path = "helpers/rbsp.rs"]
mod rbsp;

use rbsp::{BitWriter, to_nal};

struct Sps {
    max_sub_layers_minus1: u8,
    sub_layer_profile: bool,
    sub_layer_level: bool,
    profile_idc: u8,
    level_idc: u8,
    sps_id: u32,
    chroma_format_idc: u32,
    bit_depth_luma_minus8: u32,
    bit_depth_chroma_minus8: u32,
    compatibility_flags: u32,
    constraint_flags: u64,
    width: u32,
    height: u32,
    crop: Option<[u32; 4]>,
    num_negative_pics: u32,
    timing: Option<(u32, u32)>,
}

fn sample_sps(ctx: &mut noprop::TestCaseContext) -> Sps {
    let max_sub_layers_minus1 = noprop::sample_u8_in(ctx, 0..=3);
    Sps {
        max_sub_layers_minus1,
        sub_layer_profile: max_sub_layers_minus1 > 0 && noprop::sample_bool(ctx),
        sub_layer_level: max_sub_layers_minus1 > 0 && noprop::sample_bool(ctx),
        profile_idc: noprop::sample_u8_in(ctx, 0..=31),
        level_idc: noprop::sample_u8(ctx),
        sps_id: noprop::sample_u32_in(ctx, 0..=15),
        chroma_format_idc: noprop::sample_u32_in(ctx, 0..=3),
        bit_depth_luma_minus8: noprop::sample_u32_in(ctx, 0..=6),
        bit_depth_chroma_minus8: noprop::sample_u32_in(ctx, 0..=6),
        compatibility_flags: noprop::sample_u32(ctx),
        constraint_flags: noprop::sample_u64(ctx) & ((1u64 << 48) - 1),
        // クロップのオフセットは 0 か 1。4:2:0 でも符号化サイズを食いつぶさない
        width: noprop::sample_u32_in(ctx, 32..=160),
        height: noprop::sample_u32_in(ctx, 32..=160),
        crop: noprop::sample_bool(ctx).then(|| [noprop::sample_u32_in(ctx, 0..=1); 4]),
        num_negative_pics: noprop::sample_u32_in(ctx, 0..=3),
        timing: noprop::sample_bool(ctx).then(|| {
            (
                noprop::sample_u32_in(ctx, 1..=50),
                noprop::sample_u32_in(ctx, 1..=6_000),
            )
        }),
    }
}

fn write_sps(sps: &Sps) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(0, 4);
    writer.write_bits(u64::from(sps.max_sub_layers_minus1), 3);
    writer.write_bit(1);
    writer.write_bits(0, 2);
    writer.write_bit(0);
    writer.write_bits(u64::from(sps.profile_idc), 5);
    writer.write_bits(u64::from(sps.compatibility_flags), 32);
    writer.write_bits(sps.constraint_flags, 48);
    writer.write_bits(u64::from(sps.level_idc), 8);
    let max_sub = sps.max_sub_layers_minus1;
    for _ in 0..max_sub {
        writer.write_bit(u8::from(sps.sub_layer_profile));
        writer.write_bit(u8::from(sps.sub_layer_level));
    }
    if max_sub > 0 {
        for _ in max_sub..8 {
            writer.write_bits(0, 2);
        }
    }
    for _ in 0..max_sub {
        if sps.sub_layer_profile {
            writer.write_bits(0, 88);
        }
        if sps.sub_layer_level {
            writer.write_bits(0, 8);
        }
    }
    writer.write_ue(sps.sps_id);
    writer.write_ue(sps.chroma_format_idc);
    if sps.chroma_format_idc == 3 {
        writer.write_bit(0);
    }
    writer.write_ue(sps.width);
    writer.write_ue(sps.height);
    writer.write_bit(u8::from(sps.crop.is_some()));
    if let Some(crop) = sps.crop {
        for offset in crop {
            writer.write_ue(offset);
        }
    }
    writer.write_ue(sps.bit_depth_luma_minus8);
    writer.write_ue(sps.bit_depth_chroma_minus8);
    writer.write_ue(0);
    writer.write_bit(0);
    for _ in max_sub..=max_sub {
        writer.write_ue(0);
        writer.write_ue(0);
        writer.write_ue(0);
    }
    for _ in 0..6 {
        writer.write_ue(0);
    }
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    if sps.num_negative_pics == 0 {
        writer.write_ue(0);
    } else {
        writer.write_ue(1);
        writer.write_ue(sps.num_negative_pics);
        writer.write_ue(0);
        for _ in 0..sps.num_negative_pics {
            writer.write_ue(0);
            writer.write_bit(1);
        }
    }
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(0);
    writer.write_bit(u8::from(sps.timing.is_some()));
    if let Some((num_units, time_scale)) = sps.timing {
        for _ in 0..8 {
            writer.write_bit(0);
        }
        writer.write_bit(1);
        writer.write_bits(u64::from(num_units), 32);
        writer.write_bits(u64::from(time_scale), 32);
    }
    to_nal(&[0x42, 0x01], &writer.finish())
}

fn write_vps() -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_bits(0, 4);
    writer.write_bit(1);
    writer.write_bit(1);
    writer.write_bits(0, 6);
    writer.write_bits(0, 3);
    to_nal(&[0x40, 0x01], &writer.finish())
}

fn write_pps(pps_id: u32, sps_id: u32) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.write_ue(pps_id);
    writer.write_ue(sps_id);
    to_nal(&[0x44, 0x01], &writer.finish())
}

fn expected_size(sps: &Sps) -> (u32, u32) {
    let (sub_width, sub_height) = match sps.chroma_format_idc {
        1 => (2u64, 2u64),
        2 => (2, 1),
        _ => (1, 1),
    };
    let Some(crop) = sps.crop else {
        return (sps.width, sps.height);
    };
    let width = u64::from(sps.width) - sub_width * (u64::from(crop[0]) + u64::from(crop[1]));
    let height = u64::from(sps.height) - sub_height * (u64::from(crop[2]) + u64::from(crop[3]));
    (width as u32, height as u32)
}

#[test]
fn sampled_parameter_sets_roundtrip() -> noprop::TestResult {
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    let sub_layer_profile = Cell::new(0usize);
    let sub_layer_level = Cell::new(0usize);
    let crop = Cell::new(0usize);
    let timing = Cell::new(0usize);
    let negative = Cell::new(0usize);
    let second_sps = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let sps = sample_sps(ctx);
        let bytes = write_sps(&sps);
        let parsed = parse_hevc_sps(&bytes).expect("組み立てた SPS は解析できる");
        let (width, height) = expected_size(&sps);
        assert_eq!(parsed.general_profile_idc, sps.profile_idc, "プロファイル");
        assert_eq!(parsed.general_level_idc, sps.level_idc, "レベル");
        assert_eq!(parsed.general_tier_flag, 0, "ティア");
        assert_eq!(u32::from(parsed.sps_id), sps.sps_id, "SPS ID");
        assert_eq!(parsed.width, width, "幅");
        assert_eq!(parsed.height, height, "高さ");
        assert_eq!(
            parsed.chroma_format_idc, sps.chroma_format_idc as u8,
            "クロマフォーマット"
        );
        assert_eq!(
            parsed.bit_depth_luma,
            sps.bit_depth_luma_minus8 as u8 + 8,
            "ビット深度"
        );
        match (parsed.framerate, sps.timing) {
            (None, None) => {}
            (Some(got), Some((num_units, time_scale))) => {
                let expected = f64::from(time_scale) / f64::from(num_units);
                assert!(
                    (got - expected).abs() < 1e-6,
                    "フレームレート {got} {expected}"
                );
            }
            (got, expected) => panic!("フレームレートが一致しない: {got:?} {expected:?}"),
        }

        let pps_id = noprop::sample_u32_in(ctx, 0..=63);
        let pps = write_pps(pps_id, sps.sps_id);
        let parsed_pps = parse_hevc_pps(&pps).expect("組み立てた PPS は解析できる");
        assert_eq!(u32::from(parsed_pps.pps_id), pps_id, "PPS ID");
        assert_eq!(
            u32::from(parsed_pps.sps_id),
            sps.sps_id,
            "PPS が参照する SPS ID"
        );
        let vps = write_vps();
        assert_eq!(
            parse_hevc_vps(&vps)
                .expect("組み立てた VPS は解析できる")
                .vps_id,
            0,
            "VPS ID"
        );

        let another = noprop::sample_bool(ctx).then(|| {
            let mut another = sample_sps(ctx);
            another.level_idc = sps.level_idc.wrapping_add(1);
            another.sps_id = (sps.sps_id + 1) % 16;
            another.width = 176;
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
        let description = build_hevc_description(&[&vps], &sps_list, &[&pps], length_size)
            .expect("hvcC を作れる");
        assert_eq!(
            description[1] & 0x1F,
            sps.profile_idc,
            "ヘッダーの profile は先頭の SPS"
        );
        assert_eq!(
            description[12], sps.level_idc,
            "ヘッダーの level は先頭の SPS"
        );
        assert_eq!(
            description[16] & 0x03,
            sps.chroma_format_idc as u8,
            "クロマフォーマット"
        );
        assert_eq!(
            description[17] & 0x07,
            sps.bit_depth_luma_minus8 as u8,
            "輝度のビット深度"
        );
        assert_eq!(
            description[18] & 0x07,
            sps.bit_depth_chroma_minus8 as u8,
            "色差のビット深度"
        );
        assert_eq!(
            u32::from_be_bytes(description[2..6].try_into().expect("互換フラグは 4 バイト")),
            sps.compatibility_flags,
            "プロファイル互換フラグ"
        );
        let mut constraint = 0u64;
        for byte in &description[6..12] {
            constraint = (constraint << 8) | u64::from(*byte);
        }
        assert_eq!(constraint, sps.constraint_flags, "制約フラグ");
        // temporalIdNested は組み立て側が常に 1
        assert_eq!(
            description[21],
            ((sps.max_sub_layers_minus1 + 1) << 3) | (1 << 2) | length_size.length_size_minus_one(),
            "時間レイヤー数と長さの幅"
        );
        let info = parse_hevc_description(&description).expect("作った hvcC を解析できる");
        assert_eq!(info.length_size, length_size.bytes() as u8, "長さの幅");
        let parsed_last = info.sps.as_ref().expect("SPS がある");
        assert_eq!(parsed_last.width, expected_size(last).0, "最後の SPS の幅");
        assert_eq!(
            parsed_last.general_level_idc, last.level_idc,
            "最後の SPS の level"
        );

        if sps.sub_layer_profile {
            sub_layer_profile.set(sub_layer_profile.get() + 1);
        }
        if sps.sub_layer_level {
            sub_layer_level.set(sub_layer_level.get() + 1);
        }
        if sps.crop.is_some() {
            crop.set(crop.get() + 1);
        }
        if sps.timing.is_some() {
            timing.set(timing.get() + 1);
        }
        if sps.num_negative_pics > 0 {
            negative.set(negative.get() + 1);
        }
        if another.is_some() {
            second_sps.set(second_sps.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&sub_layer_profile, "サブレイヤーのプロファイル"),
            (&sub_layer_level, "サブレイヤーのレベル"),
            (&crop, "クロップ"),
            (&timing, "タイミング情報"),
            (&negative, "負方向の参照ピクチャ"),
            (&second_sps, "SPS が 2 個"),
        ],
        &runner,
    );
    Ok(())
}
