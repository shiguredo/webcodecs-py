//! AudioData とサンプルフォーマット
//!
//! サンプルはネイティブエンディアンのバイト列として保持する。

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 9.2 AudioData Interface と 9.3 Audio Sample Format で、各関数の直前に対応する節と手順の名前を書く。
// 節の番号や手順は今後の改訂で変わる可能性がある。

use std::fmt;

use crate::error::Error;

// 根拠: 9.3 Audio Sample Format
/// サンプルフォーマット
///
/// W3C WebCodecs の AudioSampleFormat に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSampleFormat {
    /// 符号なし 8 ビット、インターリーブ
    U8,
    /// 符号付き 16 ビット、インターリーブ
    S16,
    /// 符号付き 32 ビット、インターリーブ
    S32,
    /// 32 ビット浮動小数点、インターリーブ
    F32,
    /// 符号なし 8 ビット、プレーナー
    U8Planar,
    /// 符号付き 16 ビット、プレーナー
    S16Planar,
    /// 符号付き 32 ビット、プレーナー
    S32Planar,
    /// 32 ビット浮動小数点、プレーナー
    F32Planar,
}

impl AudioSampleFormat {
    /// WebCodecs の AudioSampleFormat の名前 ("u8" / "s16" / ... / "f32-planar") を返す
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::S16 => "s16",
            Self::S32 => "s32",
            Self::F32 => "f32",
            Self::U8Planar => "u8-planar",
            Self::S16Planar => "s16-planar",
            Self::S32Planar => "s32-planar",
            Self::F32Planar => "f32-planar",
        }
    }

    /// 1 サンプルあたりのバイト数
    pub fn bytes_per_sample(self) -> usize {
        match self {
            Self::U8 | Self::U8Planar => 1,
            Self::S16 | Self::S16Planar => 2,
            Self::S32 | Self::S32Planar | Self::F32 | Self::F32Planar => 4,
        }
    }

    /// プレーナー (チャンネルごとにサンプルを並べる) かどうか
    pub fn is_planar(self) -> bool {
        match self {
            Self::U8 | Self::S16 | Self::S32 | Self::F32 => false,
            Self::U8Planar | Self::S16Planar | Self::S32Planar | Self::F32Planar => true,
        }
    }
}

// 根拠: 9.2 の AudioDataInit と、9.2.5 の「valid AudioDataInit」
/// AudioData を作るときの設定
///
/// W3C WebCodecs の AudioDataInit に対応する。
#[derive(Clone)]
pub struct AudioDataInit {
    /// サンプルフォーマット
    pub format: AudioSampleFormat,
    /// サンプリングレート (Hz)
    ///
    /// 仕様は float だが、既存の Python の API が整数で受け取るため u32 で持つ。
    pub sample_rate: u32,
    /// 1 チャンネルあたりのサンプル数
    pub number_of_frames: u32,
    /// チャンネル数
    pub number_of_channels: u32,
    /// タイムスタンプ (マイクロ秒)
    pub timestamp: i64,
    /// サンプルのデータ
    ///
    /// インターリーブはフレームごとに全チャンネルのサンプルを、プレーナーはチャンネルごとに
    /// 全フレームのサンプルを、ネイティブエンディアンで並べる。
    pub data: Vec<u8>,
}

// サンプルのデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for AudioDataInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioDataInit")
            .field("format", &self.format)
            .field("sample_rate", &self.sample_rate)
            .field("number_of_frames", &self.number_of_frames)
            .field("number_of_channels", &self.number_of_channels)
            .field("timestamp", &self.timestamp)
            .field("data_len", &self.data.len())
            .finish()
    }
}

