//! 音声のエンコーダー (AudioEncoder)
//!
//! AudioData を EncodedAudioChunk に符号化する。対応するコーデックは Opus。

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 5 AudioEncoder Interface と 7.7 AudioEncoderConfig、W3C WebCodecs Opus Codec Registration
// (<https://w3c.github.io/webcodecs/opus_codec_registration.html>) の Editor's Draft (24 September 2026) の
// 6.1 OpusEncoderConfig で、どちらも節の番号や内容は今後の改訂で変わる可能性がある。
//
// 仕様の configure は対応していない設定を制御メッセージの中で判定し、Close AudioEncoder を NotSupportedError で
// 実行するが、ここでは対応しているかを configure の中で同期的に判定し、対応していなければエラーを返して state を
// 変えない。既存の Python の API の振る舞いに合わせるため。

use crate::audio_data::AudioData;
use crate::codec_runtime::{CodecFunctions, CodecRuntime, Emit};
use crate::encoded_audio_chunk::EncodedAudioChunk;
use crate::error::Error;
use crate::opus::OpusEncoder;
use crate::types::{BitrateMode, CodecState};

/// Opus の信号の種類
///
/// W3C WebCodecs Opus Codec Registration の OpusSignal に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpusSignal {
    /// 自動で判定する
    Auto,
    /// 音楽
    Music,
    /// 音声
    Voice,
}

/// Opus のアプリケーションモード
///
/// W3C WebCodecs Opus Codec Registration の OpusApplication に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpusApplication {
    /// 音声通話向け
    Voip,
    /// 音楽や一般的な音声向け
    Audio,
    /// 遅延の小ささを優先する
    Lowdelay,
}

/// Opus のエンコーダーの設定
///
/// W3C WebCodecs Opus Codec Registration の OpusEncoderConfig に対応する。
/// format と frameDuration は持たない。出力は常に Opus のパケット (format "opus") で、フレームの長さは常に 20ms とする。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpusEncoderConfig {
    /// 信号の種類。省略した場合は Auto と同じ
    pub signal: Option<OpusSignal>,
    /// アプリケーションモード。省略した場合は Audio と同じ
    pub application: Option<OpusApplication>,
    /// 計算量 (0 から 10)。省略した場合は 9
    pub complexity: Option<u32>,
    /// 想定するパケットロス率 (0 から 100 のパーセント)。省略した場合は 0
    pub packetlossperc: Option<u32>,
    /// インバンド FEC を使うかどうか。省略した場合は使わない
    pub useinbandfec: Option<bool>,
    /// DTX (無音区間の送信の省略) を使うかどうか。省略した場合は使わない
    pub usedtx: Option<bool>,
}

/// AudioEncoder の設定
///
/// W3C WebCodecs の AudioEncoderConfig に対応する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEncoderConfig {
    /// codec 文字列 (Opus は "opus")
    pub codec: String,
    /// サンプリングレート (Hz)
    pub sample_rate: u32,
    /// チャンネル数
    pub number_of_channels: u32,
    /// ビットレート (bps)。省略した場合は 128000
    pub bitrate: Option<u64>,
    /// ビットレートの制御方式。省略した場合は Variable と同じ
    pub bitrate_mode: Option<BitrateMode>,
    /// Opus のエンコーダーの設定
    pub opus: Option<OpusEncoderConfig>,
}

/// [`AudioEncoder::is_config_supported`] の結果
///
/// W3C WebCodecs の AudioEncoderSupport に対応する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEncoderSupport {
    /// 設定に対応しているかどうか
    pub supported: bool,
    /// 判定した設定の複製
    pub config: AudioEncoderConfig,
}

/// 対応しているコーデック
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioEncoderCodec {
    Opus,
}

impl AudioEncoderCodec {
    /// codec 文字列からコーデックを判別する。対応していない codec 文字列なら None
    fn from_codec_string(codec: &str) -> Option<Self> {
        match codec {
            "opus" => Some(Self::Opus),
            _ => None,
        }
    }
}

