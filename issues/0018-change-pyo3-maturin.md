# PyO3 + maturin に切り替えて C++ 実装を削除する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/change-pyo3-maturin
- Polished: {YYYY-MM-DD}
- Deps-Open: 0010, 0011, 0012, 0014, 0015, 0016, 0023
- Deps-Closed: 0008, 0009, 0013, 0017, 0019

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
- `#[pyclass]` には Send + Sync が必要。コアクレートの AudioEncoder / AudioDecoder はワーカースレッドへのチャネルと Mutex で状態を持ち、メソッドを `&self` で受けるので、`frozen` で保持する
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
- `.github/workflows/wheel.yml` の `on` に `push` を戻す。0019 で C++ の wheel を push でビルドしないように外している
  - `paths-ignore` は `**.md` だけにする。外す前の `test/**` は存在しないディレクトリを指していた。Python のテスト (`tests/`) の変更でも wheel をビルドしてテストするため、`tests/**` も除外しない
  - 0019 で `on` の上に加えた 2 行のコメント (push で動かさない理由と、リリースの手順) を削除する
  - 0019 で `CHANGES.md` の `### misc` に追加した「wheel をビルドする GitHub Actions のワークフローを push で実行しないようにする」の `[CHANGE]` が、まだ `## develop` にあれば削除する。0019 と 0018 の間のリリースでリリース済みのバージョンの節に移っていれば、そのエントリは残し、`push` を戻すことを `## develop` に新しいエントリとして記載する

### 削除するもの

- `src/bindings/`、`src/dyn/`、`third_party/NvCodec/`、`CMakeLists.txt`、`deps.json`、`.clang-format`
- `pyproject.toml` の scikit-build-core / nanobind / meson の設定
- `Makefile` の C++ 向けのターゲット (`format` の clang-format など)

### 規約とドキュメント

- THIRD_PARTY_LICENSES.md を新しい依存に合わせて更新する
- docs/PYTHON_INTERFACE.md の API の変更点を更新する
- `CHANGES.md` の `## develop` に `[CHANGE]` として記載する。Windows で VP8 / VP9 と 3.14t が使えるようになることと、Linux arm64 で Intel VPL が使えなくなること (0016) も記載する

### 0008 から引き継ぐ作業

#### CHANGES.md への記載

0008 で変わった振る舞いを、以下の種別で `CHANGES.md` の `## develop` に記載する。種別は `[CHANGE]` → `[FIX]` の順に並べる。

- `[CHANGE]` codec 文字列を仕様どおりに検査する。現行が受け付けていた次のような文字列がエラーになる
  - 省略できる項目の一部だけを書いたものと、要素が多すぎるもの (`vp09.00.10.08.01`、`av01.0.04M.08.0.112`、`av01.0.04M.08.0.112.09.16.09.0.9`)
  - profile とビット深度、色差の間引き方、モノクロ、行列係数の組み合わせが仕様にないもの (`vp09.00.10.10`、`av01.0.04M.12`、`av01.0.04M.08.0.000.01.01.01.0`、`vp09.00.10.08.01.01.01.00.00`)
  - 値の範囲の外にあるもの (`av01.0.32M.08`、`hvc1.32.6.L93.B0`、仕様にない VP9 の level の `vp09.00.12.08`、W3C WebCodecs の 7.4 が求める level の曖昧でなさを満たさない「Undefined」の VP9 の level の `vp09.00.00.08`) と、桁数が仕様と異なるもの (`vp09.0.10.08`)
  - level が 4.0 未満の AV1 の High tier (`av01.0.07H.08`)
  - 書式にない文字を含むもの (`av01.0.04M.08abc`、`avc1.42E01Exyz`、`avc1.42E01G`、`avc1.0x42E0`、`hvc1.1.6.X93`、小文字の tier の `hev1.1.6.l93.B0`)
  - 3 桁以上の HEVC の constraint flags (`hev1.1.6.L93.B00`) と、constraint flags が 6 バイトを超えるもの
