# Rust コアクレートにコーデック共通の実行基盤と Opus の AudioEncoder / AudioDecoder を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: 2026-12-17
- Model: Opus 5.5
- Branch: feature/add-rust-audio-codec-opus
- Polished: 2026-12-17
- Deps-Closed: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の第 2 段階として、AudioEncoder / AudioDecoder / VideoEncoder / VideoDecoder が共通で使う実行基盤 (状態遷移、処理キュー、ワーカースレッド、コールバック) を Rust コアクレートに実装し、その上に Opus の AudioEncoder / AudioDecoder を shiguredo_opus で実装する。

C++ 実装ではこの基盤部分で GIL と std::thread に起因する不具合が繰り返し見つかっている (0003 / 0004 / 0006 / 0007)。また VideoDecoder の reset が WebCodecs 仕様どおりに state を unconfigured に戻していない (0005)。Rust 実装ではこれらを設計段階で防ぐ。

## 現状

- `src/bindings/audio_encoder.cpp` / `audio_decoder.cpp`
  - `start_worker` で std::thread を起動し、`worker_loop` がキューを処理する
  - `handle_output` は GIL を取得して output のコールバックだけを呼ぶ
  - dequeue のコールバックは 2 か所から呼ばれる。`encode()` / `decode()` の中で呼び出し元のスレッドから呼ぶものと、`handle_encoded_frame` / `handle_decoded_frame` の中でワーカースレッドからパケットごとに呼ぶもの
  - error のコールバックは `on_error` で設定できるが、どこからも呼ばれていない
  - `worker_loop` は例外を捕捉しない。不正な Opus パケットを decode すると `Opus decoding failed: corrupted stream` の例外がスレッドの外へ出て、プロセスが終了する
  - `encode_queue_size` / `decode_queue_size`、`on_output` / `on_error` / `on_dequeue` (コールバックの差し替え)、`is_config_supported` を持つ
- close / reset の振る舞い
  - `worker_loop` は停止の指示を受けてもキューが空になるまで処理を続けるため、close / reset でも保留中の encode / decode を処理しきり、output を出してから止まる
  - `AudioDecoder::close` は `flush()` を呼んでから止まる
  - reset はワーカースレッドを止め、state を unconfigured にしてからワーカースレッドを作り直す
  - close は state が closed なら何もせずに戻る。closed のときの reset は例外を出さず、state を unconfigured に戻してしまう
  - output のコールバックの中から呼んだ場合
    - AudioEncoder の close と、AudioEncoder / AudioDecoder の reset は、ワーカースレッドが自分自身を join しようとして `thread::join failed: Resource deadlock avoided` になり、state は configured のまま残る
    - AudioDecoder の close は先に `flush()` を呼び、実行中の自分のタスクの完了 (`pending_tasks_ == 0`) を待ち続けて戻らない
- dequeue のコールバックは encode / decode のたびに呼び出し元のスレッドで 1 回、出力したパケットごとにワーカースレッドで 1 回呼ばれる
- `AudioEncoder::configure`
  - codec / sample_rate / number_of_channels がなければ例外を出す。対応しない設定は `init_opus_encoder` が例外を出し、state は変えない
  - bitrate が指定されていなければ 128000 を設定する。そのため `init_opus_encoder` の `value_or(64000)` は使われない
- `src/bindings/audio_encoder_opus.cpp`
  - `init_opus_encoder` で application / bitrate / complexity (9 を明示) を設定し、VBR は常に有効にする。signal / packetlossperc / useinbandfec / usedtx は、`opus` の設定が渡されたときだけ設定する
  - 対応サンプルレートは 8000 / 12000 / 16000 / 24000 / 48000 Hz
  - `encode_frame_opus` は入力を 20ms 単位に分割し、encode 呼び出しごとに端数をゼロ詰めしてエンコードする
  - 出力の EncodedAudioChunk の timestamp は `data.timestamp() + (samples_processed * 1000000 / config_.sample_rate)` で計算しており、`samples_processed` が `uint32_t` のため桁あふれする。48kHz で 960 × 8 サンプルの AudioData を 1 回で encode すると、timestamp は `0, 20000, 40000, 60000, 80000, 10521, 30521, 50521` になる (6 パケット目で 4800 × 1000000 が 2^32 を超える)
  - 出力の EncodedAudioChunk の duration は常に 0 (`handle_encoded_frame` で `EncodedAudioChunk(..., timestamp, 0)`)