// 根拠: 9.2.7 の AudioDataCopyToOptions
/// AudioData の copy_to / allocation_size の設定
///
/// W3C WebCodecs の AudioDataCopyToOptions に対応する。
#[derive(Debug, Clone, Copy)]
pub struct AudioDataCopyToOptions {
    /// コピーするプレーン
    ///
    /// 書き込むフォーマットがプレーナーならチャンネルの番号、インターリーブなら 0 だけを指定できる。
    pub plane_index: u32,
    /// コピーを始めるフレーム
    ///
    /// 仕様の既定値と同じく、[`AudioDataCopyToOptions::new`] は 0 にする。
    pub frame_offset: u32,
    /// コピーするフレーム数
    ///
    /// 省略すると frame_offset から最後までになる。
    pub frame_count: Option<u32>,
    /// 書き込むサンプルフォーマット
    ///
    /// 省略すると元のフォーマットのまま書き込む。元と同じフォーマットも受け付け、その場合は変換しない。
    /// 対応する変換は [`AudioData::copy_to`] に書く。
    pub format: Option<AudioSampleFormat>,
}

impl AudioDataCopyToOptions {
    /// `plane_index` だけを指定し、frame_offset を 0 に、それ以外を省略した設定を返す
    pub fn new(plane_index: u32) -> Self {
        Self {
            plane_index,
            frame_offset: 0,
            frame_count: None,
            format: None,
        }
    }
}

/// 音声のサンプル列
///
/// W3C WebCodecs の AudioData に対応する。
///
/// - フレーム: 同じ時刻の全チャンネルのサンプルの組。number_of_frames は 1 チャンネルあたりのサンプル数と等しい
/// - インターリーブ: フレームごとに全チャンネルのサンプルを並べる並び。全チャンネルで 1 つのプレーンになる
/// - プレーナー: チャンネルごとに全フレームのサンプルを並べる並び。チャンネルごとに 1 つのプレーンになる
pub struct AudioData {
    format: AudioSampleFormat,
    sample_rate: u32,
    number_of_frames: u32,
    number_of_channels: u32,
    timestamp: i64,
    /// close するまで保持するサンプルのデータ
    data: Option<Vec<u8>>,
}

// サンプルのデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for AudioData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioData")
            .field("format", &self.format)
            .field("sample_rate", &self.sample_rate)
            .field("number_of_frames", &self.number_of_frames)
            .field("number_of_channels", &self.number_of_channels)
            .field("timestamp", &self.timestamp)
            .field("data_len", &self.data.as_ref().map(Vec::len))
            .finish()
    }
}

impl AudioData {
    // 根拠: 9.2.2 の AudioData コンストラクタと、9.2.5 の「valid AudioDataInit」
    /// AudioData を作る
    ///
    /// 次の場合は [`Error::InvalidArgument`] を返す。
    ///
    /// - sample_rate、number_of_frames、number_of_channels のどれかが 0
    /// - `init.data` が number_of_frames × number_of_channels × 1 サンプルのバイト数より短い
    ///
    /// `init.data` の必要な長さより後ろはどの API からも読めないため、必要な長さだけを保持する。
    pub fn new(init: AudioDataInit) -> Result<Self, Error> {
        if init.sample_rate == 0 || init.number_of_frames == 0 || init.number_of_channels == 0 {
            return Err(Error::InvalidArgument(format!(
                "sample_rate, number_of_frames and number_of_channels must be greater than 0, got {}, {} and {}",
                init.sample_rate, init.number_of_frames, init.number_of_channels
            )));
        }
        // u32 × u32 × 4 は u64 を超え得るため u128 で計算する
        let required_size = u128::from(init.number_of_frames)
            * u128::from(init.number_of_channels)
            * init.format.bytes_per_sample() as u128;
        if (init.data.len() as u128) < required_size {
            return Err(Error::InvalidArgument(format!(
                "data is too small for {} frames x {} channels of {}: {} < {required_size}",
                init.number_of_frames,
                init.number_of_channels,
                init.format.name(),
                init.data.len()
            )));
        }
        // data の長さ以下であることを確かめたので usize に収まる
        let required_size = usize::try_from(required_size)
            .expect("size not exceeding data length must fit in usize");
        let mut data = init.data;
        data.truncate(required_size);
        data.shrink_to_fit();
        Ok(Self {
            format: init.format,
            sample_rate: init.sample_rate,
            number_of_frames: init.number_of_frames,
            number_of_channels: init.number_of_channels,
            timestamp: init.timestamp,
            data: Some(data),
        })
    }