- `[CHANGE]` AudioData の sample_rate / number_of_frames / number_of_channels の 0 をエラーにする (W3C WebCodecs の 9.2.5 の「valid AudioDataInit」)。現行は受け付け、sample_rate が 0 なら duration を 0 にする
- `[CHANGE]` AudioData の F32 から S16 への変換で、NaN を 0 にする。現行は 32767 になる
- `[CHANGE]` AudioData の `allocation_size` で、対応していない format への変換をエラーにする。現行は `copy_to` だけがエラーにし、`allocation_size` はサイズを返す。あわせて plane_index を書き込む format で検査する (9.2.5 の「Compute Copy Element Count」)。現行は元のフォーマットで検査する
- `[CHANGE]` VideoFrame の display サイズを省略した場合は、coded サイズではなく visible_rect の寸法を rotation に合わせて入れ替えた値にする (9.4.2 の VideoFrame のコンストラクタ)。指定した display サイズは rotation に関係なく入れ替えない。display_width と display_height の一方だけの指定はエラーにする
- `[CHANGE]` VideoFrame の rotation を最も近い 90 の倍数に正規化する (9.4.6 の「Parse Rotation」)。現行は指定した値をそのまま返す
- `[CHANGE]` VideoFrame の init を仕様どおりに検査する。現行はデータの長さが `coded_width * coded_height * 3 / 2` などとちょうど一致することだけを確かめており、次の入力が新たにエラーになる
  - coded_width / coded_height、display_width / display_height の 0
  - visible_rect の値が負か有限でない、幅か高さが 0 か切り捨てると 0、coded サイズからはみ出す (切り捨てる前の値で判定する)、x / y が整数でないか色差の間引きの比率の倍数でない
  - layout の要素数がプレーンの数と異なる、stride が 1 行分に足りない、プレーン同士が重なる、プレーンの終端が u32 の最大値を超える
  - データが必要なバイト数より短い。必要なバイト数は、layout を省略すると色差の寸法を切り上げたプレーンを詰めて並べた大きさ、指定するとプレーンの終端の最大値になる。データが長い場合は先頭から読む
  - visible_rect の getter は、指定した幅と高さを切り捨てた値を返す。現行は指定した値をそのまま返す
- `[CHANGE]` VideoFrame の `copy_to` / `allocation_size` の options を仕様どおりに検査する
  - rect は init の visible_rect と同じ条件で検査する
  - layout の要素数、stride、プレーン同士の重なり、u32 の最大値を検査する。現行は `copy_to` でも検査せずに書き込む
  - `allocation_size` は `copy_to` と同じ検査をして、rect と layout の両方を反映した大きさを返す。現行は rect を指定すると layout を無視して rect の寸法から求め、rect がなければ layout から独自の式 (I420 / NV12 の色差だけ高さを半分にする) で求め、どちらもなければ coded サイズから求める。対応していない変換を指定しても値を返す
  - close したフレームの options なしの `allocation_size()` を InvalidStateError にする (9.4.5 の allocationSize() の手順 1)。現行は値を返す
  - RGBA / BGRA / RGB / BGR のフレームでも、変換しない `copy_to(options)` で rect と layout を使えるようにする。現行は I420 / I422 / I444 / NV12 だけに対応する
- `[CHANGE]` エンコーダーの入力のスケーリングを、I420 に変換してから 1 回あたり縦横とも 2 分の 1 までに分けて縮小する方式にする。画素の値が変わる
  - これまでは I420 / I422 / I444 / NV12 / RGBA / BGRA は元のフォーマットのまま、RGB / BGR は I420 に変換してから、libyuv の `kFilterBox` で 1 回で縮小していた
  - 新しい方式の 1 回の縮小は libyuv の `kFilterBilinear` で行う。libyuv は縦横ともちょうど 2 分の 1 の縮小を 2x2 の平均で、縦横ともちょうど 4 分の 3 の縮小を 4 画素から 3 画素を固定の重みで求める専用の処理で行う
  - 変えた理由 (この行は CHANGES.md には書かない): libyuv のボックスフィルターは、1 つの出力画素に集める入力画素の数の逆数を整数に切り捨てて使うため値が小さくなり、縮小率が 2 分の 1 以上ではバイリニア補間に切り替わる。4 バイトの画素のバイリニア補間も重みの丸めで値が小さくなる (一色の 255 が 253 になる) ため、先に I420 に変換する
