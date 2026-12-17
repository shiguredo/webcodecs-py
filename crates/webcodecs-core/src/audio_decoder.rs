//! 音声のデコーダー (AudioDecoder)
//!
//! EncodedAudioChunk を AudioData に復号する。対応するコーデックは Opus。

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 3 AudioDecoder Interface と 7.5 AudioDecoderConfig で、節の番号や内容は今後の改訂で変わる可能性がある。
//
// 仕様の configure は対応していない設定を制御メッセージの中で判定し、Close AudioDecoder を NotSupportedError で
// 実行するが、ここでは対応しているかを configure の中で同期的に判定し、対応していなければエラーを返して state を
// 変えない。既存の Python の API の振る舞いに合わせるため。
//
// 3.5 の decode() は、configure / flush の直後 ([[key chunk required]] が true) に type が key でない
// チャンクを渡されると DataError にするが、ここでは [[key chunk required]] を持たず、type を見ずに decode する。
// 対応するコーデックの Opus は、W3C WebCodecs Opus Codec Registration の 4 EncodedAudioChunk type が
// EncodedAudioChunk の type を常に "key" とするため、type によってデコードの可否が変わらない。

use crate::audio_data::AudioData;
use crate::codec_runtime::{CodecFunctions, CodecRuntime, Emit};
use crate::encoded_audio_chunk::EncodedAudioChunk;
use crate::error::Error;
use crate::opus::OpusDecoder;
use crate::types::CodecState;

/// AudioDecoder の設定
///
/// W3C WebCodecs の AudioDecoderConfig に対応する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDecoderConfig {
    /// codec 文字列 (Opus は "opus")
    pub codec: String,
    /// サンプリングレート (Hz)
    pub sample_rate: u32,
    /// チャンネル数
    pub number_of_channels: u32,
    /// コーデック固有の設定のバイト列
    ///
    /// Opus では使わない。
    pub description: Option<Vec<u8>>,
}

/// [`AudioDecoder::is_config_supported`] の結果
///
/// W3C WebCodecs の AudioDecoderSupport に対応する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDecoderSupport {
    /// 設定に対応しているかどうか
    pub supported: bool,
    /// 判定した設定の複製
    pub config: AudioDecoderConfig,
}

/// 対応しているコーデック
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioDecoderCodec {
    Opus,
}

impl AudioDecoderCodec {
    /// codec 文字列からコーデックを判別する。対応していない codec 文字列なら None
    fn from_codec_string(codec: &str) -> Option<Self> {
        match codec {
            "opus" => Some(Self::Opus),
            _ => None,
        }
    }
}

// 根拠: WebCodecs 7.5 の「valid AudioDecoderConfig」
/// 設定が仕様上有効かどうかを確かめる
///
/// 次の場合は [`Error::InvalidArgument`] を返す。
///
/// - codec が前後の ASCII 空白を除くと空になる
/// - sample_rate または number_of_channels が 0
fn validate(config: &AudioDecoderConfig) -> Result<(), Error> {
    if config.codec.trim_ascii().is_empty() {
        return Err(Error::InvalidArgument(format!(
            "codec is empty: {:?}",
            config.codec
        )));
    }
    if config.sample_rate == 0 || config.number_of_channels == 0 {
        return Err(Error::InvalidArgument(format!(
            "sample_rate and number_of_channels must not be 0, got {} Hz with {} channels",
            config.sample_rate, config.number_of_channels
        )));
    }
    Ok(())
}

/// 有効な設定に対応しているかどうかを確かめる
///
/// 対応していない場合は理由を表す [`Error::NotSupported`] を返す。
fn check_supported(config: &AudioDecoderConfig) -> Result<(), Error> {
    let Some(codec) = AudioDecoderCodec::from_codec_string(&config.codec) else {
        return Err(Error::NotSupported(format!(
            "Unsupported codec: {}",
            config.codec
        )));
    };
    match codec {
        AudioDecoderCodec::Opus => {
            crate::opus::supported_channels(
                "decoder",
                config.sample_rate,
                config.number_of_channels,
            )?;
        }
    }
    Ok(())
}

