//! encoded_audio_chunk の単体テスト

use webcodecs_core::encoded_audio_chunk::{
    EncodedAudioChunk, EncodedAudioChunkInit, EncodedAudioChunkType,
};
use webcodecs_core::error::Error;

/// テスト用のチャンクを作る
fn new_chunk(data: Vec<u8>) -> EncodedAudioChunk {
    EncodedAudioChunk::new(EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Key,
        timestamp: 0,
        duration: 0,
        data,
    })
}

#[test]
fn copy_to_writes_data_at_the_beginning() {
    // データを書き込み先の先頭に書き込み、残りは書き換えない
    let chunk = new_chunk(vec![1, 2, 3, 4]);
    let mut destination = vec![0xEE; 6];
    chunk
        .copy_to(&mut destination)
        .expect("copy_to が成功すること");
    assert_eq!(destination, [1, 2, 3, 4, 0xEE, 0xEE]);

    // 書き込み先がデータとちょうど同じ大きさでも書き込める
    let mut destination = vec![0; 4];
    chunk
        .copy_to(&mut destination)
        .expect("ちょうどの大きさへの copy_to が成功すること");
    assert_eq!(destination, [1, 2, 3, 4]);
}

#[test]
fn copy_to_rejects_small_destination() {
    // 書き込み先がデータより 1 バイトでも小さい場合はエラーになる
    let chunk = new_chunk(vec![1, 2, 3, 4]);
    let mut destination = vec![0; 3];
    match chunk.copy_to(&mut destination) {
        Err(Error::InvalidArgument(message)) => {
            assert_eq!(message, "destination is too small: 3 < 4");
        }
        other => panic!("InvalidArgument を期待したが {other:?} だった"),
    }
    // 書き込みに失敗したときは書き込み先を変更しない
    assert_eq!(destination, [0, 0, 0]);
}

#[test]
fn attributes_keep_init_values() {
    // 属性は作るときに指定した値をそのまま返し、byte_length はデータのバイト数になる。
    // 既定の値と区別できるよう、Delta、負の timestamp、0 でない duration で作る
    let chunk = EncodedAudioChunk::new(EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Delta,
        timestamp: -20_000,
        duration: 33_333,
        data: vec![5, 6, 7],
    });
    assert_eq!(chunk.chunk_type(), EncodedAudioChunkType::Delta);
    assert_eq!(chunk.timestamp(), -20_000);
    assert_eq!(chunk.duration(), 33_333);
    assert_eq!(chunk.byte_length(), 3);
    assert_eq!(chunk.data(), [5, 6, 7]);
}

#[test]
fn debug_omits_data() {
    // Init もチャンクも、Debug は符号化したデータ全体を出力せず、バイト数だけを出力する
    let init = EncodedAudioChunkInit {
        chunk_type: EncodedAudioChunkType::Key,
        timestamp: 0,
        duration: 0,
        data: vec![1, 2, 3, 4],
    };
    assert_eq!(
        format!("{init:?}"),
        "EncodedAudioChunkInit { chunk_type: Key, timestamp: 0, duration: 0, data_len: 4 }"
    );
    let chunk = EncodedAudioChunk::new(init);
    assert_eq!(
        format!("{chunk:?}"),
        "EncodedAudioChunk { chunk_type: Key, timestamp: 0, duration: 0, data_len: 4 }"
    );
}

#[test]
fn encoded_audio_chunk_types_are_send_and_sync() {
    // エンコーダーとデコーダーはチャンクをワーカースレッドとの間で受け渡すため、Send と Sync を満たす必要がある
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<EncodedAudioChunkInit>();
    assert_send_sync::<EncodedAudioChunk>();
}
