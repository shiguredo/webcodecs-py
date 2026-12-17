//! エンコーダーとデコーダーが共通で使う実行基盤
//!
//! 状態遷移、処理のキュー、ワーカースレッド、コールバックの呼び出しを受け持ち、コーデックごとの処理は関数で受け取る。

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 3 AudioDecoder Interface と 5 AudioEncoder Interface (VideoDecoder / VideoEncoder も同じ構成) で、
// 節の番号は今後の改訂で変わる可能性がある。
//
// - 制御メッセージのキュー ([[control message queue]]) をワーカースレッドへの mpsc のチャネルで表す
// - [[encodeQueueSize]] / [[decodeQueueSize]] はワーカースレッドが現在の世代の処理を取り出したときに減らし、
//   そのたびに dequeue のコールバックを 1 回呼ぶ。仕様の Schedule Dequeue Event は、まだ発火していない dequeue
//   イベントがあれば新しく積まない ([[dequeue event scheduled]]) が、ここではまとめずに毎回呼ぶ。
//   dequeue のコールバックはワーカースレッドで同期的に呼ぶため、発火を待つイベントが残らないから
// - Reset は [[state]] を "unconfigured" にし、制御メッセージを捨て、キューのサイズを 0 にして、
//   保留中の flush を AbortError で終える。0 にする前のサイズが 1 以上なら dequeue のコールバックを 1 回呼ぶ
// - Close は Reset を実行してから [[state]] を "closed" にする。エンコードやデコードの失敗による Close は、
//   error のコールバックを呼んでから、AbortError ではなく失敗を表すエラーで flush を終える
//   (順序の理由は close_with_error を参照)
//
// 仕様は API の呼び出しとコールバックを同じイベントループで直列に実行するが、ここではワーカースレッドで
// コールバックを呼ぶ。reset / close と、それより前に始まった処理の output が重なった場合の扱いは
// 「世代番号」を参照。

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle, ThreadId};

use crate::error::Error;
use crate::types::CodecState;

/// output のコールバック
pub(crate) type OutputCallback<O> = Box<dyn FnMut(O) + Send>;
/// error のコールバック
pub(crate) type ErrorCallback = Box<dyn FnMut(Error) + Send>;
/// dequeue のコールバック
pub(crate) type DequeueCallback = Box<dyn FnMut() + Send>;
/// コーデックの処理が出力を 1 つずつ渡す関数
pub(crate) type Emit<'a, O> = &'a mut dyn FnMut(O);

