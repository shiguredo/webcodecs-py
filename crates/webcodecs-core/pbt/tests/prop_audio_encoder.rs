//! audio_encoder の PBT

use std::cell::Cell;
use std::sync::mpsc;

use webcodecs_core::audio_data::{AudioData, AudioDataInit, AudioSampleFormat};
use webcodecs_core::audio_decoder::{AudioDecoder, AudioDecoderConfig};
use webcodecs_core::audio_encoder::{AudioEncoder, AudioEncoderConfig};
use webcodecs_core::encoded_audio_chunk::{EncodedAudioChunk, EncodedAudioChunkType};
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

/// Opus が対応するサンプリングレート
const SAMPLE_RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

/// 1 ケースで encode する AudioData の最大パケット数
const MAX_PACKETS: u32 = 6;

/// AudioData を F32 に変換したサンプルの二乗和を返す
fn energy(audio: &AudioData) -> noprop::TestResult<f64> {
    let converted = audio.convert_format(AudioSampleFormat::F32)?;
    Ok(converted
        .data()?
        .chunks_exact(4)
        .map(|bytes| {
            let sample = f32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            f64::from(sample) * f64::from(sample)
        })
        .sum())
}

/// 新しい Opus のエンコーダーで AudioData を 1 回 encode し、出力したチャンクを返す
fn encode_with_new_encoder(audio: &AudioData) -> noprop::TestResult<Vec<EncodedAudioChunk>> {
    let (chunk_sender, chunk_receiver) = mpsc::channel::<EncodedAudioChunk>();
    let encoder = AudioEncoder::new(
        move |chunk| {
            chunk_sender
                .send(chunk)
                .expect("テストのスレッドが受信側を持っていること");
        },
        |error| panic!("エンコードが失敗してはいけない: {error}"),
    )?;
    encoder.configure(AudioEncoderConfig {
        codec: "opus".to_owned(),
        sample_rate: audio.sample_rate(),
        number_of_channels: audio.number_of_channels(),
        bitrate: None,
        bitrate_mode: None,
        opus: None,
    })?;
    encoder.encode(audio)?;
    encoder.flush()?;
    // Drop でワーカースレッドの終了を待つため、この後にチャンクが届くことはない
    drop(encoder);
    Ok(chunk_receiver.try_iter().collect())
}

