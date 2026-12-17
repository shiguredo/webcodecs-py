# CI と Git フックの起動条件を Rust の開発に合わせる

- Priority: Medium
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/change-ci-trigger
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) では、0018 で PyO3 に切り替えるまで Rust のコアクレートだけを開発する。この間は C++ の実装を変更しないため、C++ の wheel を push のたびにビルドしない。また、Rust のビルドに影響する設定ファイルの変更で cargo のフックが動くようにする。

- `.github/workflows/wheel.yml` は push のたびに C++ の wheel を 34 のジョブでビルドする。Rust だけを変更した push でも動き、Rust の CI (`.github/workflows/rust.yml`) の結果を見る妨げになる
  - develop の最新の実行 (2026-12-16) と 0008 の PR の実行で、ubuntu-22.04 の auditwheel (`patchelf 0.14.3 found. auditwheel repair requires patchelf >= 0.14.5.`) と Windows の dav1d のビルド (`function-like macro '__has_include_next' is not defined`) の 11 のジョブが失敗している。いずれも C++ の依存ライブラリのビルド環境に起因し、Rust の変更とは関係しない
- `prek.toml` の `cargo-fmt` / `cargo-clippy` / `cargo-test` は `types = ["rust"]` で `.rs` のファイルだけを対象にしている。`Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` だけを変えたコミットや push では動かず、依存やツールチェーンの更新でビルドや lint が壊れても気付けない

## 現状

- `.github/workflows/wheel.yml` の `on` は `workflow_dispatch` と、`paths-ignore` で `**.md` と `test/**` を除いた `push`
  - タグの push では `publish_wheel` (PyPI への公開) と `create-release` (GitHub のリリースの作成) も動く。どちらも `if: contains(github.ref, 'tags/202')` で判定する
  - `.github/workflows/test.yml` は `workflow_call` で wheel.yml から呼ばれるか、wheel の `run_id` を指定した `workflow_dispatch` でだけ動く
- `.github/workflows/rust.yml` は push と `workflow_dispatch` で cargo fmt / clippy / doc / test を 4 つの runner で実行する
- `prek.toml` の cargo のフックは `types = ["rust"]` と `pass_filenames = false` を指定している

## 設計方針

- `.github/workflows/wheel.yml` の `on` から `push` を外し、`workflow_dispatch` だけを残す
  - C++ の実装、wheel.yml の各ジョブ、test.yml は 0018 まで残す。手動で実行すれば従来どおり C++ の wheel をビルドできる
  - タグの push でのリリースも動かなくなる。C++ の wheel をリリースする場合は、タグを指定して wheel.yml を手動で実行する (`github.ref` がタグになるため `publish_wheel` / `create-release` も動く)
- `prek.toml` の `cargo-fmt` / `cargo-clippy` / `cargo-test` を、`.rs` のファイルに加えて、ワークスペースと各クレートの `Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml` の変更でも動かす
  - `types` だけでは表せないため、`files` で対象を指定する
- 0018 の「ビルドと配布」に、maturin に切り替えるときに wheel.yml の `on` に `push` を戻すことを追記する

## 完了条件

- `.github/workflows/wheel.yml` の `on` が `workflow_dispatch` だけになっている
- `Cargo.toml` だけを変えたファイル一覧で `prek run --files Cargo.toml` を実行すると cargo fmt / cargo clippy が動き、`prek run --hook-stage pre-push --files Cargo.toml` で cargo test が動く。`Cargo.lock` / `rust-toolchain.toml` / `crates/webcodecs-core/Cargo.toml` でも同じく動く
- `.rs` のファイルの変更では従来どおり cargo のフックが動き、Python や C++ のファイルだけの変更では動かない
- 0018 に wheel.yml の `push` を戻すことが書かれている
- この issue の PR で wheel.yml が動かず、rust.yml が全 runner で通る
