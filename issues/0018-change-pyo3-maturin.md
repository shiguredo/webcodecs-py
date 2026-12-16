# PyO3 + maturin に切り替えて C++ 実装を削除する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/change-pyo3-maturin
- Polished: {YYYY-MM-DD}
- Deps-Open: 0008, 0009, 0010, 0011, 0012, 0013, 0014, 0015, 0016, 0017

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の最後の段階として、0008 から 0016 で実装した Rust コアクレートを PyO3 で Python に公開し、ビルドを scikit-build-core + nanobind から maturin に切り替え、C++ 実装を削除する。

## 現状

### ビルドと配布

- `pyproject.toml` の build-backend は `scikit_build_core.build`。`CMakeLists.txt` が `nanobind_add_module` で `webcodecs_ext` を作り、依存ライブラリを `ExternalProject_Add` でビルドする
- `.pyi` は `nanobind_add_stub` で生成して wheel に同梱しており、git 管理外
- `.github/workflows/wheel.yml` のビルド対象
  - macOS 26 / 15 の arm64
  - Ubuntu 24.04 / 22.04 の x86_64 / arm64。runner 上で直接ビルドし、`auditwheel repair --only-plat` を通す
  - Windows x86_64。nanobind のビルドの問題で 3.14t を除外している
  - Python 3.12 / 3.13 / 3.14 / 3.14t
- Linux x86_64 では CUDA Toolkit 13.0.2 をセットアップし、`USE_NVIDIA_CUDA_TOOLKIT` を有効にしてビルドしている

### バインディング層

- `src/bindings/*.cpp` の nanobind で 35 のクラスと 16 の enum を公開し、`nb::sig` で型を指定している
- エンコーダー・デコーダーはワーカースレッドから GIL を取得して output / error / dequeue のコールバックを呼ぶ
- `src/webcodecs/__init__.py` が拡張モジュールを再エクスポートし、TypedDict と `get_video_codec_capabilities` を定義している

## 設計方針

### バインディング

- PyO3 0.30 のバインディングクレートを `crates/` 配下に追加し、0008 の workspace に入れる。拡張モジュール名は現行と同じ `webcodecs.webcodecs_ext` とする
- モジュールには `#[pymodule(gil_used = false)]` を明示する
- `#[pyclass]` には Send + Sync が必要。コアクレートの型はワーカースレッドへのチャネルとアトミック型で状態を持つので、`frozen` で保持する
- コールバックのクロージャでは GIL を取得して Python の callable を呼ぶ。インタプリタの終了処理中に呼ばれても panic しないようにする
- encode / decode / flush / reset / close は GIL を解放してから呼ぶ。コールバックで GIL を取得するワーカースレッドとデッドロックしないようにするため
- numpy の ndarray は rust-numpy で受け渡す
- PyO3 の enum は `enum.Enum` を継承しないため、テストが使っている `.name` や dict のキーとしての利用などの互換性を確認し、必要な属性を実装する
- `.pyi` は PyO3 の `experimental-inspect` と maturin の `--generate-stubs` で生成する (mp4-py と同じ方法)。nanobind の `nb::sig` で指定していた TypedDict の型は `#[pyo3(signature = ...)]` で指定する
- `src/webcodecs/__init__.py` の TypedDict はそのまま残す

### ビルドと配布

- `pyproject.toml` の build-backend を maturin にし、Python パッケージは現行と同じ `src/webcodecs/` に置く
- abi3 は使わず、現行と同じく Python のバージョンごとの wheel を作る
- Linux は現行と同じく Ubuntu の runner 上でビルドして auditwheel を通す
  - shiguredo の Rust クレートの prebuilt は `/etc/os-release` で Ubuntu 22.04 / 24.04 / 26.04 を判定し、それ以外では panic する (例: opus-rs の `build.rs`)。そのため manylinux のコンテナではビルドできない
- bindgen を使うクレート (vpl-rs / nvcodec-rs / video-toolbox-rs / audio-toolbox-rs) のために、runner に libclang を用意する
- CUDA Toolkit のセットアップと `USE_NVIDIA_CUDA_TOOLKIT` は不要になるので削除する
- Windows の 3.14t も対象に加える
- sdist は現行と同じく作らない

### 削除するもの

- `src/bindings/`、`src/dyn/`、`third_party/NvCodec/`、`CMakeLists.txt`、`deps.json`、`.clang-format`
- `pyproject.toml` の scikit-build-core / nanobind / meson の設定
- `Makefile` の C++ 向けのターゲット (`format` の clang-format など)

### 規約とドキュメント

- THIRD_PARTY_LICENSES.md を新しい依存に合わせて更新する
- docs/PYTHON_INTERFACE.md の API の変更点を更新する
- `CHANGES.md` の `## develop` に `[CHANGE]` として記載する。Windows で VP8 / VP9 と 3.14t が使えるようになることと、Linux arm64 で Intel VPL が使えなくなること (0016) も記載する

