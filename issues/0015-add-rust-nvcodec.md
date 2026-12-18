# Rust コアクレートに NVIDIA Video Codec SDK の VideoEncoder / VideoDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-rust-nvcodec
- Polished: {YYYY-MM-DD}
- Deps-Open: 0011
- Deps-Closed: 0013

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、NVIDIA Video Codec SDK による H.264 / H.265 / AV1 のエンコードと、H.264 / H.265 / AV1 / VP9 / VP8 のデコードを shiguredo_nvcodec を使って Rust コアクレートに実装する。

shiguredo_nvcodec は CUDA ヘッダーが見つからない場合に同梱のスタブにフォールバックするため、ビルド時の CUDA Toolkit (現行の `find_package(CUDAToolkit REQUIRED)`) が不要になる。

## 現状

- ビルド時に `USE_NVIDIA_CUDA_TOOLKIT` を有効にしたときだけ組み込まれる (`CMakeLists.txt`)
- `src/dyn/dyn.h` の仕組みで libcuda.so.1 / libnvcuvid.so.1 / libnvidia-encode.so.1 を dlopen するため、GPU がない環境でも import できる
- エンコーダー (`src/bindings/video_encoder_nvidia.cpp`)
  - プリセットは P1 / P4、チューニングは `NV_ENC_TUNING_INFO_LOW_LATENCY`、`frameIntervalP = 1` (B フレームなし)
  - レート制御は CBR / VBR で、`maxBitRate` は平均ビットレートの 1.5 倍
  - 入力は NV12。他のフォーマットや解像度の違いは libyuv の `scale_to_nv12` で変換する
  - key_frame は `NV_ENC_PIC_FLAG_FORCEIDR`、flush は `NV_ENC_PIC_FLAG_EOS`
  - 出力は Annex B 固定。description は `VideoEncoder::build_nvenc_description` で SPS / PPS から生成する
  - quantizer の指定は無視している
- デコーダー (`src/bindings/video_decoder_nvidia.cpp`)
  - `CUVID_PKT_TIMESTAMP` で入力の timestamp を渡し、表示順に並んだ `disp_info->timestamp` を出力フレームに付ける
  - `CUVID_PKT_DISCONTINUITY` と `CUVID_PKT_ENDOFSTREAM` を使う
- 関連する Python テスト: tests/test_nvidia_video_codec.py / test_hwa.py

### shiguredo_nvcodec に足りないもの

Cargo.toml のバージョンは 2026.3.0-canary.0 (安定版は 2026.2.0)。

| 現行の機能 | shiguredo_nvcodec の状況 |
|---|---|
| 初期化時の `maxBitRate` | `EncoderConfig` は `average_bitrate` のみ。`max_bitrate` は `ReconfigureParams` にしかない |
| デコーダーの timestamp を表示順で引き継ぐ | 入力順に割り当てた値を出力に付けるため、リオーダーのあるストリームでずれる可能性がある (要確認) |
| `CUVID_PKT_DISCONTINUITY` | パケットのフラグを指定できない |
| エンコーダーが満杯のときに待つ | 未回収のフレームが一定数を超えると encode が "encoder buffer is full" エラーを返す |
| デコードだけなら NVENC のライブラリがなくても使える | `CudaLibrary::load` が libnvidia-encode.so.1 を常にロードするため、ないと失敗する |

## 設計方針

- 着手前に、上記の機能追加を nvcodec-rs で行い、安定版としてリリースしておく
- 依存は Linux x86_64 ターゲット限定で追加する。現行の `USE_NVIDIA_CUDA_TOOLKIT` のような有効化の切り替えはなくす
- ランタイムのライブラリが見つからない場合は、import は成功し、configure 時にエラーにする (現行と同じ)
- VideoEncoder / VideoDecoder は 0011 の基盤を使い、description の生成は 0013 の処理を使う
- 0011 と同じく、encode に渡されたフレームは visible_rect の領域を切り出してから configure の width / height に合わせる (0008 の `scale_to_nv12` を使う)
- 0011 と同じく、configure の width / height にコーデックが扱える上限を設け、超える設定は `is_config_supported` で supported を false にし、configure をエラーにする
- 出力形式は現行と同じ Annex B のみとする。長さ前置形式の選択は 0001 で扱う
- encode が満杯で待つ間は、ワーカースレッドで待つ。API 側のスレッドを止めない
- `get_video_codec_capabilities` は現行と同じく NVIDIA を返さない (tests/test_codec_capabilities.py が前提にしている)

## 完了条件

- NVIDIA GPU のある Linux x86_64 環境で、以下を Rust のテストで検証して `cargo test` が通る
  - H.264 / H.265 / AV1 のエンコードとデコードのラウンドトリップ
  - VP8 / VP9 のデコード (0011 のエンコーダーで作ったストリームを使う)
  - B フレームを含むストリームのデコードで timestamp が正しく対応すること
  - key_frame の強制と flush
  - configure の width / height の上限を超える設定のエラー
- GPU のない環境でもビルドとテストの実行ができ、NVIDIA を使うテストは configure のエラーを確認する
