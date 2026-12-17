# Rust コアクレートに VideoEncoder / VideoDecoder の基盤と VP8 / VP9 を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-video-codec-vpx
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0009

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、0009 の実行基盤の上に VideoEncoder / VideoDecoder を作り、VP8 / VP9 を shiguredo_libvpx で実装する。

shiguredo_libvpx は Windows (MSVC) に対応しているため、移行後は現行では提供できていない Windows の VP8 / VP9 も提供できる。

## 現状

### VideoEncoder / VideoDecoder 共通

- `src/bindings/video_encoder.cpp` / `video_decoder.cpp` が状態遷移、処理キュー、ワーカースレッド、`on_dequeue`、`is_config_supported` を持つ
- encode に渡されたフレームの解像度が configure と異なる場合は、`video_scaler.cpp` の `scale_to_i420` で変換とスケーリングを行う
- encode のオプションでコーデックごとに `key_frame` と `quantizer` を指定できる
- 出力の `EncodedVideoChunkMetadata` に decoderConfig と svc (temporalLayerId) を載せる
  - temporalLayerId はエンコーダーから取得せず、`svc_frame_index_` から L1T2 なら 0, 1、L1T3 なら 0, 2, 1, 2 の周期で計算している

### VP8 / VP9

- `src/bindings/video_encoder_vpx.cpp` の `init_vpx_encoder` / `encode_frame_vpx`
  - bitrateMode に応じて `rc_end_usage` を `VPX_CBR` / `VPX_VBR` / `VPX_Q` にする
  - `rc_undershoot_pct` / `rc_overshoot_pct` / `rc_buf_sz` / `rc_buf_initial_sz` / `rc_buf_optimal_sz` を設定する
  - latencyMode に応じて `g_lag_in_frames` を 0 または 25 にする
  - VP9 は codec 文字列から `g_profile` (0 から 3) と `g_bit_depth` を設定する
  - `VP8E_SET_CPUUSED` / `VP9E_SET_ROW_MT` / `VP9E_SET_AQ_MODE` を設定し、VP8 / VP9 の両方に `VP8E_SET_STATIC_THRESHOLD` / `VP8E_SET_MAX_INTRA_BITRATE_PCT` を設定する
  - VP9 の scalabilityMode (L1T2 / L1T3) で `ts_number_layers` / `ts_periodicity` などを設定し、`VP9E_SET_SVC` を有効にして、フレームごとに `VP9E_SET_SVC_LAYER_ID` でレイヤを指定する
  - quantizer の指定は、フレームごとに `VP8E_SET_CQ_LEVEL` で設定する
- `src/bindings/video_decoder_vpx.cpp` は VP8 / VP9 を I420 にデコードする
- 関連する Python テスト
  - tests/test_vpx.py / test_vp9_svc.py / test_bitrate_mode.py / test_encoder_scaling.py
  - tests/test_video_encoder_config.py / test_video_encoder_keyframe.py / test_video_on_dequeue.py / test_parallel_video.py
  - tests/test_video_encode_decode_quality.py / test_compression_verification.py
  - tests/test_video_encoder_close_reset_deadlock.py / test_video_decoder_close_reset_deadlock.py
  - tests/test_vpx.py の `test_vp9_different_profiles` は vp09.01 / vp09.02 / vp09.03 の configure が成功することを要求している

### shiguredo_libvpx に足りないもの

Cargo.toml のバージョンは 2026.2.0-canary.3 (安定版は 2026.1.0)。デコーダーは `Decoder` と `DecodedFrame` で現行と同等にできるが、エンコーダーには以下が足りない。

| 現行の機能 | shiguredo_libvpx の状況 |
|---|---|
| VP9 の temporal SVC (`ts_*`、`VP9E_SET_SVC`、`VP9E_SET_SVC_LAYER_ID`) | 設定も API もない。FFI の `sys` モジュールは非公開なので利用側から直接呼ぶこともできない |
| `VPX_Q` | `RateControlMode` は `Vbr` / `Cbr` / `Cq` のみ |
| フレームごとの `VP8E_SET_CQ_LEVEL` | `EncodeOptions` は `force_keyframe` のみ |
| `rc_undershoot_pct` / `rc_overshoot_pct` / `rc_buf_*` | 設定項目がない |
| VP9 での `STATIC_THRESHOLD` / `MAX_INTRA_BITRATE_PCT` | `Vp8Config` にしかない |
| VP9 の Profile 1 / 2 / 3 と bit depth | `Vp9Profile` は `Profile0` / `Profile2` のみで、bit depth を指定できない |

libvpx-rs の未修正の issue も影響する。

- 0007-bug-vp9-profile2-init-fails: Profile 2 で初期化に失敗する
- 0022-add-vp9-profile2-high-bitdepth: Profile 2 の high bitdepth 対応
- 0009-bug-encoder-next-frame-replay: `next_frame` が同じパケットを再び返す
- 0010-bug-encoder-finish-deadline: `finish` の deadline が固定されている

