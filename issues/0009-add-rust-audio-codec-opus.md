# Rust コアクレートにコーデック共通の実行基盤と Opus の AudioEncoder / AudioDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-audio-codec-opus
- Polished: {YYYY-MM-DD}
- Deps-Open: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の第 2 段階として、AudioEncoder / AudioDecoder / VideoEncoder / VideoDecoder が共通で使う実行基盤 (状態遷移、処理キュー、ワーカースレッド、コールバック) を Rust コアクレートに実装し、その上に Opus の AudioEncoder / AudioDecoder を shiguredo_opus で実装する。

C++ 実装ではこの基盤部分で GIL と std::thread に起因する不具合が繰り返し見つかっている (0003 / 0004 / 0006 / 0007)。また VideoDecoder の reset が WebCodecs 仕様どおりに state を unconfigured に戻していない (0005)。Rust 実装ではこれらを設計段階で防ぐ。

## 現状

- `src/bindings/audio_encoder.cpp` / `audio_decoder.cpp`
  - `start_worker` で std::thread を起動し、`worker_loop` がキューを処理する
  - `handle_output` で GIL を取得して output / error / dequeue のコールバックを呼ぶ
  - `encode_queue_size` / `decode_queue_size`、`on_dequeue`、`is_config_supported` を持つ
- `src/bindings/audio_encoder_opus.cpp`
  - `init_opus_encoder` で application / bitrate / complexity (9 を明示) / signal / packetlossperc / useinbandfec / usedtx を設定し、VBR は常に有効にする
  - 対応サンプルレートは 8000 / 12000 / 16000 / 24000 / 48000 Hz
  - `encode_frame_opus` は入力を 20ms 単位に分割し、encode 呼び出しごとに端数をゼロ詰めしてエンコードする
- `src/bindings/audio_decoder_opus.cpp` は `opus_decode_float` で最大 120ms (5760 サンプル) を F32 で出力する
- 関連する Python テスト
  - tests/test_opus.py / test_opus_encode_decode.py / test_opus_encoder_config.py / test_opus_error_handling.py
  - tests/test_opus_float32_padding.py / test_opus_last_frame.py / test_opus_timestamp.py
  - tests/test_audio_on_dequeue.py / test_audio_duration.py / test_parallel_audio.py
  - tests/test_audio_encoder_close_reset_deadlock.py / test_audio_decoder_close_reset_deadlock.py

shiguredo_opus (2026.4.0) で現行と同等の設定ができる。

| C++ (libopus) | shiguredo_opus |
|---|---|
| `opus_encoder_create` の application | `EncoderConfig` の `application` (`Application`) |
| `OPUS_SET_BITRATE` / `OPUS_SET_COMPLEXITY` / `OPUS_SET_SIGNAL` | `bitrate` / `complexity` / `signal` |
| `OPUS_SET_PACKET_LOSS_PERC` / `OPUS_SET_INBAND_FEC` / `OPUS_SET_DTX` / `OPUS_SET_VBR` | `packet_loss_perc` / `inband_fec` (`InbandFec`) / `dtx` / `vbr` |
| `opus_encode_float` | `Encoder::encode_f32` |
| `opus_decode_float` | `Decoder::decode_f32` |

## 設計方針

### 実行基盤

- コーデックのインスタンスはワーカースレッドが所有する
  - shiguredo の各コーデッククレートの Encoder / Decoder は `Send` だが `Sync` ではないため、スレッド間で共有せずワーカースレッドに閉じ込める
  - API 側からワーカースレッドへは `std::sync::mpsc` で configure / encode / decode / flush / reset / close を送る (shiguredo-rust の「Mutex より先にチャネルを検討する」方針)
- state とキューのサイズは、任意のスレッドから読めるようにアトミック型で持つ
- output / error / dequeue のコールバックは `Box<dyn FnMut(...) + Send>` のクロージャで受け取り、ワーカースレッドから呼ぶ
  - 0018 の PyO3 層ではクロージャの中で GIL を取得して Python の callable を呼ぶ
  - コールバックを呼ぶ間は内部のロックを保持しない。コールバックの中から encode / flush / reset / close を呼んでもデッドロックしないようにする
- flush はワーカースレッドからの完了通知を待つ
- reset / close は保留中の flush を中断させる (WebCodecs 仕様の Reset / Close アルゴリズムで、保留中の flush の promise を reject する動作に相当)
- reset / close / Drop を複数のスレッドから同時に呼んでも、ワーカースレッドの停止と join は 1 回だけ行う
- reset 後の state は unconfigured にする (WebCodecs 仕様の Reset AudioEncoder / Reset AudioDecoder アルゴリズム)
- AudioEncoder / AudioDecoder / VideoEncoder / VideoDecoder の 4 クラスで共通に使える形にする。トレイトは作らない

### Opus

- `shiguredo_opus = "2026.4"` に依存する。DRED は使わないため `default-features = false` とする
- 現行の設定と端数処理を維持する
  - shiguredo_opus は `complexity` を指定しないと libopus の既定値になるため、9 を明示する
  - `Encoder::encode_f32` は入力長が 1 フレーム分と一致している必要があるため、20ms 単位の分割と端数のゼロ詰めはコアクレート側で行う

## 完了条件

- 以下の振る舞いを Rust のテストで検証し、`cargo test` が CI で通る
  - Opus のエンコードとデコードのラウンドトリップ
  - 20ms 単位の分割と端数のゼロ詰め、timestamp / duration の引き継ぎ (tests/test_opus_*.py と同じ観点)
  - configure / flush / reset / close による状態遷移と、reset 後の state が unconfigured であること
  - コールバックの中から encode / close を呼んでもデッドロックしないこと
  - 複数のスレッドから close / reset を同時に呼んでも安全であること
  - flush の完了待ちの最中に別スレッドから reset / close すると待ちが解けること
  - Drop でワーカースレッドが停止すること
- 既存の Python テストが引き続きすべて通る
