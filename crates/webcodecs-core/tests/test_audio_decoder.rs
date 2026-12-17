//! audio_decoder の単体テスト
//!
//! 設定の検査、状態遷移、不正なパケットによる失敗と flush の待ちの扱いを、Opus の AudioDecoder で検証する。
//! エンコードとのラウンドトリップは pbt/tests/prop_audio_encoder.rs で検証する。
//! reset / close による破棄やコールバックの中からの操作は、AudioEncoder と共通の実行基盤の振る舞いで、
//! tests/test_audio_encoder.rs で検証する。

#[path = "helpers/audio.rs"]
mod helpers;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use helpers::{Collector, block_first_dequeue, retry_until_flush_waited, spawn_background};
use webcodecs_core::audio_data::{AudioData, AudioSampleFormat};
use webcodecs_core::audio_decoder::{AudioDecoder, AudioDecoderConfig};
use webcodecs_core::encoded_audio_chunk::{
    EncodedAudioChunk, EncodedAudioChunkInit, EncodedAudioChunkType,
};
use webcodecs_core::error::Error;
use webcodecs_core::types::CodecState;

/// libopus が不正なパケット (OPUS_INVALID_PACKET) として扱うチャンク
///
/// TOC バイト 0xFF は 1 パケットに任意個のフレームを持つ code 3 で、続くフレーム数のバイトがないため不正になる。
fn invalid_chunk() -> EncodedAudioChunk {
    EncodedAudioChunk::new(EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Key,
        timestamp: 0,
        duration: 20_000,
        data: vec![0xFF],
    })
}

/// 48kHz ステレオの 20ms の Opus のパケット
///
/// TOC バイト 0xFC は CELT のフルバンド 20ms、ステレオ、1 フレームを表す。続く 0xFF 0xFF はフレームのデータで、
/// libopus は 48kHz では 960 フレームに復号する。
fn packet_chunk(timestamp: i64) -> EncodedAudioChunk {
    EncodedAudioChunk::new(EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Key,
        timestamp,
        duration: 20_000,
        data: vec![0xFC, 0xFF, 0xFF],
    })
}

/// Opus の AudioDecoderConfig を返す
fn opus_decoder_config(sample_rate: u32, number_of_channels: u32) -> AudioDecoderConfig {
    AudioDecoderConfig {
        codec: "opus".to_owned(),
        sample_rate,
        number_of_channels,
        description: None,
    }
}

/// output と error をチャネルに送るデコーダーを作る
fn decoder_with_collectors() -> (AudioDecoder, Collector<AudioData>, Collector<Error>) {
    let outputs = Collector::new();
    let errors = Collector::new();
    let output_sender = outputs.sender.clone();
    let error_sender = errors.sender.clone();
    let decoder = AudioDecoder::new(
        move |data| {
            output_sender
                .send(data)
                .expect("テストのスレッドが受信側を持っていること");
        },
        move |error| {
            error_sender
                .send(error)
                .expect("テストのスレッドが受信側を持っていること");
        },
    )
    .expect("デコーダーを作れること");
    (decoder, outputs, errors)
}

#[test]
fn is_config_supported_opus() {
    // Opus はサンプリングレート 5 種とチャンネル数 1 から 2 に対応する
    for sample_rate in [8_000, 12_000, 16_000, 24_000, 48_000] {
        for number_of_channels in [1, 2] {
            let config = opus_decoder_config(sample_rate, number_of_channels);
            let support = AudioDecoder::is_config_supported(&config).expect("有効な設定であること");
            assert!(
                support.supported,
                "{sample_rate} Hz / {number_of_channels} ch に対応すること"
            );
            assert_eq!(support.config, config, "判定した設定の複製を返すこと");
        }
    }
    let unsupported = [
        (
            "サンプリングレート 44100 Hz",
            opus_decoder_config(44_100, 2),
        ),
        ("チャンネル数 3", opus_decoder_config(48_000, 3)),
        (
            "対応していない codec",
            AudioDecoderConfig {
                codec: "mp3".to_owned(),
                ..opus_decoder_config(48_000, 2)
            },
        ),
    ];
    for (name, config) in unsupported {
        let support = AudioDecoder::is_config_supported(&config).expect("有効な設定であること");
        assert!(!support.supported, "{name} には対応しないこと");
    }
}