    /// サンプルフォーマット
    pub fn format(&self) -> AudioSampleFormat {
        self.format
    }

    /// サンプリングレート (Hz)
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// 1 チャンネルあたりのサンプル数
    pub fn number_of_frames(&self) -> u32 {
        self.number_of_frames
    }

    /// チャンネル数
    pub fn number_of_channels(&self) -> u32 {
        self.number_of_channels
    }

    /// タイムスタンプ (マイクロ秒)
    pub fn timestamp(&self) -> i64 {
        self.timestamp
    }

    // 根拠: 9.2.3 の duration 属性
    /// 長さ (マイクロ秒)
    ///
    /// number_of_frames × 1000000 / sample_rate を切り捨てた値。
    pub fn duration(&self) -> u64 {
        // sample_rate は new で 0 でないことを確かめている
        u64::from(self.number_of_frames) * 1_000_000 / u64::from(self.sample_rate)
    }

    /// close 済みかどうか
    pub fn is_closed(&self) -> bool {
        self.data.is_none()
    }

    // 根拠: 9.2.5 の「Close AudioData」
    /// サンプルのデータを解放する
    ///
    /// close した後にサンプルのデータを使う操作は [`Error::InvalidState`] を返す。
    /// 仕様は close で sample_rate などを 0 にするが、既存の Python の API に合わせて、
    /// close した後もそれらは元の値を返す。
    pub fn close(&mut self) {
        self.data = None;
    }

    /// サンプルのデータ全体
    ///
    /// [`AudioDataInit::data`] と同じ並びで、number_of_frames × number_of_channels × 1 サンプルのバイト数の長さを持つ。
    /// close 済みの場合は [`Error::InvalidState`] を返す。
    pub fn data(&self) -> Result<&[u8], Error> {
        self.data
            .as_deref()
            .ok_or_else(|| Error::InvalidState("AudioData is closed".to_owned()))
    }

    // 根拠: 9.2.4 の clone() と、9.2.5 の「Clone AudioData」
    /// 同じ内容の新しい AudioData を返す
    ///
    /// close 済みの場合は [`Error::InvalidState`] を返す。
    pub fn try_clone(&self) -> Result<Self, Error> {
        Ok(self.with_data(self.format, self.data()?.to_vec()))
    }

    /// サンプルフォーマットを変換した新しい AudioData を返す
    ///
    /// 同じフォーマットを指定した場合はデータをそのまま複製する。変換の方法は [`AudioData::copy_to`] と同じ。
    /// close 済みの場合は [`Error::InvalidState`]、S16 と F32 の相互変換以外の組み合わせは
    /// [`Error::NotSupported`] を返す。
    pub fn convert_format(&self, target: AudioSampleFormat) -> Result<Self, Error> {
        let source = self.data()?;
        let conversion = SampleConversion::find(self.format, target)?;
        let mut data =
            vec![0; source.len() / self.format.bytes_per_sample() * target.bytes_per_sample()];
        conversion.apply(source, &mut data);
        Ok(self.with_data(target, data))
    }

    // 根拠: 9.2.4 の allocationSize()
    /// [`AudioData::copy_to`] に必要な書き込み先のバイト数を返す
    ///
    /// `destination` の大きさ以外のエラーの条件は [`AudioData::copy_to`] と同じ。
    pub fn allocation_size(&self, options: &AudioDataCopyToOptions) -> Result<usize, Error> {
        // allocationSize() の手順 1 は close 済みの AudioData を InvalidStateError にする。
        // parse_copy_to_options はサンプルのデータを読まないため、ここで close 済みかを確かめる
        self.data()?;
        Ok(self.parse_copy_to_options(options)?.allocation_size)
    }

