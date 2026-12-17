# Rust コアクレートを追加して共通データ型を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: 2026-12-17
- Model: Opus 5.5
- Branch: feature/add-rust-core-data-types
- Polished: 2026-12-17

## 目的

webcodecs-py を nanobind + scikit-build-core (C++) から PyO3 + maturin (Rust) へ移行し、ネイティブライブラリを shiguredo 配下の Rust クレートに置き換える。本 issue はその最初の段階で、Python に依存しない Rust コアクレートを追加し、全コーデックが共通で使うデータ型を実装する。

移行する理由は以下。

- 依存ライブラリ (libopus / libaom / dav1d / libyuv / libvpx など) を `CMakeLists.txt` の `ExternalProject_Add` で自前ビルドしており、バージョン更新とビルド環境 (meson など) の維持を webcodecs-py 側で抱えている。shiguredo の Rust クレートは prebuilt の静的ライブラリを取得するため、この管理を各クレートに寄せられる
- shiguredo の Rust クレートはビルド時に定義済みの外部シンボルへ接頭辞 (`shiguredo_vpx_` / `shiguredo_aom_` / `shiguredo_dav1d_` / `shiguredo_yuv_` など) を付けており、複数のライブラリを 1 つのバイナリへ静的リンクしても衝突しない
  - hisui で shiguredo_libvpx / shiguredo_dav1d / shiguredo_libyuv / shiguredo_opus などを同時にリンクした実績がある (shiguredo_aom は hisui では使っていない)
- libvpx は `CMakeLists.txt` の `if(APPLE OR UNIX)` により Windows でビルドしておらず、Windows では VP8 / VP9 を提供できていない。shiguredo_libvpx は 2026.2.0-canary.3 から Windows (MSVC) に対応しており、安定版のリリース後に Windows でも VP8 / VP9 を提供できる (0011 参照)
- C++ のワーカースレッド実装には GIL と std::thread に起因する不具合が残っている (0004 / 0006 / 0007)
  - state の data race (0006) と二重 join (0007) は、Rust の所有権と Send / Sync の制約で型として防ぐ
  - GIL を保持したままの待ちによるデッドロック (0004) は型では防げないため、0009 のコールバック設計と 0018 の GIL の扱いで防ぐ

### 移行全体の計画

途中の段階でも既存の Python テストがすべて通る状態を保つため、WebCodecs の振る舞いを先に Rust コアクレートとして段階的に実装し、各段階は `cargo test` で検証する。Python への公開 (PyO3) は最後の 0018 で行う。C++ 実装の削除も、0017 で先に削除する FLAC と ImageDecoder を除き、0018 でまとめて行う。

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

- FLAC: 置き換え先の flac-rs は README に「本ライブラリは実験的なライブラリです。正式リリースされることはありません。」と明記されており、crates.io にも公開されていない
- ImageDecoder: macOS の ImageIO による画像デコードを扱う Rust クレートが shiguredo 配下に存在しない

## 現状

C++ の共通データ型は以下にある。

- `src/bindings/video_frame.cpp` / `video_frame.h` の `VideoFrame`
  - `VideoPixelFormat` は I420 / I422 / I444 / NV12 / RGBA / BGRA / RGB / BGR
  - プレーン情報の計算 (`calculate_plane_info`)、`copy_to` と `allocation_size`、`clone`、`close`、`metadata`
  - `copy_to` / `allocation_size` は `CopyToOptions` で rect / layout / format を指定できる
  - format を指定した `copy_to` は `VideoFrame::convert_format` に委譲する。対応する変換は I420 から RGBA / RGB / NV12 と、RGB / RGBA / BGRA / NV12 から I420 の 7 通り
  - `metadata` は任意の Python dict を `std::optional<nb::dict>` で保持している
  - native_buffer (`CVPixelBufferRef` の PyCapsule) は Apple Video Toolbox 専用