/// コーデックごとの処理
///
/// `C` は設定、`I` は入力、`O` は出力、`K` はコーデックのインスタンスの型。
/// どの関数もワーカースレッドで呼ばれ、`K` はワーカースレッドの外へ出ないため `Send` を要求しない。
/// 返したエラーは、[`Error::NotSupported`] と [`Error::Encoding`] 以外を Encoding にそろえてから、error のコールバックと
/// flush に渡す。
pub(crate) struct CodecFunctions<C, I, O, K> {
    /// 設定からコーデックのインスタンスを作る。対応していない場合は [`Error::NotSupported`] を返す
    pub(crate) create: fn(&C) -> Result<K, Error>,
    /// 入力を 1 つ処理し、出力を渡された関数に渡す。失敗した場合は [`Error::Encoding`] を返す
    pub(crate) process: fn(&mut K, I, Emit<'_, O>) -> Result<(), Error>,
    /// コーデックが保持している出力をすべて出す。失敗した場合は [`Error::Encoding`] を返す
    pub(crate) flush: fn(&mut K, Emit<'_, O>) -> Result<(), Error>,
}

/// flush の待ちの結果
enum FlushOutcome {
    /// 保留中の処理がすべて終わった
    Completed,
    /// reset / close で中断された
    Aborted,
    /// エンコードやデコードの失敗、またはコーデックを作れなかったことで closed になった
    Failed(Error),
    /// コールバックやコーデックの処理の panic で、ワーカースレッドが終わった
    Panicked,
}

/// API 側とワーカースレッドで共有する状態
///
/// state / 世代番号 / キューのサイズと、完了を待っている flush を持つ。
struct Shared {
    /// コーデックの状態
    state: CodecState,
    /// 世代番号
    ///
    /// reset / close / Drop と、失敗による Close と、ワーカースレッドの panic のたびに進める。
    /// メッセージと output は送ったときの世代番号を持ち、ワーカースレッドは現在の世代番号と異なるものを捨てる。
    /// 処理の途中で reset / close された場合は、output を出す直前の判定より後の output を出さない。
    /// 判定とコールバックの呼び出しの間はロックを保持しないため、reset / close と同時に判定を通った output は
    /// reset / close の後に届くことがある。
    generation: u64,
    /// キューのサイズ (`[[encodeQueueSize]]` / `[[decodeQueueSize]]`)
    queue_size: u32,
    /// 次に登録する flush の待ちの識別子
    next_flush_id: u64,
    /// 完了を待っている flush の識別子と、結果を送る送信側
    flushes: Vec<(u64, Sender<FlushOutcome>)>,
}

impl Shared {
    /// 保留中の処理を捨てて、次の世代に進める
    ///
    /// キューのサイズを 0 にし、保留中の flush の待ちを取り出して返す。
    /// 戻り値の bool は、0 にする前のサイズが 1 以上だったか (dequeue のコールバックを呼ぶか)。
    fn discard_pending(&mut self) -> (bool, Vec<(u64, Sender<FlushOutcome>)>) {
        let dequeue = self.discard_queue();
        (dequeue, std::mem::take(&mut self.flushes))
    }

    /// 保留中の flush の待ちを残したまま、キューのサイズを 0 にして次の世代に進める
    ///
    /// 戻り値は、0 にする前のサイズが 1 以上だったか (dequeue のコールバックを呼ぶか)。
    fn discard_queue(&mut self) -> bool {
        self.generation += 1;
        let dequeue = self.queue_size > 0;
        self.queue_size = 0;
        dequeue
    }
}

/// ワーカースレッドへのメッセージ
enum Message<C, I, O> {
    /// コーデックを設定する
    Configure { generation: u64, config: C },
    /// 入力を 1 つ処理する
    Process { generation: u64, input: I },
    /// 保留中の処理を終えてから、識別子 `id` の flush の待ちを解く
    Flush { generation: u64, id: u64 },
    /// コーデックを破棄する。`dequeue` が true なら dequeue のコールバックを呼ぶ
    Reset { dequeue: bool },
    /// ワーカースレッドを終える。`dequeue` が true なら dequeue のコールバックを呼ぶ
    Close { dequeue: bool },
    /// output のコールバックを差し替える
    SetOutput(OutputCallback<O>),
    /// error のコールバックを差し替える
    SetError(ErrorCallback),
    /// dequeue のコールバックを差し替える
    SetDequeue(Option<DequeueCallback>),
}

/// ワーカースレッドが所有するコールバック
struct Callbacks<O> {
    output: OutputCallback<O>,
    error: ErrorCallback,
    dequeue: Option<DequeueCallback>,
}

impl<O> Callbacks<O> {
    fn call_dequeue(&mut self) {
        if let Some(dequeue) = self.dequeue.as_mut() {
            dequeue();
        }
    }
}

/// エンコーダーとデコーダーの実行基盤
///
/// 1 つのインスタンスにワーカースレッドを 1 つ持ち、close または Drop まで使い続ける。
/// メソッドは `&self` で受け、複数のスレッドから同時に呼べる。
pub(crate) struct CodecRuntime<C, I, O> {
    /// エラーメッセージに使う型の名前 (AudioEncoder など)
    name: &'static str,
    // 状態をワーカースレッドだけに持たせ、API 側からはチャネルで操作を依頼する構成は採らない。
    // state() / キューのサイズは同期で読む必要があり、reset / close はワーカースレッドがコールバックやコーデックの
    // 処理の途中で止まっていても、保留中の処理を捨てて flush の待ちをすぐ解く必要があるため、ワーカースレッドの
    // 応答を待てない。
    // state / 世代番号 / キューのサイズの更新と、flush の待ちの登録と解除は 1 つのロックで直列化する。個別の
    // アトミック型で更新すると、「世代を確かめた直後に reset がキューのサイズを 0 にし、その後にワーカースレッドが
    // サイズを減らす」「flush が state を確かめた直後にワーカースレッドが失敗で終わり、その後に登録した flush の
    // 待ちを誰も解かない」といった競合が起きるため。
    // ワーカースレッドへのメッセージの送信もこのロックの中で行い、チャネルの中のメッセージの順序と世代番号の変化の
    // 順序を一致させる。コールバックとコーデックの処理の呼び出し中にはこのロックを保持しない
    /// API 側とワーカースレッドで共有する状態
    shared: Arc<Mutex<Shared>>,
    /// ワーカースレッドへのメッセージの送信側
    sender: Sender<Message<C, I, O>>,
    // close は &self で呼ばれるため、JoinHandle を取り出す内部可変性のために Mutex で保護する。
    // 取り出すときだけロックし、join の間は保持しない
    /// ワーカースレッドの JoinHandle。close または Drop で 1 回だけ取り出して join する
    worker: Mutex<Option<JoinHandle<()>>>,
    /// ワーカースレッドの識別子。コールバックの中から呼ばれたかどうかの判定に使う
    worker_id: ThreadId,
}

impl<C, I, O> CodecRuntime<C, I, O>
where
    C: Send + 'static,
    I: Send + 'static,
    O: Send + 'static,
{
    /// ワーカースレッドを起動して実行基盤を作る
    ///
    /// スレッドを起動できなかった場合は [`Error::WorkerThread`] を返す。
    pub(crate) fn new<K: 'static>(
        name: &'static str,
        output: OutputCallback<O>,
        error: ErrorCallback,
        functions: CodecFunctions<C, I, O, K>,
    ) -> Result<Self, Error> {
        let shared = Arc::new(Mutex::new(Shared {
            state: CodecState::Unconfigured,
            generation: 0,
            queue_size: 0,
            next_flush_id: 0,
            flushes: Vec::new(),
        }));
        let (sender, receiver) = mpsc::channel();
        let callbacks = Callbacks {
            output,
            error,
            dequeue: None,
        };
        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name(format!("webcodecs-{name}"))
            .spawn(move || worker_loop(receiver, &worker_shared, callbacks, &functions))
            .map_err(Error::WorkerThread)?;
        let worker_id = handle.thread().id();
        Ok(Self {
            name,
            shared,
            sender,
            worker: Mutex::new(Some(handle)),
            worker_id,
        })
    }
}

impl<C, I, O> CodecRuntime<C, I, O> {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        lock_shared(&self.shared)
    }