### 0008 から引き継ぐ作業

- VideoFrame の `metadata` を PyO3 層で保持し、`clone` などで作る新しいフレームへ引き継ぐ。コアクレートは任意の Python オブジェクトを持たないため。C++ は `clone` / `convert_format` / `create_encoder_copy` で引き継いでいる
- 0008 で C++ の振る舞いを移さずに直した 5 点を、`CHANGES.md` の `## develop` に `[FIX]` として記載する。特に RGB / BGR は、入れ替わりを利用者側で補正していた場合に結果が変わる
  - RGB と BGR の R と B の入れ替わり
  - 奇数解像度の色差プレーン
  - visible_rect を指定したフレーム: プレーンのオフセット、rect を省略した `copy_to` / `allocation_size` が WebCodecs 仕様どおり visible_rect を対象にすること、エンコーダーの入力で visible_rect を切り出すこと
  - format 指定時の `copy_to` の rect / layout
  - codec 文字列の数値の桁あふれ
- `tests/test_video_frame.py` の `test_video_frame_allocation_size_with_coded_dimensions` の期待値を、WebCodecs 仕様どおり visible_rect 基準に直す。現在は options なしの `allocation_size()` に coded サイズを期待しているが、仕様の「Parse VideoFrameCopyToOptions」は rect を省略したときの領域を visibleRect とする
- tombi の lint / format を `prek.toml` に追加する。`Cargo.lock` と `uv.lock` は対象外にする
  - 0008 では、`pyproject.toml` の `[[tool.dynamic-metadata]]` が tombi の lint で失敗するため追加を見送っている。maturin への移行でこの設定がなくなった後に追加する
  - 0009〜0016 で追加した `Cargo.toml` や `rust-toolchain.toml` も含めて既存の TOML 全体を tombi で検査するため、`prek run --all-files` で確認する
- `prek run --all-files` を通す
  - 0008 の時点で失敗していた原因のうち、`third_party/NvCodec/` / `src/bindings/` / `.clang-format` は本 issue で削除する
  - 残る `.vscode/settings.json` / `.markdownlint.jsonc` / `VERSION` の末尾改行は本 issue で直す。`VERSION` が maturin への移行で不要になる場合は削除する

### 0009 から引き継ぐ作業

- 0009 で変わった AudioEncoder / AudioDecoder の振る舞いを、以下の種別で `CHANGES.md` の `## develop` に記載する
  - VideoEncoder / VideoDecoder も同じ実行基盤を使うが、C++ の現状が音声と異なる (エラー時に error のコールバックを呼んで処理を続ける、VideoDecoder は closed のときの reset がすでにエラーになるなど) ため、動画の変化は 0011 で整理してこの節に追記する
  - `[CHANGE]` close / reset で保留中の encode / decode を破棄し、output を出さない。AudioDecoder の close は flush しない
  - `[CHANGE]` closed のときの close / reset が InvalidStateError になる。現行は close が何もせずに戻り、reset は state を unconfigured に戻す
  - `[CHANGE]` dequeue のコールバックは、ワーカースレッドがタスクを取り出すたびに 1 回と、reset / close / エラーで空でないキューを破棄したときに 1 回呼ばれる。現行は encode / decode のたびに呼び出し元のスレッドで 1 回と、出力したパケットごとにワーカースレッドで 1 回呼ばれる
  - `[FIX]` encode / decode の失敗で error のコールバックが呼ばれ、state が closed になる。現行は例外がワーカースレッドの外へ出てプロセスが終了する
  - `[FIX]` output のコールバックの中から close / reset を呼べる。現行は AudioEncoder の close と、AudioEncoder / AudioDecoder の reset が `Resource deadlock avoided` の例外になり、AudioDecoder の close は戻らない
  - `[FIX]` output のコールバックの中から呼んだ flush は、すぐ InvalidStateError を返す。現行は自分自身の完了を待ち続けて戻らない
  - `[FIX]` Opus: 1 回の encode で多くのパケットを出すときの timestamp の桁あふれを直す。パケットの先頭位置が 4295 サンプル以上になると起きる (48kHz では 6 パケット目、8kHz では 28 パケット目から)
  - `[FIX]` Opus: EncodedAudioChunk の duration が 0 から 20000 マイクロ秒になる
- PyO3 層の Drop では、GIL を解放してからコアクレートの型を Drop する。ワーカースレッドがコールバックで GIL を待っている間に、GIL を保持したまま join してデッドロックしないようにするため (0004 のデストラクタ経路)
- 0004 のデストラクタ経路 (エンコーダーやデコーダーへの最後の参照を、コールバックの実行中に GIL を保持したスレッドから手放す) のデッドロックが起きないことを確認する Python テストを追加する