- `[FIX]` 次の点を WebCodecs 仕様どおりに直す。特に RGB / BGR は、入れ替わりを利用者側で補正していた場合に結果が変わる
  - RGB と BGR の R と B の入れ替わり
  - 奇数解像度の色差プレーン。読み書きする位置に加えて、init に必要なデータの長さも変わる (I420 の 3x3 は現行の 13 バイトでなく 17 バイト)
  - visible_rect を指定したフレーム: プレーンのオフセット、rect を省略した `copy_to` / `allocation_size` が WebCodecs 仕様どおり visible_rect を対象にすること、エンコーダーの入力で visible_rect を切り出すこと
  - format 指定時の `copy_to` の rect / layout
  - codec 文字列の数値の桁あふれ
- `[FIX]` VideoFrame の init の layout どおりにプレーンを読む。現行は layout をデータの長さの計算にだけ使い、プレーンは詰めて並べたものとして読む
- `[FIX]` HEVC の codec 文字列の profile_space の英字 (`A` / `B` / `C`) を読む。現行は `hev1.A2.4.L120` の general_profile_idc を読めずに 0 にし、Apple Video Toolbox、NVIDIA、Intel VPL のエンコーダーが誤ったプロファイルを選ぶ
- `[FIX]` AudioData の `allocation_size` / `copy_to` で、frame_offset + frame_count が u32 で桁あふれする値をエラーにする。現行は検査をすり抜ける
- `[FIX]` 色差プレーンの幅か高さが 32768 を超える I422 / I444 のフレームを、エンコーダーの入力で I420 / NV12 にするときにエラーにする。現行は libyuv の `I422ToI420` / `I444ToI420` の失敗を無視し、色差を書き込まないまま符号化する
- `[FIX]` numpy 配列の外を読み書きしていたのをエラーにする。PyO3 層で配列のバイト長と連続性を確かめてからコアクレートに渡すことで直す
  - AudioData の data: 現行は shape だけを照合して dtype を見ずに number_of_frames × 1 フレームのバイト数を読むため、1 サンプルより小さい dtype (uint8 の配列を F32 として渡すなど) では配列の外を読む
  - copy_to の書き込み先: 現行の AudioData / VideoFrame / EncodedVideoChunk / EncodedAudioChunk は、`nbytes` (VideoFrame は `shape(0) * itemsize`) だけを見て配列の先頭から連続して書き込むため、連続していない配列 (負のストライドのビューなど) では配列の外を書き換える

#### docs/PYTHON_INTERFACE.md への記載

- `copy_to` で format を指定したときの rect は、変換後のフレームの座標ではなく coded サイズの座標で読む。仕様の「Convert to RGB frame」からの逸脱
- visible_rect と rect の x / y は整数で指定する。仕様の 9.7 の NOTE は小数を切り捨てるとするが、「Verify Rect Offset Alignment」の文言どおり切り捨てる前の値で位置揃えを確かめる。切り捨てると 0 になる幅と高さはエラーにする
- AudioData の `copy_to` の format は S16 と F32 の相互変換だけに対応し、仕様が必ず対応するよう求める f32-planar への変換には対応しない

#### Error を Python の例外に対応付ける

コアクレートは引数の誤りを `InvalidArgument`、対応していない値を `NotSupported`、close 済みの操作を `InvalidState` で返す。現行のテストは次を期待しており、variant ごとの一律の対応付けでは両立しないため、呼び出し箇所ごとに対応付ける。テストが確かめていない経路でも例外の型が変わる場合は、`[CHANGE]` として `CHANGES.md` に記載する。