- `src/bindings/audio_decoder_opus.cpp` は `opus_decode_float` で最大 120ms (48kHz で 5760 サンプル) を F32 で出力する
- 関連する Python テスト
  - tests/test_opus.py / test_opus_encode_decode.py / test_opus_encoder_config.py / test_opus_error_handling.py
  - tests/test_opus_float32_padding.py / test_opus_last_frame.py / test_opus_timestamp.py
  - tests/test_audio_on_dequeue.py / test_parallel_audio.py / test_free_threading.py
  - tests/test_audio_encoder_close_reset_deadlock.py / test_audio_decoder_close_reset_deadlock.py
  - tests/test_opus_error_handling.py の `test_opus_unsupported_sample_rate` は、configure が同期で RuntimeError を投げ、メッセージに `NotSupportedError` と対応サンプルレートが含まれることを確認している
  - flush を呼ばずに close / reset した後の output を確認しているテストはない

shiguredo_opus (2026.4.0) で現行と同等の設定ができる。

| C++ (libopus) | shiguredo_opus |
|---|---|
| `opus_encoder_create` の application | `EncoderConfig` の `application` (`Application`) |
| `OPUS_SET_BITRATE` / `OPUS_SET_COMPLEXITY` / `OPUS_SET_SIGNAL` | `bitrate` / `complexity` / `signal` |
| `OPUS_SET_PACKET_LOSS_PERC` / `OPUS_SET_INBAND_FEC` / `OPUS_SET_DTX` / `OPUS_SET_VBR` | `packet_loss_perc` / `inband_fec` (`InbandFec`) / `dtx` / `vbr` |
| `opus_encode_float` | `Encoder::encode_f32` |
| `opus_decode_float` | `Decoder::decode_f32` |

## 設計方針

### 型と範囲

- コアクレートに `AudioEncoder` / `AudioDecoder` を追加する。コーデックは enum で切り替え、本 issue では Opus だけを持つ。0010 で AAC を同じ enum に追加する
- 0008 で 0009 に割り当てた設定とサポート判定の型を実装する
  - `AudioEncoderConfig` / `AudioDecoderConfig` / `OpusEncoderConfig` / `AudioEncoderSupport` / `AudioDecoderSupport` と、`is_config_supported` (Opus はサンプルレート 5 種、チャンネル数 1〜2)
  - FLAC の設定は 0017 で削除するため持たない。AAC の codec 文字列は 0010 で扱う
  - codec が前後の ASCII 空白を除くと空になる設定は、W3C WebCodecs の「valid AudioEncoderConfig」/「valid AudioDecoderConfig」に従って不正な設定 (TypeError 相当の `Error::InvalidArgument`) にし、対応していない codec (NotSupportedError 相当の `Error::NotSupported`) と区別する
- メソッドは `&self` で受け、型は `Send + Sync` にする。0018 で `frozen` の `#[pyclass]` から使うため
- 実行基盤 (state、キュー、世代番号、flush の待ち、ワーカースレッドの停止と join) は 1 つのモジュールにまとめ、AudioEncoder / AudioDecoder / VideoEncoder / VideoDecoder の 4 つで共通に使う。コーデックごとの処理は enum で切り替え、トレイトは作らない

### スレッドとチャネル

- 1 つのインスタンスにワーカースレッドを 1 つ持ち、close または Drop まで使い続ける。reset ではワーカースレッドを止めない
- コーデックのインスタンスは configure を受けたワーカースレッドの中で生成・使用・破棄し、スレッド間で移動しない
  - shiguredo_audio_toolbox (0010) の Encoder / Decoder は `Send` を実装していないため、実行基盤はコーデックの型に `Send` を要求しない
- API 側からワーカースレッドへは `std::sync::mpsc` で configure / encode / decode / flush / reset / close とコールバックの差し替えを送る (shiguredo-rust の「Mutex より先にチャネルを検討する」方針)
  - `Receiver` はワーカースレッドだけが持ち、API 側の型は `Sender` を持つ
- state / 世代番号 / キューのサイズの更新と、保留中の flush の登録と解除は、1 つの `Mutex` で直列化する
  - 個別のアトミック型で更新すると、「世代を確かめた直後に reset がキューのサイズを 0 にし、その後にワーカースレッドがサイズを減らす」「flush が state を確かめた直後にワーカースレッドが失敗で終わり、その後に登録した flush の待ちを誰も解かない」といった競合が起きるため
  - このロックはコールバックの呼び出し中には保持しない。`Mutex` を使う理由はコードのコメントに書く
  - state とキューのサイズを任意のスレッドから読むためにアトミック型を併用してもよい。その場合も更新は上記のロックの中で行う