    /// ワーカースレッドにメッセージを送る
    ///
    /// ワーカースレッドは close、エラーによる Close、panic のどれでも state を closed にしてから受信側を捨てるため、
    /// ロックを保持して closed でないことを確かめてから送る場合は失敗しない。失敗した場合は InvalidState を返す。
    fn send(&self, message: Message<C, I, O>) -> Result<(), Error> {
        self.sender
            .send(message)
            .map_err(|_| Error::InvalidState(format!("{} worker thread has stopped", self.name)))
    }

    /// 現在のスレッドがワーカースレッド (コールバックの中) かどうか
    fn on_worker_thread(&self) -> bool {
        thread::current().id() == self.worker_id
    }

    /// コーデックの状態
    pub(crate) fn state(&self) -> CodecState {
        self.lock().state
    }

    /// キューのサイズ (`[[encodeQueueSize]]` / `[[decodeQueueSize]]`)
    pub(crate) fn queue_size(&self) -> u32 {
        self.lock().queue_size
    }

    /// 設定を検査して、ワーカースレッドにコーデックを設定させる
    ///
    /// closed の場合は [`Error::InvalidState`] を返す。`check` がエラーを返した場合はそのエラーを返し、
    /// どちらの場合も state を変えない。検査を通ったら state を configured にし、ワーカースレッドの応答を待たずに戻る。
    /// ワーカースレッドでコーデックを作れなかった場合は、error のコールバックが [`Error::NotSupported`] で呼ばれて
    /// closed になる。
    pub(crate) fn configure(
        &self,
        config: C,
        check: impl FnOnce(&C) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut shared = self.lock();
        if shared.state == CodecState::Closed {
            return Err(Error::InvalidState(format!("{} is closed", self.name)));
        }
        check(&config)?;
        let generation = shared.generation;
        self.send(Message::Configure { generation, config })?;
        shared.state = CodecState::Configured;
        Ok(())
    }

