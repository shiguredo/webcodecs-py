//! Opus のエンコードとデコード
//!
//! AudioEncoder / AudioDecoder のワーカースレッドで使い、shiguredo_opus を呼ぶ。

// 根拠資料は W3C WebCodecs Opus Codec Registration (<https://w3c.github.io/webcodecs/opus_codec_registration.html>) の
// Editor's Draft (24 September 2026) で、今後の改訂で変わる可能性がある。
// 4 EncodedAudioChunk type は、Opus の EncodedAudioChunk の type を常に "key" とする。

use crate::audio_data::{AudioData, AudioDataInit, AudioSampleFormat};
use crate::audio_decoder::AudioDecoderConfig;
use crate::audio_encoder::{AudioEncoderConfig, OpusApplication, OpusSignal};
use crate::codec_runtime::Emit;
use crate::encoded_audio_chunk::{EncodedAudioChunk, EncodedAudioChunkInit, EncodedAudioChunkType};
use crate::error::Error;
use crate::types::BitrateMode;

/// Opus が対応するサンプリングレート (Hz)
const SAMPLE_RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

/// Opus が対応する最大のチャンネル数
const MAX_CHANNELS: u8 = 2;

/// bitrate を指定しない場合に使うビットレート (bps)
///
/// shiguredo_opus は bitrate を指定しないとチャンネル数とサンプリングレートから決まる値を使うため、
/// 既存の Python の API と同じ値を明示する。
const DEFAULT_BITRATE: u64 = 128_000;

// 根拠: Opus Codec Registration の 6.1 OpusEncoderConfig は、complexity の既定値をモバイル以外で 9 とすることを
// 推奨する (SHOULD)。shiguredo_opus の未指定時の値は libopus に任せたもので、明示して値を固定する
/// complexity を指定しない場合に使う計算量
const DEFAULT_COMPLEXITY: u8 = 9;

/// 1 パケットが表す長さ (マイクロ秒)
///
/// フレームの長さは shiguredo_opus の既定の 20ms で、対応するどのサンプリングレートでも割り切れる。
const PACKET_DURATION_US: u64 = 20_000;

/// サンプリングレートとチャンネル数に Opus が対応しているかを確かめ、チャンネル数を返す
///
/// `role` はエラーメッセージに使う役割の名前 (encoder / decoder)。対応していない場合は [`Error::NotSupported`] を
/// 返す。メッセージは既存の Python の API と同じく NotSupportedError と対応する値を含む。
pub(crate) fn supported_channels(
    role: &str,
    sample_rate: u32,
    number_of_channels: u32,
) -> Result<u8, Error> {
    if !SAMPLE_RATES.contains(&sample_rate) {
        return Err(Error::NotSupported(format!(
            "NotSupportedError: Opus {role} only supports sample rates of 8000, 12000, 16000, 24000, or 48000 Hz. Got {sample_rate} Hz"
        )));
    }
    u8::try_from(number_of_channels)
        .ok()
        .filter(|channels| (1..=MAX_CHANNELS).contains(channels))
        .ok_or_else(|| {
            Error::NotSupported(format!(
                "NotSupportedError: Opus {role} only supports 1 or 2 channels. Got {number_of_channels} channels"
            ))
        })
}

/// Opus のエンコーダー
pub(crate) struct OpusEncoder {
    encoder: shiguredo_opus::Encoder,
    sample_rate: u32,
    number_of_channels: u32,
}