- ワーカースレッドの `JoinHandle` は 1 回だけ取り出して join する

### コールバック

- output / error / dequeue のコールバックは `Box<dyn FnMut(...) + Send>` のクロージャで受け取り、ワーカースレッドが所有して呼ぶ
- コールバックの差し替え (`on_output` / `on_error` / `on_dequeue` 相当) はワーカースレッドへのメッセージで行う。ワーカースレッドがコールバックを所有するため、呼び出し中にロックを保持しない。差し替えのメッセージは reset による破棄の対象にしない
- 0018 の PyO3 層ではクロージャの中で GIL を取得して Python の callable を呼ぶ
- dequeue のコールバックは、ワーカースレッドが現在の世代のタスクをキューから取り出してキューのサイズを減らしたときに 1 回呼ぶ (WebCodecs 仕様の「Decrement [[encodeQueueSize]] and run the Schedule Dequeue Event algorithm」)。reset / close で捨てる古い世代のタスクでは、キューのサイズを減らさず dequeue も呼ばない
- ワーカースレッドで encode / decode が失敗したら、WebCodecs 仕様の Close AudioEncoder / Close AudioDecoder を EncodingError で実行するのに相当する処理を行う。プロセスは終了させない
  - state を closed にし、保留中の encode / decode を破棄し、error のコールバックを呼んでから、保留中の flush の待ちを同じエラーで解く。仕様の Close は Reset で flush の promise を reject してから [[error callback]] を呼ぶが、reject の処理はマイクロタスクで後から走るため、利用者からは error のコールバックが先に見える。同期的に flush の待ちを解くこの実装で同じ順に見えるよう、error のコールバックを先に呼ぶ
  - キューのサイズは reset / close と同じく 0 にし、0 にする前のサイズが 1 以上なら、error のコールバックの後に dequeue のコールバックを 1 回呼ぶ (仕様の Close は Reset を実行し、Schedule Dequeue Event はタスクとして後から実行される)
  - ワーカースレッドはその後に自分で終わる。join は Drop で行う
- コールバックから自分自身を操作するテストでは、コールバックから `Weak` で参照する (`Arc` で参照すると循環して Drop されない)

### 各操作の振る舞い

- configure
  - 設定の検査は API 側で同期的に行い、対応しない設定は同期でエラー (NotSupportedError 相当) を返して state を変えない。`test_opus_unsupported_sample_rate` が確認している現行の振る舞いを維持する
  - 検査を通ったら state を同期的に configured にし、設定をワーカースレッドへ送ってコーデックを生成する。生成に失敗した場合は、encode / decode の失敗と同じ手順の Close に相当する処理を、EncodingError ではなく NotSupportedError 相当のエラーで行う
  - configure はワーカースレッドの応答を待たない。0018 で configure の間 GIL を解放しなくて済むようにするため
- flush はワーカースレッドからの完了通知を待つ
- reset / close は WebCodecs 仕様の Reset / Close アルゴリズムに合わせる (仕様の Close は Reset を実行してから state を closed にする)
  - state が closed のときの reset / close はエラー (InvalidStateError 相当) を返し、state は closed のままにする (仕様の Reset の手順 1)。現行の C++ は closed のときの close を何もせずに戻しているが、仕様に合わせる。同じインスタンスに close を 2 回呼ぶ Python テストはない
  - 保留中の encode / decode を破棄する (仕様の「Remove all control messages from the [[control message queue]]」)。reset / close より前に積まれた処理の output は出さない
  - キューのサイズを 0 にする。0 にする前のサイズが 1 以上なら、dequeue のコールバックを 1 回呼ぶ (仕様の Reset)
  - 保留中の flush の待ちを、ワーカースレッドの処理を待たずにすぐ解き、中断を表すエラー (AbortError 相当) を返す
  - 実現方法の例: reset / close は API 側で世代番号を進め、ワーカースレッドは古い世代のメッセージと output を捨てる。flush ごとの完了通知の送信側を API 側でも持ち、reset / close とワーカースレッド自身の Close に相当する処理がそこへ中断や失敗のエラーを送る
  - reset 後の state は unconfigured にする (仕様の Reset AudioEncoder / Reset AudioDecoder アルゴリズム)。ワーカースレッドはコーデックを破棄し、次の configure を待つ