    /// 入力をキューに積む
    ///
    /// configured でない場合は [`Error::InvalidState`] を返す。
    pub(crate) fn enqueue(&self, input: I) -> Result<(), Error> {
        let mut shared = self.lock();
        if shared.state != CodecState::Configured {
            return Err(Error::InvalidState(format!(
                "{} is not configured",
                self.name
            )));
        }
        let queue_size = shared
            .queue_size
            .checked_add(1)
            .ok_or_else(|| Error::InvalidState(format!("{} queue size overflowed", self.name)))?;
        let generation = shared.generation;
        self.send(Message::Process { generation, input })?;
        shared.queue_size = queue_size;
        Ok(())
    }

    /// 保留中の処理がすべて終わるまで待つ
    ///
    /// 次の場合はエラーを返す。
    ///
    /// - configured でない、またはコールバックの中 (ワーカースレッド) から呼んだ: [`Error::InvalidState`]
    /// - 待っている間に reset / close された: [`Error::Aborted`]
    /// - 待っている間にエンコードやデコードが失敗した、またはコーデックを作れなかった: error のコールバックに渡した
    ///   ものと同じ種類で同じメッセージのエラー ([`Error::Encoding`] / [`Error::NotSupported`])。error のコールバックが
    ///   戻った後に返す
    /// - 待っている間にコールバックやコーデックの処理が panic した: [`Error::InvalidState`]
    pub(crate) fn flush(&self) -> Result<(), Error> {
        // ワーカースレッドで待つと、自分自身が処理するはずの flush を待ち続けるため
        if self.on_worker_thread() {
            return Err(Error::InvalidState(format!(
                "{} flush cannot be called from a callback",
                self.name
            )));
        }
        let receiver = {
            let mut shared = self.lock();
            if shared.state != CodecState::Configured {
                return Err(Error::InvalidState(format!(
                    "{} is not configured",
                    self.name
                )));
            }
            let id = shared.next_flush_id;
            let generation = shared.generation;
            self.send(Message::Flush { generation, id })?;
            shared.next_flush_id += 1;
            let (sender, receiver) = mpsc::channel();
            shared.flushes.push((id, sender));
            receiver
        };
        // 送信側は共有の状態が持ち、完了・中断・失敗・panic のどれかで必ず送ってから捨てる。
        // flush は &self を借りている間待つため、待っている間に共有の状態が捨てられることもない
        let outcome = receiver
            .recv()
            .expect("flush outcome must be sent before the sender is dropped");
        match outcome {
            FlushOutcome::Completed => Ok(()),
            FlushOutcome::Aborted => Err(Error::Aborted(format!(
                "{} flush was aborted by reset or close",
                self.name
            ))),
            FlushOutcome::Failed(error) => Err(error),
            FlushOutcome::Panicked => Err(Error::InvalidState(format!(
                "{} worker thread panicked",
                self.name
            ))),
        }
    }

    /// 保留中の処理を捨てて、state を unconfigured に戻す
    ///
    /// closed の場合は [`Error::InvalidState`] を返し、state は closed のままにする。
    /// 完了を待っている flush はすぐに [`Error::Aborted`] で戻る。
    pub(crate) fn reset(&self) -> Result<(), Error> {
        let mut shared = self.lock();
        if shared.state == CodecState::Closed {
            return Err(Error::InvalidState(format!("{} is closed", self.name)));
        }
        shared.state = CodecState::Unconfigured;
        let (dequeue, flushes) = shared.discard_pending();
        resolve_flushes(flushes, || FlushOutcome::Aborted);
        self.send(Message::Reset { dequeue })
    }

    /// 保留中の処理を捨てて、state を closed にし、ワーカースレッドを止める
    ///
    /// closed の場合は [`Error::InvalidState`] を返す。完了を待っている flush はすぐに [`Error::Aborted`] で戻る。
    /// コールバックの中 (ワーカースレッド) から呼んだ場合は join せずに戻り、ワーカースレッドはコールバックから
    /// 戻った後に終わる。
    pub(crate) fn close(&self) -> Result<(), Error> {
        {
            let mut shared = self.lock();
            if shared.state == CodecState::Closed {
                return Err(Error::InvalidState(format!("{} is closed", self.name)));
            }
            shared.state = CodecState::Closed;
            let (dequeue, flushes) = shared.discard_pending();
            resolve_flushes(flushes, || FlushOutcome::Aborted);
            self.send(Message::Close { dequeue })?;
        }
        self.join();
        Ok(())
    }

