//! audio_encoder の単体テスト
//!
//! 設定の検査、状態遷移、reset / close による破棄、コールバックの中からの操作、複数スレッドからの操作を、
//! Opus の AudioEncoder で検証する。パケットの分割とラウンドトリップは pbt/tests/prop_audio_encoder.rs で検証する。

#[path = "helpers/audio.rs"]
mod helpers;

use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Barrier, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use helpers::{Collector, WAIT, block_first_dequeue, retry_until_flush_waited, spawn_background};
use webcodecs_core::audio_data::{AudioData, AudioDataInit, AudioSampleFormat};
use webcodecs_core::audio_encoder::{
    AudioEncoder, AudioEncoderConfig, OpusApplication, OpusEncoderConfig, OpusSignal,
};
use webcodecs_core::encoded_audio_chunk::{EncodedAudioChunk, EncodedAudioChunkType};
use webcodecs_core::error::Error;
use webcodecs_core::types::{BitrateMode, CodecState};

/// Opus の 1 パケットのフレーム数 (48kHz の 20ms)
const FRAMES_PER_PACKET_48K: u32 = 960;

/// Opus の AudioEncoderConfig を返す
fn opus_encoder_config(sample_rate: u32, number_of_channels: u32) -> AudioEncoderConfig {
    AudioEncoderConfig {
        codec: "opus".to_owned(),
        sample_rate,
        number_of_channels,
        bitrate: None,
        bitrate_mode: None,
        opus: None,
    }
}

/// 440Hz の正弦波の F32 の AudioData を作る
///
/// 振幅は 0.5 で、全チャンネルに同じ値を入れる。
fn sine_f32(
    sample_rate: u32,
    number_of_channels: u32,
    number_of_frames: u32,
    timestamp: i64,
) -> AudioData {
    let data = (0..number_of_frames)
        .flat_map(|frame| {
            let value = (2.0 * std::f32::consts::PI * 440.0 * frame as f32 / sample_rate as f32)
                .sin()
                * 0.5;
            (0..number_of_channels).flat_map(move |_| value.to_ne_bytes())
        })
        .collect();
    AudioData::new(AudioDataInit {
        format: AudioSampleFormat::F32,
        sample_rate,
        number_of_frames,
        number_of_channels,
        timestamp,
        data,
    })
    .expect("正弦波の AudioData を作れること")
}

/// output と error をチャネルに送るエンコーダーを作る
fn encoder_with_collectors() -> (AudioEncoder, Collector<EncodedAudioChunk>, Collector<Error>) {
    let outputs = Collector::new();
    let errors = Collector::new();
    let output_sender = outputs.sender.clone();
    let error_sender = errors.sender.clone();
    let encoder = AudioEncoder::new(
        move |chunk| {
            output_sender
                .send(chunk)
                .expect("テストのスレッドが受信側を持っていること");
        },
        move |error| {
            error_sender
                .send(error)
                .expect("テストのスレッドが受信側を持っていること");
        },
    )
    .expect("エンコーダーを作れること");
    (encoder, outputs, errors)
}

/// 0 から 10 までの complexity と 0 から 100 までの packetlossperc を指定した Opus の設定を返す
fn full_opus_config() -> OpusEncoderConfig {
    OpusEncoderConfig {
        signal: Some(OpusSignal::Music),
        application: Some(OpusApplication::Lowdelay),
        complexity: Some(10),
        packetlossperc: Some(100),
        useinbandfec: Some(true),
        usedtx: Some(true),
    }
}

/// 設定の検査と、対応しない設定の configure
mod config {
    use super::*;

