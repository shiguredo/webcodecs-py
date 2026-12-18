# 変更履歴

- CHANGE
  - 後方互換性のない変更
- UPDATE
  - 後方互換性がある変更
- ADD
  - 後方互換性がある追加
- FIX
  - バグ修正

## develop

- [CHANGE] FLAC を削除する
  - codec の `"flac"` 、 `FlacEncoderConfig` 、 `AudioEncoderConfig` の `flac` を削除する
  - @voluntas
- [CHANGE] ImageDecoder を削除する
  - `ImageDecoder` / `ImageTrack` / `ImageTrackList` / `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult` を削除する
  - @voluntas
- [CHANGE] .pre-commit-config.yaml を prek.toml に移行する
  - @voluntas
- [UPDATE] libvpx を v1.16.0 にアップデートする
  - @voluntas
- [UPDATE] libaom を v3.14.1 にアップデートする
  - @voluntas
- [UPDATE] libdav1d を 1.5.4 にアップデートする
  - @voluntas
- [UPDATE] libvpl を v2.17.0 にアップデートする
  - @voluntas
- [UPDATE] libyuv を最新コミットにアップデートする
  - @voluntas
- [UPDATE] nanobind の最小バージョンを 2.14.0 にする
  - @voluntas
- [UPDATE] scikit-build-core の minimum-version を 1.0.3 にする
  - @voluntas
- [FIX] VideoEncoder / AudioEncoder / VideoDecoder / AudioDecoder の close() / reset() で GIL 保持時にデッドロックする問題を修正する
  - 原因: バインディング層で `nb::call_guard<nb::gil_scoped_release>()` が付与されておらず、 メインスレッド (GIL 保持) と worker_thread の callback (`nb::gil_scoped_acquire`) で相互待ちが成立する
  - 対処: 各コーデックの close() / reset() バインディングに `nb::call_guard<nb::gil_scoped_release>()` を付与する
  - 未対応:
    - デストラクタ + VideoDecoder::configure 経由のデッドロック (issue 0004)
    - VideoDecoder::reset() の state 遷移仕様準拠 (issue 0005)
    - state_ の data race (issue 0006)
    - 並行 close()/reset() による二重 join UB (issue 0007)
  - @sile

### misc

- [CHANGE] prek の pre-commit から ty check を外す
  - C++ をビルドしない間は型スタブがなく、ty check が判定にならない
  - @voluntas
- [CHANGE] バージョン取得を [[tool.dynamic-metadata]] に移行する
  - scikit-build-core 1.0 で deprecated になる tool.scikit-build.metadata からの移行
  - @voluntas
- [CHANGE] wheel をビルドする GitHub Actions のワークフローを push で実行しないようにする
  - C++ の wheel は workflow_dispatch で手動で実行したときだけビルドする
  - PyPI への公開と GitHub のリリースの作成は、タグを指定して手動で実行したときだけ行う
  - @voluntas
- [ADD] Python に依存しない Rust のコアクレート webcodecs_core を追加する
  - VideoFrame / AudioData / EncodedVideoChunk / EncodedAudioChunk と、ピクセルフォーマットや PlaneLayout / DOMRect / VideoColorSpace などの共通の型を実装する
  - エンコーダー向けに I420 / NV12 への変換と、I420 を経由したバイリニアのスケーリングを実装する
  - AV1 / AVC / HEVC / VP8 / VP9 の codec 文字列のパースを実装する
  - エンコーダーとデコーダーが共通で使う、状態遷移とワーカースレッドとコールバックの実行基盤を実装する
  - Opus の AudioEncoder / AudioDecoder を shiguredo_opus で実装する
  - Python のパッケージからはまだ使わない
  - @voluntas
- [ADD] Rust のクレートの cargo fmt / cargo clippy / cargo doc / cargo test を実行する GitHub Actions のワークフローを追加する
  - @voluntas
- [ADD] prek の pre-commit に cargo fmt / cargo clippy を、pre-push に cargo test を追加する
  - pre-push のフックを入れるため、prek install --prepare-hooks を実行し直す必要がある
  - @voluntas
- [ADD] H.264 と H.265 の Annex B と avcC / hvcC のパーサを webcodecs_core に追加する
  - SPS / PPS / VPS から寸法とフレームレートを取り、Annex B と長さ前置形式を相互に変換する
  - fuzz ターゲットの fmt / check / clippy を GitHub Actions で確かめる。fuzz の実行はしない
  - Python のパッケージからはまだ使わない
  - @voluntas

## 2026.2.0

**リリース日**:: 2026-01-27