- `tests/test_codec_parser.py`: 不正な codec 文字列で `ValueError` と `Invalid codec string` を含むメッセージ。コアクレートの `parse_codec_string` は `NotSupported` を返し、メッセージは `Invalid AV1 profile: 9` のように `Invalid codec string` を含まない
- `tests/test_av1.py`: ビット深度 16 の `av01.0.04M.16` で `ValueError` と `Invalid AV1 bit depth` を含むメッセージ
- `tests/test_opus_error_handling.py`: 対応していないサンプルレートで `RuntimeError` と `NotSupportedError` を含むメッセージ (0009 で維持する)
- `tests/test_audio_data.py`: data の形が number_of_frames / number_of_channels と合わない場合と、plane_index が範囲外の場合に `RuntimeError`。必須の項目がない場合は `ValueError`
- `tests/test_video_frame.py`: 必須の項目がない場合に `ValueError` と `format is required` などのメッセージ。`plane()` の範囲外の plane_index は、現行は負の値も含めて `IndexError` になる (テストは確かめていない)。コアクレートの `plane` は plane_index を usize で受け取るため、PyO3 層でそのまま受けると負の値が `OverflowError` に変わる。符号付きの整数で受けて `IndexError` を保つかを決める
- `Libyuv` は検証を通った後の libyuv の失敗で、WebCodecs に相当する例外がないため、対応付ける例外を決める
- `Aborted` (AbortError 相当、reset / close で中断された flush が返す) と `Encoding` (EncodingError 相当、error のコールバックと、失敗で中断された flush が返す) に対応付ける例外を決める
- `WorkerThread` はエンコーダーやデコーダーのワーカースレッドを起動できなかったことを表し、WebCodecs に相当する例外がないため、対応付ける例外を決める
- ピクセルフォーマットの名前: コアクレートの `VideoPixelFormat::from_name` は、W3C WebCodecs の VideoPixelFormat にあって対応していない名前 (`RGBX` など) に `NotSupported` を、それ以外の未知の名前に `InvalidArgument` を返す。現行はどちらも `RuntimeError` (`Unknown pixel format: ...`) になる

#### PyO3 層で決めて実装すること

- VideoFrame の `metadata` を PyO3 層で保持し、`clone` などで作る新しいフレームへ引き継ぐ。コアクレートは任意の Python オブジェクトを持たないため。C++ は `clone` / `convert_format` / `create_encoder_copy` で引き継いでいる
- `plane()` / `planes()` が返す numpy 配列
  - 形: 現行は visible_rect の幅と高さから求め、RGB 系の列数を画素数にしているが、コアクレートの `plane` は coded サイズのプレーン全体を返し、`plane_dimensions` は (行数, 1 行のバイト数) を返す
  - 内部データへのビューにするか複製にするか: 現行は所有者を持たないビューを返すため、配列がフレームより長く生きると解放済みのメモリを指す。`test_video_frame_clone` は `planes()` の戻り値に書き込むため、読み取り専用にする場合はテストも直す
  - `planes()` の対応フォーマット: 現行は I420 / I422 / I444 以外で `RuntimeError` になる
