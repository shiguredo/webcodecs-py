//! webcodecs-py のコアクレート
//!
//! W3C WebCodecs の振る舞いを Python に依存せずに実装する。
//! Python から使うための型の変換や例外への対応付けは、このクレートを使う別のクレートで行う。

pub mod audio_data;
pub mod audio_decoder;
pub mod audio_encoder;
pub mod avc;
mod bitstream;
mod codec_runtime;
pub mod codec_string;
pub mod encoded_audio_chunk;
pub mod encoded_video_chunk;
pub mod error;
mod frame_buffer;
pub mod hevc;
pub mod nal;
mod opus;
pub mod types;
pub mod video_frame;
pub mod video_scaler;