impl OpusEncoder {
    /// 設定から Opus のエンコーダーを作る
    ///
    /// 作れなかった場合は [`Error::NotSupported`] を返す。
    pub(crate) fn new(config: &AudioEncoderConfig) -> Result<Self, Error> {
        let channels =
            supported_channels("encoder", config.sample_rate, config.number_of_channels)?;
        let mut encoder_config = shiguredo_opus::EncoderConfig::new(config.sample_rate, channels);
        // shiguredo_opus は bitrate を c_int に変換して渡す。libopus は 500 未満を 500 に、
        // 上限を超える値を上限に丸めるため、c_int に収まるよう丸めてから渡す
        let bitrate = config.bitrate.unwrap_or(DEFAULT_BITRATE);
        encoder_config.bitrate = Some(
            u32::try_from(bitrate.min(i32::MAX as u64))
                .expect("bitrate clamped to i32::MAX must fit in u32"),
        );
        encoder_config.vbr = Some(config.bitrate_mode != Some(BitrateMode::Constant));
        encoder_config.complexity = Some(DEFAULT_COMPLEXITY);
        if let Some(opus) = &config.opus {
            encoder_config.application = opus.application.map(|application| match application {
                OpusApplication::Voip => shiguredo_opus::Application::Voip,
                OpusApplication::Audio => shiguredo_opus::Application::Audio,
                OpusApplication::Lowdelay => shiguredo_opus::Application::LowDelay,
            });
            // Auto は libopus の既定 (シグナルの種類を自動で判定する) と同じなので指定しない
            encoder_config.signal = opus.signal.and_then(|signal| match signal {
                OpusSignal::Auto => None,
                OpusSignal::Music => Some(shiguredo_opus::Signal::Music),
                OpusSignal::Voice => Some(shiguredo_opus::Signal::Voice),
            });
            if let Some(complexity) = opus.complexity {
                // 設定の検査で 0 から 10 であることを確かめている
                encoder_config.complexity =
                    Some(u8::try_from(complexity).expect("complexity validated to be at most 10"));
            }
            if let Some(packetlossperc) = opus.packetlossperc {
                // 設定の検査で 0 から 100 であることを確かめている
                encoder_config.packet_loss_perc = Some(
                    u8::try_from(packetlossperc)
                        .expect("packetlossperc validated to be at most 100"),
                );
            }
            encoder_config.inband_fec = opus.useinbandfec.map(|useinbandfec| {
                if useinbandfec {
                    shiguredo_opus::InbandFec::Enabled
                } else {
                    shiguredo_opus::InbandFec::Disabled
                }
            });
            encoder_config.dtx = opus.usedtx;
        }
        let encoder = shiguredo_opus::Encoder::new(encoder_config).map_err(|error| {
            Error::NotSupported(format!("failed to create Opus encoder: {error}"))
        })?;
        Ok(Self {
            encoder,
            sample_rate: config.sample_rate,
            number_of_channels: config.number_of_channels,
        })
    }