Windows (MSVC) への対応は 2026.2.0-canary.3 からなので、それ以降の安定版が必要になる。

## 設計方針

- 着手前に、上記の機能追加と修正を libvpx-rs で行い、安定版としてリリースしておく
- VideoEncoder / VideoDecoder は 0009 の実行基盤を使う
  - 0009 の実行基盤に移ることで、VideoEncoder / VideoDecoder の振る舞いも現行の C++ から変わる。現行の C++ は音声と異なり、encode / decode の失敗で error のコールバックを呼んで処理を続け、VideoDecoder は closed のときの reset をすでにエラーにしている
  - 変わる振る舞いを現行の C++ (`src/bindings/video_encoder.cpp` / `video_decoder.cpp`) と比べて整理し、`[CHANGE]` / `[FIX]` の種別を付けて 0018 の「0009 から引き継ぐ作業」に追記する。本 issue で加える空の codec 文字列の TypeError と、width / height の上限による拒否も含める。現行の C++ は、空の codec では `is_config_supported` が supported を false にして返し、configure が `Invalid codec string` の ValueError になる。VideoEncoder の `is_config_supported` は width / height を判定に使わないため、上限を超えても supported を false にしない
- VideoDecoder の decode は、W3C WebCodecs の [[key chunk required]] に従い、configure / flush の直後に type が key でないチャンクを DataError にする。0009 の実行基盤とコアクレートの `Error` はこの手順を持たない (0009 の AudioDecoder は Opus のチャンクが常に key なので持たない)。decode の検査と configure / flush での設定を同じロックで直列化するため、実行基盤の共有状態にこの値を足し、`Error` に DataError 相当の variant を足す
- 0009 の実行基盤は、ワーカースレッドで起きた `Error::NotSupported` 以外のエラーを `Error::Encoding` にそろえて error のコールバックと flush に渡す。`scale_to_i420` が返す `InvalidArgument` / `NotSupported` / `Libyuv` を encode の失敗として扱うかを決める
- encode に渡されたフレームは、0008 の `scale_to_i420` で visible_rect の領域を切り出してから configure の width / height に合わせる
  - configure と比べるのは coded サイズではなく visible_rect の寸法とする。W3C WebCodecs の VideoEncoderConfig の width / height は、visible の寸法が異なるフレームのスケーリングを求めている。0008 の「振る舞いの基準」も、すべてのエンコーダーが visible_rect の領域を切り出すとしている
  - 0012 / 0014 / 0015 / 0016 のエンコーダーも同じ扱いにする
- configure の width / height に、コーデックが扱える上限を設ける。上限を超える設定は `is_config_supported` で supported を false にし、configure をエラーにする。0008 の `scale_to_i420` / `scale_to_nv12` が 32768 で制限するのはスケーリングの元 (visible_rect) の寸法だけで、出力の寸法はプレーンの終端が `u32::MAX` を超える場合しか拒否しないため、configure の寸法によっては 1 フレームで約 4 GiB を確保する
- codec が前後の ASCII 空白を除くと空になる設定は、W3C WebCodecs の「valid VideoEncoderConfig」/「valid VideoDecoderConfig」に従って不正な設定 (TypeError 相当の `Error::InvalidArgument`) にする。0008 の `parse_codec_string` は空の文字列を `Error::NotSupported` にするため、パースの前に確かめる
- temporalLayerId は現行と同じく webcodecs-py 側で周期から計算し、フレームごとのレイヤ指定だけを shiguredo_libvpx に渡す
- flush では、lag_in_frames が 0 でない場合も含めて、エンコーダー内に残ったフレームをすべて出力する
- `EncodedFrame` / `DecodedFrame` は借用なので、ワーカースレッド内でコピーしてからコールバックに渡す

## 完了条件

- 以下の振る舞いを Rust のテストで検証し、`cargo test` が macOS / Ubuntu / Windows の CI で通る
  - VP8 / VP9 のエンコードとデコードのラウンドトリップ
  - bitrateMode (constant / variable / quantizer) とフレームごとの quantizer
  - key_frame の強制
  - VP9 の L1T2 / L1T3 で temporalLayerId が周期どおりに出力されること (tests/test_vp9_svc.py と同じ観点)
  - VP9 の Profile 0 から 3 の configure
  - configure と異なる解像度のフレームを encode したときのスケーリング
  - visible_rect が coded サイズより小さいフレームを encode したときに、visible_rect の領域が符号化されること
  - 空の codec 文字列の設定と、上限を超える width / height の設定のエラー
  - flush で全フレームが出力されること
- 0009 の実行基盤に移ることで変わる VideoEncoder / VideoDecoder の振る舞いと、空の codec 文字列と width / height の上限による拒否を、0018 の「0009 から引き継ぐ作業」に種別付きで追記している
