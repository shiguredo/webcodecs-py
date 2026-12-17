# README の CI のバッジを Rust のワークフローに替える

- Priority: Low
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/update-readme-ci-badge
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0008, 0019

## 目的

README.md の CI のバッジは wheel のワークフローの状態を表示している。0019 で wheel のワークフローを push で動かさないようにしたため、バッジは既定のブランチ (develop) の最後の実行 (2026-12-16 の push、失敗) を表示し続け、手動で実行しない限り 0018 で push を戻すまで変わらない。この間は、実際に push で動いている Rust のワークフローの状態を表示する。

## 現状

- README.md の冒頭のバッジの `Actions status` は `https://github.com/shiguredo/webcodecs-py/workflows/wheel/badge.svg` を表示し、`https://github.com/shiguredo/webcodecs-py/actions` にリンクしている
- `.github/workflows/wheel.yml` は 0019 で `workflow_dispatch` だけになった
- `.github/workflows/rust.yml` (name: rust) は push と `workflow_dispatch` で動く

## 設計方針

- `Actions status` のバッジを Rust のワークフローの状態に替える
  - URL はワークフローの `name` ではなくファイル名で指す形式 (`actions/workflows/rust.yml/badge.svg`) にし、リンク先もそのワークフローの実行一覧 (`actions/workflows/rust.yml`) にする
  - 代替テキストは、0018 で wheel のバッジを並べたときに区別できるよう `rust` にする
- 0018 の「## 設計方針」の「### ビルドと配布」に、次を追記する。0018 の `Deps-Open:` に 0024 を加える
  - wheel の `push` を戻すときに、wheel のワークフローのバッジを Rust のバッジと並べて加える。0018 の後は両方のワークフローが push で動くため、両方を表示する
  - wheel のバッジも同じくファイル名の形式 (`actions/workflows/wheel.yml/badge.svg`、リンク先は `actions/workflows/wheel.yml`) にし、代替テキストは `wheel` にする
- 0018 の「## 完了条件」に、「README.md に代替テキストが `rust` と `wheel` の 2 つのバッジが並び、wheel のバッジの画像の URL が `https://github.com/shiguredo/webcodecs-py/actions/workflows/wheel.yml/badge.svg`、リンク先が `https://github.com/shiguredo/webcodecs-py/actions/workflows/wheel.yml` になっている」を追記する
- README.md の変更なので `CHANGES.md` には記載しない (`.md` の変更は変更履歴に反映しない規約)

## 完了条件

- README.md のバッジの画像の URL が `https://github.com/shiguredo/webcodecs-py/actions/workflows/rust.yml/badge.svg`、リンク先が `https://github.com/shiguredo/webcodecs-py/actions/workflows/rust.yml`、代替テキストが `rust` になっている
- 0018 の「### ビルドと配布」に wheel のバッジを加える 2 つの項目が、「## 完了条件」に上の文が書かれ、`Deps-Open:` に 0024 がある
