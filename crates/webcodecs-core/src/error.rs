//! コアクレートの処理が返すエラー

use std::fmt;

/// コアクレートの処理が返すエラー
///
/// 各 variant の説明に、W3C WebCodecs のどの例外に相当するかを書く。
/// Python の例外への対応付けは、このクレートを使う側で行う。
#[derive(Debug)]
pub enum Error {
    /// オブジェクトの状態に合わない操作をした (close 済みのオブジェクトの操作など)
    ///
    /// WebCodecs の InvalidStateError に相当する。
    InvalidState(String),
    /// 引数の値が不正
    ///
    /// WebCodecs の TypeError / RangeError に相当する。
    InvalidArgument(String),
    /// 対応していない形式、変換の組み合わせ、codec 文字列、エンコーダーやデコーダーの設定か、
    /// libyuv のスケーリングが扱える 32768 を超える幅や高さを指定した
    ///
    /// WebCodecs の NotSupportedError に相当する。
    NotSupported(String),
    /// reset / close によって処理が中断された
    ///
    /// WebCodecs の AbortError に相当する。reset / close の時点で完了を待っていた flush が返す。
    Aborted(String),
    /// エンコードまたはデコードが失敗した
    ///
    /// WebCodecs の EncodingError に相当する。エンコーダーやデコーダーのワーカースレッドでの失敗を表す。
    Encoding(String),
    /// エンコーダーやデコーダーのワーカースレッドを起動できなかった
    ///
    /// OS がスレッドを作れなかったことを表し、[`std::io::Error`] を持つ。WebCodecs に相当する例外はない。
    WorkerThread(std::io::Error),
    /// libyuv の処理が失敗した
    ///
    /// このクレートの検証を通った後に libyuv が失敗したことを表し、[`shiguredo_libyuv::Error`] を持つ。
    /// WebCodecs に相当する例外はない。寸法やストライドが libyuv の扱える C の int の範囲を超える場合
    /// (1 行のバイト数が 2^31 以上になる RGB 系のフォーマットの I420 への変換など) に起きる。
    Libyuv(shiguredo_libyuv::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidState(message)
            | Self::InvalidArgument(message)
            | Self::NotSupported(message)
            | Self::Aborted(message)
            | Self::Encoding(message) => f.write_str(message),
            Self::WorkerThread(error) => write!(f, "failed to spawn worker thread: {error}"),
            Self::Libyuv(error) => write!(f, "libyuv error: {error}"),
        }
    }
}

// Display が libyuv や OS のエラーの内容を含むため、エラーの連鎖を表示する側で同じ内容が二重に出ないよう、
// source() は既定の None のままにする
impl std::error::Error for Error {}

impl From<shiguredo_libyuv::Error> for Error {
    fn from(error: shiguredo_libyuv::Error) -> Self {
        Self::Libyuv(error)
    }
}
