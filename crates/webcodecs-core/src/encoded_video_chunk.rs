//! 符号化した映像のチャンク (EncodedVideoChunk)

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 8.2 EncodedVideoChunk Interface で、節の番号は今後の改訂で変わる可能性がある。

use std::fmt;

use crate::error::Error;

/// チャンクの種類
///
/// W3C WebCodecs の EncodedVideoChunkType に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodedVideoChunkType {
    /// 他のチャンクを参照せずにデコードできるキーフレーム
    Key,
    /// 前のチャンクを参照する差分フレーム
    Delta,
}

/// EncodedVideoChunk を作るときの設定
///
/// W3C WebCodecs の EncodedVideoChunkInit に対応する。
#[derive(Clone)]
pub struct EncodedVideoChunkInit {
    /// チャンクの種類
    pub chunk_type: EncodedVideoChunkType,
    /// タイムスタンプ (マイクロ秒)
    pub timestamp: i64,
    /// 表示時間 (マイクロ秒)
    ///
    /// 仕様は省略できる (null になる) が、既存の Python の API と同じく省略した場合は 0 として扱う。
    pub duration: u64,
    /// 符号化したデータ
    pub data: Vec<u8>,
}

// 符号化したデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for EncodedVideoChunkInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncodedVideoChunkInit")
            .field("chunk_type", &self.chunk_type)
            .field("timestamp", &self.timestamp)
            .field("duration", &self.duration)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// 符号化した映像の 1 チャンク
///
/// W3C WebCodecs の EncodedVideoChunk に対応する。作った後は変更できない。
#[derive(Clone)]
pub struct EncodedVideoChunk {
    chunk_type: EncodedVideoChunkType,
    timestamp: i64,
    duration: u64,
    data: Vec<u8>,
}

// 符号化したデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for EncodedVideoChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncodedVideoChunk")
            .field("chunk_type", &self.chunk_type)
            .field("timestamp", &self.timestamp)
            .field("duration", &self.duration)
            .field("data_len", &self.data.len())
            .finish()
    }
}

impl EncodedVideoChunk {
    /// EncodedVideoChunk を作る
    pub fn new(init: EncodedVideoChunkInit) -> Self {
        Self {
            chunk_type: init.chunk_type,
            timestamp: init.timestamp,
            duration: init.duration,
            data: init.data,
        }
    }

    /// チャンクの種類
    pub fn chunk_type(&self) -> EncodedVideoChunkType {
        self.chunk_type
    }

    /// タイムスタンプ (マイクロ秒)
    pub fn timestamp(&self) -> i64 {
        self.timestamp
    }

    /// 表示時間 (マイクロ秒)
    pub fn duration(&self) -> u64 {
        self.duration
    }

    /// データのバイト数
    ///
    /// W3C WebCodecs の EncodedVideoChunk.byteLength に対応する。
    pub fn byte_length(&self) -> usize {
        self.data.len()
    }

    /// 符号化したデータ
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// データを `destination` の先頭に書き込む
    ///
    /// `destination` の残りは書き換えない。`destination` がデータより小さい場合は
    /// [`Error::InvalidArgument`] を返し、`destination` を書き換えない。
    pub fn copy_to(&self, destination: &mut [u8]) -> Result<(), Error> {
        if destination.len() < self.data.len() {
            return Err(Error::InvalidArgument(format!(
                "destination is too small: {} < {}",
                destination.len(),
                self.data.len()
            )));
        }
        destination[..self.data.len()].copy_from_slice(&self.data);
        Ok(())
    }
}
