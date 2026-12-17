//! 音声のエンコーダーとデコーダーのテストで共有するヘルパー

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use webcodecs_core::error::Error;

/// コールバックを待つ上限
///
/// ワーカースレッドの処理を待つときに使う。届かない場合にテストが止まり続けないようにするための値で、
/// 通常はすぐに届く。
pub const WAIT: Duration = Duration::from_secs(10);

/// 届かないことを確かめるときに待つ時間
///
/// 「出ないこと」の確認は、ワーカースレッドの処理が終わったこと (flush や close の完了) を確かめてから行い、
/// この時間はチャネルに残っているものがないかを見るためだけに使う。
pub const SETTLE: Duration = Duration::from_millis(50);

/// コールバックから値を受け取るチャネル
///
/// コールバックはワーカースレッドで呼ばれるため、テストのスレッドへはチャネルで渡す。
pub struct Collector<T> {
    pub sender: Sender<T>,
    pub receiver: Receiver<T>,
}

impl<T> Collector<T> {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { sender, receiver }
    }

    /// 値を 1 つ受け取る。[`WAIT`] 以内に届かなければ panic する
    pub fn recv(&self, what: &str) -> T {
        self.receiver
            .recv_timeout(WAIT)
            .unwrap_or_else(|error| panic!("{what} が届かない: {error}"))
    }

    /// すでに届いている値をすべて受け取る
    pub fn drain(&self) -> Vec<T> {
        self.receiver.try_iter().collect()
    }

    /// [`SETTLE`] の間に値が届かないことを確かめる
    pub fn assert_empty(&self, what: &str) {
        match self.receiver.recv_timeout(SETTLE) {
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            Ok(_) => panic!("{what} が届いてはいけない"),
        }
    }
}

/// 最初の 1 回だけ、ゲートに値が届くまで止まる dequeue のコールバックを `register` で登録する
///
/// 戻り値は、dequeue のコールバックが呼ばれるたびに通知を受け取る [`Collector`] と、止まっているワーカースレッドを
/// 再開させるゲートの送信側。最初の呼び出しはワーカースレッドが encode / decode を取り出した直後なので、
/// テストのスレッドはその処理を始める前のワーカースレッドを止めたまま操作できる。
pub fn block_first_dequeue(
    register: impl FnOnce(Box<dyn FnMut() + Send>),
) -> (Collector<()>, Sender<()>) {
    let events = Collector::new();
    let (gate_sender, gate_receiver) = mpsc::channel::<()>();
    let event_sender = events.sender.clone();
    let mut first = true;
    register(Box::new(move || {
        event_sender
            .send(())
            .expect("テストのスレッドが受信側を持っていること");
        if first {
            first = false;
            gate_receiver
                .recv_timeout(WAIT)
                .expect("テストのスレッドがワーカースレッドを再開させること");
        }
    }));
    (events, gate_sender)
}

/// `scenario` を、flush の待ちが登録されるまでの猶予を延ばしながら繰り返し、flush が待っていた状態で
/// 中断や失敗で戻ったときの結果を返す
///
/// flush を別スレッドで呼んでから操作するテストでは、flush の待ちの登録が操作より遅れると、flush は待たずに
/// InvalidState で戻る。この登録の完了は公開 API から観測できないため、遅れた回は捨てて猶予を延ばしてやり直す。
/// 猶予は 10ms から倍々に 8 回 (最後は 1280ms) 延ばす。
pub fn retry_until_flush_waited(mut scenario: impl FnMut(Duration) -> Result<(), Error>) -> Error {
    for attempt in 0..8 {
        let delay = Duration::from_millis(10 << attempt);
        match scenario(delay) {
            Err(Error::InvalidState(_)) => continue,
            Ok(()) => panic!("flush が成功してはいけない"),
            Err(error) => return error,
        }
    }
    panic!("flush の待ちが一度も中断の前に登録されなかった");
}

/// 別スレッドで実行している処理の結果
///
/// 処理が戻らない不具合があってもテストが止まり続けないよう、結果は [`WAIT`] を上限に待つ。
pub struct Background<T> {
    receiver: Receiver<T>,
}

impl<T> Background<T> {
    /// 結果を受け取る。[`WAIT`] 以内に戻らない場合と、処理が panic した場合は panic する
    pub fn wait(self, what: &str) -> T {
        self.receiver
            .recv_timeout(WAIT)
            .unwrap_or_else(|error| panic!("{what} が戻らない: {error}"))
    }
}

/// `operation` を別スレッドで実行する
pub fn spawn_background<T: Send + 'static>(
    operation: impl FnOnce() -> T + Send + 'static,
) -> Background<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        // テストのスレッドが待つのをやめた後は、結果を受け取る側がいない
        let _ = sender.send(operation());
    });
    Background { receiver }
}