    // 根拠: 9.2.4 の copyTo()
    /// `options` が指定するサンプルを `destination` の先頭から書き込む
    ///
    /// プレーナーは `plane_index` のチャンネルの、インターリーブは全チャンネルの、
    /// frame_offset から frame_count 分のサンプルを書き込む。`destination` の残りは書き換えない。
    /// format を指定すると変換して書き込む。仕様は f32-planar への変換に必ず対応するよう求めるが、
    /// 既存の Python の API と同じく S16 と F32 の相互変換だけに対応する。
    ///
    /// - S16 から F32: 32767 で割る。-32768 は -1.0 をわずかに下回るが、そのまま保持する
    /// - F32 から S16: [-1, 1] に収めてから 32767 を掛け、0 の方向に切り捨てる。NaN は、最大値などにする根拠が
    ///   ないため無音の 0 にする
    ///
    /// 次の場合はエラーを返し、`destination` を書き換えない。
    ///
    /// - close 済み ([`Error::InvalidState`])
    /// - 書き込むフォーマットがプレーナーで plane_index がチャンネル数以上、
    ///   またはインターリーブで plane_index が 0 以外 ([`Error::InvalidArgument`])
    /// - 対応していないフォーマットの変換を指定した ([`Error::NotSupported`])
    /// - frame_offset がフレーム数以上 ([`Error::InvalidArgument`])
    /// - frame_count が frame_offset から最後までのフレーム数を超える ([`Error::InvalidArgument`])
    /// - `destination` が必要なバイト数より小さい ([`Error::InvalidArgument`])
    pub fn copy_to(
        &self,
        destination: &mut [u8],
        options: &AudioDataCopyToOptions,
    ) -> Result<(), Error> {
        let data = self.data()?;
        let parsed = self.parse_copy_to_options(options)?;
        if destination.len() < parsed.allocation_size {
            return Err(Error::InvalidArgument(format!(
                "destination is too small: {} < {}",
                destination.len(),
                parsed.allocation_size
            )));
        }
        let source_bytes = parsed.element_count * self.format.bytes_per_sample();
        parsed.conversion.apply(
            &data[parsed.source_offset..parsed.source_offset + source_bytes],
            &mut destination[..parsed.allocation_size],
        );
        Ok(())
    }

    // 根拠: 9.2.5 の「Compute Copy Element Count」
    /// copy_to / allocation_size の設定を検証し、読み出す位置と書き込むバイト数を求める
    fn parse_copy_to_options(
        &self,
        options: &AudioDataCopyToOptions,
    ) -> Result<ParsedCopyToOptions, Error> {
        // 手順 1 から 4: プレーンの番号は書き込むフォーマットで検証する
        let format = options.format.unwrap_or(self.format);
        if format.is_planar() {
            if options.plane_index >= self.number_of_channels {
                return Err(Error::InvalidArgument(format!(
                    "plane_index out of range for {}: {} >= {}",
                    format.name(),
                    options.plane_index,
                    self.number_of_channels
                )));
            }
        } else if options.plane_index != 0 {
            return Err(Error::InvalidArgument(format!(
                "plane_index must be 0 for interleaved {}, got {}",
                format.name(),
                options.plane_index
            )));
        }

        // 手順 5: 変換に対応しているか
        let conversion = SampleConversion::find(self.format, format)?;

        // 手順 6 から 9: コピーするフレームの範囲
        let frame_offset = options.frame_offset;
        if frame_offset >= self.number_of_frames {
            return Err(Error::InvalidArgument(format!(
                "frame_offset out of range: {frame_offset} >= {}",
                self.number_of_frames
            )));
        }
        let remaining_frames = self.number_of_frames - frame_offset;
        let frame_count = options.frame_count.unwrap_or(remaining_frames);
        if frame_count > remaining_frames {
            return Err(Error::InvalidArgument(format!(
                "frame_count exceeds the remaining frames: {frame_count} > {remaining_frames}"
            )));
        }

        // 手順 10 から 12: 書き込むサンプル数は、インターリーブなら全チャンネル分になる。
        // new で data の長さが number_of_frames × number_of_channels × 1 サンプルのバイト数以上であることを
        // 確かめているため、以下の積と和は data の長さ (S16 から F32 への変換で書き込む側は 2 倍) 以下に収まる
        let channels = self.number_of_channels as usize;
        let element_count = if format.is_planar() {
            frame_count as usize
        } else {
            frame_count as usize * channels
        };
        // 対応する変換はどれもプレーナーかどうかを変えないため、読み出す位置は元のフォーマットの並びで決まる
        let sample_bytes = self.format.bytes_per_sample();
        let frames = self.number_of_frames as usize;
        let source_offset = if self.format.is_planar() {
            (options.plane_index as usize * frames + frame_offset as usize) * sample_bytes
        } else {
            frame_offset as usize * channels * sample_bytes
        };
        Ok(ParsedCopyToOptions {
            conversion,
            source_offset,
            element_count,
            allocation_size: element_count * format.bytes_per_sample(),
        })
    }

