//! 符号化した音声のチャンク (EncodedAudioChunk)

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 8.1 EncodedAudioChunk Interface で、節の番号は今後の改訂で変わる可能性がある。

use std::fmt;

use crate::error::Error;

/// チャンクの種類
///
/// W3C WebCodecs の EncodedAudioChunkType に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodedAudioChunkType {
    /// 他のチャンクを参照せずにデコードできるチャンク
    Key,
    /// 前のチャンクを参照するチャンク
    Delta,
}

/// EncodedAudioChunk を作るときの設定
///
/// W3C WebCodecs の EncodedAudioChunkInit に対応する。
#[derive(Clone)]
pub struct EncodedAudioChunkInit {
    /// チャンクの種類
    pub chunk_type: EncodedAudioChunkType,
    /// タイムスタンプ (マイクロ秒)
    pub timestamp: i64,
    /// 長さ (マイクロ秒)
    ///
    /// 仕様は省略できる (null になる) が、既存の Python の API と同じく省略した場合は 0 として扱う。
    pub duration: u64,
    /// 符号化したデータ
    pub data: Vec<u8>,
}

// 符号化したデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for EncodedAudioChunkInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncodedAudioChunkInit")
            .field("chunk_type", &self.chunk_type)
            .field("timestamp", &self.timestamp)
            .field("duration", &self.duration)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// 符号化した音声の 1 チャンク
///
/// W3C WebCodecs の EncodedAudioChunk に対応する。作った後は変更できない。
#[derive(Clone)]
pub struct EncodedAudioChunk {
    chunk_type: EncodedAudioChunkType,
    timestamp: i64,
    duration: u64,
    data: Vec<u8>,
}

// 符号化したデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for EncodedAudioChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncodedAudioChunk")
            .field("chunk_type", &self.chunk_type)
            .field("timestamp", &self.timestamp)
            .field("duration", &self.duration)
            .field("data_len", &self.data.len())
            .finish()
    }
}

impl EncodedAudioChunk {
    /// EncodedAudioChunk を作る
    pub fn new(init: EncodedAudioChunkInit) -> Self {
        Self {
            chunk_type: init.chunk_type,
            timestamp: init.timestamp,
            duration: init.duration,
            data: init.data,
        }
    }

    /// チャンクの種類
    pub fn chunk_type(&self) -> EncodedAudioChunkType {
        self.chunk_type
    }

    /// タイムスタンプ (マイクロ秒)
    pub fn timestamp(&self) -> i64 {
        self.timestamp
    }

    /// 長さ (マイクロ秒)
    pub fn duration(&self) -> u64 {
        self.duration
    }

    /// データのバイト数
    ///
    /// W3C WebCodecs の EncodedAudioChunk.byteLength に対応する。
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