- `src/bindings/video_scaler.cpp` の `scale_to_i420` / `scale_to_nv12`
  - ソフトウェアエンコーダー (`video_encoder_vpx.cpp` / `video_encoder_aom.cpp`) と NVIDIA / Intel VPL のエンコーダーが、encode のたびに入力フレームを I420 / NV12 へ変換するために呼ぶ。入力フレームと configure の解像度が異なる場合はスケーリングも行う
- `src/bindings/audio_data.cpp` / `audio_data.h` の `AudioData`
  - `AudioSampleFormat` は U8 / S16 / S32 / F32 とそれぞれの planar
  - `copy_to` / `allocation_size` / `clone` / `close`
  - `copy_to` のフォーマット変換は static 関数 `convert_s16_to_f32` / `convert_f32_to_s16` による S16 と F32 の相互変換だけで、それ以外の組み合わせは `Unsupported format conversion` のエラーにする
    - S16 から F32 は `/ 32767.0f`、F32 から S16 は [-1, 1] にクランプしてから `* 32767.0f` して整数へ切り捨てる
  - `AudioData::convert_format` はエンコーダー (`audio_encoder_opus.cpp` など) が内部で使う変換で、Python には公開していない
- `src/bindings/encoded_video_chunk.cpp` / `encoded_audio_chunk.cpp` の `EncodedVideoChunk` / `EncodedAudioChunk`
- `src/bindings/codec_parser.cpp` / `codec_parser.h` の `parse_codec_string` (AV1 / AVC / HEVC / VP8 / VP9 の codec 文字列)
- `src/bindings/webcodecs_types.h` の enum と構造体
  - `CodecState` / `HardwareAcceleration` / `LatencyMode` / `BitrateMode` / `VideoEncoderBitrateMode` / `AlphaOption`
  - `VideoColorPrimaries` / `VideoTransferCharacteristics` / `VideoMatrixCoefficients`
  - `PlaneLayout` / `DOMRect` / `VideoColorSpace` / `VideoFrameBufferInit`
  - コーデックの設定とサポート判定の構造体 (`VideoEncoderConfig` / `AudioEncoderConfig` / `*Support` など) と、`SvcOutputMetadata` / `EncodedVideoChunkMetadata` も同じファイルにある

C++ が使っている libyuv の関数には、shiguredo_libyuv (2026.2.0) にすべて対応する関数がある。

| libyuv | shiguredo_libyuv |
|---|---|
| `I420Scale` / `I422Scale` / `I444Scale` / `NV12Scale` / `ARGBScale` (`kFilterBox`) | `i420_scale` / `i422_scale` / `i444_scale` / `nv12_scale` / `argb_scale` (`FilterMode::Box`) |
| `I420ToNV12` / `NV12ToI420` / `I422ToI420` / `I444ToI420` | `i420_to_nv12` / `nv12_to_i420` / `i422_to_i420` / `i444_to_i420` |
| `ARGBToI420` / `ABGRToI420` / `RGB24ToI420` / `RAWToI420` | `argb_to_i420` / `abgr_to_i420` / `rgb24_to_i420` / `raw_to_i420` |
| `I420ToABGR` / `I420ToRGB24` / `CopyPlane` | `i420_to_abgr` / `i420_to_rgb24` / `copy_plane` |

### C++ 実装が WebCodecs 仕様や libyuv の前提と食い違っている箇所

C++ の振る舞いをそのまま移すと、以下の不具合も持ち込む。既存の Python テストはいずれも検出していない。

- RGB と BGR の R と B が入れ替わっている
  - libyuv の RGB24 はメモリ上で B, G, R の順、RAW は R, G, B の順 (libyuv の `docs/formats.md`)
  - C++ は webcodecs-py の RGB に `RGB24ToI420` / `I420ToRGB24`、BGR に `RAWToI420` を使っている (`video_scaler.cpp` の `scale_to_i420` / `scale_to_nv12` と `VideoFrame::convert_format`)
  - RGB 形式の純赤 (255, 0, 0) を `copy_to` で I420 に変換すると、Y, U, V が 41, 239, 110 (青の値) になる。RGBA 形式の純赤は 82, 90, 239 で正しい
  - 往復で同じように入れ替わるため、往復だけを確認するテストでは検出できない
