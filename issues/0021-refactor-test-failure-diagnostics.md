# Rust コアクレートのテストの失敗時の診断を改善する

- Priority: Low
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/refactor-test-failure-diagnostics
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0008

## 目的

0008 で追加した Rust のコアクレートのテストは、失敗したときに原因を特定する情報が足りない箇所がある。テストが失敗したときに、どのケースで、どの値が、どの呼び出し元で食い違ったのかを出力から読み取れるようにし、調査の手間を減らす。0008 のレビューで指摘され、反映を見送った改善をまとめて扱う。

## 現状

- `assert!(matches!(..., Err(Error::...)))` の形のアサーションが `crates/webcodecs-core/tests/` の test_video_frame.rs / test_audio_data.rs / test_video_scaler.rs に多数ある。失敗しても実際の値 (成功した値や別の variant のエラー) を出力しない。`crates/webcodecs-core/pbt/tests/` にはこの形のアサーションはなく、`prop_codec_string.rs` は `match` で期待しない値を `panic!` のメッセージに含めている
- `crates/webcodecs-core/tests/test_video_scaler.rs` の `assert_planes` / `assert_size` は、ループや複数の呼び出し元から使うヘルパーだが `#[track_caller]` がなく、失敗の位置がヘルパーの中を指す
- PBT のピクセルデータやサンプルの比較 (`crates/webcodecs-core/pbt/tests/prop_video_scaler.rs` の `assert_eq!(i420_planes(&i420)?, expected, ...)`、`crates/webcodecs-core/pbt/tests/prop_audio_data.rs` の `copy_to_matches_reference` など) は、大きな `Vec<u8>` を `assert_eq!` で比べるため、失敗すると配列全体を出力し、最初に食い違った位置が分からない
- PBT のクロージャの中の `?` で返るエラーには、どのケースで起きたかの情報 (`case` の文字列) が付かない

## 設計方針

- `matches!` のアサーションは、失敗時に実際の値を出力する形にする (例: `match` で期待しない値を `panic!` のメッセージに含める、または期待するエラーのメッセージを `assert_eq!` で比べる)
- テストのヘルパーに `#[track_caller]` を付ける
- 大きなバイト列の比較は、最初に食い違った位置 (プレーン、行、列、インデックス) と前後の値だけを出力するヘルパーを `crates/webcodecs-core/tests/helpers/` と PBT のクレートに用意して使う
- PBT の `?` で返すエラーに、ケースの情報を付ける
- テストが検証する内容 (期待値、ケース、カバレッジゲート) は変えない。テストの削除や無効化はしない
- 本体のコード (`crates/webcodecs-core/src/`) は変更しない

## 完了条件

- `crates/webcodecs-core/tests/` に、失敗時に実際の値を出力しない `assert!(matches!(...))` が残っていない
- 複数の呼び出し元から使うテストのヘルパーに `#[track_caller]` が付いている
- 大きなバイト列の比較の失敗時に、最初に食い違った位置と値が出力される
- `cargo test` が `.github/workflows/rust.yml` の全 runner で通る
