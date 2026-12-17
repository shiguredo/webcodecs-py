# AudioData の copy_to で f32-planar への変換に対応する

- Priority: Medium
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/add-audio-data-f32-planar-conversion
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0008

## 目的

W3C WebCodecs の AudioData の copyTo は、どのサンプルフォーマットからでも f32-planar に変換して書き込めることを求めている (MUST)。Rust のコアクレートの `AudioData::copy_to` は、既存の Python の API と同じく S16 と F32 の相互変換にしか対応しておらず、ほかの組み合わせを `Error::NotSupported` にしている。この逸脱は 0008 で doc に明記したまま残っているため、仕様どおり f32-planar への変換に対応する。

## 現状

- `crates/webcodecs-core/src/audio_data.rs`
  - `AudioData::copy_to` の doc に「仕様は f32-planar への変換に必ず対応するよう求めるが、既存の Python の API と同じく S16 と F32 の相互変換だけに対応する」とある
  - 変換は private な `SampleConversion` (`Copy` / `S16ToF32` / `F32ToS16`) が行い、`SampleConversion::find` がそれ以外の組み合わせを `Error::NotSupported` (`unsupported format conversion: {source} to {target}`) にする
  - `AudioData::convert_format` も同じ `SampleConversion` を使う
  - S16 から F32 は 32767 で割り、F32 から S16 は [-1, 1] に収めてから 32767 を掛けて 0 の方向に切り捨て、NaN は 0 にする
- 現行の C++ (`src/bindings/audio_data.cpp` の `AudioData::copy_to`) も S16 と F32 の相互変換だけに対応している

## 設計方針

- `AudioData::copy_to` の format に f32-planar を指定した場合、u8 / s16 / s32 / f32 と各 planar のどのフォーマットからでも変換して書き込む
  - インターリーブからは、plane_index のチャンネルのサンプルを取り出して変換する
  - 整数から浮動小数点への変換の係数は、仕様の Audio Sample Format の定義と、既存の S16 から F32 の変換 (32767 で割る) との整合を polish で確定させる
- f32-planar 以外への変換 (S16 と F32 の相互変換を除く) は、引き続き `Error::NotSupported` にする
- `AudioData::convert_format` には f32-planar への変換を加えない。エンコーダーの入力の変換で必要になった場合は、その issue (0009 / 0010 など) で加える
- 変換の性質は PBT で検証する (各フォーマットのサンプルを f32-planar に変換した値が、参照実装で計算した値と一致する)
- `AudioData::copy_to` の doc から仕様からの逸脱の記述を削除する
- Python に公開した時点で利用者に見える変化になるため、`CHANGES.md` に `[ADD]` として記載する
  - 0018 がまだ closed でなければ、0018 に「### 0020 から引き継ぐ作業」を設けて、`CHANGES.md` の `## develop` に記載する `[ADD]` を書く
  - 0018 がすでに closed なら、`CHANGES.md` の `## develop` に直接 `[ADD]` を書く
- 仕様からの逸脱として docs に書く指示も片付ける
  - 0018 がまだ closed でなければ、0018 の「#### docs/PYTHON_INTERFACE.md への記載」から、AudioData の `copy_to` が f32-planar への変換に対応しない旨の行を削除する
  - 0018 がすでに closed なら、docs/PYTHON_INTERFACE.md の該当する記述を削除する

## 完了条件

- 8 つのサンプルフォーマットのすべてから f32-planar への `copy_to` が成功し、値が参照実装と一致することを PBT で検証している
- f32-planar 以外への未対応の変換が `Error::NotSupported` になることを単体テストで検証している
- `AudioData::copy_to` の doc に f32-planar への変換の逸脱の記述が残っていない
- 設計方針のとおり、0018 の「### 0020 から引き継ぐ作業」または `CHANGES.md` の `## develop` に、f32-planar への変換の `[ADD]` を書いている
- 設計方針のとおり、0018 がまだ closed でなければ 0018 の「#### docs/PYTHON_INTERFACE.md への記載」に、0018 がすでに closed なら docs/PYTHON_INTERFACE.md に、f32-planar への変換に対応しない旨の記述が残っていない
- `cargo test` が `.github/workflows/rust.yml` の全 runner で通る