/// ワーカースレッドで使うデコーダーのインスタンス
enum DecoderInstance {
    Opus(OpusDecoder),
}

fn create_instance(config: &AudioDecoderConfig) -> Result<DecoderInstance, Error> {
    match AudioDecoderCodec::from_codec_string(&config.codec) {
        Some(AudioDecoderCodec::Opus) => Ok(DecoderInstance::Opus(OpusDecoder::new(config)?)),
        None => Err(Error::NotSupported(format!(
            "Unsupported codec: {}",
            config.codec
        ))),
    }
}

fn decode_input(
    instance: &mut DecoderInstance,
    chunk: EncodedAudioChunk,
    emit: Emit<'_, AudioData>,
) -> Result<(), Error> {
    match instance {
        DecoderInstance::Opus(decoder) => decoder.decode(&chunk, emit),
    }
}

fn flush_instance(instance: &mut DecoderInstance, _emit: Emit<'_, AudioData>) -> Result<(), Error> {
    match instance {
        // 1 パケットごとにデコード結果を出すため、保持している出力はない
        DecoderInstance::Opus(_) => Ok(()),
    }
}

/// 音声のデコーダー
///
/// W3C WebCodecs の AudioDecoder に対応する。デコードはインスタンスごとに 1 つ持つワーカースレッドで行い、
/// output / error / dequeue のコールバックはワーカースレッドから呼ぶ。メソッドは複数のスレッドから同時に呼べる。
/// Drop はワーカースレッドを止めて終了を待つ (コールバックの中で Drop した場合は待たない)。
/// コールバックが panic してワーカースレッドが終わると state は closed になり、その panic は Drop で再開する。
pub struct AudioDecoder {
    runtime: CodecRuntime<AudioDecoderConfig, EncodedAudioChunk, AudioData>,
}

impl AudioDecoder {
    /// デコーダーを作る
    ///
    /// `output` はデコードした AudioData ごとに、`error` はデコードの失敗などで closed になったときに呼ばれる。
    /// ワーカースレッドを起動できなかった場合は [`Error::WorkerThread`] を返す。
    pub fn new(
        output: impl FnMut(AudioData) + Send + 'static,
        error: impl FnMut(Error) + Send + 'static,
    ) -> Result<Self, Error> {
        let runtime = CodecRuntime::new(
            "AudioDecoder",
            Box::new(output),
            Box::new(error),
            CodecFunctions {
                create: create_instance,
                process: decode_input,
                flush: flush_instance,
            },
        )?;
        Ok(Self { runtime })
    }

    // 根拠: WebCodecs 3.5 の isConfigSupported()
    /// 設定に対応しているかどうかを返す
    ///
    /// 設定が仕様上有効でない場合 (codec が空など) は [`Error::InvalidArgument`] を返す。
    pub fn is_config_supported(config: &AudioDecoderConfig) -> Result<AudioDecoderSupport, Error> {
        validate(config)?;
        Ok(AudioDecoderSupport {
            supported: check_supported(config).is_ok(),
            config: config.clone(),
        })
    }

    // 根拠: WebCodecs 3.5 の configure()
    /// デコーダーを設定する
    ///
    /// 次の場合はエラーを返し、state を変えない。
    ///
    /// - 設定が仕様上有効でない: [`Error::InvalidArgument`]
    /// - closed: [`Error::InvalidState`]
    /// - 対応していない設定: [`Error::NotSupported`]
    ///
    /// 成功すると state を configured にし、ワーカースレッドの応答を待たずに戻る。ワーカースレッドで
    /// コーデックを作れなかった場合は、error のコールバックが [`Error::NotSupported`] で呼ばれて closed になる。
    pub fn configure(&self, config: AudioDecoderConfig) -> Result<(), Error> {
        validate(&config)?;
        self.runtime.configure(config, check_supported)
    }

    // 根拠: WebCodecs 3.5 の decode()
    /// EncodedAudioChunk のデコードをキューに積む
    ///
    /// `chunk` は複製して積む。configured でない場合は [`Error::InvalidState`] を返す。
    /// デコードの失敗は error のコールバックで通知し、closed になる。
    pub fn decode(&self, chunk: &EncodedAudioChunk) -> Result<(), Error> {
        self.runtime.enqueue(chunk.clone())
    }

