# C++ の wheel を push でビルドしないようにする

- Priority: Medium
- Created: 2026-12-17
- Completed: 2026-12-17
- Model: Opus 5.5
- Branch: feature/change-ci-trigger
- Polished: 2026-12-17
- Deps-Closed: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) では、0018 で PyO3 に切り替えるまで C++ の実装をビルドしない (ユーザーの決定)。0017 は C++ の実装から FLAC と ImageDecoder を削除するが、ビルドでは確かめない。そのため、C++ の wheel を push のたびにビルドしないようにする。

- `.github/workflows/wheel.yml` は push のたびに C++ の wheel を 27 のジョブ (macOS 8、Ubuntu 16、Windows 3) でビルドする。Rust だけを変更した push でも動き、Rust の CI (`.github/workflows/rust.yml`) の結果を見る妨げになる
  - develop の最新の実行 (2026-12-16) と 0008 の PR の実行で、ubuntu-22.04 の auditwheel (`patchelf 0.14.3 found. auditwheel repair requires patchelf >= 0.14.5.`) と Windows の dav1d のビルド (`function-like macro '__has_include_next' is not defined`) の 11 のジョブが失敗している。いずれも C++ の依存ライブラリのビルド環境に起因し、Rust の変更とは関係しない

## 現状

- `.github/workflows/wheel.yml` の `on` は `workflow_dispatch` と、`paths-ignore` で `**.md` と `test/**` を除いた `push`
  - タグの push では `publish_wheel` (PyPI への公開) と `create-release` (GitHub のリリースの作成) も動く。どちらも `if: contains(github.ref, 'tags/202')` で判定する
  - `.github/workflows/test.yml` は `workflow_call` で wheel.yml から呼ばれるか、wheel の `run_id` を指定した `workflow_dispatch` でだけ動く
- `.github/workflows/rust.yml` は push と `workflow_dispatch` で cargo fmt / clippy / doc / test を 4 つの runner で実行する

## 設計方針

- `.github/workflows/wheel.yml` の `on` から `push` を外し、`workflow_dispatch` だけを残す
  - C++ の実装、wheel.yml の各ジョブ、test.yml は 0018 まで残す。手動で実行すれば従来どおり C++ の wheel をビルドできる
  - タグの push でのリリースも動かなくなる。C++ の wheel をリリースする場合は、タグを指定して wheel.yml を手動で実行する。ただし「目的」の 11 のジョブの失敗が直るまでは、`publish_wheel` / `create-release` が依存する `test` まで到達しない
  - `on` の上に、push で動かさない理由とリリースの手順をコメントで書く
- 0018 を次のとおり書き換える
  - 「## 設計方針」の「### ビルドと配布」に、maturin に切り替えるときに wheel.yml の `on` に `push` を戻すこと、`paths-ignore` を `**.md` だけにすること (外す前の `test/**` は存在しないディレクトリを指していた)、`on` の上のコメントを削除すること、下記の `CHANGES.md` の扱いを追記する
  - 「## 完了条件」に、wheel.yml の `on` に `push` が戻り、`paths-ignore` とコメントが設計方針どおりになっていることを追加する
  - `Deps-Open:` に 0019 を加える。0019 で外した `push` を戻す作業を含むため
- `CHANGES.md` の `## develop` の `### misc` に、`[CHANGE]` として wheel.yml を push で動かさないようにすることを記載する
  - 0018 で `push` を戻すとき、このエントリがまだ `## develop` にあれば削除する。0019 と 0018 の間のリリースでこのエントリがリリース済みのバージョンの節に移っていれば、そのエントリは残し、`push` を戻すことを `## develop` に新しいエントリとして記載する

## 完了条件

- `.github/workflows/wheel.yml` の `on` が `workflow_dispatch` だけになっている
- `on` の上に、push で動かさない理由とリリースの手順のコメントがある
- 0018 の「## 設計方針」の「### ビルドと配布」に、`push` を戻すこと、`paths-ignore` を `**.md` だけにすること、コメントを削除すること、`CHANGES.md` のエントリの扱いが書かれている
- 0018 の「## 完了条件」に `push` の復帰、`paths-ignore`、コメントの削除が書かれ、`Deps-Open:` に 0019 がある
- `CHANGES.md` の `### misc` に wheel.yml の変更が `[CHANGE]` として記載されている
- この issue の PR で wheel.yml が動かず、rust.yml が全 runner で通る

## 解決方法

- `.github/workflows/wheel.yml`
  - `on` から `push` (と `paths-ignore`) を外し、`workflow_dispatch` だけを残した
  - `on` の上に、PyO3 + maturin に切り替えるまでは C++ の実装をビルドしない方針のため push では動かさないことと、リリースはタグを指定して手動で実行することをコメントで書いた
- `CHANGES.md` の `## develop` の `### misc` に、`[CHANGE]` として「wheel をビルドする GitHub Actions のワークフローを push で実行しないようにする」を記載した
- 0018 を書き換えた
  - 「## 設計方針」の「### ビルドと配布」に、`push` を戻すこと、`paths-ignore` を `**.md` だけにすること (外す前の `test/**` は存在しないディレクトリを指していた)、0019 で加えた 2 行のコメントを削除すること、`CHANGES.md` のエントリの扱い (まだ `## develop` にあれば削除し、リリース済みなら残して新しいエントリを記載する) を追記した
  - 「## 完了条件」に、`push` の復帰、`paths-ignore`、コメントの削除を追加した
  - `Deps-Open:` に 0019 を加えた (この issue を closed にする追記コミットで `Deps-Closed:` に移した)
- この issue と同じ層で、C++ をビルドしない決定に合わせて 0009 から 0017 の完了条件から既存の Python テストを外し、0008 のレビューで見つかった後続の issue への追記 (visible_rect の切り出し、width / height の上限、空の codec 文字列) と、0020 / 0021 / 0022 の起票を行った
- `/review-diff-code` を 5 周回し、致命的・重要の指摘を反映した。主なものは 0011 の上限の根拠の誤り (32768 はスケーリングの元の制限で、出力は `u32::MAX` まで)、0018 の空の codec の [CHANGE] の現行の挙動、0020 の 0018 への引き継ぎの手順、0017 の ty check が確認にならないこと
- 「この issue の PR で wheel.yml が動かず、rust.yml が全 runner で通る」は、この issue の PR の CI で確かめる
