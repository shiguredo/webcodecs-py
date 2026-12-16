# Rust コアクレートに H.264 / H.265 のビットストリーム処理を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-avc-hevc-bitstream
- Polished: {YYYY-MM-DD}
- Deps-Open: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、H.264 / H.265 のビットストリーム処理を Rust コアクレートに実装する。対象はパーサ、description (avcC / hvcC) の生成、Annex B と長さ前置形式の相互変換。

これらは次の 2 つに必要になる。

- 独自拡張として Python に公開しているパーサ関数の移植
- 0014 / 0015 / 0016 の H.264 / H.265 対応エンコーダー・デコーダーでの共通処理

## 現状

### Python に公開しているパーサ (docs/PYTHON_INTERFACE.md の独自拡張)

- `src/bindings/avc_parser.cpp`: `parse_avc_annexb` / `parse_avc_description` と、内部の `parse_avc_sps` / `parse_avc_pps` / `parse_avc_nal_unit_header`
- `src/bindings/hevc_parser.cpp`: `parse_hevc_annexb` / `parse_hevc_description` と、内部の `parse_hevc_vps` / `parse_hevc_sps` / `parse_hevc_pps` / `parse_hevc_nal_unit_header`
- `src/bindings/bitstream_reader.h` (Exp-Golomb を含むビット単位の読み出し)
- 関連する Python テスト: tests/test_avc_parser.py / test_hevc_parser.py / prop_avc_parser.py / prop_hevc_parser.py

### エンコーダー・デコーダー内部の処理

- `src/bindings/nal_utils.h` の `find_annexb_nal_units`: Annex B から NAL ユニットの位置を取り出す
- description の生成がエンコーダーごとに分かれている
  - Apple Video Toolbox: `video_encoder_apple_video_toolbox.cpp` の `extract_description` (CMFormatDescription から取得)
  - NVIDIA: `video_encoder_nvidia.cpp` の `VideoEncoder::build_nvenc_description` (SPS / PPS から生成)
  - Intel VPL: `video_encoder_intel_vpl.cpp` の `VideoEncoder::build_vpl_description` (SPS / PPS から生成)
- Apple Video Toolbox のデコーダーは Annex B 入力からパラメーターセットを取り出して format description を作っている (`video_decoder_apple_video_toolbox.cpp` の `create_format_description`)

### 既存の Rust 実装

shiguredo_mp4 の `bitstream` モジュール (`mp4-rs/src/bitstream/h264.rs` / `h265.rs`) に Annex B の分割、長さ前置形式との相互変換、SPS の解析、avcC / hvcC の生成がある。ただし以下が足りないため、パーサの移植には使えない。

- PPS / VPS の解析がない
- SPS の VUI (framerate) を読まない
- 寸法の上限が u16

## 設計方針

- C++ のパーサを Rust コアクレートに移植する。パースする項目と Python に返す情報は現行と同じにする
- Annex B の分割、長さ前置形式との相互変換、avcC / hvcC の生成も同じモジュールに実装し、0014 / 0015 / 0016 から共通に使う
- 入力は信頼できないバイト列なので、パースでパニックしないこと、サイズを示す値で事前にメモリを確保しないことを守る (shiguredo-rust の `Vec::with_capacity` の規約)
- shiguredo_mp4 には依存しない。PPS / VPS の解析などを mp4-rs に追加するより、WebCodecs 用途の処理として webcodecs-py に閉じる方が依存が少ない

## 完了条件

- 以下を Rust のテストで検証し、`cargo test` が CI で通る
  - tests/test_avc_parser.py / test_hevc_parser.py と同じ観点の単体テスト
  - tests/prop_avc_parser.py / prop_hevc_parser.py と同じ観点の noprop による PBT
  - Annex B と長さ前置形式の相互変換、avcC / hvcC の生成と解析のラウンドトリップ
- cargo-fuzz のターゲットを `fuzz/` に追加し、パーサが任意の入力でパニックしないことを確認している
- 既存の Python テストが引き続きすべて通る