- 奇数解像度の色差プレーンの幅と高さを切り捨てで計算している
  - `calculate_plane_info` は I420 の U のオフセットを `width_ * height_`、サイズを `width_ * height_ / 4` とし、`video_scaler.cpp` は色差のストライドを `frame.width() / 2` にしている
  - WebCodecs 仕様と shiguredo_libyuv は切り上げで扱う。shiguredo_libyuv の入力検査 (`validate_yuv_src_inner`) は色差の幅を `div_ceil` で求め、ストライドが足りなければ `U stride smaller than chroma width` のエラーを返す
  - 641x480 の I420 では、C++ のサイズは 461520 で色差ストライドは 320、仕様どおりならサイズは 461760 で色差ストライドは 321 になる
- visible_rect を指定するとプレーンのオフセットがずれる
  - `init_from_dict` は `width_` / `height_` を visible_rect の幅と高さにし、`calculate_plane_info` はそれでオフセットを計算するが、データ本体は coded サイズで並んでいる
  - coded が 1920x1080、visible_rect が 1280x720 の I420 では、U のオフセットが 921600 になる。実際の U の位置は 2073600
  - `copy_to` が対象にする領域は経路によって異なる
    - options を省略すると、visible サイズで計算した `plane_sizes_` の分を先頭からコピーする
    - format を指定すると、`VideoFrame::convert_format` が visible_rect の幅と高さで変換する
    - rect を含まず、format を省略するか元と同じフォーマットを指定した options を渡すと、coded 全体をコピーする。この経路は I420 / I422 / I444 / NV12 だけに対応し、それ以外のフォーマットではエラーにする
    - 前の 2 つは visible_rect の x / y を無視しており、データが coded サイズで並んでいるため読む位置もずれる
  - options なしの `allocation_size()` は coded サイズを返す。コメントには「WebCodecs API 準拠」とある
  - `video_scaler.cpp` も visible_rect の幅と高さを寸法とストライドに使い、x / y を無視している
- format を指定した `copy_to` で rect と layout が適用されない
  - 変換後のフレームに対して `converted->copy_to(destination)` を呼んでおり、コメントは「rect は元フレームに適用済み」としているが、rect も layout も適用していない
- codec 文字列の数値を `uint8_t` に変換するときに桁あふれする
  - `dec_to_uint8` は `static_cast<uint8_t>(std::stoi(dec))` で、`av01.256.04M.08` の profile は 0 として受理される

## 設計方針

### workspace とクレートの構成

- リポジトリのルートに仮想 workspace の `Cargo.toml` を置き、コアクレートを `crates/webcodecs-core/` に追加する
  - パッケージ名は `webcodecs_core`、`publish = false` とする
  - 0018 で PyO3 バインディングのクレートを同じ workspace に追加する
- PBT 用のクレートを `crates/webcodecs-core/pbt/` に置き、workspace の member にする
  - `publish = false` とし、`[dependencies]` に `noprop = "0.2"`、`[dev-dependencies]` に `webcodecs_core` を置く
  - PBT のファイルは `crates/webcodecs-core/pbt/tests/prop_<module>.rs` とする
- edition は 2024、`rust-version = "1.95"`、`rust-toolchain.toml` の `channel = "1.95"` とする
  - Python に配布するライブラリなので shiguredo-rust のライブラリ向け規約に従う
  - 0016 で依存する shiguredo_vpl の MSRV が 1.95 のため、最初からそろえる
- コアクレートは pyo3 に依存させず、Python なしで `cargo test` できるようにする
- コアクレートの通常の依存は `shiguredo_libyuv = "2026.2"` (フォーマット変換とスケーリング) のみとする。各依存には用途をコメントで書く
- エラーはコアクレート独自の `Error` 型で返す。Python の例外への対応付けは 0018 で行う

### 本 issue で実装する範囲