### 0013 から引き継ぐ作業

- `AVCNalUnitType` / `HEVCNalUnitType` は PyO3 層で定義する。コアクレートは nal_unit_type を整数で返す
- コアクレートの H.264 / H.265 のパース関数が返すエラーは、docs/PYTHON_INTERFACE.md の「エラー処理」どおり `ValueError` にする
- 0013 で直した H.264 / H.265 の振る舞いを、以下の種別で `CHANGES.md` の `## develop` に記載する
  - `[FIX]` H.265 の SPS で sub-layer の profile_tier_level を読み飛ばす。現行は `sps_max_sub_layers_minus1` が 1 以上で sub-layer のフラグが立っていると、寸法などがずれた値になるか `RuntimeError` になる
  - `[FIX]` H.264 / H.265 のパラメーターセットで、Exp-Golomb 符号の値のうち仕様が定数で示す値域を外れる値と、符号化サイズ以上のクロップと、寸法の計算が桁あふれする値を `ValueError` にする。`parse_*_annexb` / `parse_*_description` では、そのパラメーターセットを解析に失敗したものとして無視する。現行は値域を検査せずに返し、255 を超える値は 8 ビットに切り詰める。寸法は、クロップが符号化サイズと等しければ 0 を返し、それを超えるか計算が桁あふれすると桁あふれした値を返す
  - `[FIX]` `parse_avc_sps` / `parse_avc_pps` / `parse_hevc_vps` / `parse_hevc_sps` / `parse_hevc_pps` に途中で切れたデータを渡したときに `ValueError` にする。`parse_*_annexb` / `parse_*_description` では、そのパラメーターセットを無視する。現行は `RuntimeError` になるが、H.265 の SPS は bit depth より後ろで、H.264 の SPS は VUI の一部の位置で切れていても成功する
  - `[FIX]` `parse_avc_description` / `parse_hevc_description` で、途中で切れた description は切れた位置で解析をやめる。現行は切れた位置からずれたまま読み直し、SPS の中身から PPS の解析結果を作り出すことがある
  - `[FIX]` `parse_avc_description` で、長さ 0 の SPS / PPS を飛ばして次の要素を読む。現行は、SPS の配列の途中に長さ 0 の SPS があると次の SPS の長さ欄の上位バイトを PPS の個数として読み、長さ 0 の PPS があるとそれより後ろの PPS を読まない
  - `[FIX]` `HEVCSpsInfo.framerate` を VUI の timing info から返す。現行は常に `None` になる
  - `[FIX]` `HEVCNalUnitHeader.is_irap` と `is_key_frame` を、nal_unit_type が 22 / 23 (RSV_IRAP_VCL22 / RSV_IRAP_VCL23) のときも真にする
  - `[FIX]` NVIDIA / Intel VPL の H.265 の description (hvcC) の profile / level / 互換フラグ / chromaFormat / bitDepth を SPS から設定する。現行は固定値で、Main10 などで誤る
  - `[FIX]` NVIDIA / Intel VPL の H.264 の description (avcC) に、profile_idc が 66 / 77 / 88 以外のときに必要な chroma_format / bit depth の欄を書く
  - 上の NVIDIA / Intel VPL の 2 件は、0015 / 0016 で description の生成を 0013 の処理に切り替えた時点で変わる。この注記は `CHANGES.md` には書かない

### 既存の issue

- 0004 / 0006 / 0007 は C++ のワーカースレッド実装の不具合で、C++ 実装の削除によってなくなる。0009 の設計で同じ問題を防いでいることを、既存の tests/test_*_close_reset_deadlock.py と「0009 から引き継ぐ作業」で追加するデストラクタ経路のテストが通ることで確認したうえで closed にする
- 0005 (VideoDecoder の reset 後の state) は 0009 / 0011 の実装で仕様どおりになるので、Python のテストで確認したうえで closed にする

## 完了条件

- `uv build --wheel` で wheel をビルドでき、`.pyi` が同梱されている
- macOS / Ubuntu / Windows で `UV_NO_SYNC=1 uv run pytest --timeout=10` がすべて通る。free-threading の 3.14t を含む
- `uv run ty check` が通る
- `.github/workflows/wheel.yml` で全プラットフォームの wheel がビルドできる
- リポジトリに C++ のソース、CMake、nanobind の設定が残っていない
- THIRD_PARTY_LICENSES.md、docs/PYTHON_INTERFACE.md、CHANGES.md を更新している
- 「0008 から引き継ぐ作業」がすべて済んでおり、tombi を含む `prek run --all-files` が通る
- 「0009 から引き継ぐ作業」がすべて済んでいる
- 「0013 から引き継ぐ作業」がすべて済んでいる
- 0004 / 0005 / 0006 / 0007 を closed にしている
