# Rust コアクレートに Apple Video Toolbox の VideoEncoder / VideoDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-video-toolbox
- Polished: {YYYY-MM-DD}
- Deps-Open: 0011
- Deps-Closed: 0013

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、macOS の Apple Video Toolbox による H.264 / H.265 のエンコードと、H.264 / H.265 / VP9 / AV1 のデコードを shiguredo_video_toolbox を使って Rust コアクレートに実装する。

## 現状

### エンコーダー (`src/bindings/video_encoder_apple_video_toolbox.cpp`)

- H.264 / H.265 をエンコードする
- codec 文字列からプロファイルとレベルを選ぶ (H.264 は `kVTProfileLevel_H264_High_4_0` のようにレベルまで指定し、H.265 は AutoLevel)
- エンコーダーの仕様辞書で `kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder` を指定する
- `kVTCompressionPropertyKey_RealTime` と `kVTCompressionPropertyKey_AllowFrameReordering` を設定する
- 入力は NV12 のフルレンジ (`kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`)。解像度が異なる場合は VTPixelTransferSession でスケーリングする
- 出力形式は既定で長さ前置形式。`avc` / `hevc` の `format` に `"annexb"` を指定すると Annex B で出力し、キーフレームにパラメーターセットを含める
- 長さ前置形式のキーフレームでは `extract_description` で description を出力する
- `VideoFrame` の native_buffer (`"CVPixelBufferRef"` という名前の PyCapsule) を入力として受け付ける

### デコーダー (`src/bindings/video_decoder_apple_video_toolbox.cpp`)

- H.264 / H.265 は Annex B 入力からパラメーターセットを取り出して format description を作る (`create_format_description`)。configure の description は使っていない
- VP9 / AV1 は `create_vp9_format_description` / `create_av1_format_description` で SampleDescriptionExtensionAtoms 付きの format description を作る
- `kVTDecompressionPropertyKey_RealTime` を設定する

関連する Python テスト: tests/test_apple_video_toolbox.py / test_native_buffer.py / test_hwa.py / test_codec_capabilities.py

### shiguredo_video_toolbox で足りないもの

Cargo.toml のバージョンは 2026.2.0-canary.4 (安定版は 2026.1.1)。macOS 専用で、他の OS では `compile_error!` になる。

キーフレームの出力 (`encoder/frame.rs`) に `sps_list` / `pps_list` (H.265 では VPS も) が含まれるので、description は 0013 の avcC / hvcC 生成で作れる。Annex B と長さ前置形式の変換も 0013 で行える。それ以外で足りないものは以下。

| 現行の機能 | shiguredo_video_toolbox の状況 |
|---|---|
| H.264 のレベル指定 | `H264Profile` は `Baseline` / `Main` / `High` のみでレベルを指定できない |
| エンコーダーの仕様辞書 (`EnableHardwareAcceleratedVideoEncoder`) | `encoder/session.rs` の `VTCompressionSessionCreate` に仕様辞書として null を渡している |
| NV12 フルレンジ (420f) の入力 | `FrameData::Nv12` はビデオレンジ (`kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`) |
| デコーダーの `kVTDecompressionPropertyKey_RealTime` | 設定できない |
| H.264 / H.265 の複数のパラメーターセットでのデコーダー初期化 | `DecoderCodec::H264` / `DecoderCodec::Hevc` はそれぞれ 1 組だけ受け取る |
| VP9 / AV1 の SampleDescriptionExtensionAtoms | `DecoderCodec::Vp9` / `DecoderCodec::Av1` は幅と高さだけを受け取る。atoms なしでデコードできるかは要確認 |

native_buffer の入力には `Encoder::encode_pixel_buffer` (unsafe) が使える。

## 設計方針

- 着手前に、上記の機能追加を video-toolbox-rs で行い、安定版としてリリースしておく
- 依存は macOS ターゲット限定で追加する
- VideoEncoder / VideoDecoder は 0011 の基盤を使う
- 0011 と同じく、encode に渡されたフレームは visible_rect の領域を切り出してから configure の width / height に合わせる。VTPixelTransferSession でスケーリングする場合も、visible_rect の領域を入力にする
- 0011 と同じく、configure の width / height にコーデックが扱える上限を設け、超える設定は `is_config_supported` で supported を false にし、configure をエラーにする
- 出力形式の切り替え、description の生成、デコーダー入力の Annex B から長さ前置形式への変換は 0013 の処理を使う
- shiguredo_video_toolbox の `Encoder` / `Decoder` は `Send` だが `Sync` ではないため、ワーカースレッドが所有する
- コールバックは Video Toolbox の内部スレッドから呼ばれる。デコード結果の `Nv12Frame` / `I420Frame` は `Send` ではないため、コールバックの中でコピーしてからワーカースレッドへ渡す
- native_buffer は 0008 の VideoFrame に macOS 専用のフィールドとして追加する。PyCapsule から CVPixelBuffer を取り出すのは 0018 の PyO3 層で行う
- `get_video_codec_capabilities` の Apple Video Toolbox の判定もここで移植する

## 完了条件

- 以下を Rust のテストで検証し、macOS の CI で `cargo test` が通る
  - H.264 / H.265 のエンコードとデコードのラウンドトリップ (長さ前置形式と Annex B の両方)
  - キーフレームで description が出力され、0013 のパーサで解析できること
  - VP9 / AV1 のデコード (0011 / 0012 のエンコーダーで作ったストリームを使う)
  - CVPixelBuffer を入力にしたエンコード
  - configure と異なる解像度のフレームのスケーリング
  - configure の width / height の上限を超える設定のエラー