- `VideoFrame` / `VideoPixelFormat` / `CopyToOptions` 相当の型と、プレーンレイアウトの計算、`copy_to`、`allocation_size`、`clone`、`close`、フォーマット変換、`scale_to_i420` / `scale_to_nv12` 相当のスケーリング
- `AudioData` / `AudioSampleFormat` と、`copy_to`、`allocation_size`、`clone`、`close`、S16 と F32 の相互変換。エンコーダーが内部で使う `AudioData::convert_format` 相当の変換も含める
- `EncodedVideoChunk` / `EncodedAudioChunk`
- codec 文字列のパース (AV1 / AVC / HEVC / VP8 / VP9)
- `webcodecs_types.h` の enum と、`PlaneLayout` / `DOMRect` / `VideoColorSpace` / `VideoFrameBufferInit` 相当の構造体
- 以下は本 issue では扱わない
  - コーデックの設定とサポート判定の構造体: AudioEncoder / AudioDecoder 用は 0009、VideoEncoder / VideoDecoder 用と `SvcOutputMetadata` / `EncodedVideoChunkMetadata` は 0011 で実装する
  - VideoFrame の `metadata`: 任意の Python オブジェクトを含むため、コアクレートには持たせない。0018 の PyO3 層で保持し、`clone` などで作る新しいフレームへの引き継ぎも 0018 で行う
  - native_buffer: Apple Video Toolbox 専用なので 0014 で扱う

### 振る舞いの基準

- 既存の Python テストが確認している振る舞いは維持する。ただし、WebCodecs 仕様を読み違えた期待値は仕様に合わせる (下記の visible_rect)
- 対応するフォーマットや変換の組み合わせは現行と同じにする。対応範囲を広げる拡張はしない
- 「C++ 実装が WebCodecs 仕様や libyuv の前提と食い違っている箇所」に挙げた 5 点は、C++ の振る舞いを移さず、以下のとおり正しい振る舞いで実装する
  - RGB はメモリ上で R, G, B の順として扱い、`raw_to_i420` / `i420_to_raw` を使う。BGR は B, G, R の順として扱い、`rgb24_to_i420` を使う (I420 から BGR への変換は現行の対応範囲に含まれない)
  - 色差プレーンの幅と高さは切り上げで計算する
  - visible_rect を指定しても、プレーンのオフセットとストライドは coded サイズのデータの並びで計算する
    - rect を省略した `copy_to` / `allocation_size` は、format の指定の有無にかかわらず、WebCodecs 仕様どおり visible_rect の領域 (x / y を含む) を対象にする。W3C WebCodecs の「Parse VideoFrameCopyToOptions」の手順 1 は、rect を省略したときの領域 (defaultRect) を visibleRect とする
    - `tests/test_video_frame.py` の `test_video_frame_allocation_size_with_coded_dimensions` は options なしの `allocation_size()` に coded サイズを期待しており、C++ のコメントも「WebCodecs API 準拠」としている。docs/PYTHON_INTERFACE.md の「WebCodecs API にできるだけ準拠」という方針に対して、この期待値は仕様の読み違いなので、仕様どおりにする
    - 0008 では C++ を変更しないため、Python テストはそのまま通る。テストの期待値は 0018 で Rust 実装に切り替えるときに仕様どおりに直す (0018 の「0008 から引き継ぐ作業」)
    - すべてのエンコーダー (0014 の Apple Video Toolbox を含む) は、入力の visible_rect の領域を切り出してから configure の解像度へスケーリングする。本 issue の `scale_to_i420` / `scale_to_nv12` 相当の処理もこれに従う。例えば coded 1920x1088、visible_rect 1920x1080、configure 1920x1080 では、下の 8 行を切り落とすだけでスケーリングはしない
  - format を指定した `copy_to` でも rect と layout を適用する
  - codec 文字列で `u8` に収める数値が 255 を超える場合はエラーにする
- この修正は 0018 で Python に公開した時点で利用者に見える変化になるため、0018 で `CHANGES.md` に [FIX] として記載する (0018 の「0008 から引き継ぐ作業」)