#[test]
fn invalid_config_is_invalid_argument() {
    // codec が空 (前後の ASCII 空白を除いて空) の設定と、sample_rate / number_of_channels が 0 の設定は
    // 不正な設定で InvalidArgument になり、対応していない設定の NotSupported と区別される。
    // どちらも configure は state を変えない
    let (decoder, _outputs, _errors) = decoder_with_collectors();
    let invalid = [
        (
            "空の codec",
            AudioDecoderConfig {
                codec: String::new(),
                ..opus_decoder_config(48_000, 2)
            },
        ),
        (
            "空白だけの codec",
            AudioDecoderConfig {
                codec: " \t\n".to_owned(),
                ..opus_decoder_config(48_000, 2)
            },
        ),
        ("サンプリングレート 0 Hz", opus_decoder_config(0, 2)),
        ("チャンネル数 0", opus_decoder_config(48_000, 0)),
    ];
    for (name, config) in invalid {
        assert!(
            matches!(
                AudioDecoder::is_config_supported(&config),
                Err(Error::InvalidArgument(_))
            ),
            "{name} の is_config_supported は InvalidArgument になること"
        );
        assert!(
            matches!(decoder.configure(config), Err(Error::InvalidArgument(_))),
            "{name} の configure は InvalidArgument になること"
        );
    }
    let error = decoder
        .configure(AudioDecoderConfig {
            codec: "mp3".to_owned(),
            ..opus_decoder_config(48_000, 2)
        })
        .expect_err("対応していない codec は失敗すること");
    assert!(
        matches!(&error, Error::NotSupported(message) if message == "Unsupported codec: mp3"),
        "対応していない codec は NotSupported になること: {error:?}"
    );
    let error = decoder
        .configure(opus_decoder_config(44_100, 2))
        .expect_err("44100 Hz は対応しないこと");
    assert!(
        matches!(&error, Error::NotSupported(message) if message.contains("NotSupportedError")),
        "対応しないサンプリングレートは NotSupported になること: {error:?}"
    );
    assert_eq!(
        decoder.state(),
        CodecState::Unconfigured,
        "state が変わらないこと"
    );
}

