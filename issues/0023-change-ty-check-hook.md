# C++ をビルドしない間は prek の ty check を外す

- Priority: Medium
- Created: 2026-12-17
- Completed: {YYYY-MM-DD}
- Model: Opus 5.5
- Branch: feature/change-ty-check-hook
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0019

## 目的

PyO3 + maturin に切り替える (0018) まで C++ の実装をビルドしない方針にし、0019 で CI もそれに合わせた。prek の `ty-check` は C++ のビルドで生成される型スタブを前提にしているため、C++ をビルドしていない環境ではコミットのたびに失敗する。手元に以前のビルドで作った古いスタブがある環境では通るが、そのスタブに照らした判定は削除や変更の確認にならない。この間は ty check を prek から外す。

## 現状

- `prek.toml` の `ty-check` は `entry = "uv run ty check"`、`pass_filenames = false`、`always_run = true` で、pre-commit のたびに Python のファイルの変更の有無にかかわらず動く
- `src/webcodecs/__init__.py` は `from .webcodecs_ext import (...)` で C++ の拡張モジュールから型を読み込む
  - `webcodecs_ext.pyi` は `CMakeLists.txt` の `nanobind_add_stub` が C++ のビルドで生成し、`.gitignore` の `*.pyi` で git の管理外にしている
  - 生成物のない状態 (`git archive HEAD` を展開したもの) で `ty check` を実行すると ``error[unresolved-import]: Cannot resolve imported module `.webcodecs_ext` `` で失敗する (0019 のレビューで確認)
- 0017 は C++ をビルドしないまま C++ と Python から FLAC と ImageDecoder を削除し、確認から ty check を外している

## 設計方針

- `prek.toml` から `ty-check` のフックを削除する
  - 型スタブをリポジトリに置く案は採らない。C++ の実装と一緒に更新しないと実装と食い違い、0018 で PyO3 から生成するスタブに置き換わるため
  - `files` で `.py` の変更に限る案も採らない。`.py` を変えたコミットでは引き続き失敗するため
  - ty の `allowed-unresolved-imports` で `webcodecs.webcodecs_ext` の解決の失敗を許す案も採らない。`unused-type-ignore-comment` の warning が残って失敗し、それも抑えるとスタブがある環境での判定まで弱めるため
- shiguredo-python の規約は prek で ty をフックするよう定めているが、この間は型スタブがなく判定が成り立たないため一時的に外し、0018 で戻す
- `prek.toml` に、ty check を外している理由をコメントで書く
- 0018 に、PyO3 + maturin の型スタブを生成できるようになった時点で `ty-check` のフックを戻し、このコメントを削除することを追記する。0018 の `Deps-Open:` に 0023 を加える
- `CHANGES.md` の `## develop` の `### misc` に `[CHANGE]` として記載する。0018 でフックを戻すとき、このエントリがまだ `## develop` にあれば削除し、リリース済みなら残して戻したことを新しいエントリとして記載する (0019 と同じ扱い)

## 完了条件

- `prek.toml` に `ty-check` のフックがなく、外している理由のコメントがある
- 型スタブのない状態で、Python のファイルを変えたコミットの pre-commit が ty check で失敗しない
- 0018 にフックを戻す作業が書かれ、`Deps-Open:` に 0023 がある
- `CHANGES.md` の `### misc` に `[CHANGE]` として記載されている
