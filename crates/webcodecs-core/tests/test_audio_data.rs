//! audio_data の単体テスト
//!
//! サンプルフォーマットごとのサンプルの並び、S16 と F32 の変換の具体的な値、エラーの経路を検証する。
//! サンプルの並びは仕様から求めた具体的なバイト列で固定し、範囲や plane_index を変えたフォーマットを変えない
//! copy_to と、-32767 から 32767 の S16 が F32 を経由して元に戻ることは PBT で検証する。

use webcodecs_core::audio_data::{
    AudioData, AudioDataCopyToOptions, AudioDataInit, AudioSampleFormat,
};
use webcodecs_core::error::Error;

/// サンプリングレート 48 kHz、タイムスタンプ 0 の AudioData を作る
fn new_audio(
    format: AudioSampleFormat,
    number_of_frames: u32,
    number_of_channels: u32,
    data: Vec<u8>,
) -> AudioData {
    AudioData::new(AudioDataInit {
        format,
        sample_rate: 48_000,
        number_of_frames,
        number_of_channels,
        timestamp: 0,
        data,
    })
    .expect("AudioData の作成に成功すること")
}

/// すべてのサンプルフォーマット
const ALL_FORMATS: [AudioSampleFormat; 8] = [
    AudioSampleFormat::U8,
    AudioSampleFormat::S16,
    AudioSampleFormat::S32,
    AudioSampleFormat::F32,
    AudioSampleFormat::U8Planar,
    AudioSampleFormat::S16Planar,
    AudioSampleFormat::S32Planar,
    AudioSampleFormat::F32Planar,
];

/// copy_to して書き込んだデータを返す
fn copy(audio: &AudioData, options: &AudioDataCopyToOptions) -> Vec<u8> {
    let size = audio
        .allocation_size(options)
        .expect("allocation_size が成功すること");
    let mut destination = vec![0; size];
    audio
        .copy_to(&mut destination, options)
        .expect("copy_to が成功すること");
    destination
}

/// S16 のサンプル列をバイト列にする
fn s16_bytes(samples: &[i16]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_ne_bytes())
        .collect()
}

/// F32 のサンプル列をバイト列にする
fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_ne_bytes())
        .collect()
}

/// バイト列を S16 のサンプル列にする
fn s16_samples(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| i16::from_ne_bytes([chunk[0], chunk[1]]))
        .collect()
}

