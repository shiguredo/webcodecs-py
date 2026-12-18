# Rust コアクレートに Intel VPL の VideoEncoder / VideoDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-intel-vpl
- Polished: {YYYY-MM-DD}
- Deps-Open: 0011
- Deps-Closed: 0013

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、Intel VPL による H.264 / H.265 のエンコードとデコードを shiguredo_vpl を使って Rust コアクレートに実装する。

## 現状

- Linux では常に組み込まれる (`CMakeLists.txt` の `INTEL_VPL_ENABLED`)。x86_64 と arm64 の両方が対象
- libvpl を dlopen するため、Intel GPU がない環境でも import できる
- エンコーダー (`src/bindings/video_encoder_intel_vpl.cpp`)
  - `MFXLoad` でハードウェア実装 (`MFX_IMPL_TYPE_HARDWARE`) を選ぶ。アダプタは自動で選ばれる
  - レート制御は CBR / VBR。`TargetKbps` と `MaxKbps` (平均の 1.5 倍) を `mfxU16` にキャストして設定している
  - `AsyncDepth = 1`、`GopRefDist = 1`
  - `mfxExtCodingOption` で `AUDelimiter = OFF` / `MaxDecFrameBuffering = 1`、`mfxExtCodingOption2` で `RepeatPPS = ON` を設定する
  - 出力は Annex B 固定。description は `VideoEncoder::build_vpl_description` で SPS / PPS から生成する
- デコーダー (`src/bindings/video_decoder_intel_vpl.cpp`) は `AsyncDepth = 1` で H.264 / H.265 をデコードする
- 関連する Python テスト: tests/test_intel_vpl.py / test_hwa.py / test_codec_capabilities.py

### shiguredo_vpl で足りないもの

バージョンは 2026.5.0、MSRV は 1.95。対応ターゲットは Linux x86_64 のみ (`src/lib.rs` の `compile_error!`)。

| 現行の機能 | shiguredo_vpl の状況 |
|---|---|
| アダプタの自動選択 | `AdapterSelector::DrmRenderNode` で `/dev/dri/renderD<N>` を指定する必要がある |
| `AUDelimiter` / `MaxDecFrameBuffering` / `RepeatPPS` | 拡張バッファは LookAheadDepth や QVBR などのみで、これらは設定できない |

`AsyncDepth` は `async_depth` で設定できるが、既定値は 4 なので `Some(1)` を明示する必要がある。

## 設計方針

- 着手前に、上記の機能追加を vpl-rs で行い、リリースしておく
- 依存は Linux x86_64 ターゲット限定で追加する
  - shiguredo_vpl は Linux arm64 に対応していないため、移行後は Linux arm64 で Intel VPL が使えなくなる。Intel の GPU を載せた arm64 の Linux 環境は想定しにくいため、これを受け入れる
- shiguredo_vpl は libvpl のディスパッチャーを静的リンクし、実装ランタイムは実行時に読み込む。Intel GPU がない環境でも import できることを確認する
- VideoEncoder / VideoDecoder は 0011 の基盤を使い、description の生成は 0013 の処理を使う
- 0011 と同じく、encode に渡されたフレームは visible_rect の領域を切り出してから configure の width / height に合わせる (0008 の `scale_to_i420` / `scale_to_nv12` のうち、Intel VPL の入力のフォーマットに合うものを使う)
- 0011 と同じく、configure の width / height にコーデックが扱える上限を設け、超える設定は `is_config_supported` で supported を false にし、configure をエラーにする
- 出力形式は現行と同じ Annex B のみとする。長さ前置形式の選択は 0001 で扱う
- `get_video_codec_capabilities` の Intel VPL の判定もここで移植する

## 完了条件

- Intel GPU のある Linux x86_64 環境で、以下を Rust のテストで検証して `cargo test` が通る
  - H.264 / H.265 のエンコードとデコードのラウンドトリップ
  - key_frame の強制と flush
  - 出力ストリームに AUD が含まれず、キーフレームごとに PPS が含まれること
  - configure の width / height の上限を超える設定のエラー
- Intel GPU のない Linux x86_64 環境でも、ビルドとテストの実行ができる