- ワーカースレッドの停止と join は close と Drop で行い、1 回だけ行う。Drop は state を見ずに停止して join する。複数のスレッドから close / reset / Drop を同時に呼んでも panic せず (close より後に呼ばれた close / reset は InvalidStateError 相当のエラーを返す)、最後の state は closed になる
- ワーカースレッド上 (コールバックの中) から呼ばれた場合
  - encode / decode はそのまま積む
  - flush は自分自身の完了を待つことになるため、待たずにエラー (InvalidStateError 相当) を返す
  - reset / close は、join しないことを除いて他のスレッドから呼んだ場合と同じ処理を行う。保留中の flush の待ちも解く。ワーカースレッドはコールバックから戻った後に close のメッセージを受けて終わる
  - Drop も join しない
- ワーカースレッド以外での Drop は close と同じく停止して join する。0018 の PyO3 層は、GIL を保持したまま join しないように、GIL を解放してから Drop する (0004 のデストラクタ経路のデッドロックを防ぐ)

### Opus

- `shiguredo_opus = "2026.4"` に依存する。DRED は使わないため `default-features = false` とする
- 現行の設定と端数処理を維持する
  - bitrate が指定されていなければ、`AudioEncoder::configure` と同じく 128000 を明示する。shiguredo_opus は bitrate を指定しないとチャンネル数とサンプルレートから決まる値になるため
  - complexity は 9 を明示する。shiguredo_opus の `EncoderConfig::complexity` の doc は未指定時の値を 10 としているが、libopus 1.6.1 の `opus_encoder_init` は 9 を設定しており一致しないため、明示して値を固定する
  - `Encoder::encode_f32` は入力長が 1 フレーム分と一致している必要があるため、20ms 単位の分割と端数のゼロ詰めはコアクレート側で行う
- C++ の振る舞いを移さず、以下は正しい振る舞いで実装する
  - timestamp の計算は 64 bit で行い、桁あふれさせない
  - 出力の EncodedAudioChunk の duration は、各パケットが表す長さ (20ms = 20000 マイクロ秒) にする。端数をゼロ詰めした最後のパケットも 20000 マイクロ秒とする

### 0018 への引き継ぎ

- 本 issue で変わる振る舞いは、0018 で Python に公開した時点で利用者に見える。`CHANGES.md` への記載と、PyO3 層の Drop で GIL を解放することは、0018 の「0009 から引き継ぐ作業」に書いてある
- C++ 実装と Python パッケージ (`src/webcodecs/`) は本 issue では変更しない

## 完了条件

- 以下の振る舞いを Rust のテストで検証し、`cargo test` が `.github/workflows/rust.yml` の全 runner で通る
  - Opus のエンコードとデコードのラウンドトリップ
  - 20ms 単位の分割と端数のゼロ詰め (tests/test_opus.py の `test_opus_variable_frame_sizes` / `test_opus_encoder_multiple_frames_single_encode` と同じ観点)
  - 48kHz で 960 × 8 サンプルの AudioData を 1 回で encode したとき、timestamp が 20000 刻みになり、duration がすべて 20000 になること
  - `is_config_supported` と、対応しない設定の configure が同期でエラーになり state が変わらないこと
  - 空の codec 文字列の設定が `Error::InvalidArgument` になり、対応していない codec の `Error::NotSupported` と区別されること
  - configure / flush / reset / close による状態遷移と、reset 後の state が unconfigured であること
  - reset / close で保留中の encode / decode が破棄され、その output が出ないこと。キューのサイズが 0 になり、dequeue のコールバックが 1 回呼ばれること
  - closed のときの reset / close がエラーになり、state が closed のままであること
  - 不正な Opus パケットの decode で error のコールバックが呼ばれ、state が closed になること。decode の直後に呼んだ flush が、ワーカースレッドが decode を処理する前から待っていた場合も、closed になった後に呼んだ場合も、すぐエラーで戻ること
  - output のコールバックの中から encode / flush / reset / close を呼んだとき、デッドロックせず、flush がエラーを返すこと
  - 複数のスレッドから close / reset を同時に呼んでも panic せず、最後の state が closed になること
  - flush の完了待ちの最中に、別スレッドまたは output のコールバックの中から reset / close すると、待ちがすぐ解けてエラーが返ること
  - ワーカースレッド以外の Drop でワーカースレッドが停止すること、コールバックの中で最後の参照が Drop されても panic しないこと
  - コールバックの差し替えが、差し替えより後に積んだ encode / decode の output / dequeue に反映されること
