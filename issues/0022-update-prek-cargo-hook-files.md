# prek の cargo のフックを Cargo の設定ファイルの変更でも動かす

- Priority: Medium
- Created: 2026-12-17
- Completed: 2026-12-17
- Model: Opus 5.5
- Branch: feature/update-prek-cargo-hook-files
- Polished: 2026-12-17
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

## 解決方法

- `prek.toml` の `cargo-fmt` / `cargo-clippy` / `cargo-test` から `types = ["rust"]` を削除し、3 つとも `files = { glob = ["**/*.rs", "**/Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] }` で対象を指定した
  - `**/` はルートにも一致するため、ルートと各クレートの `Cargo.toml` を拾う。`Cargo.lock` と `rust-toolchain.toml` はルートだけに一致する
  - グローバルの `exclude` (`target/**`、`_deps/**` など) は `files` より優先されるため、ビルドの生成物の `Cargo.toml` や `.rs` は拾わない
- 3 つのフックに共通する理由 (Cargo の設定ファイルだけの変更でも動かすこと、`types` を使わない理由) をコメントで書き、`cargo-fmt` だけのコメントとは空行で分けた
- `CHANGES.md` には記載しない。0008 の「prek の pre-commit に cargo fmt / cargo clippy を、pre-push に cargo test を追加する」がまだ `## develop` にあり、develop との最終的な差分はこのエントリで表せるため
- 確認した結果
  - `prek run cargo-fmt cargo-clippy --files <ファイル>` と `prek run --stage pre-push cargo-test --files <ファイル>` を、`Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` / `crates/webcodecs-core/Cargo.toml` / `crates/webcodecs-core/pbt/Cargo.toml` / `.rs` のそれぞれで実行し、すべて動いて通った
  - `pyproject.toml` / `.py` / `.cpp` だけを渡すと、3 つとも `(no files to check)Skipped` になった
  - 実際の Git フックでも、`Cargo.toml` だけを変えて clippy の lint を厳しくしたコミットが cargo clippy の失敗で止まること、`rust-toolchain.toml` だけを変えた push (新しいブランチの最初の push を含む) で cargo test が動くことを確かめた
  - フックの種類 (pre-commit / pre-push) は変えていないため、`prek install` を実行し直す必要はない
- この issue と同じ層で、0019 のレビューで見つかった 0023 (C++ をビルドしない間は prek の ty check を外す) と 0024 (README の CI のバッジを Rust のワークフローに替える) を起票した
  - 0023 の open のコミットに、0024 の分の `issues/SEQUENCE` の更新が混ざっている。履歴を書き換えないため、ここに記録する
- `/review-diff-code` を 5 周回した。致命的は 0 件、重要は 2 件で、どちらも 0023 の記述だった
  - 0018 で ty のフックを戻す前に、開発環境で型スタブを用意する手段を決める必要がある
  - 0018 に追記させる項目に `CHANGES.md` の扱いがなかった