### 開発環境と CI

- `prek.toml` を shiguredo-rust の規約とテンプレート (`prek.toml`) に合わせる
  - `default_stages = ["pre-commit"]` と `default_install_hook_types = ["pre-commit", "pre-push"]` を追加する。既存の `clang-format-check` / `ruff-format-check` / `ty-check` は stages を指定していないため、引き続き pre-commit だけで動く
  - `cargo fmt` / `cargo clippy` を pre-commit に、`cargo test` を pre-push に追加する
  - 設定の変更後は `prek install --prepare-hooks` をやり直す。やり直さないと pre-push のフックが入らない
  - `exclude` に `target/**` を追加する
  - tombi の lint / format は本 issue では追加せず、0018 で追加する (0018 の「0008 から引き継ぐ作業」)
    - 既存の `pyproject.toml` の `[[tool.dynamic-metadata]]` は scikit-build-core では正しい設定だが、tombi の lint がスキーマ違反 (`expected a value of type Table, but found Array`) として失敗し、整形では解消できない。また `uv.lock` も TOML として tombi の対象に入り、format の検査に失敗する
    - この設定は 0018 で maturin に移行すると削除されるため、そのときに `Cargo.lock` と `uv.lock` を対象外にして追加する。旧形式への書き戻しやスキーマ検証の無効化はしない
- `.gitignore` に `target/` を追加する
- CI には独立したワークフロー `.github/workflows/rust.yml` を追加し、push と `workflow_dispatch` で `cargo test` を実行する
  - 既存の `.github/workflows/test.yml` は `workflow_call` と、wheel の `run_id` を必須とする `workflow_dispatch` でしか起動せず、wheel.yml の `needs: [build_macos, build_ubuntu, build_windows]` の後で呼ばれる。ここに置くと C++ の wheel ビルドがすべて成功するまで `cargo test` が走らないため使わない
  - wheel.yml と同じく `paths-ignore` で `**.md` を除外する
  - runner は `ubuntu-24.04` / `ubuntu-24.04-arm` / `macos-26` / `windows-2025-vs2026` とする。`ubuntu-slim` には rustup が入っていないため使えない
  - いずれも shiguredo_libyuv の prebuilt がある環境 (macOS arm64、Ubuntu 22.04 / 24.04 / 26.04 の x86_64 / arm64、Windows x86_64) に含まれる
  - toolchain は runner に入っている rustup で `rust-toolchain.toml` の toolchain を入れる。setup action は使わない
  - action はコミットハッシュ固定とバージョンコメントの形式で参照する
- C++ 実装と Python パッケージ (`src/webcodecs/`) は変更しない

## 完了条件

- `cargo test` が `.github/workflows/rust.yml` の全 runner で通る
- 以下の振る舞いを Rust の単体テストで検証している
  - VideoFrame: ピクセルフォーマットごとのプレーンレイアウト、`copy_to` の rect / layout / format 指定、フォーマット変換とスケーリング (tests/test_video_frame.py / tests/test_encoder_scaling.py と同じ観点)
  - 「振る舞いの基準」で直す 5 点: RGB / BGR の純色を I420 に変換したときの U / V の値、奇数解像度のプレーンレイアウト、visible_rect 指定時のプレーンのオフセット、rect を省略した `copy_to` / `allocation_size` が visible_rect を対象にすること、エンコーダー入力の変換で visible_rect を切り出すこと、format 指定時の rect / layout の適用、255 を超える数値を含む codec 文字列のエラー
  - AudioData: サンプルフォーマットごとの `copy_to`、S16 と F32 の相互変換、未対応の組み合わせがエラーになること
  - codec 文字列のパース (tests/test_codec_parser.py と同じ観点)