- 本 issue のコミットで pre-commit と pre-push の prek のフックが通る

## 解決方法

### 実装

- `crates/webcodecs-core/src/codec_runtime.rs`: エンコーダーとデコーダーが共通で使う実行基盤を追加した
  - API 側は `std::sync::mpsc` の `Sender` でワーカースレッドへ configure / encode / decode / flush / reset / close とコールバックの差し替えを送る。コーデックとコールバックはワーカースレッドが所有する
  - state / 世代番号 / キューのサイズ / 保留中の flush を 1 つの `Mutex` で直列化し、ロックはコールバックの呼び出し中に保持しない
  - reset / close / Drop と失敗の Close は世代番号を進め、ワーカースレッドは古い世代のメッセージと output を捨てる
  - ワーカースレッドのエラーは `WorkerError` で NotSupported / Encoding にそろえる
  - コールバックが panic した場合は、保留中の flush の待ちを解いてからワーカースレッドを終わらせ、panic は close または Drop の join で呼び出し元に戻す
- `crates/webcodecs-core/src/audio_encoder.rs` / `audio_decoder.rs`: `AudioEncoder` / `AudioDecoder` と設定・サポート判定の型を追加した。メソッドは `&self` で受け、型は `Send + Sync` にした
- `crates/webcodecs-core/src/opus.rs`: shiguredo_opus で Opus のエンコードとデコードを行う。20ms 単位の分割と端数のゼロ詰め、64 bit の timestamp の計算、duration を 20000 マイクロ秒にすることを行う
- `crates/webcodecs-core/src/error.rs`: `Aborted` (AbortError 相当)、`Encoding` (EncodingError 相当)、`WorkerThread` (ワーカースレッドの起動の失敗) を追加した
- `crates/webcodecs-core/Cargo.toml`: `shiguredo_opus = { version = "2026.4", default-features = false }` を追加した

### 設計判断

- 失敗の Close では、error のコールバックを呼んでから保留中の flush の待ちを同じ種類とメッセージのエラーで解き、その後に dequeue のコールバックを呼ぶ。仕様の Close は flush の promise を reject してから error のコールバックを呼ぶが、reject の処理はマイクロタスクで後から走るため、利用者から見える順に合わせた
- コールバックの差し替えは、きっかけになった呼び出し (configure / encode / flush / reset / close) の時点で設定されていたコールバックが呼ばれる、という規則で doc に書いた。reset / close / 失敗で捨てたときの dequeue は、それぞれ reset / close / 失敗した encode / decode がきっかけになる
- AudioDecoder は [[key chunk required]] を持たず、chunk の type を見ずに decode する。Opus の登録は chunk の type を常に key とするため。VideoDecoder での扱いは 0011 の設計方針に追記した
- Opus の complexity は 9 を明示した (仕様の 6.1 の既定値の SHOULD と libopus の初期値に合わせる)

### テスト

- 単体テスト: `tests/test_audio_encoder.rs` (26 件)、`tests/test_audio_decoder.rs` (7 件)、`tests/test_error.rs` に追加した。完了条件の振る舞いのほか、設定し直し、キューに積まれた encode へのコールバックの差し替えの反映、コールバックの panic の close での再開、`Send + Sync` を確かめる。スレッドをまたぐ待ちは `tests/helpers/audio.rs` の `spawn_background` で期限を付けた
- PBT: `pbt/tests/prop_audio_encoder.rs` で、最大 6 パケット分の長さで、対応する 5 種のサンプルレートと 1〜2 チャンネルの AudioData のエンコードとデコードのラウンドトリップで、パケット数・timestamp・duration と、2 パケット以上の入力でのデコード後のエネルギーの比 (0.25 から 4) を確かめる
- `cargo test --locked` は 124 件が通り、音声のテストを 20 回繰り返して失敗しないことを確かめた。`.github/workflows/rust.yml` の全 runner での `cargo test` は、この issue の PR の CI で確かめる

### 0018 への引き継ぎ

- 0009 で変わる振る舞い (flush の InvalidState / AbortError、失敗時の Close、コールバックの差し替えの規則、キューのサイズを減らす時点、timestamp の桁あふれの修正、設定し直しの扱いなど) の `CHANGES.md` への記載と、PyO3 層で決めること (error のコールバックに渡す値、Python のコールバックの例外を panic にしないこと、Drop で GIL を解放すること) を、0018 の「0009 から引き継ぐ作業」に書いた