// 根拠: WebCodecs 7.7 の「valid AudioEncoderConfig」と、Opus Codec Registration 6.1 の
// 「To check if an OpusEncoderConfig is valid」
/// 設定が仕様上有効かどうかを確かめる
///
/// 次の場合は [`Error::InvalidArgument`] を返す。
///
/// - codec が前後の ASCII 空白を除くと空になる
/// - sample_rate または number_of_channels が 0
/// - opus の complexity が 10 を超える、または packetlossperc が 100 を超える
fn validate(config: &AudioEncoderConfig) -> Result<(), Error> {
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
    if let Some(opus) = &config.opus {
        if let Some(complexity) = opus.complexity
            && complexity > 10
        {
            return Err(Error::InvalidArgument(format!(
                "Opus complexity must be between 0 and 10, got {complexity}"
            )));
        }
        if let Some(packetlossperc) = opus.packetlossperc
            && packetlossperc > 100
        {
            return Err(Error::InvalidArgument(format!(
                "Opus packetlossperc must be between 0 and 100, got {packetlossperc}"
            )));
        }
    }
    Ok(())
}

/// 有効な設定に対応しているかどうかを確かめる
///
/// 対応していない場合は理由を表す [`Error::NotSupported`] を返す。
fn check_supported(config: &AudioEncoderConfig) -> Result<(), Error> {
    let Some(codec) = AudioEncoderCodec::from_codec_string(&config.codec) else {
        return Err(Error::NotSupported(format!(
            "Unsupported codec: {}",
            config.codec
        )));
    };
    match codec {
        AudioEncoderCodec::Opus => {
            crate::opus::supported_channels(
                "encoder",
                config.sample_rate,
                config.number_of_channels,
            )?;
            // libopus は 0 のビットレートを不正な値として扱う
            if config.bitrate == Some(0) {
                return Err(Error::NotSupported(
                    "NotSupportedError: Opus encoder does not support a bitrate of 0".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

/// ワーカースレッドで使うエンコーダーのインスタンス
enum EncoderInstance {
    Opus(OpusEncoder),
}

fn create_instance(config: &AudioEncoderConfig) -> Result<EncoderInstance, Error> {
    match AudioEncoderCodec::from_codec_string(&config.codec) {
        Some(AudioEncoderCodec::Opus) => Ok(EncoderInstance::Opus(OpusEncoder::new(config)?)),
        None => Err(Error::NotSupported(format!(
            "Unsupported codec: {}",
            config.codec
        ))),
    }
}

fn encode_input(
    instance: &mut EncoderInstance,
    data: AudioData,
    emit: Emit<'_, EncodedAudioChunk>,
) -> Result<(), Error> {
    match instance {
        EncoderInstance::Opus(encoder) => encoder.encode(&data, emit),
    }
}

fn flush_instance(
    instance: &mut EncoderInstance,
    _emit: Emit<'_, EncodedAudioChunk>,
) -> Result<(), Error> {
    match instance {
        // encode のたびに端数をゼロで埋めてパケットにするため、保持している出力はない
        EncoderInstance::Opus(_) => Ok(()),
    }
}

/// 音声のエンコーダー
///
/// W3C WebCodecs の AudioEncoder に対応する。エンコードはインスタンスごとに 1 つ持つワーカースレッドで行い、
/// output / error / dequeue のコールバックはワーカースレッドから呼ぶ。メソッドは複数のスレッドから同時に呼べる。
/// Drop はワーカースレッドを止めて終了を待つ (コールバックの中で Drop した場合は待たない)。
/// コールバックが panic してワーカースレッドが終わると state は closed になり、その panic は Drop で再開する。
pub struct AudioEncoder {
    runtime: CodecRuntime<AudioEncoderConfig, AudioData, EncodedAudioChunk>,
}

impl AudioEncoder {
    /// エンコーダーを作る
    ///
    /// `output` はエンコードしたチャンクごとに、`error` はエンコードの失敗などで closed になったときに呼ばれる。
    /// ワーカースレッドを起動できなかった場合は [`Error::WorkerThread`] を返す。
    pub fn new(
        output: impl FnMut(EncodedAudioChunk) + Send + 'static,
        error: impl FnMut(Error) + Send + 'static,
    ) -> Result<Self, Error> {
        let runtime = CodecRuntime::new(
            "AudioEncoder",
            Box::new(output),
            Box::new(error),
            CodecFunctions {
                create: create_instance,
                process: encode_input,
                flush: flush_instance,
            },
        )?;
        Ok(Self { runtime })
    }

    // 根拠: WebCodecs 5.5 の isConfigSupported()
    /// 設定に対応しているかどうかを返す
    ///
    /// 設定が仕様上有効でない場合 (codec が空など) は [`Error::InvalidArgument`] を返す。
    pub fn is_config_supported(config: &AudioEncoderConfig) -> Result<AudioEncoderSupport, Error> {
        validate(config)?;
        Ok(AudioEncoderSupport {
            supported: check_supported(config).is_ok(),
            config: config.clone(),
        })
    }

    // 根拠: WebCodecs 5.5 の configure()
    /// エンコーダーを設定する
    ///
    /// 次の場合はエラーを返し、state を変えない。
    ///
    /// - 設定が仕様上有効でない: [`Error::InvalidArgument`]
    /// - closed: [`Error::InvalidState`]
    /// - 対応していない設定: [`Error::NotSupported`]
    ///
    /// 成功すると state を configured にし、ワーカースレッドの応答を待たずに戻る。ワーカースレッドで
    /// コーデックを作れなかった場合は、error のコールバックが [`Error::NotSupported`] で呼ばれて closed になる。
    pub fn configure(&self, config: AudioEncoderConfig) -> Result<(), Error> {
        validate(&config)?;
        self.runtime.configure(config, check_supported)
    }

    // 根拠: WebCodecs 5.5 の encode()
    /// AudioData のエンコードをキューに積む
    ///
    /// `data` は複製して積む。`data` が close 済みの場合は [`Error::InvalidArgument`]、configured でない場合は
    /// [`Error::InvalidState`] を返す。エンコードの失敗は error のコールバックで通知し、closed になる。
    pub fn encode(&self, data: &AudioData) -> Result<(), Error> {
        if data.is_closed() {
            return Err(Error::InvalidArgument("AudioData is closed".to_owned()));
        }
        self.runtime.enqueue(data.try_clone()?)
    }

    // 根拠: WebCodecs 5.5 の flush()
    /// キューに積んだエンコードがすべて終わり、output が呼ばれるまで待つ
    ///
    /// 次の場合はエラーを返す。
    ///
    /// - configured でない、またはコールバックの中から呼んだ: [`Error::InvalidState`]
    /// - 待っている間に reset / close された: [`Error::Aborted`]
    /// - 待っている間にエンコードが失敗した: [`Error::Encoding`]
    /// - 待っている間にコーデックを作れなかった: [`Error::NotSupported`]
    /// - 待っている間にコールバックが panic した: [`Error::InvalidState`]
    ///
    /// 失敗やコーデックを作れなかったことで戻る場合は、error のコールバックが戻った後に、そのコールバックに
    /// 渡したものと同じ種類で同じメッセージのエラーを返す。
    pub fn flush(&self) -> Result<(), Error> {
        self.runtime.flush()
    }

    // 根拠: WebCodecs 5.5 の reset() と 5.6 の「Reset AudioEncoder」
    /// 保留中のエンコードを捨てて、state を unconfigured に戻す
    ///
    /// closed の場合は [`Error::InvalidState`] を返す。完了を待っている flush は [`Error::Aborted`] で戻る。
    pub fn reset(&self) -> Result<(), Error> {
        self.runtime.reset()
    }

    // 根拠: WebCodecs 5.5 の close() と 5.6 の「Close AudioEncoder」
    /// 保留中のエンコードを捨てて、state を closed にし、ワーカースレッドを止める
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

    /// キューに積んだまま、まだワーカースレッドが取り出していないエンコードの数
    ///
    /// W3C WebCodecs の AudioEncoder.encodeQueueSize に対応する。
    pub fn encode_queue_size(&self) -> u32 {
        self.runtime.queue_size()
    }

    /// output のコールバックを差し替える
    ///
    /// コールバックは、きっかけになった呼び出し (configure / encode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    pub fn on_output(&self, output: impl FnMut(EncodedAudioChunk) + Send + 'static) {
        self.runtime.set_output(Box::new(output));
    }

    /// error のコールバックを差し替える
    ///
    /// コールバックは、きっかけになった呼び出し (configure / encode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    pub fn on_error(&self, error: impl FnMut(Error) + Send + 'static) {
        self.runtime.set_error(Box::new(error));
    }

    /// dequeue のコールバックを差し替える
    ///
    /// ワーカースレッドがエンコードをキューから取り出したときと、reset / close / エラーで空でないキューを
    /// 捨てたときに 1 回ずつ呼ばれる。W3C WebCodecs の AudioEncoder.ondequeue に対応する。
    ///
    /// コールバックは、きっかけになった呼び出し (configure / encode / flush / reset / close) の時点で設定されていたものが
    /// 呼ばれる。差し替えより前の呼び出しがきっかけのものは、差し替えの後に起きる場合も差し替え前のコールバックに
    /// 届く。ワーカースレッドが終わった後は何もしない。
    /// 取り出したときの dequeue は encode、reset / close で捨てたときの dequeue は reset / close、失敗で捨てたときの
    /// dequeue は失敗した encode がきっかけになる。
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