#[test]
fn state_transitions() {
    // unconfigured → configured → unconfigured (reset) → configured → closed の順に遷移し、
    // closed のときの操作はすべて InvalidState になる
    let (decoder, outputs, errors) = decoder_with_collectors();
    assert!(matches!(
        decoder.decode(&packet_chunk(0)),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(decoder.flush(), Err(Error::InvalidState(_))));

    decoder
        .configure(opus_decoder_config(48_000, 2))
        .expect("configure できること");
    assert_eq!(decoder.state(), CodecState::Configured);
    decoder
        .decode(&packet_chunk(1_000))
        .expect("decode を積めること");
    decoder.flush().expect("flush が成功すること");
    let data = outputs.recv("デコードした AudioData");
    // AudioData はチャンクの timestamp を持つ F32 で、20ms (960 フレーム) になる
    assert_eq!(data.format(), AudioSampleFormat::F32);
    assert_eq!(data.sample_rate(), 48_000);
    assert_eq!(data.number_of_channels(), 2);
    assert_eq!(data.number_of_frames(), 960);
    assert_eq!(data.timestamp(), 1_000);

    decoder.reset().expect("reset できること");
    assert_eq!(
        decoder.state(),
        CodecState::Unconfigured,
        "reset 後は unconfigured になること"
    );
    assert!(matches!(
        decoder.decode(&packet_chunk(0)),
        Err(Error::InvalidState(_))
    ));
    decoder
        .configure(opus_decoder_config(24_000, 1))
        .expect("configure し直せること");
    decoder.close().expect("close できること");
    assert_eq!(decoder.state(), CodecState::Closed);
    assert!(matches!(decoder.close(), Err(Error::InvalidState(_))));
    assert!(matches!(decoder.reset(), Err(Error::InvalidState(_))));
    assert!(matches!(
        decoder.configure(opus_decoder_config(48_000, 2)),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        decoder.decode(&packet_chunk(0)),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(decoder.flush(), Err(Error::InvalidState(_))));
    assert_eq!(decoder.state(), CodecState::Closed);
    assert!(
        errors.drain().is_empty(),
        "error のコールバックが呼ばれないこと"
    );
}

#[test]
fn invalid_packet_closes_the_decoder() {
    // 不正なパケットの decode で error のコールバックが Encoding で呼ばれ、closed になる。
    // 保留中の decode は破棄され、0 にする前のキューのサイズが 1 以上なので dequeue のコールバックが 1 回呼ばれる。
    // closed になった後に呼んだ flush はすぐ InvalidState で戻る
    let (decoder, outputs, errors) = decoder_with_collectors();
    let (dequeues, gate_sender) = block_first_dequeue(|callback| decoder.on_dequeue(callback));
    decoder
        .configure(opus_decoder_config(48_000, 2))
        .expect("configure できること");
    decoder
        .decode(&invalid_chunk())
        .expect("decode を積めること");
    dequeues.recv("不正なパケットの dequeue");
    // 不正なパケットの後ろに正しいパケットを残しておく
    decoder
        .decode(&packet_chunk(0))
        .expect("decode を積めること");
    assert_eq!(decoder.decode_queue_size(), 1);
    gate_sender
        .send(())
        .expect("ワーカースレッドが待っていること");

    let error = errors.recv("error のコールバック");
    assert!(
        matches!(&error, Error::Encoding(message) if message.contains("Opus decoding failed")),
        "Encoding になること: {error:?}"
    );
    assert_eq!(decoder.state(), CodecState::Closed);
    assert_eq!(
        decoder.decode_queue_size(),
        0,
        "キューのサイズが 0 になること"
    );
    dequeues.recv("破棄による dequeue");
    assert!(matches!(decoder.flush(), Err(Error::InvalidState(_))));
    outputs.assert_empty("破棄した decode の output");
    dequeues.assert_empty("2 回目の破棄による dequeue");
}

#[test]
fn flush_waiting_for_invalid_packet_fails() {
    // ワーカースレッドが不正なパケットを処理する前から待っていた flush は、デコードの失敗で closed になると
    // error のコールバックが戻った後に、そのコールバックに渡したものと同じ種類で同じメッセージのエラーで戻る
    let mut callback_error = None;
    let error = retry_until_flush_waited(|delay| {
        // error のコールバックは、値を送る前に止まる。flush の待ちをコールバックより先に解く実装なら、flush は
        // コールバックが値を送る前に戻る。
        // 受信側はデコーダーより先に宣言し、後に捨てる。flush が待たずに戻ってやり直す回では、コールバックが
        // 止まっている間にこのクロージャを抜け、デコーダーの Drop がワーカースレッドを join する。受信側を先に
        // 捨てると、その後にコールバックが送れずに panic する
        let errors = Collector::new();
        let error_sender = errors.sender.clone();
        let (decoder, _outputs, _errors) = decoder_with_collectors();
        let decoder = Arc::new(decoder);
        decoder.on_error(move |error| {
            thread::sleep(Duration::from_millis(100));
            error_sender
                .send(error)
                .expect("テストのスレッドが受信側を持っていること");
        });
        let (dequeues, gate_sender) = block_first_dequeue(|callback| decoder.on_dequeue(callback));
        decoder
            .configure(opus_decoder_config(48_000, 2))
            .expect("configure できること");
        decoder
            .decode(&invalid_chunk())
            .expect("decode を積めること");
        dequeues.recv("不正なパケットの dequeue");
        let flusher = {
            let decoder = Arc::clone(&decoder);
            spawn_background(move || decoder.flush())
        };
        thread::sleep(delay);
        gate_sender
            .send(())
            .expect("ワーカースレッドが待っていること");
        let result = flusher.wait("flush");
        // flush の待ちの登録が失敗より遅れた回は、flush が待たずに InvalidState で戻り、error のコールバックが
        // まだ呼ばれていないことがある。この回はやり直すため、ここでは確かめない
        if matches!(result, Err(Error::InvalidState(_))) {
            return result;
        }
        // 待っていた flush は error のコールバックが戻った後に戻るため、この時点で値が届いている
        let mut received = errors.drain();
        assert_eq!(
            received.len(),
            1,
            "flush が戻った時点で error のコールバックが 1 回呼ばれていること"
        );
        callback_error = received.pop();
        result
    });
    assert!(
        matches!(&error, Error::Encoding(message) if message.contains("Opus decoding failed")),
        "Encoding で戻ること: {error:?}"
    );
    match callback_error {
        Some(Error::Encoding(message)) => assert_eq!(
            error.to_string(),
            message,
            "flush と error のコールバックが同じメッセージを受け取ること"
        ),
        other => panic!("error のコールバックが Encoding で呼ばれること: {other:?}"),
    }
}

#[test]
fn empty_chunk_closes_the_decoder() {
    // 長さ 0 のチャンクは libopus がパケットとして受け付けないため、error のコールバックが Encoding で呼ばれ、
    // closed になる (パケットの損失として補間した音声は出さない)
    let (decoder, outputs, errors) = decoder_with_collectors();
    decoder
        .configure(opus_decoder_config(48_000, 2))
        .expect("configure できること");
    let empty = EncodedAudioChunk::new(EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Key,
        timestamp: 0,
        duration: 20_000,
        data: Vec::new(),
    });
    decoder.decode(&empty).expect("decode を積めること");
    let error = errors.recv("error のコールバック");
    assert!(
        matches!(&error, Error::Encoding(message) if message.contains("Opus decoding failed")),
        "Encoding になること: {error:?}"
    );
    assert_eq!(decoder.state(), CodecState::Closed);
    outputs.assert_empty("長さ 0 のチャンクの output");
}

#[test]
fn types_are_send_and_sync() {
    // PyO3 の frozen なクラスとして保持し、複数のスレッドから呼べるよう Send + Sync であること
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AudioDecoder>();
    assert_send_sync::<AudioDecoderConfig>();
}
