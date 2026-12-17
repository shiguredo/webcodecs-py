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

- `Actions status` のバッジを `workflows/rust/badge.svg` に替える
- 0018 に、wheel の `push` を戻すときにバッジを wheel のワークフローに戻すか、両方を表示するかを決めることを追記する。0018 の `Deps-Open:` に 0024 を加える
- README.md の変更なので `CHANGES.md` には記載しない (`.md` の変更は変更履歴に反映しない規約)

## 完了条件

- README.md のバッジが Rust のワークフローの状態を表示している
- 0018 にバッジの扱いが書かれ、`Deps-Open:` に 0024 がある
