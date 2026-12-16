# FLAC と ImageDecoder を削除する

- Priority: Medium
- Created: 2026-12-16
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/remove-flac-image-decoder
- Polished: {YYYY-MM-DD}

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
- README.md のコーデック一覧、docs/PYTHON_INTERFACE.md、docs/IDL.md、THIRD_PARTY_LICENSES.md の libflac

### ImageDecoder

- `src/bindings/image_decoder.cpp` / `image_decoder.h` (`ImageDecoder` / `ImageTrack` / `ImageTrackList`)
- `src/bindings/webcodecs_ext.cpp` の `init_image_decoder`
- `CMakeLists.txt` の `WEBCODECS_SOURCES` の `image_decoder.cpp` と、ImageDecoder だけが使う `-framework ImageIO` / `-framework CoreGraphics`
- `src/webcodecs/__init__.py` の `ImageDecoder` の再エクスポートと `ImageDecoderInit` / `ImageDecodeOptions` / `ImageDecodeResult`
- tests/test_image_decoder.py
- README.md、docs/PYTHON_INTERFACE.md、docs/IDL.md の ImageDecoder の記載

## 設計方針

- 上記をすべて削除する。FLAC や ImageDecoder を指定した場合は、ほかの非対応コーデックと同じく `is_config_supported` が supported を false にし、configure がエラーになる
- `CHANGES.md` の `## develop` に `[CHANGE]` として FLAC の削除と ImageDecoder の削除を記載する
- 将来の再追加は、置き換え先のクレートが用意できた時点で別 issue として扱う

## 完了条件

- `rg -i 'flac|image_?decoder|ImageTrack'` で、`CHANGES.md` と `issues/` 以外に該当がない
- `make develop` でビルドでき、`NO_UV_SYNC=1 uv run pytest --timeout=10` がすべて通る
- `uv run ty check` が通る
- docs/PYTHON_INTERFACE.md と CHANGES.md を更新している