- numpy 配列の形、dtype、連続性の扱い。コアクレートはバイト列だけを受け取る
  - VideoFrame の data: `test_video_frame_rgba` は (高さ, 幅, 4) の 3 次元の配列を渡す。現行はバイト数だけを見る
  - AudioData の data: 現行は ndim (1 か 2) と shape を number_of_frames / number_of_channels と照合し (プレーナーは (チャンネル数, フレーム数)、インターリーブは (フレーム数, チャンネル数))、合わなければ `RuntimeError` にする (`tests/test_audio_data.py` の `test_audio_data_invalid_shape_error` が期待する)。dtype とバイト数は見ない。コアクレートの `AudioData::new` はバイト列の長さだけを見て、長いデータは必要な長さに切り詰めて受け付けるため、shape の照合は PyO3 層に残す。データが短い場合と shape が合わない場合の例外の型も決める
  - AudioData の `copy_to` の書き込み先: `tests/audio_test_helpers.py` は float32 の (フレーム数, チャンネル数) の 2 次元の配列に書き込む。現行はバイト数だけを見る
  - VideoFrame の `copy_to` の書き込み先: 現行は 1 次元以外を `RuntimeError` にし、`shape(0) * itemsize` をバイト数とする
  - どの配列も、連続していない場合にコピーするかエラーにするかを決める (`[FIX]` の numpy 配列の外の読み書きを参照)
- AudioData の `get_channel_data`。コアクレートは持たないため PyO3 層で実装する。プレーナーは `copy_to` の plane_index で取り出し、インターリーブは `data()` から 1 チャンネル分を取り出す (コアクレートの `copy_to` はインターリーブの plane_index に 0 しか受け付けず、インターリーブからプレーナーへの変換にも対応しない)
- VideoFrame の `duration` の書き込み。現行は読み書きできるが、コアクレートの VideoFrame は setter を持たない。PyO3 のクラスを frozen にする場合は、PyO3 層で値を持つかフレームを作り直す
- AudioData / VideoFrame の `close` と VideoFrame の `plane_mut` はコアクレートで `&mut self` を取るため、frozen の pyclass からは排他を用意しないと呼べない。Mutex で包むか frozen にしないかを決める。Mutex を使う場合は理由をコメントに書く
- VideoFrame の `visible_rect` は常に DOMRect を返す。現行のデコーダーが作るフレームは visible_rect を持たず None を返すため、型と値が変わることを `CHANGES.md` に `[CHANGE]` として記載する
- ピクセルフォーマットの文字列は、コアクレートの `VideoPixelFormat::from_name` / `name` で変換する (エラーの対応付けは「Error を Python の例外に対応付ける」を参照)

#### Python テストの期待値の修正

- `tests/test_video_frame.py` の `test_video_frame_allocation_size_with_coded_dimensions` の期待値を、WebCodecs 仕様どおり visible_rect 基準に直す。現在は options なしの `allocation_size()` に coded サイズを期待しているが、仕様の「Parse VideoFrameCopyToOptions」は rect を省略したときの領域を visibleRect とする

#### prek

- tombi の lint / format を `prek.toml` に追加する。`Cargo.lock` と `uv.lock` は対象外にする
  - 0008 では、`pyproject.toml` の `[[tool.dynamic-metadata]]` が tombi の lint で失敗するため追加を見送っている。maturin への移行でこの設定がなくなった後に追加する
  - 0008〜0016 で追加した `Cargo.toml` や `rust-toolchain.toml` も含めて既存の TOML 全体を tombi で検査するため、`prek run --all-files` で確認する
- `prek run --all-files` を通す
  - 0008 の時点で失敗していた原因のうち、`third_party/NvCodec/` / `src/bindings/` / `.clang-format` は本 issue で削除する
  - 残る `.vscode/settings.json` / `.markdownlint.jsonc` / `VERSION` の末尾改行は本 issue で直す。`VERSION` が maturin への移行で不要になる場合は削除する

### 0009 から引き継ぐ作業