- [UPDATE] libopus を v1.6.1 にアップデートする
  - @voluntas
- [ADD] VideoEncoder にスケーリング機能を追加する
  - WebCodecs API 仕様に準拠: encode で渡されるフレームの解像度と configure で指定した解像度が異なる場合に自動的にスケーリング
  - 対応ピクセルフォーマット: I420, I422, I444, NV12, RGBA, BGRA, RGB, BGR
  - Apple Video Toolbox: VTPixelTransferSession を使用 (I420, NV12, BGRA のみ直接対応、他は NV12 に変換)
  - ソフトウェアエンコーダー (AV1/VP8/VP9): libyuv を使用してフォーマット変換とスケーリング
  - NVENC / Intel VPL: libyuv を使用してフォーマット変換とスケーリング
  - @voluntas
- [ADD] VP9 で scalabilityMode (L1T2/L1T3) をサポートする
  - VideoEncoderConfig で `scalability_mode` を指定可能
  - 出力コールバックの metadata に `svc.temporal_layer_id` が含まれる
  - Spatial SVC (L2T* など) は未対応
  - @voluntas
- [ADD] AV1 で scalabilityMode (L1T2/L1T3) をサポートする
  - VideoEncoderConfig で `scalability_mode` を指定可能
  - 出力コールバックの metadata に `svc.temporal_layer_id` が含まれる
  - libaom の制約により SVC 使用時は自動的に REALTIME モードが適用される
  - Spatial SVC (L2T* など) は未対応
  - @voluntas
- [ADD] H.264/H.265 ヘッダーパーサーを追加する
  - `parse_avc_annexb` / `parse_avc_description` で H.264 の SPS/PPS 情報を抽出
  - `parse_hevc_annexb` / `parse_hevc_description` で H.265 の VPS/SPS/PPS 情報を抽出
  - 個別パーサー: `parse_avc_sps`, `parse_avc_pps`, `parse_hevc_vps`, `parse_hevc_sps`, `parse_hevc_pps`
  - `AVCNalUnitType` / `HEVCNalUnitType` enum を追加 (IntEnum 相当)
  - 戻り値の型: `AVCSpsInfo`, `AVCPpsInfo`, `AVCNalUnitHeader`, `AVCAnnexBInfo`, `AVCDescriptionInfo`
  - 戻り値の型: `HEVCVpsInfo`, `HEVCSpsInfo`, `HEVCPpsInfo`, `HEVCNalUnitHeader`, `HEVCAnnexBInfo`, `HEVCDescriptionInfo`
  - @voluntas

## 2026.1.0

**リリース日**:: 2026-01-07

- [UPDATE] libuv を `022efdb0b771f7353741dbe360b8bef4e0a874eb` にアップデートする
  - @voluntas
- [UPDATE] libdav1d を v1.5.3 にアップデートする
  - @voluntas
- [UPDATE] libvpl を v2.16.0 にアップデートする
  - @voluntas
- [UPDATE] libopus を v1.6 にアップデートする
  - @voluntas
- [UPDATE] macOS で hardware_acceleration_engine 未指定時に H.264/HEVC で Apple Video Toolbox を自動選択するように修正する
  - WebCodecs API 準拠の自動選択動作を実装
  - HardwareAccelerationEngine.APPLE_VIDEO_TOOLBOX を明示的に指定しなくても H.264/HEVC では Video Toolbox が使用される
  - @voluntas
- [ADD] VideoFrame に native_buffer サポートを追加する (macOS)
  - コンストラクタで PyCapsule (CVPixelBufferRef) を直接受け取れるようになる
  - Apple Video Toolbox エンコーダーが直接利用可能
  - native_buffer のみの VideoFrame では plane()/planes()/copy_to()/clone() は RuntimeError
  - @voluntas
- [ADD] Python 3.14t の Free-Threading ビルドに対応する
  - VideoEncoder / VideoDecoder / AudioEncoder / AudioDecoder でスレッドセーフなコールバック管理を実装
  - nanobind の nb::ft_mutex を使用した排他制御
  - Windows 3.14t は nanobind ビルドの問題により非対応
  - @voluntas
- [ADD] Apple Video Toolbox で VP9/AV1 デコーダーをサポートする
  - VideoDecoderConfig で hardware_acceleration_engine に HardwareAccelerationEngine.APPLE_VIDEO_TOOLBOX を指定した場合のみ有効
  - デフォルトは libvpx (VP9) / dav1d (AV1) によるソフトウェアデコード
  - @voluntas