- 以下の性質を noprop の PBT で検証している
  - I420 から NV12、NV12 から I420 へ変換すると元のデータとビット単位で一致する
  - S16 から F32、F32 から S16 へ変換すると、-32767 から 32767 の値は元に戻る (-32768 は -32767 になるため単体テストで固定する)
  - codec 文字列: PBT 側でサンプリングしたパラメータから文字列を組み立て、パース結果が元のパラメータと一致する。文字列の組み立てはテストコードに置き、公開 API には追加しない
- 本 issue のコミットで pre-commit と pre-push の prek のフックが通る
  - `prek run --all-files` は、本 issue と関係のない既存ファイル (`third_party/NvCodec/` の行末空白や `.clang-format` の check-yaml など) で develop の時点から失敗するため、完了条件にしない
- 既存の Python テスト (`make develop` の後に `UV_NO_SYNC=1 uv run pytest tests/ --timeout=10`) が引き続きすべて通る

## 解決方法

### 追加したもの

- ルートに仮想 workspace の `Cargo.toml` と `rust-toolchain.toml` (channel 1.95、rustfmt / clippy) を追加し、`crates/webcodecs-core/` にコアクレート `webcodecs_core`、`crates/webcodecs-core/pbt/` に PBT のクレート `webcodecs_core_pbt` を置いた。コアクレートの依存は `shiguredo_libyuv` だけ
- `src/` のモジュール
  - `video_frame.rs`: `VideoFrame` / `VideoFrameBufferInit` / `VideoFrameCopyToOptions`。W3C WebCodecs の 9.4.2 のコンストラクタ、9.4.5 / 9.4.6 の「Parse Visible Rect」「Verify Rect Offset Alignment」「Parse VideoFrameCopyToOptions」「Compute Layout and Allocation Size」「Parse Rotation」の手順で検査する
  - `frame_buffer.rs` (非公開): プレーンを詰めて並べたピクセルデータ、layout の計算、フォーマット変換、スケーリング
  - `video_scaler.rs`: エンコーダーの入力を作る `scale_to_i420` / `scale_to_nv12`。visible_rect を切り出してからスケーリングし、変換する
  - `audio_data.rs`: `AudioData` / `AudioSampleFormat` / `AudioDataInit` / `AudioDataCopyToOptions`。9.2.5 の「valid AudioDataInit」と「Compute Copy Element Count」の手順で検査し、S16 と F32 の相互変換と `convert_format` を持つ
  - `encoded_video_chunk.rs` / `encoded_audio_chunk.rs`: 8.1 / 8.2 の EncodedVideoChunk / EncodedAudioChunk
  - `codec_string.rs`: AV1 / AVC / HEVC / VP8 / VP9 の codec 文字列のパース (`parse_codec_string`)
  - `types.rs`: `VideoPixelFormat`、`PlaneLayout`、`DomRect`、`VideoColorSpace` と 7.x の列挙型
  - `error.rs`: `Error` (`InvalidState` / `InvalidArgument` / `NotSupported` / `Libyuv`)。それぞれ InvalidStateError、TypeError / RangeError、NotSupportedError に相当し、`Libyuv` は検証を通った後の libyuv の失敗を表す
- `.github/workflows/rust.yml`: ubuntu-24.04 / ubuntu-24.04-arm / macos-26 / windows-2025-vs2026 で cargo fmt / clippy / doc / test を実行する
- `prek.toml`: pre-commit に cargo fmt / clippy、pre-push に cargo test を追加し、`.gitignore` に `target/` を追加した

### 設計判断

- ピクセルデータは、layout を指定した init でも layout どおりに読み、色差の寸法を切り上げたプレーンを詰めて並べた形で持つ。`plane` / `plane_mut` / `plane_dimensions` でプレーンごとに読み書きできる
- スケーリングは、どのフォーマットも I420 に変換してから行い、縮小を 1 回あたり縦横とも 2 分の 1 までに分けて libyuv の `FilterMode::Bilinear` で行う。拡大は縮小が終わる回にまとめる
  - C++ の `kFilterBox` を使わない理由: libyuv のボックスフィルターは 1 つの出力画素に集める入力画素の数の逆数を整数に切り捨てて使うため値が小さくなり、縦に 258 画素以上を集めると 16 ビットの合計が桁あふれし得る
  - 先に I420 にする理由: 4 バイトの画素のバイリニア補間は重みの丸めで値が小さくなり (一色の 255 が 253 になる)、3 バイトの画素の RGBScale は shiguredo_libyuv が公開していない
  - libyuv は縦横ともちょうど 2 分の 1 を 2x2 の平均、ちょうど 4 分の 3 を固定の重みの専用処理で行い、幅 1 のプレーンは補間しない
  - libyuv の ScalePlane が扱えない 32768 を超える寸法と、I422 / I444 の色差プレーンが 32768 を超える場合は `NotSupported` にする