- 0009 で変わった AudioEncoder / AudioDecoder の振る舞いを、以下の種別で `CHANGES.md` の `## develop` に記載する
  - VideoEncoder / VideoDecoder も同じ実行基盤を使うが、C++ の現状が音声と異なる (エラー時に error のコールバックを呼んで処理を続ける、VideoDecoder は closed のときの reset がすでにエラーになるなど) ため、動画の変化は 0011 で整理してこの節に追記する
  - `[CHANGE]` close / reset で保留中の encode / decode を破棄し、output を出さない。AudioDecoder の close は flush しない
  - `[CHANGE]` codec が前後の ASCII 空白を除くと空になる設定は、`is_config_supported` / configure が TypeError になる。現行は AudioEncoder / AudioDecoder ともに、`is_config_supported` は例外を出さずに supported を false にして返し、configure は `Unsupported codec: ` の RuntimeError になる
  - `[CHANGE]` closed のときの close / reset が InvalidStateError になる。現行は close が何もせずに戻り、reset は state を unconfigured に戻す
  - `[CHANGE]` dequeue のコールバックは、ワーカースレッドがタスクを取り出すたびに 1 回と、reset / close / エラーで空でないキューを破棄したときに 1 回呼ばれる。現行は encode / decode のたびに呼び出し元のスレッドで 1 回と、出力したパケットごとにワーカースレッドで 1 回呼ばれる
  - `[CHANGE]` Opus: bitrate_mode が "constant" のとき CBR でエンコードする。現行は bitrate_mode を見ずに常に VBR でエンコードする
  - `[CHANGE]` Opus: complexity が 10 を超える設定と packetlossperc が 100 を超える設定は、`is_config_supported` / configure が TypeError になる (W3C WebCodecs Opus Codec Registration の OpusEncoderConfig の有効性の判定)。現行は `is_config_supported` が opus の設定を見ずに supported を返し、configure は libopus が値を拒否したことを無視して、その値を使わずにエンコードする
  - `[CHANGE]` sample_rate または number_of_channels が 0 の設定は、AudioEncoder / AudioDecoder の `is_config_supported` / configure が TypeError になる (W3C WebCodecs の「valid AudioEncoderConfig」/「valid AudioDecoderConfig」)。現行は `is_config_supported` が supported を false にして返し、configure は RuntimeError になる
  - `[CHANGE]` Opus: bitrate が 2^31 以上の設定は、libopus の上限のビットレートでエンコードする。現行は C の int に切り詰めた値を libopus に渡すため、切り詰めた後の値のビットレートになるか、0 以下の値として拒否されたことを無視して libopus の既定のビットレートになる (切り詰めた後の値が -1 (`OPUS_BITRATE_MAX`) になる場合だけは上限のビットレートになる)
  - `[CHANGE]` unconfigured / closed のときの flush が InvalidStateError になる。現行は state を見ずに、キューが空になるまで待って戻る
  - `[CHANGE]` flush の完了を待っている間に reset / close されると、flush が AbortError になる。現行は reset / close がワーカースレッドに残りの encode / decode を処理させてから止めるため、flush は例外を出さずに戻る
  - `[CHANGE]` `on_output` / `on_error` / `on_dequeue` の差し替えは、呼び出しの順に反映する。コールバックは、きっかけになった呼び出し (configure / encode / decode / flush / reset / close) の時点で設定されていたものが呼ばれ、差し替えより前に積んだ encode / decode の output / dequeue は差し替え前のコールバックに届く。現行はすぐに差し替えるため、すでに積んだ encode / decode の output / dequeue も新しいコールバックに届く
  - `[CHANGE]` `encode_queue_size` / `decode_queue_size` は、ワーカースレッドが encode / decode を取り出した時点で減る (W3C WebCodecs の encode() / decode() の手順どおり)。現行は処理を終えた後に減るため、処理中の 1 件を数える
  - `[CHANGE]` Opus: 長さ 0 のチャンクの decode は、error のコールバックが EncodingError で呼ばれ、state が closed になる。現行は libopus がパケットの損失として扱い、補間した音声 (5760 フレーム) を出力する。flush の完了を待っていた場合は、同じエラーで flush が失敗する
  - `[CHANGE]` Opus: bitrate が 0 の設定には対応せず、`is_config_supported` は supported を false にし、configure は NotSupportedError になる。現行は libopus が 0 を拒否したことを無視し、libopus の既定のビットレートでエンコードする
  - `[CHANGE]` Opus: 設定とサンプルレートが異なる AudioData を encode すると、error のコールバックが EncodingError で呼ばれ、state が closed になる。現行は設定のサンプルレートの音声とみなしてエンコードする。flush の完了を待っていた場合は、同じエラーで flush が失敗する
  - `[FIX]` encode / decode の失敗で error のコールバックが呼ばれ、state が closed になる。現行は例外がワーカースレッドの外へ出てプロセスが終了する。flush の完了を待っていた場合は、error のコールバックが呼ばれた後に、同じエラーで flush が失敗する
  - `[FIX]` output のコールバックの中から close / reset を呼べる。現行は AudioEncoder の close と、AudioEncoder / AudioDecoder の reset が `Resource deadlock avoided` の例外になり、AudioDecoder の close は戻らない
  - `[FIX]` output のコールバックの中から呼んだ flush は、すぐ InvalidStateError を返す。現行は自分自身の完了を待ち続けて戻らない
  - `[FIX]` Opus: 1 回の encode で多くのパケットを出すときの timestamp の桁あふれを直す。パケットの先頭位置が 4295 サンプル以上になると起きる (48kHz では 6 パケット目、8kHz では 28 パケット目から)。timestamp が i64 を超える場合は、error のコールバックが EncodingError で呼ばれ、state が closed になる。現行は符号付き整数の桁あふれのまま出力する。flush の完了を待っていた場合は、同じエラーで flush が失敗する
  - `[FIX]` Opus: EncodedAudioChunk の duration が 0 から 20000 マイクロ秒になる
  - `[FIX]` close 済みの AudioData の encode は、同期で TypeError になる。現行は close 済みの状態のままキューに積み、ワーカースレッドで F32 に変換するときの例外がスレッドの外へ出てプロセスが終了する
  - `[FIX]` Opus: 設定とチャンネル数が異なる AudioData を encode すると、error のコールバックが EncodingError で呼ばれ、state が closed になる。現行は設定のチャンネル数で読むため、AudioData のチャンネル数が少ないと AudioData の外を読み、多いと誤った並びとして読んだ音声をエンコードする。flush の完了を待っていた場合は、同じエラーで flush が失敗する
  - `[FIX]` configured のときに configure し直すと、それより前に積んだ encode / decode は前の設定で処理し、後に積んだものを新しい設定で処理する。現行は configure の呼び出しで設定とエンコーダー / デコーダーをすぐ作り直すため、積み済みの encode / decode も新しい設定で処理し、古いエンコーダー / デコーダーを破棄せずにリークする
  - `[FIX]` configured のときに対応しない設定で configure し直すと、configure が同期的にエラーになり、前の設定のまま使い続けられる (例外の型は「Error を Python の例外に対応付ける」に従う)。現行も configure は対応しない設定で同期的に例外を出す (bitrate が 0 の設定は除く。別の項目を参照) が、設定だけを書き換えて state を configured のまま残す。AudioEncoder では、サンプルレートで拒否された場合は古いエンコーダーを書き換えた設定 (チャンネル数、フレームサイズ、timestamp の計算) で使い続け、codec を書き換えた場合は encode を何も出さずに捨て、`opus_encoder_create` が失敗した場合は次の encode でプロセスが終了する。AudioDecoder も同じ構造
