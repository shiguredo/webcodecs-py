# prek の cargo のフックを Cargo の設定ファイルの変更でも動かす

- Priority: Medium
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/update-prek-cargo-hook-files
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0008

## 目的

0008 で `prek.toml` に追加した cargo のフックは `.rs` のファイルの変更でしか動かない。`Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` だけを変えたコミットや push では動かず、依存やツールチェーンの更新でビルドや lint が壊れてもコミットや push の時点で気付けない。これらのファイルの変更でも cargo のフックが動くようにする。

## 現状

- `prek.toml` の `cargo-fmt` / `cargo-clippy` / `cargo-test` は `types = ["rust"]` と `pass_filenames = false` を指定している。`cargo-test` は `stages = ["pre-push"]` で、ほかの 2 つは `default_stages` の pre-commit で動く
- `prek run --files Cargo.toml` では cargo fmt / cargo clippy が `(no files to check)Skipped` になる
- prek のファイルの種別の判定 (`prek util identify`) では、`Cargo.toml` は `cargo, toml`、`Cargo.lock` は `cargo-lock, toml`、`rust-toolchain.toml` は `toml` だけになる。`rust-toolchain.toml` だけを拾う種別はなく、`toml` で拾うと `pyproject.toml` なども対象になる
- ワークスペースの Cargo.toml は、ルートの `Cargo.toml`、`crates/webcodecs-core/Cargo.toml`、`crates/webcodecs-core/pbt/Cargo.toml` の 3 つ

## 設計方針

- 3 つのフックから `types = ["rust"]` を削除し、`files` だけで対象を指定する
  - prek は `files` と `types` を AND で絞り込むため、`types = ["rust"]` を残したまま `files` を足すと、Cargo の設定ファイルだけの変更では引き続き Skipped になる
  - 対象は `.rs` のファイル、任意の階層の `Cargo.toml`、ルートの `Cargo.lock` と `rust-toolchain.toml` とする
- 3 つのフックで同じ `files` を使う
- `CHANGES.md` の扱い
  - 0008 で `## develop` の `### misc` に追加した「prek の pre-commit に cargo fmt / cargo clippy を、pre-push に cargo test を追加する」がまだ `## develop` にあれば、新しいエントリは追加しない。develop との最終的な差分は、このエントリで表せる
  - そのエントリがリリース済みのバージョンの節に移っていれば、`## develop` の `### misc` に `[UPDATE]` として、Cargo の設定ファイルの変更でも cargo のフックを動かすことを記載する

## 完了条件

- `prek run --files <ファイル>` で、`Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` / `crates/webcodecs-core/Cargo.toml` / `.rs` のファイルのそれぞれについて cargo fmt / cargo clippy が動く
- `prek run --stage pre-push --files <ファイル>` で、同じファイルについて cargo test が動く
- `.py` / `.cpp` / `pyproject.toml` だけを渡した場合は、cargo のフックが Skipped になる