    /// AudioData をエンコードし、20ms ごとのパケットを `emit` に渡す
    ///
    /// AudioData を 20ms ごとに分け、最後の端数はゼロで埋めて 1 パケットにする。
    /// AudioData のサンプリングレートやチャンネル数が設定と異なる場合、F32 に変換できないフォーマットの場合、
    /// パケットの timestamp が i64 を超える場合、エンコードに失敗した場合は [`Error::Encoding`] を返す。
    pub(crate) fn encode(
        &mut self,
        data: &AudioData,
        emit: Emit<'_, EncodedAudioChunk>,
    ) -> Result<(), Error> {
        if data.sample_rate() != self.sample_rate
            || data.number_of_channels() != self.number_of_channels
        {
            return Err(Error::Encoding(format!(
                "AudioData does not match the configuration: expected {} Hz with {} channels, got {} Hz with {} channels",
                self.sample_rate,
                self.number_of_channels,
                data.sample_rate(),
                data.number_of_channels()
            )));
        }
        let converted = data
            .convert_format(AudioSampleFormat::F32)
            .map_err(|error| Error::Encoding(format!("failed to convert AudioData: {error}")))?;
        let samples: Vec<f32> = converted
            .data()
            .map_err(|error| Error::Encoding(error.to_string()))?
            .chunks_exact(4)
            .map(|bytes| f32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect();

        let frame_samples = self.encoder.frame_samples();
        let channels = self.number_of_channels as usize;
        let mut padded = Vec::new();
        for (index, frame) in samples.chunks(frame_samples * channels).enumerate() {
            let frame = if frame.len() < frame_samples * channels {
                padded.clear();
                padded.extend_from_slice(frame);
                padded.resize(frame_samples * channels, 0.0);
                padded.as_slice()
            } else {
                frame
            };
            let packet = self
                .encoder
                .encode_f32(frame)
                .map_err(|error| Error::Encoding(format!("Opus encoding failed: {error}")))?;
            // パケットの先頭のサンプル位置は AudioData のフレーム数 (u32) 以下で、マイクロ秒にしても i64 に収まる。
            // 桁あふれしないよう 64 bit で計算する
            let offset_samples = (index * frame_samples) as u64;
            let offset_us = i64::try_from(offset_samples * 1_000_000 / u64::from(self.sample_rate))
                .expect("offset in microseconds of u32 frames must fit in i64");
            let timestamp = data.timestamp().checked_add(offset_us).ok_or_else(|| {
                Error::Encoding(format!(
                    "timestamp overflowed: {} + {offset_us}",
                    data.timestamp()
                ))
            })?;
            emit(EncodedAudioChunk::new(EncodedAudioChunkInit {
                chunk_type: EncodedAudioChunkType::Key,
                timestamp,
                duration: PACKET_DURATION_US,
                data: packet,
            }));
        }
        Ok(())
    }
}

/// Opus のデコーダー
pub(crate) struct OpusDecoder {
    decoder: shiguredo_opus::Decoder,
    sample_rate: u32,
    number_of_channels: u32,
}

impl OpusDecoder {
    /// 設定から Opus のデコーダーを作る
    ///
    /// 作れなかった場合は [`Error::NotSupported`] を返す。
    pub(crate) fn new(config: &AudioDecoderConfig) -> Result<Self, Error> {
        let sample_rate = config.sample_rate;
        let number_of_channels = config.number_of_channels;
        let channels = supported_channels("decoder", sample_rate, number_of_channels)?;
        let decoder =
            shiguredo_opus::Decoder::new(shiguredo_opus::DecoderConfig::new(sample_rate, channels))
                .map_err(|error| {
                    Error::NotSupported(format!("failed to create Opus decoder: {error}"))
                })?;
        Ok(Self {
            decoder,
            sample_rate,
            number_of_channels,
        })
    }

    /// Opus のパケットをデコードし、F32 の AudioData を `emit` に渡す
    ///
    /// AudioData の timestamp はチャンクの timestamp にする。不正なパケットの場合は [`Error::Encoding`] を返す。
    pub(crate) fn decode(
        &mut self,
        chunk: &EncodedAudioChunk,
        emit: Emit<'_, AudioData>,
    ) -> Result<(), Error> {
        let samples = self
            .decoder
            .decode_f32(chunk.data())
            .map_err(|error| Error::Encoding(format!("Opus decoding failed: {error}")))?;
        let number_of_frames = samples.len() / self.number_of_channels as usize;
        // libopus は正しいパケットから 0 サンプルを返さない (フレーム数 0 のパケットは不正なパケットとして失敗する) が、
        // フレーム数 0 の AudioData は作れないため、防御として出力しない
        if number_of_frames == 0 {
            return Ok(());
        }
        let data = samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect();
        let audio = AudioData::new(AudioDataInit {
            format: AudioSampleFormat::F32,
            sample_rate: self.sample_rate,
            // 1 パケットは最大 120ms (48kHz で 5760 サンプル) なので u32 に収まる
            number_of_frames: u32::try_from(number_of_frames)
                .expect("Opus packet frames must fit in u32"),
            number_of_channels: self.number_of_channels,
            timestamp: chunk.timestamp(),
            data,
        })
        .map_err(|error| Error::Encoding(format!("failed to create AudioData: {error}")))?;
        emit(audio);
        Ok(())
    }
}
