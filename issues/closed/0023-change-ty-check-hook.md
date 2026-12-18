# C++ をビルドしない間は prek の ty check を外す

- Priority: Medium
- Created: 2026-12-17
- Completed: 2026-12-18
- Model: Opus 5.5
- Branch: feature/change-ty-check-hook
- Polished: {YYYY-MM-DD}
- Deps-Closed: 0019

## 目的

PyO3 + maturin に切り替える (0018) まで C++ の実装をビルドしない方針にし、0019 で CI もそれに合わせた。prek の `ty-check` は C++ のビルドで生成される型スタブを前提にしているため、型スタブのない環境 (C++ をビルドしたことのない環境) ではコミットのたびに失敗する。以前のビルドで作った古いスタブが手元に残っている環境では通るが、そのスタブに照らした判定は削除や変更の確認にならない。この間は ty check を prek から外す。

## 現状

- `prek.toml` の `ty-check` は `entry = "uv run ty check"`、`pass_filenames = false`、`always_run = true` で、pre-commit のたびに Python のファイルの変更の有無にかかわらず動く
- `src/webcodecs/__init__.py` は `from .webcodecs_ext import (...)` で C++ の拡張モジュールから型を読み込む
  - `webcodecs_ext.pyi` は `CMakeLists.txt` の `nanobind_add_stub` が C++ のビルドで生成し、`.gitignore` の `*.pyi` で git の管理外にしている
  - 生成物のない状態 (`git archive HEAD` を展開したもの) で `ty check` を実行すると ``error[unresolved-import]: Cannot resolve imported module `.webcodecs_ext` `` で失敗する (0019 のレビューで確認)
- 0017 は C++ をビルドしないまま C++ と Python から FLAC と ImageDecoder を削除する計画で、確認に ty check を使わない
- 0018 は `.pyi` を maturin の `--generate-stubs` で生成する (mp4-py と同じ方法)。mp4-py では開発ビルドの `maturin develop --release` はスタブを生成せず、wheel のビルドか `maturin generate-stubs` で生成し、`*.pyi` を git の管理外にしている。スタブが git の管理外でビルドのときにしか作られない点は C++ のときと変わらない

## 設計方針

- `prek.toml` から `ty-check` のフックを削除する
  - 型スタブをリポジトリに置く案は採らない。C++ の実装と一緒に更新しないと実装と食い違い、0018 で PyO3 から生成するスタブに置き換わるため
  - `files` で `.py` の変更に限る案も採らない。`.py` を変えたコミットでは引き続き失敗するため
  - ty の `allowed-unresolved-imports` で `webcodecs.webcodecs_ext` の解決の失敗を許す案も採らない。`unused-type-ignore-comment` の warning が残って失敗し、それも抑えるとスタブがある環境での判定まで弱めるため
- shiguredo-python の規約は prek で ty をフックするよう定めているが、この間は型スタブがないか古く、判定が成り立たないため一時的に外し、0018 で戻す
- `pyproject.toml` の `lint` グループの ty と `[tool.ty]` の設定は、手動で `uv run ty check` を実行するときと 0018 で戻すときのために残す
- `prek.toml` に、ty check を外している理由をコメントで書く
- `CHANGES.md` の `## develop` の `### misc` に `[CHANGE]` として「prek の pre-commit から ty check を外す」を記載する
- 0018 の「## 設計方針」に「### 0023 から引き継ぐ作業」を新しく作り (「### 0013 から引き継ぐ作業」の後)、次の 3 つを書く。0018 の `Deps-Open:` に 0023 を加える
  - 開発環境で型スタブを用意する手段を決める (例: 開発ビルドで `maturin develop --generate-stubs` を使う、フックの中でスタブを生成してから ty check を実行する)。スタブが git の管理外でビルドのときにしか作られないため、決めずにフックを戻すと、スタブのない環境で同じ失敗が再発する
  - その手段を用意したうえで、shiguredo-python の規約に沿った形で ty のフックを戻し、`prek.toml` の外している理由のコメントを削除する
  - 0023 で `CHANGES.md` の `### misc` に追加した「prek の pre-commit から ty check を外す」の `[CHANGE]` が、まだ `## develop` にあれば削除する。リリース済みのバージョンの節に移っていれば残し、ty のフックを戻したことを `## develop` に新しいエントリとして記載する (0019 と同じ扱い)
- 0018 の「## 完了条件」に、次の 2 つを書く
  - 「0023 から引き継ぐ作業」がすべて済んでいる
  - 型スタブを生成していない新しい clone でも、決めた手順どおりに準備すれば ty のフックが通る

## 完了条件

- `prek.toml` に `ty-check` のフックがなく、外している理由のコメントがある
- `CHANGES.md` の `### misc` に「prek の pre-commit から ty check を外す」が `[CHANGE]` として記載されている
- 0018 に「### 0023 から引き継ぐ作業」の 3 つと「## 完了条件」の 2 つが書かれ、`Deps-Open:` に 0023 がある

## 解決方法

- `prek.toml` から `ty-check` フックを削除し、外している理由をコメントで残した。`pyproject.toml` の ty と `[tool.ty]` は残した
- `CHANGES.md` の `### misc` に「prek の pre-commit から ty check を外す」を `[CHANGE]` で記載した
- 0018 の「### 0013 から引き継ぐ作業」の後に「### 0023 から引き継ぐ作業」を追加し、型スタブの用意、フックを戻すこと、`CHANGES.md` の扱いの 3 つを書いた。完了条件に、その作業が済んでいることと、新しい clone でも決めた手順で ty のフックが通ることを追加した
- 0018 の `Deps-Open:` に 0023 を加えた。引き継ぐ作業は 0018 側に残るため、`Deps-Closed` には移していない