    #[test]
    fn is_config_supported_opus() {
        // Opus はサンプリングレート 5 種とチャンネル数 1 から 2 に対応する
        for sample_rate in [8_000, 12_000, 16_000, 24_000, 48_000] {
            for number_of_channels in [1, 2] {
                let config = opus_encoder_config(sample_rate, number_of_channels);
                let support =
                    AudioEncoder::is_config_supported(&config).expect("有効な設定であること");
                assert!(
                    support.supported,
                    "{sample_rate} Hz / {number_of_channels} ch に対応すること"
                );
                assert_eq!(support.config, config, "判定した設定の複製を返すこと");
            }
        }

        // 対応しない設定は supported が false になり、エラーにはならない
        let unsupported = [
            (
                "サンプリングレート 44100 Hz",
                opus_encoder_config(44_100, 2),
            ),
            ("チャンネル数 3", opus_encoder_config(48_000, 3)),
            (
                "対応していない codec",
                AudioEncoderConfig {
                    codec: "vorbis".to_owned(),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
            (
                "bitrate 0",
                AudioEncoderConfig {
                    bitrate: Some(0),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
        ];
        for (name, config) in unsupported {
            let support = AudioEncoder::is_config_supported(&config).expect("有効な設定であること");
            assert!(!support.supported, "{name} には対応しないこと");
        }
    }

    #[test]
    fn invalid_config_is_invalid_argument() {
        // codec が空 (前後の ASCII 空白を除いて空) の設定、sample_rate / number_of_channels が 0 の設定、
        // 範囲外の complexity / packetlossperc は不正な設定で、is_config_supported と configure の両方が
        // InvalidArgument を返す。configure は state を変えない
        let invalid = [
            ("サンプリングレート 0 Hz", opus_encoder_config(0, 2)),
            ("チャンネル数 0", opus_encoder_config(48_000, 0)),
            (
                "空の codec",
                AudioEncoderConfig {
                    codec: String::new(),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
            (
                "空白だけの codec",
                AudioEncoderConfig {
                    codec: " \t\n".to_owned(),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
            (
                "complexity 11",
                AudioEncoderConfig {
                    opus: Some(OpusEncoderConfig {
                        complexity: Some(11),
                        ..OpusEncoderConfig::default()
                    }),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
            (
                "packetlossperc 101",
                AudioEncoderConfig {
                    opus: Some(OpusEncoderConfig {
                        packetlossperc: Some(101),
                        ..OpusEncoderConfig::default()
                    }),
                    ..opus_encoder_config(48_000, 2)
                },
            ),
        ];
        let (encoder, _outputs, _errors) = encoder_with_collectors();
        for (name, config) in invalid {
            assert!(
                matches!(
                    AudioEncoder::is_config_supported(&config),
                    Err(Error::InvalidArgument(_))
                ),
                "{name} の is_config_supported は InvalidArgument になること"
            );
            assert!(
                matches!(encoder.configure(config), Err(Error::InvalidArgument(_))),
                "{name} の configure は InvalidArgument になること"
            );
            assert_eq!(
                encoder.state(),
                CodecState::Unconfigured,
                "{name} で state が変わらないこと"
            );
        }

        // 範囲の上限 (complexity 10 / packetlossperc 100) は有効
        let config = AudioEncoderConfig {
            opus: Some(full_opus_config()),
            ..opus_encoder_config(48_000, 2)
        };
        assert!(
            AudioEncoder::is_config_supported(&config)
                .expect("有効な設定であること")
                .supported,
            "complexity 10 / packetlossperc 100 に対応すること"
        );
    }

    #[test]
    fn unsupported_config_fails_synchronously() {
        // 対応しない設定の configure は同期で NotSupported を返し、state を変えない
        let (encoder, _outputs, errors) = encoder_with_collectors();
        let error = encoder
            .configure(opus_encoder_config(44_100, 2))
            .expect_err("44100 Hz は対応しないこと");
        match error {
            Error::NotSupported(message) => {
                // 既存の Python の API と同じく、NotSupportedError と対応するサンプリングレートをメッセージに含む
                assert!(
                    message.contains("NotSupportedError"),
                    "メッセージ: {message}"
                );
                assert!(
                    message.contains("8000, 12000, 16000, 24000, or 48000"),
                    "メッセージ: {message}"
                );
            }
            other => panic!("NotSupported になること: {other:?}"),
        }
        assert_eq!(
            encoder.state(),
            CodecState::Unconfigured,
            "state が変わらないこと"
        );

        let error = encoder
            .configure(AudioEncoderConfig {
                codec: "vorbis".to_owned(),
                ..opus_encoder_config(48_000, 2)
            })
            .expect_err("対応していない codec は失敗すること");
        assert!(
            matches!(&error, Error::NotSupported(message) if message == "Unsupported codec: vorbis"),
            "対応していない codec は NotSupported になること: {error:?}"
        );

        // configured のときに対応しない設定を渡しても、configured のまま元の設定で使い続けられる
        encoder
            .configure(opus_encoder_config(48_000, 1))
            .expect("configure できること");
        assert!(matches!(
            encoder.configure(opus_encoder_config(48_000, 3)),
            Err(Error::NotSupported(_))
        ));
        assert_eq!(
            encoder.state(),
            CodecState::Configured,
            "state が変わらないこと"
        );
        encoder
            .encode(&sine_f32(48_000, 1, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        errors.assert_empty("error のコールバック");
    }

    #[test]
    fn encoder_options_are_accepted() {
        // bitrate の上限超え (c_int に収まらない値は丸めて渡す)、CBR、Opus のすべての設定を指定しても
        // エンコーダーを作れ、encode できる
        let configs = [
            AudioEncoderConfig {
                bitrate: Some(u64::MAX),
                ..opus_encoder_config(48_000, 2)
            },
            AudioEncoderConfig {
                bitrate: Some(6_000),
                bitrate_mode: Some(BitrateMode::Constant),
                ..opus_encoder_config(16_000, 1)
            },
            AudioEncoderConfig {
                bitrate_mode: Some(BitrateMode::Variable),
                opus: Some(full_opus_config()),
                ..opus_encoder_config(8_000, 2)
            },
            AudioEncoderConfig {
                opus: Some(OpusEncoderConfig {
                    signal: Some(OpusSignal::Auto),
                    application: Some(OpusApplication::Voip),
                    complexity: Some(0),
                    packetlossperc: Some(0),
                    useinbandfec: Some(false),
                    usedtx: Some(false),
                }),
                ..opus_encoder_config(24_000, 1)
            },
            AudioEncoderConfig {
                opus: Some(OpusEncoderConfig {
                    signal: Some(OpusSignal::Voice),
                    application: Some(OpusApplication::Audio),
                    ..OpusEncoderConfig::default()
                }),
                ..opus_encoder_config(12_000, 2)
            },
        ];
        for config in configs {
            let (encoder, outputs, errors) = encoder_with_collectors();
            let sample_rate = config.sample_rate;
            let number_of_channels = config.number_of_channels;
            encoder
                .configure(config.clone())
                .unwrap_or_else(|error| panic!("{config:?} を configure できること: {error}"));
            encoder
                .encode(&sine_f32(
                    sample_rate,
                    number_of_channels,
                    sample_rate / 50,
                    0,
                ))
                .expect("encode を積めること");
            encoder.flush().expect("flush が成功すること");
            assert_eq!(
                outputs.drain().len(),
                1,
                "{config:?} で 1 パケットになること"
            );
            errors.assert_empty("error のコールバック");
        }
    }
}

/// パケットへの分割と、encode の失敗
mod encode {
    use super::*;

    #[test]
    fn encode_splits_into_20ms_packets_with_64bit_timestamps() {
        // 48kHz で 960 × 8 サンプルの AudioData を 1 回で encode すると、20ms ごとの 8 パケットになる。
        // timestamp は 64 bit で計算するため 20000 刻みのまま桁あふれせず、duration はすべて 20000 になる
        let (encoder, outputs, errors) = encoder_with_collectors();
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K * 8, 0))
            .expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");

        let chunks = outputs.drain();
        let timestamps: Vec<i64> = chunks.iter().map(EncodedAudioChunk::timestamp).collect();
        assert_eq!(
            timestamps,
            vec![0, 20_000, 40_000, 60_000, 80_000, 100_000, 120_000, 140_000],
            "timestamp が 20000 刻みになること"
        );
        for chunk in &chunks {
            assert_eq!(chunk.duration(), 20_000, "duration が 20000 になること");
            assert_eq!(
                chunk.chunk_type(),
                EncodedAudioChunkType::Key,
                "Opus のチャンクは常に key になること"
            );
            assert!(chunk.byte_length() > 0, "パケットが空でないこと");
        }
        errors.assert_empty("error のコールバック");
    }

    #[test]
    fn encode_rejects_closed_audio_data() {
        // close 済みの AudioData の encode は InvalidArgument で、キューに積まない
        let (encoder, _outputs, _errors) = encoder_with_collectors();
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        let mut data = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0);
        data.close();
        assert!(matches!(
            encoder.encode(&data),
            Err(Error::InvalidArgument(_))
        ));
        assert_eq!(encoder.encode_queue_size(), 0);
    }

    #[test]
    fn encode_errors_close_the_encoder() {
        // ワーカースレッドで encode が失敗すると、error のコールバックが Encoding で呼ばれて closed になる
        let mismatched = sine_f32(16_000, 2, 320, 0);
        let unsupported_format = AudioData::new(AudioDataInit {
            format: AudioSampleFormat::U8,
            sample_rate: 48_000,
            number_of_frames: FRAMES_PER_PACKET_48K,
            number_of_channels: 2,
            timestamp: 0,
            data: vec![128; FRAMES_PER_PACKET_48K as usize * 2],
        })
        .expect("U8 の AudioData を作れること");
        // 2 パケット目の timestamp が i64 を超える
        let overflowing = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K * 2, i64::MAX);
        let cases = [
            ("設定と異なるサンプリングレート", mismatched),
            (
                "設定と異なるチャンネル数",
                sine_f32(48_000, 1, FRAMES_PER_PACKET_48K, 0),
            ),
            ("F32 に変換できないフォーマット", unsupported_format),
            ("timestamp の桁あふれ", overflowing),
        ];
        for (name, data) in cases {
            let (encoder, _outputs, errors) = encoder_with_collectors();
            encoder
                .configure(opus_encoder_config(48_000, 2))
                .expect("configure できること");
            encoder.encode(&data).expect("encode を積めること");
            let error = errors.recv("error のコールバック");
            assert!(
                matches!(error, Error::Encoding(_)),
                "{name} で Encoding になること: {error:?}"
            );
            assert_eq!(
                encoder.state(),
                CodecState::Closed,
                "{name} で closed になること"
            );
            assert_eq!(
                encoder.encode_queue_size(),
                0,
                "失敗した後のキューのサイズが 0 であること"
            );
            // closed になった後の flush はすぐ InvalidState で戻る
            assert!(matches!(encoder.flush(), Err(Error::InvalidState(_))));
        }
    }

    #[test]
    fn stale_failure_after_reset_does_not_close() {
        // 処理の途中で reset された古い世代の失敗では closed にならず、error のコールバックも呼ばれない。
        // timestamp が i64::MAX の 2 パケット分の AudioData は、1 パケット目を出した後、2 パケット目の timestamp の
        // 桁あふれで失敗する。1 パケット目の output のコールバックの中で reset と configure をしておく
        let events = Collector::<Result<(), Error>>::new();
        let slot: Arc<Mutex<Weak<AudioEncoder>>> = Arc::new(Mutex::new(Weak::new()));
        let weak_slot = Arc::clone(&slot);
        let event_sender = events.sender.clone();
        let errors = Collector::new();
        let error_sender = errors.sender.clone();
        let encoder = Arc::new(
            AudioEncoder::new(
                move |_chunk| {
                    let encoder = weak_slot
                        .lock()
                        .expect("テストの Mutex が poison していないこと")
                        .upgrade()
                        .expect("テストのスレッドがエンコーダーを持っていること");
                    let result = encoder
                        .reset()
                        .and_then(|()| encoder.configure(opus_encoder_config(48_000, 2)));
                    event_sender
                        .send(result)
                        .expect("テストのスレッドが受信側を持っていること");
                },
                move |error| {
                    error_sender
                        .send(error)
                        .expect("テストのスレッドが受信側を持っていること");
                },
            )
            .expect("エンコーダーを作れること"),
        );
        *slot
            .lock()
            .expect("テストの Mutex が poison していないこと") = Arc::downgrade(&encoder);
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K * 2, i64::MAX))
            .expect("encode を積めること");
        events
            .recv("1 パケット目の output")
            .expect("コールバックの中の reset と configure が成功すること");
        // flush が成功すれば、2 パケット目の失敗を処理し終えている
        encoder.flush().expect("flush が成功すること");
        assert_eq!(
            encoder.state(),
            CodecState::Configured,
            "closed にならないこと"
        );
        assert!(
            errors.drain().is_empty(),
            "error のコールバックが呼ばれないこと"
        );
        assert!(
            events.drain().is_empty(),
            "reset の後の世代では、reset 前に積んだ encode の 2 パケット目の output を出さないこと"
        );
    }
}

/// 状態遷移と、reset / close / Drop による破棄と停止
mod lifecycle {
    use super::*;

    #[test]
    fn state_transitions() {
        // unconfigured → configured → (flush) → unconfigured (reset) → configured → closed の順に遷移する
        let (encoder, _outputs, errors) = encoder_with_collectors();
        assert_eq!(encoder.state(), CodecState::Unconfigured);

        // unconfigured の encode / flush は InvalidState
        let data = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0);
        assert!(matches!(encoder.encode(&data), Err(Error::InvalidState(_))));
        assert!(matches!(encoder.flush(), Err(Error::InvalidState(_))));
        // unconfigured の reset はできる
        encoder.reset().expect("unconfigured の reset はできること");
        assert_eq!(encoder.state(), CodecState::Unconfigured);

        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        assert_eq!(encoder.state(), CodecState::Configured);
        encoder.encode(&data).expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        assert_eq!(
            encoder.state(),
            CodecState::Configured,
            "flush で state は変わらないこと"
        );

        encoder.reset().expect("reset できること");
        assert_eq!(
            encoder.state(),
            CodecState::Unconfigured,
            "reset 後は unconfigured になること"
        );
        assert!(matches!(encoder.encode(&data), Err(Error::InvalidState(_))));

        // reset 後に configure し直して使える
        encoder
            .configure(opus_encoder_config(24_000, 1))
            .expect("configure し直せること");
        encoder
            .encode(&sine_f32(24_000, 1, 480, 0))
            .expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");

        encoder.close().expect("close できること");
        assert_eq!(encoder.state(), CodecState::Closed);

        // closed のときの操作はすべて InvalidState で、state は closed のまま
        assert!(matches!(encoder.close(), Err(Error::InvalidState(_))));
        assert!(matches!(encoder.reset(), Err(Error::InvalidState(_))));
        assert!(matches!(
            encoder.configure(opus_encoder_config(48_000, 2)),
            Err(Error::InvalidState(_))
        ));
        assert!(matches!(encoder.encode(&data), Err(Error::InvalidState(_))));
        assert!(matches!(encoder.flush(), Err(Error::InvalidState(_))));
        assert_eq!(encoder.state(), CodecState::Closed);
        errors.assert_empty("error のコールバック");
    }

    #[test]
    fn reconfigure_applies_to_later_encodes() {
        // configured のまま別の設定で configure し直すと、それより前に積んだ encode は前の設定で、
        // 後に積んだ encode は新しい設定でエンコードされ、output は積んだ順に出る
        let (encoder, outputs, errors) = encoder_with_collectors();
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");
        encoder
            .configure(opus_encoder_config(24_000, 1))
            .expect("configure し直せること");
        encoder
            .encode(&sine_f32(24_000, 1, 480, 1_000_000))
            .expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        let timestamps: Vec<i64> = outputs
            .drain()
            .iter()
            .map(EncodedAudioChunk::timestamp)
            .collect();
        assert_eq!(
            timestamps,
            vec![0, 1_000_000],
            "積んだ順に output が出ること"
        );
        assert!(
            errors.drain().is_empty(),
            "設定と一致する AudioData なので error のコールバックが呼ばれないこと"
        );
    }

    #[test]
    fn dequeue_is_called_once_per_encode() {
        // dequeue のコールバックは、ワーカースレッドが encode を取り出すたびに 1 回呼ばれる。
        // 出力したパケットの数には依存しない (1 回の encode で 3 パケットを出しても 1 回)
        let (encoder, outputs, _errors) = encoder_with_collectors();
        let dequeues = Collector::new();
        let dequeue_sender = dequeues.sender.clone();
        encoder.on_dequeue(move || {
            dequeue_sender
                .send(())
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        for index in 0..4 {
            encoder
                .encode(&sine_f32(
                    48_000,
                    2,
                    FRAMES_PER_PACKET_48K * 3,
                    index * 60_000,
                ))
                .expect("encode を積めること");
        }
        encoder.flush().expect("flush が成功すること");
        assert_eq!(dequeues.drain().len(), 4, "encode の回数だけ呼ばれること");
        assert_eq!(outputs.drain().len(), 12, "3 パケットずつ出ること");
        assert_eq!(encoder.encode_queue_size(), 0);
    }

    #[test]
    fn reset_discards_pending_encodes() {
        // reset は保留中の encode を破棄し、その output を出さない。キューのサイズは 0 になり、
        // 0 にする前のサイズが 1 以上なので dequeue のコールバックが 1 回呼ばれる
        let (encoder, outputs, errors) = encoder_with_collectors();
        let (dequeues, gate) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        let data = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0);
        // 1 つ目の encode を取り出したところでワーカースレッドを止め、残りの 2 つをキューに残す
        encoder.encode(&data).expect("encode を積めること");
        dequeues.recv("1 つ目の encode の dequeue");
        encoder.encode(&data).expect("encode を積めること");
        encoder.encode(&data).expect("encode を積めること");
        assert_eq!(encoder.encode_queue_size(), 2);

        encoder.reset().expect("reset できること");
        assert_eq!(
            encoder.encode_queue_size(),
            0,
            "キューのサイズが 0 になること"
        );
        assert_eq!(encoder.state(), CodecState::Unconfigured);

        // ワーカースレッドを再開させる。取り出し済みの 1 つ目も含め、reset 前の encode の output は出ない
        gate.send(()).expect("ワーカースレッドが待っていること");
        // configure し直して flush すると、reset の処理を終えたことを確かめられる
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure し直せること");
        encoder.flush().expect("flush が成功すること");
        assert_eq!(
            dequeues.drain().len(),
            1,
            "reset で dequeue が 1 回呼ばれること"
        );
        outputs.assert_empty("reset 前の encode の output");
        errors.assert_empty("error のコールバック");
    }

    #[test]
    fn close_discards_pending_encodes() {
        // close も reset と同じく保留中の encode を破棄し、dequeue のコールバックを 1 回呼ぶ
        let (encoder, outputs, errors) = encoder_with_collectors();
        let encoder = Arc::new(encoder);
        let (dequeues, gate) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        let data = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0);
        encoder.encode(&data).expect("encode を積めること");
        dequeues.recv("1 つ目の encode の dequeue");
        encoder.encode(&data).expect("encode を積めること");

        // close はワーカースレッドの終了を待つため、止めているワーカースレッドを再開させる前に別スレッドで呼ぶ
        let closer = {
            let encoder = Arc::clone(&encoder);
            spawn_background(move || encoder.close())
        };
        // close は state を closed にしてからワーカースレッドの終了を待つ
        let deadline = Instant::now() + WAIT;
        while encoder.state() != CodecState::Closed {
            assert!(
                Instant::now() < deadline,
                "close が state を closed にすること"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            encoder.encode_queue_size(),
            0,
            "キューのサイズが 0 になること"
        );
        gate.send(()).expect("ワーカースレッドが待っていること");
        closer.wait("close").expect("close できること");

        // close はワーカースレッドの終了を待って戻るため、この時点でコールバックはすべて呼ばれ終わっている
        assert_eq!(
            dequeues.drain().len(),
            1,
            "close で dequeue が 1 回呼ばれること"
        );
        assert!(
            outputs.drain().is_empty(),
            "close 前の encode の output が出ないこと"
        );
        assert!(
            errors.drain().is_empty(),
            "error のコールバックが呼ばれないこと"
        );
    }

    #[test]
    fn reset_and_close_with_empty_queue_do_not_call_dequeue() {
        // キューが空のときの reset / close は dequeue のコールバックを呼ばない
        let (encoder, _outputs, _errors) = encoder_with_collectors();
        let dequeues = Collector::new();
        let dequeue_sender = dequeues.sender.clone();
        encoder.on_dequeue(move || {
            dequeue_sender
                .send(())
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder.reset().expect("reset できること");
        encoder.close().expect("close できること");
        // close はワーカースレッドの終了を待つため、呼ばれていればこの時点で届いている
        assert!(dequeues.drain().is_empty(), "dequeue が呼ばれないこと");
    }

    #[test]
    fn concurrent_close_and_reset_do_not_panic() {
        // 複数のスレッドから close / reset を同時に呼んでも panic せず、最後の state は closed になる。
        // close より後に呼ばれた close / reset は InvalidState を返す
        for _ in 0..20 {
            let (encoder, _outputs, _errors) = encoder_with_collectors();
            encoder
                .configure(opus_encoder_config(48_000, 2))
                .expect("configure できること");
            for index in 0..4 {
                encoder
                    .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, index * 20_000))
                    .expect("encode を積めること");
            }
            let encoder = Arc::new(encoder);
            let barrier = Arc::new(Barrier::new(8));
            let handles: Vec<_> = (0..8)
                .map(|index| {
                    let encoder = Arc::clone(&encoder);
                    let barrier = Arc::clone(&barrier);
                    thread::spawn(move || {
                        barrier.wait();
                        if index % 2 == 0 {
                            encoder.close()
                        } else {
                            encoder.reset()
                        }
                    })
                })
                .collect();
            let mut closed = 0;
            for (index, handle) in handles.into_iter().enumerate() {
                let result = handle.join().expect("スレッドが panic しないこと");
                match result {
                    Ok(()) if index % 2 == 0 => closed += 1,
                    Ok(()) | Err(Error::InvalidState(_)) => {}
                    Err(error) => panic!("想定外のエラー: {error:?}"),
                }
            }
            assert_eq!(closed, 1, "close が成功するのは 1 回だけであること");
            assert_eq!(
                encoder.state(),
                CodecState::Closed,
                "最後の state は closed になること"
            );
        }
    }

    #[test]
    fn flush_is_aborted_by_reset_or_close_from_another_thread() {
        // flush の完了待ちの最中に別スレッドから reset / close すると、待ちがすぐ解けて Aborted が返る
        for use_close in [false, true] {
            let error = retry_until_flush_waited(|delay| {
                let (encoder, outputs, _errors) = encoder_with_collectors();
                let encoder = Arc::new(encoder);
                let (dequeues, gate) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
                encoder
                    .configure(opus_encoder_config(48_000, 2))
                    .expect("configure できること");
                encoder
                    .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
                    .expect("encode を積めること");
                // ワーカースレッドを止めているため、flush は encode が終わるまで完了しない
                dequeues.recv("encode の dequeue");
                let flusher = {
                    let encoder = Arc::clone(&encoder);
                    spawn_background(move || encoder.flush())
                };
                thread::sleep(delay);
                let operator = {
                    let encoder = Arc::clone(&encoder);
                    spawn_background(move || {
                        if use_close {
                            encoder.close()
                        } else {
                            encoder.reset()
                        }
                    })
                };
                // close はワーカースレッドの終了を待つため、flush の結果を受け取ってから再開させる
                let result = flusher.wait("flush");
                gate.send(()).expect("ワーカースレッドが待っていること");
                operator
                    .wait("reset / close")
                    .expect("reset / close できること");
                drop(encoder);
                assert!(
                    outputs.drain().is_empty(),
                    "中断した encode の output が出ないこと"
                );
                result
            });
            assert!(
                matches!(error, Error::Aborted(_)),
                "close: {use_close} で Aborted になること: {error:?}"
            );
        }
    }

    #[test]
    fn drop_stops_the_worker_thread() {
        // ワーカースレッド以外で Drop すると、ワーカースレッドを止めて終了を待つ。
        // ワーカースレッドが終わるとコールバックも破棄されるため、送信側が閉じたことで終了を確かめられる
        let (encoder, outputs, errors) = encoder_with_collectors();
        let Collector {
            sender: output_sender,
            receiver: output_receiver,
        } = outputs;
        drop(output_sender);
        let Collector {
            sender: error_sender,
            receiver: error_receiver,
        } = errors;
        drop(error_sender);
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K * 50, 0))
            .expect("encode を積めること");
        drop(encoder);
        // 出ていた output を読み捨ててから、送信側 (コールバック) が破棄されていることを確かめる
        let _ = output_receiver.try_iter().count();
        assert_eq!(
            output_receiver.try_recv().map(|_| ()),
            Err(TryRecvError::Disconnected),
            "Drop の後に output のコールバックが破棄されていること"
        );
        assert_eq!(
            error_receiver.try_recv().map(|_| ()),
            Err(TryRecvError::Disconnected),
            "Drop の後に error のコールバックが破棄されていること"
        );
    }
}

/// コールバックの差し替えと、コールバックの中からの操作
mod callbacks {
    use super::*;

    #[test]
    fn callback_replacement_applies_to_later_outputs() {
        // on_output / on_dequeue / clear_on_dequeue の差し替えは、差し替えより後に積んだ encode の output / dequeue に
        // 反映される
        let (encoder, first_outputs, _errors) = encoder_with_collectors();
        let first_dequeues = Collector::new();
        let first_dequeue_sender = first_dequeues.sender.clone();
        encoder.on_dequeue(move || {
            first_dequeue_sender
                .send(())
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        let data = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0);
        encoder.encode(&data).expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        assert_eq!(first_outputs.drain().len(), 1);
        assert_eq!(first_dequeues.drain().len(), 1);

        let second_outputs = Collector::new();
        let second_output_sender = second_outputs.sender.clone();
        encoder.on_output(move |chunk| {
            second_output_sender
                .send(chunk)
                .expect("テストのスレッドが受信側を持っていること");
        });
        let second_dequeues = Collector::new();
        let second_dequeue_sender = second_dequeues.sender.clone();
        encoder.on_dequeue(move || {
            second_dequeue_sender
                .send(())
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder.encode(&data).expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        assert_eq!(
            second_outputs.drain().len(),
            1,
            "差し替え後の output に届くこと"
        );
        assert_eq!(
            second_dequeues.drain().len(),
            1,
            "差し替え後の dequeue に届くこと"
        );
        assert!(
            first_outputs.drain().is_empty(),
            "差し替え前の output に届かないこと"
        );
        assert!(
            first_dequeues.drain().is_empty(),
            "差し替え前の dequeue に届かないこと"
        );

        // dequeue のコールバックを外すと呼ばれない
        encoder.clear_on_dequeue();
        encoder.encode(&data).expect("encode を積めること");
        encoder.flush().expect("flush が成功すること");
        assert_eq!(second_outputs.drain().len(), 1);
        assert!(
            second_dequeues.drain().is_empty(),
            "外した dequeue が呼ばれないこと"
        );
    }

    #[test]
    fn callback_replacement_does_not_apply_to_queued_encodes() {
        // 差し替えより前に積んだ encode の output は、ワーカースレッドが処理中のものも、まだキューに残っているものも
        // 差し替え前のコールバックに届く。差し替えより後に積んだ encode の output だけが新しいコールバックに届く
        let (encoder, first_outputs, errors) = encoder_with_collectors();
        let (dequeues, gate_sender) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");
        // ワーカースレッドは 1 つ目の encode を取り出したところで止まっている
        dequeues.recv("1 つ目の encode の dequeue");
        // 2 つ目の encode は差し替えの時点でキューに残っている
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 1_000_000))
            .expect("encode を積めること");
        assert_eq!(encoder.encode_queue_size(), 1);
        let second_outputs = Collector::new();
        let second_output_sender = second_outputs.sender.clone();
        encoder.on_output(move |chunk| {
            second_output_sender
                .send(chunk)
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 2_000_000))
            .expect("encode を積めること");
        gate_sender
            .send(())
            .expect("ワーカースレッドが待っていること");
        encoder.flush().expect("flush が成功すること");

        let first: Vec<i64> = first_outputs
            .drain()
            .iter()
            .map(EncodedAudioChunk::timestamp)
            .collect();
        let second: Vec<i64> = second_outputs
            .drain()
            .iter()
            .map(EncodedAudioChunk::timestamp)
            .collect();
        assert_eq!(
            first,
            vec![0, 1_000_000],
            "差し替え前に積んだ encode の output は差し替え前のコールバックに届くこと"
        );
        assert_eq!(
            second,
            vec![2_000_000],
            "差し替え後に積んだ encode の output は新しいコールバックに届くこと"
        );
        errors.assert_empty("error のコールバック");
    }

    #[test]
    fn close_resumes_callback_panic() {
        // close が state を closed にしてからワーカースレッドが終わるまでの間にコールバックが panic すると、
        // close を呼んだスレッドでその panic を再開する。ここでは close が空でないキューを捨てたときの
        // dequeue のコールバックを panic させる
        let (encoder, _outputs, _errors) = encoder_with_collectors();
        let (gate_sender, gate_receiver) = mpsc::channel::<()>();
        let (dequeue_sender, dequeue_receiver) = mpsc::channel::<()>();
        let mut calls = 0;
        encoder.on_dequeue(move || {
            calls += 1;
            if calls == 1 {
                dequeue_sender
                    .send(())
                    .expect("テストのスレッドが受信側を持っていること");
                gate_receiver
                    .recv_timeout(WAIT)
                    .expect("テストのスレッドがワーカースレッドを再開させること");
            } else {
                panic!("close による dequeue で panic する");
            }
        });
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");
        dequeue_receiver
            .recv_timeout(WAIT)
            .expect("1 つ目の encode の dequeue が呼ばれること");
        // 2 つ目の encode はキューに残り、close はそれを捨てて dequeue のコールバックを呼ぶ
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 1_000_000))
            .expect("encode を積めること");
        let encoder = Arc::new(encoder);
        let closer = {
            let encoder = Arc::clone(&encoder);
            thread::spawn(move || encoder.close())
        };
        // close が state を closed にしてから、ワーカースレッドを再開させる
        let deadline = Instant::now() + WAIT;
        while encoder.state() != CodecState::Closed {
            assert!(
                Instant::now() < deadline,
                "close が state を closed にすること"
            );
            thread::sleep(Duration::from_millis(1));
        }
        gate_sender
            .send(())
            .expect("ワーカースレッドが待っていること");
        // join の結果は WAIT を上限に待つ
        let deadline = Instant::now() + WAIT;
        while !closer.is_finished() {
            assert!(Instant::now() < deadline, "close が戻ること");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            closer.join().is_err(),
            "ワーカースレッドの panic が close を呼んだスレッドで再開されること"
        );
    }

    #[test]
    fn error_callback_replacement_applies_to_later_errors() {
        // on_error の差し替えは、差し替えより後に積んだ encode の失敗の error のコールバックに反映される
        let (encoder, _outputs, first_errors) = encoder_with_collectors();
        let second_errors = Collector::new();
        let second_error_sender = second_errors.sender.clone();
        encoder.on_error(move |error| {
            second_error_sender
                .send(error)
                .expect("テストのスレッドが受信側を持っていること");
        });
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        // 設定とサンプリングレートが異なる AudioData で encode を失敗させる
        encoder
            .encode(&sine_f32(16_000, 2, 320, 0))
            .expect("encode を積めること");
        let error = second_errors.recv("差し替え後の error のコールバック");
        assert!(
            matches!(error, Error::Encoding(_)),
            "Encoding になること: {error:?}"
        );
        assert!(
            first_errors.drain().is_empty(),
            "差し替え前の error のコールバックが呼ばれないこと"
        );
    }

    #[test]
    fn operations_from_output_callback_do_not_deadlock() {
        // output のコールバックの中から encode / flush / reset / configure / close を呼んでもデッドロックしない。
        // flush は自分自身の完了を待つことになるため InvalidState を返す
        let events = Collector::<(&'static str, Result<(), Error>)>::new();
        // close を呼んだ output のチャンクの timestamp
        let close_timestamps = Collector::<i64>::new();
        let close_timestamp_sender = close_timestamps.sender.clone();
        let slot: Arc<Mutex<Weak<AudioEncoder>>> = Arc::new(Mutex::new(Weak::new()));
        let event_sender = events.sender.clone();
        let weak_slot = Arc::clone(&slot);
        let mut outputs = 0;
        let strong = Arc::new(
            AudioEncoder::new(
                move |chunk: EncodedAudioChunk| {
                    outputs += 1;
                    let encoder = weak_slot
                        .lock()
                        .expect("テストの Mutex が poison していないこと")
                        .upgrade()
                        .expect("テストのスレッドがエンコーダーを持っていること");
                    // reset の前に積む encode と後に積む encode は、timestamp で区別する
                    let before_reset = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 1_000_000);
                    let after_reset = sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 2_000_000);
                    let send = |name, result| {
                        event_sender
                            .send((name, result))
                            .expect("テストのスレッドが受信側を持っていること");
                    };
                    if outputs == 1 {
                        send("flush", encoder.flush());
                        send("encode", encoder.encode(&before_reset));
                        send("reset", encoder.reset());
                        send(
                            "configure",
                            encoder.configure(opus_encoder_config(48_000, 2)),
                        );
                        send("encode after reset", encoder.encode(&after_reset));
                    } else {
                        close_timestamp_sender
                            .send(chunk.timestamp())
                            .expect("テストのスレッドが受信側を持っていること");
                        send("close", encoder.close());
                    }
                },
                |error| panic!("error のコールバックが呼ばれてはいけない: {error}"),
            )
            .expect("エンコーダーを作れること"),
        );
        *slot
            .lock()
            .expect("テストの Mutex が poison していないこと") = Arc::downgrade(&strong);
        strong
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        strong
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");

        let (name, result) = events.recv("1 回目の output での flush");
        assert_eq!(name, "flush");
        assert!(
            matches!(result, Err(Error::InvalidState(_))),
            "コールバックの中の flush は InvalidState になること: {result:?}"
        );
        for expected in ["encode", "reset", "configure", "encode after reset"] {
            let (name, result) = events.recv(expected);
            assert_eq!(name, expected);
            result.unwrap_or_else(|error| panic!("{expected} が成功すること: {error}"));
        }
        // reset 前に積んだ encode は破棄され、reset 後に積んだ encode の output で close が呼ばれる
        let (name, result) = events.recv("2 回目の output での close");
        assert_eq!(name, "close");
        result.expect("コールバックの中の close が成功すること");
        assert_eq!(
            close_timestamps.recv("close を呼んだ output の timestamp"),
            2_000_000,
            "reset 後に積んだ encode の output で close が呼ばれること"
        );
        assert_eq!(strong.state(), CodecState::Closed);
        // ワーカースレッドで呼んだ close は join しないが、Drop で join できる
        drop(strong);
        assert!(
            events.drain().is_empty(),
            "close の後に output が出ないこと"
        );
    }

    #[test]
    fn flush_is_aborted_by_reset_or_close_from_output_callback() {
        // flush の完了待ちの最中に output のコールバックの中から reset / close すると、待ちがすぐ解けて Aborted が返る
        for use_close in [false, true] {
            let error = retry_until_flush_waited(|delay| {
                let slot: Arc<Mutex<Weak<AudioEncoder>>> = Arc::new(Mutex::new(Weak::new()));
                let weak_slot = Arc::clone(&slot);
                let encoder = Arc::new(
                    AudioEncoder::new(
                        move |_chunk| {
                            let encoder = weak_slot
                                .lock()
                                .expect("テストの Mutex が poison していないこと")
                                .upgrade()
                                .expect("テストのスレッドがエンコーダーを持っていること");
                            let result = if use_close {
                                encoder.close()
                            } else {
                                encoder.reset()
                            };
                            result.expect("コールバックの中の reset / close が成功すること");
                        },
                        |error| panic!("error のコールバックが呼ばれてはいけない: {error}"),
                    )
                    .expect("エンコーダーを作れること"),
                );
                *slot
                    .lock()
                    .expect("テストの Mutex が poison していないこと") = Arc::downgrade(&encoder);
                let (dequeues, gate) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
                encoder
                    .configure(opus_encoder_config(48_000, 2))
                    .expect("configure できること");
                encoder
                    .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
                    .expect("encode を積めること");
                dequeues.recv("encode の dequeue");
                let flusher = {
                    let encoder = Arc::clone(&encoder);
                    spawn_background(move || encoder.flush())
                };
                thread::sleep(delay);
                // ワーカースレッドを再開させると、encode の output のコールバックの中で reset / close する
                gate.send(()).expect("ワーカースレッドが待っていること");
                flusher.wait("flush")
            });
            assert!(
                matches!(error, Error::Aborted(_)),
                "close: {use_close} で Aborted になること: {error:?}"
            );
        }
    }

    #[test]
    fn drop_of_last_reference_in_callback_does_not_panic() {
        // コールバックの中で最後の参照が Drop されても panic しない。Drop はワーカースレッドを join せず、
        // ワーカースレッドはコールバックから戻った後に終わる
        let events = Collector::<&'static str>::new();
        let slot: Arc<Mutex<Weak<AudioEncoder>>> = Arc::new(Mutex::new(Weak::new()));
        let (gate_sender, gate_receiver) = mpsc::channel::<()>();
        let weak_slot = Arc::clone(&slot);
        let event_sender = events.sender.clone();
        let encoder = Arc::new(
            AudioEncoder::new(
                move |_chunk| {
                    let Some(encoder) = weak_slot
                        .lock()
                        .expect("テストの Mutex が poison していないこと")
                        .upgrade()
                    else {
                        return;
                    };
                    event_sender
                        .send("upgraded")
                        .expect("テストのスレッドが受信側を持っていること");
                    // テストのスレッドが自分の参照を捨てるまで待ってから、最後の参照を捨てる
                    gate_receiver
                        .recv_timeout(WAIT)
                        .expect("テストのスレッドがワーカースレッドを再開させること");
                    drop(encoder);
                    event_sender
                        .send("dropped")
                        .expect("テストのスレッドが受信側を持っていること");
                },
                |error| panic!("error のコールバックが呼ばれてはいけない: {error}"),
            )
            .expect("エンコーダーを作れること"),
        );
        *slot
            .lock()
            .expect("テストの Mutex が poison していないこと") = Arc::downgrade(&encoder);
        encoder
            .configure(opus_encoder_config(48_000, 2))
            .expect("configure できること");
        encoder
            .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
            .expect("encode を積めること");
        assert_eq!(events.recv("参照の取得"), "upgraded");
        drop(encoder);
        gate_sender
            .send(())
            .expect("ワーカースレッドが待っていること");
        assert_eq!(events.recv("最後の参照の Drop"), "dropped");
        // ワーカースレッドが終わるとコールバックが破棄され、送信側が閉じる
        let Collector { sender, receiver } = events;
        drop(sender);
        assert_eq!(
            receiver.recv_timeout(WAIT).map(|_| ()),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "ワーカースレッドが終わること"
        );
    }

    #[test]
    fn callback_panic_releases_waiting_flush() {
        // output のコールバックが panic してワーカースレッドが終わると、完了を待っていた flush は
        // InvalidState で戻り、state は closed になる。panic は Drop でその Drop を呼んだスレッドに伝わる
        for attempt in 0..8 {
            let encoder = Arc::new(
                AudioEncoder::new(
                    |_chunk| panic!("テストのために output のコールバックで panic する"),
                    |error| panic!("error のコールバックが呼ばれてはいけない: {error}"),
                )
                .expect("エンコーダーを作れること"),
            );
            let (dequeues, gate) = block_first_dequeue(|callback| encoder.on_dequeue(callback));
            encoder
                .configure(opus_encoder_config(48_000, 2))
                .expect("configure できること");
            encoder
                .encode(&sine_f32(48_000, 2, FRAMES_PER_PACKET_48K, 0))
                .expect("encode を積めること");
            dequeues.recv("encode の dequeue");
            let flusher = {
                let encoder = Arc::clone(&encoder);
                spawn_background(move || encoder.flush())
            };
            // flush の待ちの登録は公開 API から観測できないため、登録が panic より遅れた回は猶予を延ばしてやり直す
            thread::sleep(Duration::from_millis(10 << attempt));
            gate.send(()).expect("ワーカースレッドが待っていること");
            let result = flusher.wait("flush");
            assert_eq!(encoder.state(), CodecState::Closed, "closed になること");
            // closed になった後の close は InvalidState で、panic は伝えない
            assert!(matches!(encoder.close(), Err(Error::InvalidState(_))));
            // panic は Drop を呼んだスレッドに伝わる
            let dropper = thread::spawn(move || drop(encoder));
            assert!(
                dropper.join().is_err(),
                "ワーカースレッドの panic が Drop を呼んだスレッドに伝わること"
            );
            match result {
                Err(Error::InvalidState(message)) if message.contains("panicked") => return,
                // flush の待ちの登録が panic より遅れ、closed になった後に呼ばれた
                Err(Error::InvalidState(_)) => continue,
                other => panic!("InvalidState で戻ること: {other:?}"),
            }
        }
        panic!("flush の待ちが一度も panic の前に登録されなかった");
    }
}

#[test]
fn types_are_send_and_sync() {
    // PyO3 の frozen なクラスとして保持し、複数のスレッドから呼べるよう Send + Sync であること
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AudioEncoder>();
    assert_send_sync::<AudioEncoderConfig>();
    assert_send_sync::<OpusEncoderConfig>();
}