- [ADD] NVIDIA Video Codec SDK (H.264/HEVC) で description (avcC/hvcC) をサポートする
  - キーフレーム時に decoder_config.description を提供する
  - デコーダーの configure で description を指定可能
  - @voluntas
- [ADD] Intel VPL (H.264/HEVC) をサポートする
  - VideoEncoder / VideoDecoder で hardware_acceleration_engine に HardwareAccelerationEngine.INTEL_VPL を指定できる
  - H.264 / HEVC のハードウェアエンコード/デコードに対応
  - キーフレーム時に decoder_config.description (avcC/hvcC) を提供する
  - Ubuntu x86_64 のみ対応
- [ADD] ImageDecoder を追加する (macOS)
  - WebCodecs ImageDecoder API を実装
  - macOS の Image I/O フレームワークを使用
  - JPEG、PNG、GIF、WebP、BMP、TIFF、HEIC/HEIF に対応
  - @voluntas

### misc

- [CHANGE] GitHub Actions で auditwheel を uvx 経由で実行するように変更する
  - pyproject.toml から pypi 依存グループを削除
  - @voluntas
- [CHANGE] NVIDIA Video Codec SDK のビルドオプション名を変更する
  - `NVIDIA_CUDA_TOOLKIT` → `USE_NVIDIA_CUDA_TOOLKIT`
  - @voluntas

## 2025.2.0

**リリース日**:: 2025-12-08

- [ADD] NVIDIA Video Codec SDK (NVENC/NVDEC) をサポートする
  - VideoEncoder / VideoDecoder で hardware_acceleration_engine に HardwareAccelerationEngine.NVIDIA_VIDEO_CODEC を指定できる
  - H.264 / HEVC / AV1 のハードウェアエンコード/デコードに対応
  - ビルド時に `NVIDIA_CUDA_TOOLKIT=true` の環境変数指定が必要
  - Ubuntu のみ対応
  - @voluntas
- [ADD] VideoDecoder に hardware_acceleration_engine オプションを追加する
  - HardwareAccelerationEngine ENUM でハードウェアアクセラレーションエンジンを指定可能
  - @voluntas
- [CHANGE] dict key の命名規則を camelCase から snake_case に統一する
  - `keyFrame` -> `key_frame`
  - `colorSpace` -> `color_space`
  - `codedWidth` -> `coded_width`
  - `codedHeight` -> `coded_height`
  - `decoderConfig` -> `decoder_config`
  - @voluntas
- [ADD] VP8/VP9 エンコーダー/デコーダーを追加する (macOS / Ubuntu)
  - libvpx 1.15.2 を使用
  - VP9 Profile 0/1/2/3 に対応 (10/12-bit 含む)
  - @voluntas
- [ADD] Python 3.12 に対応する
  - @voluntas
- [ADD] AudioData と VideoFrame でコンテキストマネージャー (with 文) をサポートする
  - `__enter__` / `__exit__` を実装し、with 文で自動的に close() が呼ばれるようにする
  - @voluntas
- [ADD] VideoEncoder の output callback で EncodedVideoChunkMetadata をサポートする
  - WebCodecs API 準拠で、キーフレーム時に decoder_config を含む metadata を提供する
  - @voluntas
- [ADD] VideoToolbox エンコーダーでキーフレーム時に decoder_config.description (avcC/hvcC) を提供する
  - @voluntas
- [UPDATE] nanobind の dict.get() を使用してオプションフィールドの取得を簡潔化する
  - @voluntas

### misc

- [UPDATE] nanobind バインディングで `nb::arg()` を `_a` リテラル形式に統一する
  - @voluntas
- [ADD] pytest-benchmark を開発依存に追加する
  - @voluntas
- [ADD] tests/benchmarks/ にベンチマークテストを追加する
  - bench_ prefix を持つファイルのみがベンチマークとして実行される
  - @voluntas
- [UPDATE] examples/blend2d_to_mp4.py で metadata.decoder_config.description を使用して MP4 を生成するように修正する
  - @voluntas
- [UPDATE] examples/blend2d_to_mp4.py で H.264 High Profile Level 5.1 に対応する
  - @voluntas

## 2025.1.2

**リリース日**:: 2025-11-29

- [FIX] VideoDecoderConfig と AudioDecoderConfig の description を string 型から bytes 型に修正する
  - WebCodecs API 仕様では AllowSharedBufferSource（バイナリデータ）として定義されている
  - @voluntas

## 2025.1.1

**リリース日**:: 2025-11-27

- [FIX] Apple Video Toolbox で連続フレームデコードが動かない問題を修正する
  - @voluntas

## 2025.1.0

**リリース日**:: 2025-11-25

**祝いリリース**