- OpusEncoderConfig の format と frame_duration はコアクレートが持たない。出力は常に Opus のパケット (format "opus") で、フレームの長さは常に 20ms とする。現行の C++ も受け取って無視している。PyO3 層で、"ogg" や 20000 以外の frame_duration を指定されたときに NotSupportedError にするか、受け取って無視するかを決め、変わる場合は `CHANGES.md` に記載する
- AudioDecoder は W3C WebCodecs の [[key chunk required]] を持たず、configure / flush の直後でも type が delta のチャンクを decode する。仕様は DataError にする。Opus の EncodedAudioChunk の type は常に key なので、docs/PYTHON_INTERFACE.md に仕様からの逸脱として記載する
- AudioDecoderConfig の description は Opus では使わない。W3C WebCodecs Opus Codec Registration は、description があればビットストリームを Ogg 形式とみなし、Identification Header の Pre-skip で [[priming samples to discard]] を初期化するとしている。docs/PYTHON_INTERFACE.md に仕様からの逸脱として記載する
- 別スレッドから reset / close を呼んだとき、その直前に出力の判定を通った output が reset / close の後に 1 つ届くことがある。コアクレートは判定とコールバックの呼び出しの間にロックを保持しないため。PyO3 層ではコールバックが GIL を待つためこの間が広がり、Python から見えやすくなる。docs/PYTHON_INTERFACE.md に記載する
- error のコールバックに渡す値を決める。現行の `.pyi` は `Callable[[str], None]` だが、音声の C++ は一度も呼ばない。コアクレートは `Error::Encoding` (encode / decode の失敗) と `Error::NotSupported` (configure の後にワーカースレッドでコーデックを作れなかった) を渡す。str にするか例外のインスタンスにするかを決め、`.pyi` を更新する
- Python のコールバックが例外を出しても、PyO3 層のクロージャで panic させない。コアクレートはコールバックの panic でワーカースレッドを終わらせ、state を closed にして、その panic を Drop (または close) で呼び出し元に再開するため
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

