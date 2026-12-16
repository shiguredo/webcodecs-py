# Rust コアクレートに AAC (Apple Audio Toolbox) の AudioEncoder / AudioDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-audio-codec-aac
- Polished: {YYYY-MM-DD}
- Deps-Open: 0009

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、macOS の AAC エンコード / デコードを shiguredo_audio_toolbox を使って Rust コアクレートに実装する。

## 現状

- `src/bindings/audio_encoder_apple_audio_toolbox.cpp` (macOS のみ)
  - F32 のインターリーブ PCM を入力に AAC-LC へエンコードする
  - `kAudioConverterEncodeBitRate` でビットレートを設定するが、設定に失敗しても無視して続行する
  - flush 後は AudioConverter を作り直す
- `src/bindings/audio_decoder_apple_audio_toolbox.cpp` (macOS のみ)
  - F32 で出力し、出力チャンネル数は configure のチャンネル数に合わせる
- エンコード時に decoderConfig (description) を出力しておらず、デコード時も description を使っていない
- 関連する Python テスト: tests/test_apple_audio_toolbox.py

### shiguredo_audio_toolbox に足りないもの

Cargo.toml のバージョンは 2026.2.0-canary.2 (安定版は 2026.1.0)。現行と同等にするには以下がクレート側に必要になる。

| 現行の機能 | shiguredo_audio_toolbox の状況 |
|---|---|
| F32 入力でのエンコード | `Encoder::encode` は `&[i16]` のみ受け付ける |
| 入力に合わせたチャンネル数での F32 出力 | `Decoder` の出力はステレオ (2ch) の 16bit 固定 |

未修正のバグ issue も影響する。

| audio-toolbox-rs の issue | 影響 |
|---|---|
| 0041-bug-encoder-callback-buffer-capacity | 入力コールバックが変換器バッファの容量を検査しない |
| 0042-bug-encoder-encode-after-finish | `Encoder::finish` 後の encode が入力を黙って捨てる。flush 後に encode を続ける経路に関わる |
| 0051-bug-encoder-partial-output-no-more-input | 終端時の部分出力を捨てる。flush で最後のフレームが失われる |
| 0052-bug-decoder-zero-packet-request | 0 パケット要求時にもデータを設定する |

## 設計方針

- 着手前に、上記の機能追加とバグ修正を audio-toolbox-rs で行い、安定版としてリリースしておく
- 依存は macOS ターゲット限定で追加する (`[target.'cfg(target_os = "macos")'.dependencies]`)
- AudioEncoder / AudioDecoder の実行基盤は 0009 のものを使う
- flush 後に encode を続ける場合は、現行と同じく Encoder を作り直す
- ビットレートの設定に失敗した場合は、現行のように無視せずエラーにする。非対応のビットレートは `is_config_supported` で supported を false にする

## 完了条件

- macOS の CI で以下を Rust のテストで検証し、`cargo test` が通る
  - モノラル / ステレオの F32 入力で AAC のエンコードとデコードのラウンドトリップができ、デコード結果のチャンネル数が入力と一致する
  - flush で最後のフレームまで出力され、flush 後も encode を続けられる (tests/test_apple_audio_toolbox.py と同じ観点)
- 既存の Python テストが引き続きすべて通る