#[test]
fn opus_encode_decode_round_trip() -> noprop::TestResult {
    // 任意の長さの AudioData を 1 回で encode すると、20ms ごとのパケットに分かれ、最後の端数はゼロで埋めて
    // 1 パケットになる。各パケットの timestamp は AudioData の timestamp から 20000 マイクロ秒刻みで、
    // duration は 20000、type は key になる。
    // すべてのパケットを decode すると、パケットごとに 20ms 分のフレーム数で、チャンクの timestamp を持つ
    // F32 の AudioData になる
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 端数があるケース: フレーム数は 1/3 の確率で 6 個の境界値から選び、そのうち 1 / packet - 1 / packet + 1 /
    // 最大 - 1 の 4 個が端数を持つ。残りの 2/3 は 1..=最大 から選び、端数を持たない確率は 1/packet 以下なので、
    // p ≥ 1/3 × 4/6 = 2/9。(7/9)^256 は無視できる
    let partial_packets = Cell::new(0usize);
    // 端数がないケース: 境界値の packet と最大で p ≥ 1/3 × 2/6 = 1/9。(8/9)^256 は無視できる
    let exact_packets = Cell::new(0usize);
    // S16 の入力 (F32 に変換してから encode する経路): p = 1/2
    let s16_inputs = Cell::new(0usize);
    // ステレオ: p = 1/2
    let stereo_inputs = Cell::new(0usize);
    // 音声の中身を確かめるケース (2 パケット分以上): 境界値側は 6 個のうち max_frames - 1 / max_frames の 2 個で
    // 1/3 × 2/6 = 1/9、乱数側は 1..=6 パケット分から一様に選んで 2 パケット分以上になるのが約 2/3 で
    // 2/3 × 2/3 = 4/9。合わせて p ≈ 5/9。(4/9)^256 は無視できる
    let energy_checks = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let sample_rate = noprop::sample_choice(ctx, &SAMPLE_RATES);
        let number_of_channels = noprop::sample_u32_in(ctx, 1..=2);
        let packet_frames = sample_rate / 50;
        let max_frames = packet_frames * MAX_PACKETS;
        let number_of_frames = noprop::sample_with_boundaries(
            ctx,
            &[
                1,
                packet_frames - 1,
                packet_frames,
                packet_frames + 1,
                max_frames - 1,
                max_frames,
            ],
            noprop::Ratio::one_nth(3),
            |ctx| noprop::sample_u32_in(ctx, 1..=max_frames),
        );
        let timestamp = noprop::sample_with_boundaries(
            ctx,
            &[0i64, -1, 1],
            noprop::Ratio::one_nth(4),
            // -10^12 から 10^12 マイクロ秒 (約 11.6 日) の範囲。i64 の端は timestamp の桁あふれのエラーになるため
            // 単体テストで扱う
            |ctx| noprop::sample_u64_in(ctx, 0..=2_000_000_000_000) as i64 - 1_000_000_000_000,
        );
        let use_s16 = noprop::sample_bool(ctx);
        let sample_count = (number_of_frames * number_of_channels) as usize;
        let sample_bytes = if use_s16 { 2 } else { 4 };
        let (format, data): (AudioSampleFormat, Vec<u8>) = if use_s16 {
            let data = (0..sample_count)
                .flat_map(|_| noprop::sample_i16(ctx).to_ne_bytes())
                .collect();
            (AudioSampleFormat::S16, data)
        } else {
            let data = (0..sample_count)
                .flat_map(|_| {
                    let value = noprop::sample_i32_in(ctx, -1_000_000..=1_000_000) as f32 / 1e6;
                    value.to_ne_bytes()
                })
                .collect();
            (AudioSampleFormat::F32, data)
        };
        // 端数を明示的にゼロで埋めて、パケットの長さの倍数にした AudioData
        let padded_frames = number_of_frames.div_ceil(packet_frames) * packet_frames;
        let mut padded_data = data.clone();
        padded_data.resize(
            (padded_frames * number_of_channels) as usize * sample_bytes,
            0,
        );
        let audio = AudioData::new(AudioDataInit {
            format,
            sample_rate,
            number_of_frames,
            number_of_channels,
            timestamp,
            data,
        })?;
        let padded_audio = AudioData::new(AudioDataInit {
            format,
            sample_rate,
            number_of_frames: padded_frames,
            number_of_channels,
            timestamp,
            data: padded_data,
        })?;

        let chunks = encode_with_new_encoder(&audio)?;

        // 端数はゼロで埋めてエンコードするため、明示的にゼロで埋めた AudioData と同じパケットになる。
        // libopus は同じ設定と同じ入力から同じパケットを作る
        let padded_chunks = encode_with_new_encoder(&padded_audio)?;
        let packets: Vec<&[u8]> = chunks.iter().map(EncodedAudioChunk::data).collect();
        let padded_packets: Vec<&[u8]> =
            padded_chunks.iter().map(EncodedAudioChunk::data).collect();
        assert_eq!(
            packets, padded_packets,
            "ゼロで埋めた AudioData と同じパケット"
        );

        let expected_packets = number_of_frames.div_ceil(packet_frames) as usize;
        assert_eq!(chunks.len(), expected_packets, "パケット数");
        for (index, chunk) in chunks.iter().enumerate() {
            assert_eq!(
                chunk.timestamp(),
                timestamp + index as i64 * 20_000,
                "{index} 番目のパケットの timestamp"
            );
            assert_eq!(
                chunk.duration(),
                20_000,
                "{index} 番目のパケットの duration"
            );
            assert_eq!(chunk.chunk_type(), EncodedAudioChunkType::Key);
        }

        let (data_sender, data_receiver) = mpsc::channel::<AudioData>();
        let decoder = AudioDecoder::new(
            move |data| {
                data_sender
                    .send(data)
                    .expect("テストのスレッドが受信側を持っていること");
            },
            |error| panic!("デコードが失敗してはいけない: {error}"),
        )?;
        decoder.configure(AudioDecoderConfig {
            codec: "opus".to_owned(),
            sample_rate,
            number_of_channels,
            description: None,
        })?;
        for chunk in &chunks {
            decoder.decode(chunk)?;
        }
        decoder.flush()?;
        drop(decoder);
        let decoded: Vec<AudioData> = data_receiver.try_iter().collect();
        assert_eq!(decoded.len(), chunks.len(), "デコードした AudioData の数");
        for (data, chunk) in decoded.iter().zip(&chunks) {
            assert_eq!(data.format(), AudioSampleFormat::F32);
            assert_eq!(data.sample_rate(), sample_rate);
            assert_eq!(data.number_of_channels(), number_of_channels);
            assert_eq!(
                data.number_of_frames(),
                packet_frames,
                "1 パケットのフレーム数"
            );
            assert_eq!(
                data.timestamp(),
                chunk.timestamp(),
                "チャンクの timestamp を持つこと"
            );
        }

        // デコードした音声が入力の音声を表していること。入力は振幅が一様に分布する雑音で、Opus は帯域ごとの
        // エネルギーを保って符号化するため、全体の二乗和はほぼ保たれる。デコードした音声はアルゴリズム遅延
        // (6.5ms) の分だけ後ろにずれ、最後のパケットの末尾が出力に含まれないため、2 パケット分 (40ms) 以上の
        // 入力に限って確かめ、4 倍までの差を許す
        if number_of_frames >= packet_frames * 2 {
            let input_energy = energy(&audio)?;
            let decoded_energy = decoded
                .iter()
                .map(energy)
                .sum::<noprop::TestResult<f64>>()?;
            let ratio = decoded_energy / input_energy;
            assert!(
                (0.25..=4.0).contains(&ratio),
                "デコードした音声の二乗和が入力の 1/4 から 4 倍に収まること: {ratio}"
            );
            energy_checks.set(energy_checks.get() + 1);
        }

        if number_of_frames % packet_frames == 0 {
            exact_packets.set(exact_packets.get() + 1);
        } else {
            partial_packets.set(partial_packets.get() + 1);
        }
        if use_s16 {
            s16_inputs.set(s16_inputs.get() + 1);
        }
        if number_of_channels == 2 {
            stereo_inputs.set(stereo_inputs.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&partial_packets, "端数があるケース"),
            (&exact_packets, "端数がないケース"),
            (&s16_inputs, "S16 の入力"),
            (&stereo_inputs, "ステレオ"),
            (&energy_checks, "音声の中身を確かめるケース"),
        ],
        &runner,
    );
    Ok(())
}