### 0023 から引き継ぐ作業

- 開発環境で型スタブを用意する手段を決める (例: 開発ビルドで `maturin develop --generate-stubs` を使う、フックの中でスタブを生成してから ty check を実行する)。スタブが git の管理外でビルドのときにしか作られないため、決めずにフックを戻すと、スタブのない環境で同じ失敗が再発する
- その手段を用意したうえで、shiguredo-python の規約に沿った形で ty のフックを戻し、`prek.toml` の外している理由のコメントを削除する
- 0023 で `CHANGES.md` の `### misc` に追加した「prek の pre-commit から ty check を外す」の `[CHANGE]` が、まだ `## develop` にあれば削除する。リリース済みのバージョンの節に移っていれば残し、ty のフックを戻したことを `## develop` に新しいエントリとして記載する (0019 と同じ扱い)

### 既存の issue

- 0004 / 0006 / 0007 は C++ のワーカースレッド実装の不具合で、C++ 実装の削除によってなくなる。0009 の設計で同じ問題を防いでいることを、既存の tests/test_*_close_reset_deadlock.py と「0009 から引き継ぐ作業」で追加するデストラクタ経路のテストが通ることで確認したうえで closed にする
- 0005 (VideoDecoder の reset 後の state) は 0009 / 0011 の実装で仕様どおりになるので、Python のテストで確認したうえで closed にする

## 完了条件

- `uv build --wheel` で wheel をビルドでき、`.pyi` が同梱されている
- macOS / Ubuntu / Windows で `UV_NO_SYNC=1 uv run pytest --timeout=10` がすべて通る。free-threading の 3.14t を含む
- `uv run ty check` が通る
- `.github/workflows/wheel.yml` で全プラットフォームの wheel がビルドできる
- `.github/workflows/wheel.yml` の `on` に `push` が戻り、`paths-ignore` が `**.md` だけになっていて、0019 で `on` の上に加えた 2 行のコメントが残っていない
- リポジトリに C++ のソース、CMake、nanobind の設定が残っていない
- THIRD_PARTY_LICENSES.md、docs/PYTHON_INTERFACE.md、CHANGES.md を更新している
- 「0008 から引き継ぐ作業」がすべて済んでおり、tombi を含む `prek run --all-files` が通る
- 「0009 から引き継ぐ作業」がすべて済んでいる
- 「0013 から引き継ぐ作業」がすべて済んでいる
- 「0023 から引き継ぐ作業」がすべて済んでいる
- 型スタブを生成していない新しい clone でも、決めた手順どおりに準備すれば ty のフックが通る
- 0004 / 0005 / 0006 / 0007 を closed にしている