/// バイト列を F32 のサンプル列にする
fn f32_samples(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

#[test]
fn sample_format_properties() {
    // 名前、1 サンプルのバイト数、プレーナーかどうかは、W3C WebCodecs の 9.3 Audio Sample Format の
    // AudioSampleFormat の値と各フォーマットの定義 (u8 は 8 ビット、s16 は 16 ビット、s32 と f32 は 32 ビットで、
    // 名前が -planar で終わるものはチャンネルごとにプレーンを分ける) と同じ
    let expected = [
        ("u8", 1, false),
        ("s16", 2, false),
        ("s32", 4, false),
        ("f32", 4, false),
        ("u8-planar", 1, true),
        ("s16-planar", 2, true),
        ("s32-planar", 4, true),
        ("f32-planar", 4, true),
    ];
    for (format, (name, bytes, planar)) in ALL_FORMATS.into_iter().zip(expected) {
        assert_eq!(format.name(), name, "{format:?} の名前");
        assert_eq!(
            format.bytes_per_sample(),
            bytes,
            "{format:?} の 1 サンプルのバイト数"
        );
        assert_eq!(
            format.is_planar(),
            planar,
            "{format:?} がプレーナーかどうか"
        );
    }
}

#[test]
fn copy_to_each_format_reads_spec_sample_layout() {
    // 2 フレーム × 2 チャンネルのデータに 1 から順にバイトを並べ、2 フレーム目を copy_to で読む。
    // 期待値は 9.3 Audio Sample Format の定義 (1 サンプルのバイト数と、インターリーブかプレーナーか) から求めた
    // バイト列で、PBT の参照実装とは独立に各フォーマットの並びを固定する。
    // インターリーブは plane_index 0 で 2 フレーム目の全チャンネル (サンプルの番号 2 と 3) を、
    // プレーナーは plane_index 1 のチャンネルの 2 フレーム目 (サンプルの番号 3) を読む
    let cases: [(AudioSampleFormat, u32, &[u8]); 8] = [
        (AudioSampleFormat::U8, 0, &[3, 4]),
        (AudioSampleFormat::S16, 0, &[5, 6, 7, 8]),
        (AudioSampleFormat::S32, 0, &[9, 10, 11, 12, 13, 14, 15, 16]),
        (AudioSampleFormat::F32, 0, &[9, 10, 11, 12, 13, 14, 15, 16]),
        (AudioSampleFormat::U8Planar, 1, &[4]),
        (AudioSampleFormat::S16Planar, 1, &[7, 8]),
        (AudioSampleFormat::S32Planar, 1, &[13, 14, 15, 16]),
        (AudioSampleFormat::F32Planar, 1, &[13, 14, 15, 16]),
    ];
    for (format, plane_index, expected) in cases {
        // 1 サンプルが最大 4 バイトなので、2 フレーム × 2 チャンネルは最大 16 バイト。長いデータは先頭だけを使う
        let audio = new_audio(format, 2, 2, (1..=16).collect());
        let options = AudioDataCopyToOptions {
            frame_offset: 1,
            ..AudioDataCopyToOptions::new(plane_index)
        };
        assert_eq!(copy(&audio, &options), expected, "{format:?} の copy_to");
    }
}

#[test]
fn s16_to_f32_divides_by_32767() {
    // S16 から F32 は 32767 で割る
    // 期待値は f32 の割り算の結果を、f32 を一意に表す桁数の 10 進数で書いたもの
    let samples = [0i16, 1, -1, 16_384, 32_767, -32_767, -32_768];
    let audio = new_audio(
        AudioSampleFormat::S16,
        samples.len() as u32,
        1,
        s16_bytes(&samples),
    );
    let options = AudioDataCopyToOptions {
        format: Some(AudioSampleFormat::F32),
        ..AudioDataCopyToOptions::new(0)
    };
    // 32767 はちょうど 1.0 になり、-32768 は -1.0 より小さくなる
    assert_eq!(
        f32_samples(&copy(&audio, &options)),
        [
            0.0,
            0.000_030_518_51,
            -0.000_030_518_51,
            0.500_015_26,
            1.0,
            -1.0,
            -1.000_030_5
        ]
    );
}

#[test]
fn f32_to_s16_clamps_and_truncates() {
    // F32 から S16 は [-1, 1] に収めてから 32767 を掛け、0 の方向に切り捨てる
    let samples = [0.0f32, 1.0, -1.0, 1.5, -2.0, 0.5, -0.5, f32::NAN];
    let audio = new_audio(
        AudioSampleFormat::F32,
        samples.len() as u32,
        1,
        f32_bytes(&samples),
    );
    let options = AudioDataCopyToOptions {
        format: Some(AudioSampleFormat::S16),
        ..AudioDataCopyToOptions::new(0)
    };
    // 0.5 * 32767 = 16383.5 は 0 の方向に切り捨てて 16383 になる。NaN は 0 になる
    assert_eq!(
        s16_samples(&copy(&audio, &options)),
        [0, 32_767, -32_767, 32_767, -32_767, 16_383, -16_383, 0]
    );
}

#[test]
fn s16_minimum_becomes_negative_maximum_after_round_trip() {
    // -32768 は F32 にすると -1.0 より小さくなり、S16 に戻すときに -1.0 に収めるため -32767 になる
    let audio = new_audio(AudioSampleFormat::S16, 1, 1, s16_bytes(&[-32_768]));
    let f32_audio = audio
        .convert_format(AudioSampleFormat::F32)
        .expect("F32 への変換が成功すること");
    let s16_audio = f32_audio
        .convert_format(AudioSampleFormat::S16)
        .expect("S16 への変換が成功すること");
    assert_eq!(
        s16_samples(s16_audio.data().expect("data が成功すること")),
        [-32_767]
    );
}

#[test]
fn convert_format_matches_copy_to() {
    // convert_format は copy_to と同じ変換をし、それ以外の属性を引き継ぐ
    let samples = [0i16, 100, -100, 32_767, -32_768, 12_345];
    let audio = AudioData::new(AudioDataInit {
        format: AudioSampleFormat::S16,
        sample_rate: 44_100,
        number_of_frames: 3,
        number_of_channels: 2,
        timestamp: 777,
        data: s16_bytes(&samples),
    })
    .expect("AudioData の作成に成功すること");
    let converted = audio
        .convert_format(AudioSampleFormat::F32)
        .expect("F32 への変換が成功すること");
    let options = AudioDataCopyToOptions {
        format: Some(AudioSampleFormat::F32),
        ..AudioDataCopyToOptions::new(0)
    };
    assert_eq!(
        converted.data().expect("data が成功すること"),
        copy(&audio, &options)
    );
    assert_eq!(converted.format(), AudioSampleFormat::F32);
    assert_eq!(converted.sample_rate(), 44_100);
    assert_eq!(converted.number_of_frames(), 3);
    assert_eq!(converted.number_of_channels(), 2);
    assert_eq!(converted.timestamp(), 777);

    // 同じフォーマットを指定するとデータをそのまま複製する
    let same = audio
        .convert_format(AudioSampleFormat::S16)
        .expect("同じフォーマットへの変換が成功すること");
    assert_eq!(
        same.data().expect("data が成功すること"),
        audio.data().expect("data が成功すること")
    );
}

#[test]
fn unsupported_conversion_is_error() {
    // 異なるフォーマットの 56 通りの組み合わせのうち、S16 と F32 の相互変換以外の 54 通りは NotSupported になる
    let supported = [
        (AudioSampleFormat::S16, AudioSampleFormat::F32),
        (AudioSampleFormat::F32, AudioSampleFormat::S16),
    ];
    let cases = ALL_FORMATS.into_iter().flat_map(|source| {
        ALL_FORMATS
            .into_iter()
            .filter(move |&target| target != source && !supported.contains(&(source, target)))
            .map(move |target| (source, target))
    });
    for (source, target) in cases {
        // 1 サンプルは最大 4 バイトなので、2 フレーム × 1 チャンネルは 8 バイトあれば足りる
        let audio = new_audio(source, 2, 1, vec![0; 8]);
        let options = AudioDataCopyToOptions {
            format: Some(target),
            ..AudioDataCopyToOptions::new(0)
        };
        let mut destination = vec![0; 64];
        assert!(
            matches!(audio.allocation_size(&options), Err(Error::NotSupported(_))),
            "{source:?} から {target:?} の allocation_size"
        );
        assert!(
            matches!(
                audio.copy_to(&mut destination, &options),
                Err(Error::NotSupported(_))
            ),
            "{source:?} から {target:?} の copy_to"
        );
        assert!(
            matches!(audio.convert_format(target), Err(Error::NotSupported(_))),
            "{source:?} から {target:?} の convert_format"
        );
    }
}

#[test]
fn copy_to_rejects_invalid_options() {
    // plane_index と frame_offset / frame_count の範囲外と、書き込み先の不足は InvalidArgument になる
    let planar = new_audio(AudioSampleFormat::S16Planar, 4, 2, vec![0; 16]);
    let interleaved = new_audio(AudioSampleFormat::S16, 4, 2, vec![0; 16]);
    let cases = [
        (
            "プレーナーの plane_index がチャンネル数以上",
            &planar,
            AudioDataCopyToOptions::new(2),
        ),
        (
            "インターリーブの plane_index が 0 以外",
            &interleaved,
            AudioDataCopyToOptions::new(1),
        ),
        (
            // plane_index は元のフォーマットでなく書き込むフォーマットで検証する
            "インターリーブの S16 から書き込むプレーナーの F32Planar で plane_index がチャンネル数以上",
            &interleaved,
            AudioDataCopyToOptions {
                format: Some(AudioSampleFormat::F32Planar),
                ..AudioDataCopyToOptions::new(2)
            },
        ),
        (
            "プレーナーの S16Planar から書き込むインターリーブの F32 で plane_index が 0 以外",
            &planar,
            AudioDataCopyToOptions {
                format: Some(AudioSampleFormat::F32),
                ..AudioDataCopyToOptions::new(1)
            },
        ),
        (
            "frame_offset がフレーム数以上",
            &interleaved,
            AudioDataCopyToOptions {
                frame_offset: 4,
                ..AudioDataCopyToOptions::new(0)
            },
        ),
        (
            "frame_count が frame_offset から最後までのフレーム数を超える",
            &interleaved,
            AudioDataCopyToOptions {
                frame_offset: 1,
                frame_count: Some(4),
                ..AudioDataCopyToOptions::new(0)
            },
        ),
        (
            // frame_offset + frame_count は u32 で桁あふれするが、範囲外としてエラーになる
            "frame_count が u32 の最大値",
            &interleaved,
            AudioDataCopyToOptions {
                frame_offset: 1,
                frame_count: Some(u32::MAX),
                ..AudioDataCopyToOptions::new(0)
            },
        ),
    ];
    // エラーのときは書き込み先を書き換えないことも確かめるため、0 以外の値で埋めておく
    for (case, audio, options) in cases {
        let mut destination = vec![0xEE; 64];
        assert!(
            matches!(
                audio.allocation_size(&options),
                Err(Error::InvalidArgument(_))
            ),
            "{case}の allocation_size"
        );
        assert!(
            matches!(
                audio.copy_to(&mut destination, &options),
                Err(Error::InvalidArgument(_))
            ),
            "{case}の copy_to"
        );
        assert_eq!(
            destination, [0xEE; 64],
            "{case}の書き込み先が変わらないこと"
        );
    }

    // 書き込み先が 1 バイト足りない
    let mut destination = vec![0xEE; 15];
    match interleaved.copy_to(&mut destination, &AudioDataCopyToOptions::new(0)) {
        Err(Error::InvalidArgument(message)) => {
            assert_eq!(message, "destination is too small: 15 < 16")
        }
        other => panic!("InvalidArgument を期待したが {other:?} だった"),
    }
    assert_eq!(destination, [0xEE; 15], "書き込み先が変わらないこと");
}

#[test]
fn allocation_size_follows_target_format() {
    // 元のフォーマットでなく、書き込むフォーマットの 1 サンプルのバイト数で求める
    // 2 バイトの S16 の 2 チャンネル 480 フレームを、4 バイトの F32 で書き込む
    let interleaved = new_audio(AudioSampleFormat::S16, 960, 2, vec![0; 960 * 2 * 2]);
    let options = AudioDataCopyToOptions {
        format: Some(AudioSampleFormat::F32),
        frame_count: Some(480),
        ..AudioDataCopyToOptions::new(0)
    };
    assert_eq!(
        interleaved
            .allocation_size(&options)
            .expect("allocation_size が成功すること"),
        480 * 2 * 4
    );
}

#[test]
fn new_rejects_invalid_init() {
    // W3C WebCodecs の「valid AudioDataInit」のとおり、sample_rate / number_of_frames /
    // number_of_channels が 0 の場合と、データが必要な長さより短い場合は InvalidArgument になる
    let valid = AudioDataInit {
        format: AudioSampleFormat::S16,
        sample_rate: 48_000,
        number_of_frames: 960,
        number_of_channels: 2,
        timestamp: 0,
        data: vec![0; 960 * 2 * 2],
    };
    let cases = [
        (
            "sample_rate が 0",
            AudioDataInit {
                sample_rate: 0,
                ..valid.clone()
            },
        ),
        (
            "number_of_frames が 0",
            AudioDataInit {
                number_of_frames: 0,
                data: Vec::new(),
                ..valid.clone()
            },
        ),
        (
            "number_of_channels が 0",
            AudioDataInit {
                number_of_channels: 0,
                data: Vec::new(),
                ..valid.clone()
            },
        ),
        (
            "データが 1 バイト足りない",
            AudioDataInit {
                data: vec![0; 960 * 2 * 2 - 1],
                ..valid.clone()
            },
        ),
        (
            // 必要なバイト数は u64 に収まらないが、桁あふれせずにエラーになる
            "フレーム数とチャンネル数が u32 の最大値",
            AudioDataInit {
                format: AudioSampleFormat::F32,
                number_of_frames: u32::MAX,
                number_of_channels: u32::MAX,
                data: Vec::new(),
                ..valid.clone()
            },
        ),
    ];
    for (case, init) in cases {
        assert!(
            matches!(AudioData::new(init), Err(Error::InvalidArgument(_))),
            "{case}"
        );
    }
}

#[test]
fn new_keeps_only_required_bytes() {
    // データが必要な長さより長い場合は受け付け、先頭の必要な長さだけを保持する
    let audio = AudioData::new(AudioDataInit {
        format: AudioSampleFormat::S16,
        sample_rate: 48_000,
        number_of_frames: 2,
        number_of_channels: 1,
        timestamp: 0,
        data: vec![1, 2, 3, 4, 5, 6],
    })
    .expect("AudioData の作成に成功すること");
    assert_eq!(audio.data().expect("data が成功すること"), [1, 2, 3, 4]);
}

#[test]
fn duration_is_truncated_microseconds() {
    // duration はフレーム数とサンプリングレートからマイクロ秒で求め、端数は切り捨てる
    let audio = new_audio(AudioSampleFormat::S16, 960, 2, vec![0; 960 * 2 * 2]);
    assert_eq!(audio.duration(), 20_000);
    let audio = AudioData::new(AudioDataInit {
        format: AudioSampleFormat::U8,
        sample_rate: 44_100,
        number_of_frames: 1024,
        number_of_channels: 1,
        timestamp: 0,
        data: vec![0; 1024],
    })
    .expect("AudioData の作成に成功すること");
    // 1024 × 1000000 / 44100 = 23219.95...
    assert_eq!(audio.duration(), 23_219);
}

#[test]
fn try_clone_copies_attributes_and_samples() {
    // 複製は属性とデータを引き継ぐ。new_audio の既定の値と区別できるよう、F32 の 2 チャンネル、
    // 44100 Hz、負の timestamp で作る
    let data = f32_bytes(&[0.5, -0.5, 0.25, -0.25]);
    let audio = AudioData::new(AudioDataInit {
        format: AudioSampleFormat::F32,
        sample_rate: 44_100,
        number_of_frames: 2,
        number_of_channels: 2,
        timestamp: -5,
        data: data.clone(),
    })
    .expect("AudioData の作成に成功すること");
    let cloned = audio.try_clone().expect("try_clone が成功すること");
    assert_eq!(cloned.format(), AudioSampleFormat::F32);
    assert_eq!(cloned.sample_rate(), 44_100);
    assert_eq!(cloned.number_of_frames(), 2);
    assert_eq!(cloned.number_of_channels(), 2);
    assert_eq!(cloned.timestamp(), -5);
    assert_eq!(cloned.duration(), audio.duration());
    assert_eq!(cloned.data().expect("data が成功すること"), data);
}

#[test]
fn closed_audio_keeps_attributes_and_rejects_sample_access() {
    // close した AudioData のサンプルを使う操作は InvalidState になる
    // 仕様は close で sample_rate などを 0 にするが、既存の Python の API に合わせて元の値を返す
    let mut audio = AudioData::new(AudioDataInit {
        format: AudioSampleFormat::S16,
        sample_rate: 44_100,
        number_of_frames: 2,
        number_of_channels: 1,
        timestamp: -5,
        data: vec![1, 2, 3, 4],
    })
    .expect("AudioData の作成に成功すること");
    let cloned = audio.try_clone().expect("try_clone が成功すること");
    assert!(!audio.is_closed(), "close する前は閉じていないこと");
    audio.close();
    assert!(audio.is_closed(), "close した後は閉じていること");
    assert_eq!(audio.format(), AudioSampleFormat::S16);
    assert_eq!(audio.sample_rate(), 44_100);
    assert_eq!(audio.number_of_frames(), 2);
    assert_eq!(audio.number_of_channels(), 1);
    assert_eq!(audio.timestamp(), -5);
    // 2 × 1000000 / 44100 = 45.35...
    assert_eq!(audio.duration(), 45);
    let options = AudioDataCopyToOptions::new(0);
    let mut destination = vec![0; 4];
    assert!(matches!(audio.data(), Err(Error::InvalidState(_))));
    assert!(matches!(
        audio.allocation_size(&options),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        audio.copy_to(&mut destination, &options),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(audio.try_clone(), Err(Error::InvalidState(_))));
    assert!(matches!(
        audio.convert_format(AudioSampleFormat::F32),
        Err(Error::InvalidState(_))
    ));
    // close する前に複製したものは影響を受けない
    assert_eq!(cloned.data().expect("data が成功すること"), [1, 2, 3, 4]);
}

#[test]
fn audio_data_types_are_send_and_sync() {
    // Python のバインディングはスレッドをまたいで AudioData を渡すため、Send と Sync であることを型で確かめる
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AudioData>();
    assert_send_sync::<AudioDataInit>();
    assert_send_sync::<AudioDataCopyToOptions>();
}

#[test]
fn debug_omits_sample_data() {
    // Init も AudioData も、Debug はサンプルのデータ全体を出力せず、バイト数だけを出力する
    let init = AudioDataInit {
        format: AudioSampleFormat::U8,
        sample_rate: 48_000,
        number_of_frames: 3,
        number_of_channels: 1,
        timestamp: 0,
        data: vec![201, 202, 203],
    };
    assert_eq!(
        format!("{init:?}"),
        "AudioDataInit { format: U8, sample_rate: 48000, number_of_frames: 3, number_of_channels: 1, timestamp: 0, data_len: 3 }"
    );
    let mut audio = AudioData::new(init).expect("AudioData の作成に成功すること");
    assert_eq!(
        format!("{audio:?}"),
        "AudioData { format: U8, sample_rate: 48000, number_of_frames: 3, number_of_channels: 1, timestamp: 0, data_len: Some(3) }"
    );
    audio.close();
    assert_eq!(
        format!("{audio:?}"),
        "AudioData { format: U8, sample_rate: 48000, number_of_frames: 3, number_of_channels: 1, timestamp: 0, data_len: None }"
    );
}
