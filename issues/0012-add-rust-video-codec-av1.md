# Rust コアクレートに AV1 (libaom エンコーダー / dav1d デコーダー) を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-video-codec-av1
- Polished: {YYYY-MM-DD}
- Deps-Open: 0011

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、AV1 のエンコードを shiguredo_aom、デコードを shiguredo_dav1d で Rust コアクレートに実装する。

## 現状

- `src/bindings/video_encoder_aom.cpp`
  - bitrateMode が quantizer のときは `rc_end_usage` を `AOM_Q` にする
  - 初期化時に `aom_codec_control` で 40 個の制御を設定する
  - quantizer の指定は、フレームごとに `AV1E_SET_QUANTIZER_ONE_PASS` で設定する
  - scalabilityMode (L1T2 / L1T3) では `AV1E_SET_SVC_PARAMS` を設定し、フレームごとに `AV1E_SET_SVC_LAYER_ID` でレイヤを指定する
  - temporalLayerId は VP9 と同じく `svc_frame_index_` から周期で計算している
- `src/bindings/video_decoder_dav1d.cpp` は dav1d で I420 にデコードする
- 関連する Python テスト: tests/test_av1.py / test_av1_svc.py と、0011 に挙げた VideoEncoder / VideoDecoder 共通のテスト

### shiguredo_dav1d

`DecoderConfig` の `n_threads` / `max_frame_delay` / `operating_point` / `all_layers` で現行と同じ設定ができ、クレート側への追加は不要。

### shiguredo_aom に足りないもの

バージョンは 2026.3.0。

| 現行の機能 | shiguredo_aom の状況 |
|---|---|
| `AV1E_SET_SVC_PARAMS` / フレームごとの `AV1E_SET_SVC_LAYER_ID` | ない。aom-rs の issues/pending/0013-enh-add-svc-runtime-control.md で保留中 |
| フレームごとの `AV1E_SET_QUANTIZER_ONE_PASS` | `EncodeOptions` / `ReconfigureParams` にない |
| 初期化時の制御 40 個 | 29 個はある。`AUTO_TILES` / `DISABLE_TRELLIS_QUANT` / `ENABLE_DIST_WTD_COMP` / `ENABLE_DIFF_WTD_COMP` / `ENABLE_INTERINTRA_COMP` / `ENABLE_INTERINTRA_WEDGE` / `ENABLE_INTRA_EDGE_FILTER` / `ENABLE_MASKED_COMP` / `ENABLE_QM` / `ENABLE_SMOOTH_INTERINTRA` / `ENABLE_TX64` の 11 個がない |
| flush 後も encode を続ける | `Encoder::finish` の後の encode は "encoder already finished" で失敗する |

## 設計方針

- 着手前に、上記の機能追加を aom-rs で行い、リリースしておく
  - aom-rs の pending の 0013 は、SVC の設計判断を進めて open に戻す必要がある
- flush 後に encode を続ける場合は、Encoder を作り直すか、aom-rs に finish 後も使い続けられる API を追加するかを aom-rs 側の対応と合わせて決める
- temporalLayerId の計算とフレームの受け渡しは 0011 の VP9 と同じ方式にする
- 0011 と同じく、encode に渡されたフレームは visible_rect の領域を切り出してから configure の width / height に合わせる (0008 の `scale_to_i420` を使う)
- 0011 と同じく、configure の width / height にコーデックが扱える上限を設け、超える設定は `is_config_supported` で supported を false にし、configure をエラーにする

## 完了条件

- 以下の振る舞いを Rust のテストで検証し、`cargo test` が macOS / Ubuntu / Windows の CI で通る
  - AV1 のエンコードとデコードのラウンドトリップ
  - bitrateMode (constant / variable / quantizer) とフレームごとの quantizer
  - key_frame の強制
  - L1T2 / L1T3 で temporalLayerId が周期どおりに出力されること (tests/test_av1_svc.py と同じ観点)
  - flush 後も encode を続けられること
  - configure の width / height の上限を超える設定のエラー
