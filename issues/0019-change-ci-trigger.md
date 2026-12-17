# C++ の wheel を push でビルドしないようにする

- Priority: Medium
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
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
