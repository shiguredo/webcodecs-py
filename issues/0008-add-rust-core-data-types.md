# Rust コアクレートを追加して共通データ型を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-core-data-types
- Polished: {YYYY-MM-DD}

## 目的

webcodecs-py を nanobind + scikit-build-core (C++) から PyO3 + maturin (Rust) へ移行し、ネイティブライブラリを shiguredo 配下の Rust クレートに置き換える。本 issue はその最初の段階で、Python に依存しない Rust コアクレートを追加し、全コーデックが共通で使うデータ型を実装する。

移行する理由は以下。

- 依存ライブラリ (libopus / libaom / dav1d / libyuv / libvpx など) を `CMakeLists.txt` の `ExternalProject_Add` で自前ビルドしており、バージョン更新とビルド環境 (meson など) の維持を webcodecs-py 側で抱えている。shiguredo の Rust クレートは prebuilt の静的ライブラリを取得するため、この管理を各クレートに寄せられる
- shiguredo の Rust クレートはビルド時に定義済みの外部シンボルへ接頭辞 (`shiguredo_vpx_` / `shiguredo_aom_` / `shiguredo_dav1d_` / `shiguredo_yuv_` など) を付けており、複数のライブラリを 1 つのバイナリへ静的リンクしても衝突しない。hisui で同時リンクの実績がある
- libvpx は `CMakeLists.txt` の `if(APPLE OR UNIX)` により Windows でビルドしておらず、Windows では VP8 / VP9 を提供できていない。shiguredo_libvpx は Windows (MSVC) に対応している
- C++ のワーカースレッド実装には GIL と std::thread に起因する不具合が残っている (0004 / 0006 / 0007)。Rust の所有権と Send / Sync の制約で同種の不具合を設計段階で防ぐ

### 移行全体の計画

途中の段階でも既存の Python テストがすべて通る状態を保つため、WebCodecs の振る舞いを先に Rust コアクレートとして段階的に実装し、各段階は `cargo test` で検証する。Python への公開 (PyO3) と C++ 実装の削除は最後の 0018 でまとめて行う。

| issue | 内容 |
|---|---|
| 0008 | Rust コアクレートと共通データ型 (本 issue) |
| 0009 | コーデック共通の実行基盤と Opus |
| 0010 | AAC (Apple Audio Toolbox) |
| 0011 | VideoEncoder / VideoDecoder の基盤と VP8 / VP9 |
| 0012 | AV1 (libaom / dav1d) |
| 0013 | H.264 / H.265 のビットストリーム処理 |
| 0014 | Apple Video Toolbox |
| 0015 | NVIDIA Video Codec SDK |
| 0016 | Intel VPL |
| 0017 | FLAC と ImageDecoder の削除 |
| 0018 | PyO3 + maturin への切り替えと C++ 実装の削除 |

FLAC と ImageDecoder は今回の移行の対象外とし、0017 で削除する。

- FLAC: 置き換え先の flac-rs は README に「実験的なライブラリで正式リリースされることはありません」と明記されており、crates.io にも公開されていない
- ImageDecoder: macOS の ImageIO / CoreGraphics を扱う Rust クレートが shiguredo 配下に存在しない

## 現状

C++ の共通データ型は以下にある。

- `src/bindings/video_frame.cpp` の `VideoFrame`
  - `VideoPixelFormat` は I420 / I422 / I444 / NV12 / RGBA / BGRA / RGB / BGR
  - プレーン情報の計算 (`calculate_plane_info`)、`copy_to` と `allocation_size` (`CopyToOptions` による rect / layout 指定)、`clone`、`close`、`metadata`
  - native_buffer (`CVPixelBufferRef` の PyCapsule) は Apple Video Toolbox 専用
- `src/bindings/video_scaler.cpp` の `scale_to_i420` / `scale_to_nv12`
  - encode 時に入力フレームと configure の解像度が異なる場合のフォーマット変換とスケーリング
- `src/bindings/audio_data.cpp` の `AudioData`
  - `AudioSampleFormat` は U8 / S16 / S32 / F32 とそれぞれの planar
  - `copy_to` / `allocation_size` / `clone` / `close`
  - フォーマット変換は `AudioData::convert_format` による F32 と S16 の相互変換のみ