- RGB 系から YUV への変換は BT.601 の limited range で行い、出力の color_space の行列係数を smpte170m、full_range を false にする
- visible_rect と copy_to の rect の x / y は整数で指定する。9.7 の NOTE は小数を切り捨てるとするが、「Verify Rect Offset Alignment」の文言どおり切り捨てる前の値で位置揃えを確かめる
- format を指定した copy_to の rect は coded サイズの座標で読み、位置揃えは元のフォーマットで確かめる (9.4.6 の手順 4)
- close した VideoFrame / AudioData の属性は、既存の Python の API に合わせて元の値を返す (仕様の「Close」は 0 にする)
- AudioData の S16 と F32 の変換は既存の API と同じく 32767 で対称に変換し、NaN は 0 にする。f32-planar への変換は既存の API と同じく対応しない (9.2.5 の MUST からの逸脱として doc に書いた)
- codec 文字列は各コーデックの登録が参照する資料 (AV1-ISOBMFF、RFC 6381、ISO/IEC 14496-15 の E.3、VP binding) の書式と値の組み合わせを検査し、エラーは `NotSupported` で返す。予約済みの値は、AV1 の seq_profile 3 から 7 と VP9 の chromaSubsampling 4 から 7 を除いて受け付ける。VP9 の level の「Undefined」の 0 は、7.4 が求める level の曖昧でなさを満たさないため受け付けない
- `VideoPixelFormat::from_name` は、W3C WebCodecs の VideoPixelFormat にあって対応していない名前を `NotSupported`、それ以外の未知の名前を `InvalidArgument` にする
- 「振る舞いの基準」の 5 点は C++ の振る舞いを移さず、正しい振る舞いで実装した

### テスト

- 単体テスト: `tests/test_video_frame.rs` / `test_video_scaler.rs` / `test_types.rs` / `test_error.rs` / `test_audio_data.rs` / `test_codec_string.rs` / `test_encoded_video_chunk.rs` / `test_encoded_audio_chunk.rs`。private な `next_scale_step` は `frame_buffer.rs` の `#[cfg(test)]` で全組み合わせを確かめる
- PBT (`pbt/tests/`): `prop_video_frame.rs` (I420 と NV12 の往復、copy_to と参照実装の一致、rotation)、`prop_video_scaler.rs` (寸法と一色の保存、2 分の 1 の縮小の値、YUV と RGB の変換の値)、`prop_audio_data.rs` (S16 と F32 の往復、copy_to と参照実装の一致)、`prop_codec_string.rs` (組み立てた codec 文字列のパース、書式にない文字の拒否)。カバレッジゲートを `pbt/src/lib.rs` の `assert_gates` で確かめる
- 既存の Python テスト (`UV_NO_SYNC=1 uv run pytest tests/ --timeout=10`) は 341 件が通り、108 件はハードウェアが必要なためスキップされた
- `.github/workflows/rust.yml` の全 runner での `cargo test` は、この issue の PR の CI で確かめる

### 0018 への引き継ぎ

- 0008 で変わる振る舞いの `CHANGES.md` への記載、docs への記載、`Error` の Python の例外への対応付け、PyO3 層で決めること (numpy 配列の形と連続性、metadata、frozen と `&mut self` など)、Python テストの期待値の修正、prek の tombi を、0018 の「0008 から引き継ぐ作業」に書いた
