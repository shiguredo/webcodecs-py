# FLAC と ImageDecoder を削除する

- Priority: Medium
- Created: 2026-12-16
- Completed: 2026-12-18
- Model: Opus 5.5
- Branch: feature/remove-flac-image-decoder
- Polished: 2026-12-17

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) では、ネイティブライブラリをすべて shiguredo 配下の Rust クレートに置き換える。FLAC と ImageDecoder には使える置き換え先がないため、移行の対象外として削除する。

- FLAC: 置き換え先の flac-rs は README に「本ライブラリは実験的なライブラリです。正式リリースされることはありません。」と明記されており、crates.io にも公開されていない。また encode のたびにフレームを取り出す API がなく、finish でストリーム全体をまとめて返すため、現行の AudioEncoder の動作と合わない
- ImageDecoder: macOS の ImageIO / CoreGraphics を直接呼んでおり、これを扱う Rust クレートが shiguredo 配下に存在しない

0018 で PyO3 に切り替える前に削除しておき、0018 で移植する範囲から外す。

## 現状

### FLAC

- `src/bindings/audio_encoder_flac.cpp` / `audio_decoder_flac.cpp`
- `src/bindings/audio_encoder.cpp` / `audio_encoder.h` / `audio_decoder.cpp` / `audio_decoder.h` の FLAC 向けの分岐 (`encode_frame_flac` など)
- `src/bindings/webcodecs_types.h` の `FlacEncoderConfig` と、`AudioEncoderConfig` の flac 設定
- `CMakeLists.txt` の libflac のビルドとリンク (`FLAC__NO_DLL` を含む)、`deps.json` の `libflac`
- `src/webcodecs/__init__.py` の `FlacEncoderConfig` と `AudioEncoderConfig` の `flac` フィールド
- tests/test_flac.py
- README.md の「特徴」と「コーデック」、docs/PYTHON_INTERFACE.md の `FlacEncoderConfig` とコーデックの表、docs/IDL.md の `## FLAC WebCodecs Registration` の節、THIRD_PARTY_LICENSES.md の libflac

### ImageDecoder

- `src/bindings/image_decoder.cpp` / `image_decoder.h` (`ImageDecoder` / `ImageTrack` / `ImageTrackList`)
- `src/bindings/webcodecs_ext.cpp` の `init_image_decoder`
- `CMakeLists.txt` の `WEBCODECS_SOURCES` の `image_decoder.cpp` と、ImageDecoder だけが使う `-framework ImageIO` / `-framework CoreGraphics`
- `src/webcodecs/__init__.py` の `ImageDecoder` / `ImageTrack` / `ImageTrackList` の再エクスポートと `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult`、`__all__` のそれぞれ
- tests/test_image_decoder.py
- `pyproject.toml` の `[dependency-groups]` の `test` にある `pillow`。tests/test_image_decoder.py だけが使っている (`from PIL import Image`)
- README.md の「特徴」の ImageDecoder の行、docs/PYTHON_INTERFACE.md の `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult` / `ImageDecoder` / `ImageTrackList` / `ImageTrack` の節と使用例
- docs/IDL.md は W3C WebCodecs 仕様の IDL の写しで、`## WebCodecs` の節に `interface ImageDecoder` などを含む。実装していない `constructor(CanvasImageSource image, ...)` もそのまま含めている
- 現行の ImageDecoder は macOS 以外でもクラスとして公開されており、コンストラクタが `ImageDecoder is only supported on macOS` の RuntimeError を投げる

## 設計方針

- 「現状」に挙げたものを削除する。ただし docs/IDL.md の `## WebCodecs` の節は仕様の写しなので、ImageDecoder の IDL も含めてそのまま残す
- 削除後の振る舞い
  - FLAC: codec に `"flac"` を指定すると、ほかの非対応コーデックと同じく `AudioEncoder` / `AudioDecoder` の `is_config_supported` が supported を false にし、configure が `Unsupported codec` の RuntimeError になる (`AudioEncoder::configure` / `AudioDecoder::configure` の else 節)
  - ImageDecoder: `ImageDecoder` / `ImageTrack` / `ImageTrackList` / `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult` を `webcodecs` から削除するため、全プラットフォームで import がエラーになる。代わりのスタブは置かない