    /// ワーカースレッドの終了を待つ
    ///
    /// ワーカースレッドから呼んだ場合と、すでに join した場合は何もしない。
    /// ワーカースレッドが panic で終わった場合は、その panic を呼び出し元で再開する。
    fn join(&self) {
        if self.on_worker_thread() {
            return;
        }
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle
            && let Err(payload) = handle.join()
        {
            // panic を握りつぶさないよう、ワーカースレッドの panic を呼び出し元に伝える
            std::panic::resume_unwind(payload);
        }
    }

    /// output のコールバックを差し替える
    ///
    /// 差し替えはメッセージの順に反映する。コールバックは、きっかけになったメッセージ (Configure / Process / Flush /
    /// Reset / Close) を処理する時点のものが呼ばれる。差し替えより前に送ったメッセージがきっかけのものは、差し替えの
    /// 後に起きる場合も差し替え前のコールバックに届く。ワーカースレッドが終わった後は何もしない。
    pub(crate) fn set_output(&self, output: OutputCallback<O>) {
        self.send_callback(Message::SetOutput(output));
    }

    /// error のコールバックを差し替える
    ///
    /// 反映のされ方は [`CodecRuntime::set_output`] と同じ。
    pub(crate) fn set_error(&self, error: ErrorCallback) {
        self.send_callback(Message::SetError(error));
    }

    /// dequeue のコールバックを差し替える。`None` で呼ばないようにする
    ///
    /// 反映のされ方は [`CodecRuntime::set_output`] と同じ。
    pub(crate) fn set_dequeue(&self, dequeue: Option<DequeueCallback>) {
        self.send_callback(Message::SetDequeue(dequeue));
    }

    fn send_callback(&self, message: Message<C, I, O>) {
        // ワーカースレッドが終わった後はコールバックが呼ばれないため、差し替えを捨ててよい
        let _ = self.sender.send(message);
    }
}

impl<C, I, O> Drop for CodecRuntime<C, I, O> {
    fn drop(&mut self) {
        {
            // Drop の中では panic を重ねないよう、poison でも状態を取り出す
            let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if shared.state != CodecState::Closed {
                shared.state = CodecState::Closed;
                // flush は &self を借りて待つため、Drop の時点で完了を待っている flush はない。
                // 世代を進めて、ワーカースレッドに残っている処理の output を出さないようにする
                shared.discard_pending();
                // closed でなければ受信側は残っているため、送信は失敗しない。panic で終わっている場合は
                // PanicGuard がすでに closed にしており、この分岐に入らない (panic は下の join で伝える)
                let _ = self.sender.send(Message::Close { dequeue: false });
            }
        }
        // コールバックの中で最後の参照が Drop された場合は、自分自身を join できないため、
        // JoinHandle を捨てて切り離す。ワーカースレッドはコールバックから戻った後に Close を受けて終わる
        if self.on_worker_thread() {
            return;
        }
        let handle = self
            .worker
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle
            && let Err(payload) = handle.join()
            && !thread::panicking()
        {
            std::panic::resume_unwind(payload);
        }
    }
}

/// 保留中の flush の待ちを、`outcome` が作る結果で解く
fn resolve_flushes(
    flushes: Vec<(u64, Sender<FlushOutcome>)>,
    mut outcome: impl FnMut() -> FlushOutcome,
) {
    for (_, sender) in flushes {
        // 待っている側は受信するまで受信側を捨てないため、送信の失敗は起きない
        let _ = sender.send(outcome());
    }
}

/// 共有の状態をロックする
fn lock_shared(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // ロックの中ではコールバックやコーデックの処理を呼ばず、panic する処理もないため、poison にはならない
    shared
        .lock()
        .expect("codec runtime lock must not be poisoned")
}

/// 現在の世代のときだけ output のコールバックを呼ぶ関数を返す
///
/// 処理の途中で reset / close された場合は output を出さない。
fn current_output<'a, O>(
    shared: &'a Mutex<Shared>,
    generation: u64,
    output: &'a mut OutputCallback<O>,
) -> impl FnMut(O) + 'a {
    move |item| {
        if is_current(shared, generation) {
            output(item);
        }
    }
}

