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

- AGENTS.md の C++ / nanobind 向けの規約を Rust / PyO3 向けに書き換える (「Python ではなく C++ で機能を実装すること」、pyi スタブの生成、`make format`、ビルド手順など)
- THIRD_PARTY_LICENSES.md を新しい依存に合わせて更新する
- docs/PYTHON_INTERFACE.md の API の変更点を更新する
- `CHANGES.md` の `## develop` に `[CHANGE]` として記載する。Windows で VP8 / VP9 と 3.14t が使えるようになることと、Linux arm64 で Intel VPL が使えなくなること (0016) も記載する

### 既存の issue

- 0004 / 0006 / 0007 は C++ のワーカースレッド実装の不具合で、C++ 実装の削除によってなくなる。0009 の設計で同じ問題を防いでいることを、既存の tests/test_*_close_reset_deadlock.py が通ることで確認したうえで closed にする
- 0005 (VideoDecoder の reset 後の state) は 0009 / 0011 の実装で仕様どおりになるので、Python のテストで確認したうえで closed にする

## 完了条件

- `uv build --wheel` で wheel をビルドでき、`.pyi` が同梱されている
- macOS / Ubuntu / Windows で `NO_UV_SYNC=1 uv run pytest --timeout=10` がすべて通る。free-threading の 3.14t を含む
- `uv run ty check` が通る
- `.github/workflows/wheel.yml` で全プラットフォームの wheel がビルドできる
- リポジトリに C++ のソース、CMake、nanobind の設定が残っていない
- AGENTS.md、THIRD_PARTY_LICENSES.md、docs/PYTHON_INTERFACE.md、CHANGES.md を更新している
- 0004 / 0005 / 0006 / 0007 を closed にしている