    // 根拠: WebCodecs 3.5 の flush()
    /// キューに積んだデコードがすべて終わり、output が呼ばれるまで待つ
    ///
    /// 次の場合はエラーを返す。
    ///
    /// - configured でない、またはコールバックの中から呼んだ: [`Error::InvalidState`]
    /// - 待っている間に reset / close された: [`Error::Aborted`]
    /// - 待っている間にデコードが失敗した: [`Error::Encoding`]
    /// - 待っている間にコーデックを作れなかった: [`Error::NotSupported`]
    /// - 待っている間にコールバックが panic した: [`Error::InvalidState`]
    ///
    /// 失敗やコーデックを作れなかったことで戻る場合は、error のコールバックが戻った後に、そのコールバックに
    /// 渡したものと同じ種類で同じメッセージのエラーを返す。
    pub fn flush(&self) -> Result<(), Error> {
        self.runtime.flush()
    }

    // 根拠: WebCodecs 3.5 の reset() と 3.6 の「Reset AudioDecoder」
    /// 保留中のデコードを捨てて、state を unconfigured に戻す
    ///
    /// closed の場合は [`Error::InvalidState`] を返す。完了を待っている flush は [`Error::Aborted`] で戻る。
    pub fn reset(&self) -> Result<(), Error> {
        self.runtime.reset()
    }

    // 根拠: WebCodecs 3.5 の close() と 3.6 の「Close AudioDecoder」
    /// 保留中のデコードを捨てて、state を closed にし、ワーカースレッドを止める
    ///
    /// closed の場合は [`Error::InvalidState`] を返す。完了を待っている flush は [`Error::Aborted`] で戻る。
    /// コールバックの中から呼んだ場合は、ワーカースレッドの終了を待たずに戻る。
    ///
    /// # Panics
    ///
    /// close が state を closed にしてからワーカースレッドが終わるまでの間にコールバックが panic した場合は、
    /// その panic を呼び出し元で再開する。panic ですでに closed になっていた場合は [`Error::InvalidState`] を返し、
    /// panic は Drop で再開する。
    pub fn close(&self) -> Result<(), Error> {
        self.runtime.close()
    }

    /// 状態
    pub fn state(&self) -> CodecState {
        self.runtime.state()
    }

    /// キューに積んだまま、まだワーカースレッドが取り出していないデコードの数
    ///
    /// W3C WebCodecs の AudioDecoder.decodeQueueSize に対応する。
    pub fn decode_queue_size(&self) -> u32 {
        self.runtime.queue_size()
    }

    /// output のコールバックを差し替える
    ///
    /// コールバックは、きっかけになった呼び出し (configure / decode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    pub fn on_output(&self, output: impl FnMut(AudioData) + Send + 'static) {
        self.runtime.set_output(Box::new(output));
    }

    /// error のコールバックを差し替える
    ///
    /// コールバックは、きっかけになった呼び出し (configure / decode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    pub fn on_error(&self, error: impl FnMut(Error) + Send + 'static) {
        self.runtime.set_error(Box::new(error));
    }

    /// dequeue のコールバックを差し替える
    ///
    /// ワーカースレッドがデコードをキューから取り出したときと、reset / close / エラーで空でないキューを
    /// 捨てたときに 1 回ずつ呼ばれる。W3C WebCodecs の AudioDecoder.ondequeue に対応する。
    ///
    /// コールバックは、きっかけになった呼び出し (configure / decode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    /// 取り出したときの dequeue は decode、reset / close で捨てたときの dequeue は reset / close、失敗で捨てたときの
    /// dequeue は失敗した decode がきっかけになる。
    pub fn on_dequeue(&self, dequeue: impl FnMut() + Send + 'static) {
        self.runtime.set_dequeue(Some(Box::new(dequeue)));
    }

    /// dequeue のコールバックを外す
    ///
    /// 外す前の呼び出しがきっかけの dequeue は、外した後に起きる場合も呼ばれる。
    pub fn clear_on_dequeue(&self) {
        self.runtime.set_dequeue(None);
    }
}