/// ワーカースレッドが panic で終わるときに、完了を待っている flush の待ちを解くガード
///
/// panic を捕まえずに、巻き戻しの途中で Drop が呼ばれることを使う。state を closed にして保留中の処理を捨て、
/// 待っている flush を [`FlushOutcome::Panicked`] で解く。panic 自体は close / Drop の join で呼び出し元に伝わる。
struct PanicGuard<'a> {
    shared: &'a Mutex<Shared>,
}

impl Drop for PanicGuard<'_> {
    fn drop(&mut self) {
        if !thread::panicking() {
            return;
        }
        // panic はロックの外で起きるため poison にはならないが、巻き戻しの途中で panic を重ねないよう
        // poison でも状態を取り出す
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        shared.state = CodecState::Closed;
        let (_, flushes) = shared.discard_pending();
        resolve_flushes(flushes, || FlushOutcome::Panicked);
    }
}

/// 世代番号が現在のものかどうか
fn is_current(shared: &Mutex<Shared>, generation: u64) -> bool {
    lock_shared(shared).generation == generation
}

/// 現在の世代の処理を取り出したことを記録する
///
/// 現在の世代ならキューのサイズを 1 減らして true を返す。古い世代なら何もせず false を返す。
fn take_task(shared: &Mutex<Shared>, generation: u64) -> bool {
    let mut shared = lock_shared(shared);
    if shared.generation != generation {
        return false;
    }
    // 現在の世代の Process は積んだときに 1 ずつ数えているため、0 から減らすことはない
    shared.queue_size = shared.queue_size.saturating_sub(1);
    true
}

/// flush の待ちを完了で解く
fn complete_flush(shared: &Mutex<Shared>, id: u64) {
    let mut shared = lock_shared(shared);
    if let Some(index) = shared
        .flushes
        .iter()
        .position(|(flush_id, _)| *flush_id == id)
    {
        let (_, sender) = shared.flushes.swap_remove(index);
        // 待っている側は受信するまで受信側を捨てないため、送信の失敗は起きない
        let _ = sender.send(FlushOutcome::Completed);
    }
}

/// error のコールバックと flush に渡す、ワーカースレッドで起きたエラー
///
/// [`Error::NotSupported`] と [`Error::Encoding`] はそのまま保ち、それ以外はエンコードやデコードの失敗として
/// Encoding にそろえる。error のコールバックと flush に同じ種類で同じメッセージのエラーを渡すため、
/// [`Error`] を複製する代わりにメッセージを持つ 2 種類に限る。
enum WorkerError {
    /// コーデックを作れなかった
    NotSupported(String),
    /// エンコードやデコードに失敗した
    Encoding(String),
}

impl WorkerError {
    /// ワーカースレッドで起きたエラーを 2 種類にそろえる
    fn new(error: Error) -> Self {
        match error {
            Error::NotSupported(message) => Self::NotSupported(message),
            Error::Encoding(message) => Self::Encoding(message),
            other => Self::Encoding(other.to_string()),
        }
    }

    /// 同じ種類と同じメッセージの [`Error`] を作る
    fn to_error(&self) -> Error {
        match self {
            Self::NotSupported(message) => Error::NotSupported(message.clone()),
            Self::Encoding(message) => Error::Encoding(message.clone()),
        }
    }
}

/// ワーカースレッドで起きたエラーで Close に相当する処理を行う
///
/// `generation` が現在の世代なら、state を closed にして保留中の処理を捨て、error のコールバックを呼んでから、
/// flush の待ちを同じ種類で同じメッセージのエラー ([`WorkerError`] でそろえたもの) で解く。0 にする前の
/// キューのサイズが 1 以上なら、最後に dequeue のコールバックを呼ぶ。
/// ワーカースレッドを終えるべきなら true を返す。古い世代 (reset / close 済み) の失敗なら何もせず false を返す。
fn close_with_error<O>(
    shared: &Mutex<Shared>,
    generation: u64,
    error: Error,
    callbacks: &mut Callbacks<O>,
) -> bool {
    let dequeue = {
        let mut shared = lock_shared(shared);
        if shared.generation != generation {
            return false;
        }
        shared.state = CodecState::Closed;
        shared.discard_queue()
    };
    // 根拠: W3C WebCodecs の Close AudioEncoder / Close AudioDecoder は、Reset で flush の promise を reject してから
    // [[error callback]] を呼ぶ。reject の処理はマイクロタスクで後から走り、dequeue イベントは別のタスクで発火するため、
    // 利用者からは error のコールバック、flush の失敗、dequeue の順に見える。同じ順に見えるよう、error のコールバックを
    // 呼び終えてから flush の待ちを解く。closed にした後は flush の待ちが登録されず、reset / close も
    // InvalidState で戻るため、コールバックの間に待ちが増えたり解かれたりはしない。コールバックが panic した場合は
    // PanicGuard が待ちを解く
    let error = WorkerError::new(error);
    (callbacks.error)(error.to_error());
    let flushes = std::mem::take(&mut lock_shared(shared).flushes);
    resolve_flushes(flushes, || FlushOutcome::Failed(error.to_error()));
    if dequeue {
        callbacks.call_dequeue();
    }
    true
}