    /// フォーマットとデータだけを差し替えた新しい AudioData を返す
    fn with_data(&self, format: AudioSampleFormat, data: Vec<u8>) -> Self {
        Self {
            format,
            sample_rate: self.sample_rate,
            number_of_frames: self.number_of_frames,
            number_of_channels: self.number_of_channels,
            timestamp: self.timestamp,
            data: Some(data),
        }
    }
}

/// 検証した copy_to / allocation_size の設定
struct ParsedCopyToOptions {
    /// サンプルの変換
    conversion: SampleConversion,
    /// 読み出しを始めるバイト位置
    source_offset: usize,
    /// コピーするサンプル数 (仕様の「Compute Copy Element Count」が求める要素数)
    element_count: usize,
    /// 書き込むバイト数
    allocation_size: usize,
}

/// サンプルの変換
#[derive(Debug, Clone, Copy)]
enum SampleConversion {
    /// 同じフォーマットのまま複製する
    Copy,
    /// S16 から F32 に変換する
    S16ToF32,
    /// F32 から S16 に変換する
    F32ToS16,
}

impl SampleConversion {
    /// `source` から `target` への変換を返す
    ///
    /// 同じフォーマットと、S16 と F32 の相互変換だけに対応し、それ以外は [`Error::NotSupported`] を返す。
    fn find(source: AudioSampleFormat, target: AudioSampleFormat) -> Result<Self, Error> {
        match (source, target) {
            (AudioSampleFormat::S16, AudioSampleFormat::F32) => Ok(Self::S16ToF32),
            (AudioSampleFormat::F32, AudioSampleFormat::S16) => Ok(Self::F32ToS16),
            _ if source == target => Ok(Self::Copy),
            _ => Err(Error::NotSupported(format!(
                "unsupported format conversion: {} to {}",
                source.name(),
                target.name()
            ))),
        }
    }

    /// `source` のサンプルを変換して `destination` に書き込む
    ///
    /// `destination` は `source` と同じサンプル数を変換先のフォーマットで表すバイト数であることを
    /// 呼び出し側で保証する。
    fn apply(self, source: &[u8], destination: &mut [u8]) {
        match self {
            Self::Copy => destination.copy_from_slice(source),
            Self::S16ToF32 => {
                for (input, output) in source.chunks_exact(2).zip(destination.chunks_exact_mut(4)) {
                    let sample = i16::from_ne_bytes([input[0], input[1]]);
                    // 既存の Python の API と同じ値にするため、32768 ではなく 32767 で割る
                    output.copy_from_slice(&(f32::from(sample) / 32767.0).to_ne_bytes());
                }
            }
            Self::F32ToS16 => {
                for (input, output) in source.chunks_exact(4).zip(destination.chunks_exact_mut(2)) {
                    let sample = f32::from_ne_bytes([input[0], input[1], input[2], input[3]]);
                    // f32 から整数への as は 0 の方向に切り捨て、NaN は 0 になる。as も範囲外を飽和させるが、
                    // -1 を下回る値を -32768 ではなく -32767 にして既存の Python の API と同じ値にするため、
                    // 先に [-1, 1] に収める
                    let converted = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                    output.copy_from_slice(&converted.to_ne_bytes());
                }
            }
        }
    }
}