- `src/bindings/encoded_video_chunk.cpp` / `encoded_audio_chunk.cpp` の `EncodedVideoChunk` / `EncodedAudioChunk`
- `src/bindings/codec_parser.cpp` の `parse_codec_string` (AV1 / AVC / HEVC / VP8 / VP9 の codec 文字列)
- `src/bindings/webcodecs_types.h` の enum と構造体
  - `CodecState` / `HardwareAcceleration` / `LatencyMode` / `BitrateMode` / `VideoEncoderBitrateMode` / `AlphaOption`
  - `VideoColorPrimaries` / `VideoTransferCharacteristics` / `VideoMatrixCoefficients`
  - `PlaneLayout` / `DOMRect` / `VideoColorSpace`

C++ が使っている libyuv の関数には、shiguredo_libyuv (2026.2.0) にすべて対応する関数がある。

| libyuv | shiguredo_libyuv |
|---|---|
| `I420Scale` / `I422Scale` / `I444Scale` / `NV12Scale` / `ARGBScale` (`kFilterBox`) | `i420_scale` / `i422_scale` / `i444_scale` / `nv12_scale` / `argb_scale` (`FilterMode::Box`) |
| `I420ToNV12` / `NV12ToI420` / `I422ToI420` / `I444ToI420` | `i420_to_nv12` / `nv12_to_i420` / `i422_to_i420` / `i444_to_i420` |
| `ARGBToI420` / `ABGRToI420` / `RGB24ToI420` / `RAWToI420` | `argb_to_i420` / `abgr_to_i420` / `rgb24_to_i420` / `raw_to_i420` |
| `I420ToABGR` / `I420ToRGB24` / `CopyPlane` | `i420_to_abgr` / `i420_to_rgb24` / `copy_plane` |

## 設計方針

- リポジトリのルートに仮想 workspace の `Cargo.toml` を置き、コアクレートを `crates/webcodecs-core/` に追加する
  - パッケージ名は `webcodecs_core`、`publish = false` とする
  - 0018 で PyO3 バインディングのクレートを同じ workspace に追加する
- edition は 2024、`rust-version = "1.95"`、`rust-toolchain.toml` の `channel = "1.95"` とする
  - Python に配布するライブラリなので shiguredo-rust のライブラリ向け規約に従う
  - 0016 で依存する shiguredo_vpl の MSRV が 1.95 のため、最初からそろえる
- コアクレートは pyo3 に依存させず、Python なしで `cargo test` できるようにする
- 依存は `shiguredo_libyuv = "2026.2"` (フォーマット変換とスケーリング) のみとする
- native_buffer は Apple Video Toolbox 専用なので 0014 で扱う
- 対応範囲は現行と同じにする。`AudioData` のフォーマット変換を広げるなどの拡張はしない
- エラーはコアクレート独自の `Error` 型で返す。Python の例外への対応付けは 0018 で行う
- `prek.toml` に `cargo fmt` / `cargo clippy` (commit 時) と `cargo test` (pre-push 時) を追加する
- CI (`.github/workflows/test.yml`) に macOS / Ubuntu / Windows で `cargo test` を実行するジョブを追加する
- C++ 実装と Python パッケージ (`src/webcodecs/`) は変更しない

## 完了条件

- `cargo test` が macOS / Ubuntu / Windows の CI で通る
- 以下の振る舞いを Rust のテストで検証している
  - VideoFrame: ピクセルフォーマットごとのプレーンレイアウト、`copy_to` の rect / layout 指定、フォーマット変換とスケーリング (tests/test_video_frame.py / tests/test_encoder_scaling.py と同じ観点)
  - AudioData: サンプルフォーマットごとの `copy_to` と F32 / S16 の変換 (tests/test_audio_data.py と同じ観点)
  - codec 文字列のパース (tests/test_codec_parser.py と同じ観点)
- 変換とパースのラウンドトリップを noprop の PBT で検証している
- 既存の Python テスト (`NO_UV_SYNC=1 uv run pytest --timeout=10`) が引き続きすべて通る