/// ワーカースレッドの本体
///
/// コーデックのインスタンスはこのスレッドの中で作り、使い、捨てる。
fn worker_loop<C, I, O, K>(
    receiver: Receiver<Message<C, I, O>>,
    shared: &Mutex<Shared>,
    mut callbacks: Callbacks<O>,
    functions: &CodecFunctions<C, I, O, K>,
) {
    // panic の巻き戻しでは、後に宣言したローカル変数から捨て、引数はその後に捨てる。
    // - 受信側は引数のまま借りて回すため、PanicGuard が state を closed にした後に捨てられる。これで
    //   「closed でないのにメッセージを送れない」間をなくす
    // - PanicGuard を codec より後に宣言するため、codec の Drop より先に closed にして flush の待ちを解く
    let mut codec: Option<K> = None;
    let _panic_guard = PanicGuard { shared };
    // close / Drop は Close を送るため、通常は Close で終わる。API 側の送信側がすべて捨てられた場合も終わる
    for message in receiver.iter() {
        let failure = match message {
            Message::SetOutput(output) => {
                callbacks.output = output;
                None
            }
            Message::SetError(error) => {
                callbacks.error = error;
                None
            }
            Message::SetDequeue(dequeue) => {
                callbacks.dequeue = dequeue;
                None
            }
            Message::Configure { generation, config } => {
                if !is_current(shared, generation) {
                    continue;
                }
                // 新しいインスタンスを作る前に、前の設定のインスタンスを捨てる
                codec = None;
                match (functions.create)(&config) {
                    Ok(created) => {
                        codec = Some(created);
                        None
                    }
                    Err(error) => Some((generation, error)),
                }
            }
            Message::Process { generation, input } => {
                if !take_task(shared, generation) {
                    continue;
                }
                callbacks.call_dequeue();
                let mut emit = current_output(shared, generation, &mut callbacks.output);
                match codec.as_mut() {
                    Some(codec) => (functions.process)(codec, input, &mut emit)
                        .err()
                        .map(|error| (generation, error)),
                    None => Some((generation, not_configured_error())),
                }
            }
            Message::Flush { generation, id } => {
                if !is_current(shared, generation) {
                    // reset / close または失敗で、待ちはすでに解かれている
                    continue;
                }
                let mut emit = current_output(shared, generation, &mut callbacks.output);
                let result = match codec.as_mut() {
                    Some(codec) => (functions.flush)(codec, &mut emit),
                    None => Err(not_configured_error()),
                };
                match result {
                    Ok(()) => {
                        complete_flush(shared, id);
                        None
                    }
                    Err(error) => Some((generation, error)),
                }
            }
            Message::Reset { dequeue } => {
                codec = None;
                if dequeue {
                    callbacks.call_dequeue();
                }
                None
            }
            Message::Close { dequeue } => {
                if dequeue {
                    callbacks.call_dequeue();
                }
                break;
            }
        };
        // 古い世代 (処理中に reset / close された) の失敗は捨てる。インスタンスは、後に続く Reset のメッセージで
        // 捨てるか、Configure のメッセージで作り直す
        if let Some((generation, error)) = failure
            && close_with_error(shared, generation, error, &mut callbacks)
        {
            break;
        }
    }
}

/// configured の世代でコーデックのインスタンスがない場合のエラー
///
/// configure の Configure メッセージは同じ世代の Process / Flush より先に送られ、インスタンスを作れなかった場合は
/// 世代が進むため、現在の世代でインスタンスがないことは起きない。panic させずにエラーとして扱う。
fn not_configured_error() -> Error {
    Error::Encoding("codec is not configured on the worker thread".to_owned())
}
