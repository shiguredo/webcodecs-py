//! audio_data の PBT

use std::cell::Cell;

use webcodecs_core::audio_data::{
    AudioData, AudioDataCopyToOptions, AudioDataInit, AudioSampleFormat,
};
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

/// バイト列を S16 のサンプル列にする
fn s16_samples(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| i16::from_ne_bytes([chunk[0], chunk[1]]))
        .collect()
}

#[test]
fn s16_f32_round_trip() -> noprop::TestResult {
    // -32767 から 32767 の S16 は、F32 に変換してから S16 に戻すと元の値になる
    // -32768 は -32767 になるため、生成する範囲から外して単体テストで固定している
    // copy_to と convert_format の両方の経路で確かめ、frame_offset / frame_count の切り出しも混ぜる
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 各サンプルは 1/8 の確率で 5 個の境界値から選ぶため、端の値 (-32767 / 32767) になる確率は
    // 1/8 × 2/5 = 1/20 になる。1 ケースに 1 個以上のサンプルがあるので、1024 ケースで一度も
    // 現れない確率は (19/20)^1024 以下で無視できる
    let extreme_samples = Cell::new(0usize);
    // フレーム数が 1 になるのは境界値の 1/4 × 1/2 と 1..=64 の 3/4 × 1/64 で約 0.14。
    // 2 フレーム以上なら、frame_offset 0 で最後までを選ぶ確率は 1/4 以下なので、p ≥ 0.86 × 3/4 ≈ 0.6。
    // (0.4)^1024 は無視できる
    let partial_copies = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(1024, |ctx| {
        let number_of_frames =
            noprop::sample_with_boundaries(ctx, &[1u32, 64], noprop::Ratio::one_nth(4), |ctx| {
                noprop::sample_u32_in(ctx, 1..=64)
            });
        let number_of_channels = noprop::sample_u32_in(ctx, 1..=4);
        let sample_count = (number_of_frames * number_of_channels) as usize;
        let samples: Vec<i16> = (0..sample_count)
            .map(|_| {
                noprop::sample_with_boundaries(
                    ctx,
                    &[-32_767i16, -1, 0, 1, 32_767],
                    noprop::Ratio::one_nth(8),
                    |ctx| noprop::sample_i16_in(ctx, -32_767..=32_767),
                )
            })
            .collect();
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect();
        let audio = AudioData::new(AudioDataInit {
            format: AudioSampleFormat::S16,
            sample_rate: 48_000,
            number_of_frames,
            number_of_channels,
            timestamp: 0,
            data,
        })?;

        // convert_format の経路
        let f32_audio = audio.convert_format(AudioSampleFormat::F32)?;
        let s16_audio = f32_audio.convert_format(AudioSampleFormat::S16)?;
        assert_eq!(
            s16_samples(s16_audio.data()?),
            samples,
            "convert_format の往復"
        );

        // copy_to の経路。フレームの一部を切り出してから F32 にし、S16 に戻す
        let frame_offset = noprop::sample_u32_in(ctx, 0..number_of_frames);
        let frame_count = noprop::sample_u32_in(ctx, 1..=number_of_frames - frame_offset);
        let to_f32 = AudioDataCopyToOptions {
            frame_offset,
            frame_count: Some(frame_count),
            format: Some(AudioSampleFormat::F32),
            ..AudioDataCopyToOptions::new(0)
        };
        let mut f32_data = vec![0; audio.allocation_size(&to_f32)?];
        audio.copy_to(&mut f32_data, &to_f32)?;
        let partial = AudioData::new(AudioDataInit {
            format: AudioSampleFormat::F32,
            sample_rate: 48_000,
            number_of_frames: frame_count,
            number_of_channels,
            timestamp: 0,
            data: f32_data,
        })?;
        let to_s16 = AudioDataCopyToOptions {
            format: Some(AudioSampleFormat::S16),
            ..AudioDataCopyToOptions::new(0)
        };
        let mut s16_data = vec![0; partial.allocation_size(&to_s16)?];
        partial.copy_to(&mut s16_data, &to_s16)?;
        let start = (frame_offset * number_of_channels) as usize;
        let end = start + (frame_count * number_of_channels) as usize;
        assert_eq!(
            s16_samples(&s16_data),
            &samples[start..end],
            "copy_to の往復 (frame_offset {frame_offset}, frame_count {frame_count})"
        );

        if samples
            .iter()
            .any(|&sample| sample == 32_767 || sample == -32_767)
        {
            extreme_samples.set(extreme_samples.get() + 1);
        }
        if frame_count < number_of_frames {
            partial_copies.set(partial_copies.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&extreme_samples, "-32767 / 32767 を含むサンプル"),
            (&partial_copies, "フレームの一部だけの copy_to"),
        ],
        &runner,
    );
    Ok(())
}

/// すべてのサンプルフォーマットと、1 サンプルのバイト数、プレーナーかどうかの組
///
/// W3C WebCodecs の 9.3 Audio Sample Format の定義から書き写した値で、参照実装はこの表だけを使い、
/// テスト対象の `bytes_per_sample` / `is_planar` に頼らない。
const FORMATS: [(AudioSampleFormat, usize, bool); 8] = [
    (AudioSampleFormat::U8, 1, false),
    (AudioSampleFormat::S16, 2, false),
    (AudioSampleFormat::S32, 4, false),
    (AudioSampleFormat::F32, 4, false),
    (AudioSampleFormat::U8Planar, 1, true),
    (AudioSampleFormat::S16Planar, 2, true),
    (AudioSampleFormat::S32Planar, 4, true),
    (AudioSampleFormat::F32Planar, 4, true),
];

#[test]
fn copy_to_matches_reference() -> noprop::TestResult {
    // フォーマットを変えない copy_to は、元のデータから指定の範囲のサンプルをそのまま書き込む
    //
    // - 参照実装はサンプルの (フレーム, チャンネル) から元のデータの位置を求め、書き込む順に並べる。
    //   インターリーブは frame × チャンネル数 + channel、プレーナーは channel × フレーム数 + frame の位置にある
    // - インターリーブは plane_index 0 で全チャンネルを、プレーナーは plane_index のチャンネルだけを書き込む
    // - format は省略するか、元と同じフォーマットを指定する
    // - frame_count を省略すると frame_offset から最後までを書き込む
    // - frame_count が 0 なら何も書き込まない (9.2.5 の「Compute Copy Element Count」は 0 を拒否しない)
    // - allocation_size は書き込むバイト数と一致し、書き込み先の残りは書き換えない
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // フレーム数は 1/4 の確率で境界値 1 か 64 を選び、それ以外は 1..=64 から一様に選ぶ。
    // 以下の p はこの分布から求めた値で、最も小さい p ≈ 0.125 でも、512 ケースで 1 度も到達しない確率は
    // (1 - 0.125)^512 ≈ 2.0e-30 になる
    //
    // プレーナーで plane_index が 0 以外になるのは、プレーナーが 1/2、チャンネル数 c が 1..=4 から一様で
    // plane_index が 0..c から一様なので、p = 1/2 × (0 + 1/2 + 2/3 + 3/4) / 4 ≈ 0.24
    let non_zero_plane_cases = Cell::new(0usize);
    // frame_count を省略するのは p = 1/2
    let omitted_frame_count_cases = Cell::new(0usize);
    // frame_count に 0 を指定するのは、指定する 1/2 と、境界値の 0 を選ぶ 1/4 × 1/2 か 0..=残りのフレーム数
    // から一様に 0 を選ぶ場合を合わせて、フレーム数と frame_offset の分布で平均して p ≈ 0.125
    let zero_frame_count_cases = Cell::new(0usize);
    // 途中のフレームから始まるのは、フレーム数 n のとき frame_offset が 0..n から一様なので (n - 1) / n で、
    // フレーム数の分布で平均して p ≈ 0.82
    let offset_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(512, |ctx| {
        let (format, sample_bytes, planar) = noprop::sample_choice(ctx, &FORMATS);
        let number_of_frames =
            noprop::sample_with_boundaries(ctx, &[1u32, 64], noprop::Ratio::one_nth(4), |ctx| {
                noprop::sample_u32_in(ctx, 1..=64)
            });
        let number_of_channels = noprop::sample_u32_in(ctx, 1..=4);
        let frames = number_of_frames as usize;
        let channels = number_of_channels as usize;
        let data = noprop::sample_bytes_vec(ctx, frames * channels * sample_bytes);
        let audio = AudioData::new(AudioDataInit {
            format,
            sample_rate: 48_000,
            number_of_frames,
            number_of_channels,
            timestamp: 0,
            data: data.clone(),
        })?;

        let plane_index = if planar {
            noprop::sample_u32_in(ctx, 0..number_of_channels)
        } else {
            0
        };
        let frame_offset = noprop::sample_u32_in(ctx, 0..number_of_frames);
        let remaining_frames = number_of_frames - frame_offset;
        let frame_count = noprop::sample_bool(ctx).then(|| {
            noprop::sample_with_boundaries(
                ctx,
                &[0, remaining_frames],
                noprop::Ratio::one_nth(4),
                |ctx| noprop::sample_u32_in(ctx, 0..=remaining_frames),
            )
        });
        let options = AudioDataCopyToOptions {
            plane_index,
            frame_offset,
            frame_count,
            format: noprop::sample_bool(ctx).then_some(format),
        };

        // 参照実装: 書き込む (フレーム, チャンネル) の順にサンプルを並べる
        let first_frame = frame_offset as usize;
        let end_frame = first_frame + frame_count.unwrap_or(remaining_frames) as usize;
        let written_channels: Vec<usize> = if planar {
            vec![plane_index as usize]
        } else {
            (0..channels).collect()
        };
        let mut expected = Vec::new();
        for frame in first_frame..end_frame {
            for &channel in &written_channels {
                let index = if planar {
                    channel * frames + frame
                } else {
                    frame * channels + channel
                };
                expected.extend_from_slice(&data[index * sample_bytes..(index + 1) * sample_bytes]);
            }
        }

        let case = format!(
            "{format:?} の {number_of_frames} フレーム {number_of_channels} チャンネルの {options:?}"
        );
        assert_eq!(
            audio.allocation_size(&options)?,
            expected.len(),
            "{case} の allocation_size"
        );
        // 書き込み先を 4 バイト長くし、残りを書き換えないことを確かめる
        let mut destination = vec![0xEE; expected.len() + 4];
        audio.copy_to(&mut destination, &options)?;
        assert_eq!(&destination[..expected.len()], expected, "{case} の書き込んだデータ");
        assert_eq!(&destination[expected.len()..], [0xEE; 4], "{case} の残り");

        let gates = [
            (plane_index > 0, &non_zero_plane_cases),
            (frame_count.is_none(), &omitted_frame_count_cases),
            (frame_count == Some(0), &zero_frame_count_cases),
            (frame_offset > 0, &offset_cases),
        ];
        for (reached, cases) in gates {
            if reached {
                cases.set(cases.get() + 1);
            }
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&non_zero_plane_cases, "plane_index が 0 以外のプレーナー"),
            (&omitted_frame_count_cases, "frame_count の省略"),
            (&zero_frame_count_cases, "frame_count が 0"),
            (&offset_cases, "途中のフレームから始まる copy_to"),
        ],
        &runner,
    );
    Ok(())
}