- `pillow` を `pyproject.toml` から削除し、`uv lock` で `uv.lock` を更新する
- ドキュメント
  - README.md の「特徴」と「コーデック」から FLAC と ImageDecoder を削除する。THIRD_PARTY_LICENSES.md から libflac を削除する
  - docs/PYTHON_INTERFACE.md の FLAC と ImageDecoder の記載を削除する。そのうえで「## 未実装の機能」に「### 未実装のクラス」を設けて `ImageDecoder` / `ImageTrackList` / `ImageTrack` を載せ、「### 未実装の辞書型」の表に `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult` を加える。理由は、shiguredo 配下に macOS の Image I/O を扱う Rust クレートがないこととする。docs/PYTHON_INTERFACE.md は仕様にあって実装していないものをこの節に載せている (`VideoColorSpaceInit`、`PredefinedColorSpace` など)
  - docs/IDL.md の `## FLAC WebCodecs Registration` の節を削除する。この節は実装しているコーデックの登録仕様として追加したもの (AAC の実装時に `## AAC WebCodecs Registration` を追加している)
- `CHANGES.md` の `## develop` に、`[CHANGE]` として次の 2 点を記載する
  - FLAC の削除: codec の `"flac"`、`FlacEncoderConfig`、`AudioEncoderConfig` の `flac` を削除する
  - ImageDecoder の削除: `ImageDecoder` / `ImageTrack` / `ImageTrackList` / `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult` を削除する
- 将来の再追加は、置き換え先のクレートが用意できた時点で別 issue として扱う
- C++ の実装は 0018 で削除するまでビルドしないため、`make develop` と pytest では確かめない。削除の確認は rg で行う。`webcodecs_ext.pyi` は C++ のビルドで生成されるため、ビルドしない状態の `uv run ty check` は古いスタブで判定するか、スタブがなければ `.webcodecs_ext` を解決できずに失敗し、削除の確認にならない

## 完了条件

- `rg -i 'flac|image_?decode|ImageTrack|ImageIO|CoreGraphics|pillow' src tests examples CMakeLists.txt deps.json pyproject.toml uv.lock Makefile README.md THIRD_PARTY_LICENSES.md` で該当がない
- `rg -i flac docs` で該当がない
- `uv run ruff format --check src/webcodecs/__init__.py` が通る (構文が誤っていると解析できずに失敗するため、構文の確認も兼ねる)
- docs/PYTHON_INTERFACE.md で `rg -i 'image_?decode|ImageTrack'` に一致する行が「## 未実装の機能」の節の中にだけある
- `CHANGES.md` の `## develop` に、設計方針の 2 点を `[CHANGE]` として記載している

## 解決方法

### 実装

- `src/bindings/audio_encoder_flac.cpp` / `audio_decoder_flac.cpp` / `image_decoder.cpp` / `image_decoder.h` を削除した
- `AudioEncoder` / `AudioDecoder` から FLAC の分岐、設定、libFLAC の呼び出しを削除した。`"flac"` は他の非対応コーデックと同じく、`is_config_supported` が false を返し、`configure` が `Unsupported codec` の `RuntimeError` になる
- `webcodecs_ext` から `init_image_decoder` を外した。`ImageDecoder` などの再エクスポートと TypedDict は置かない
- `CMakeLists.txt` から libflac のビルドとリンク、`FLAC__NO_DLL`、`image_decoder.cpp`、ImageDecoder だけが使う ImageIO / CoreGraphics を削除した。`deps.json` から `libflac` を削除した
- `pyproject.toml` の test 依存から `pillow` を削除し、`uv lock` で `uv.lock` を更新した
- README の特徴とコーデック、`THIRD_PARTY_LICENSES.md` の libflac、`docs/IDL.md` の `## FLAC WebCodecs Registration` を削除した。`docs/IDL.md` の `## WebCodecs` にある ImageDecoder の IDL は残した
- `docs/PYTHON_INTERFACE.md` の FLAC と ImageDecoder の記載を削除し、「## 未実装の機能」にクラスと辞書型を追加した。理由は、shiguredo 配下に macOS の Image I/O を扱う Rust クレートがないこと
- `CHANGES.md` の `## develop` に、FLAC の削除と ImageDecoder の削除を `[CHANGE]` で記載した
- `tests/test_flac.py` と `tests/test_image_decoder.py` を削除した。C++ はビルドせず、pytest も実行していない

### 依存の更新

- 0018 の `Deps-Open` から 0017 を外し、`Deps-Closed` に加えた
