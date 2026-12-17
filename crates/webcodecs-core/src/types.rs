//! コーデック全体で共通に使う列挙型と構造体

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) で、
// 各型の直前に対応する節を書く。BitrateMode だけは W3C MediaStream Recording で定義され、
// WebCodecs の AudioEncoderConfig から参照される。どちらも改訂で節の番号や値が変わる可能性がある。

use crate::error::Error;

// 根拠: W3C WebCodecs 7.15 CodecState
/// コーデックの状態
///
/// W3C WebCodecs の CodecState に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecState {
    /// configure 前、または reset 後
    Unconfigured,
    /// configure 済み
    Configured,
    /// close 済み
    Closed,
}

// 根拠: W3C WebCodecs 7.9 Hardware Acceleration
/// ハードウェアアクセラレーションの希望
///
/// W3C WebCodecs の HardwareAcceleration に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareAcceleration {
    /// 指定しない
    NoPreference,
    /// ハードウェアを優先する
    PreferHardware,
    /// ソフトウェアを優先する
    PreferSoftware,
}

// 根拠: W3C WebCodecs 7.11 Latency Mode
/// エンコーダーの遅延の扱い
///
/// W3C WebCodecs の LatencyMode に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatencyMode {
    /// 品質を優先する
    Quality,
    /// 遅延の小ささを優先する
    Realtime,
}

// 根拠: W3C MediaStream Recording の BitrateMode (WebCodecs 7.7 AudioEncoderConfig の bitrateMode が参照する)
/// AudioEncoder のビットレートの制御方式
///
/// W3C MediaStream Recording の BitrateMode に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitrateMode {
    /// 固定ビットレート
    Constant,
    /// 可変ビットレート
    Variable,
}

// 根拠: W3C WebCodecs 7.14 VideoEncoderBitrateMode
/// VideoEncoder のビットレートの制御方式
///
/// W3C WebCodecs の VideoEncoderBitrateMode に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoEncoderBitrateMode {
    /// 固定ビットレート
    Constant,
    /// 可変ビットレート
    Variable,
    /// フレームごとに量子化パラメーターを指定する
    Quantizer,
}

// 根拠: W3C WebCodecs 7.10 Alpha Option
/// アルファチャンネルの扱い
///
/// W3C WebCodecs の AlphaOption に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaOption {
    /// アルファチャンネルを保持する
    Keep,
    /// アルファチャンネルを捨てる
    Discard,
}

// 根拠: W3C WebCodecs 9.11 Video Color Primaries
/// 色域
///
/// W3C WebCodecs の VideoColorPrimaries に対応する。
/// [`VideoColorSpace`] は値を文字列で持つため、このクレートの中では使わない。
/// Python に公開する列挙型の値の一覧として持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoColorPrimaries {
    /// BT.709 の色域
    Bt709,
    /// BT.601 の PAL の色域
    Bt470bg,
    /// BT.601 の NTSC の色域
    Smpte170m,
    /// BT.2020 / BT.2100 の色域
    Bt2020,
    /// SMPTE EG 432-1 の P3 D65 の色域
    Smpte432,
}

// 根拠: W3C WebCodecs 9.12 Video Transfer Characteristics
/// 伝達特性
///
/// W3C WebCodecs の VideoTransferCharacteristics に対応する。
/// [`VideoColorPrimaries`] と同じく、このクレートの中では使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoTransferCharacteristics {
    /// BT.709 の伝達特性
    Bt709,
    /// BT.601 の伝達特性
    Smpte170m,
    /// IEC 61966-2-1 (sRGB) の伝達特性
    Iec61966_2_1,
    /// 線形
    Linear,
    /// SMPTE ST 2084 (PQ)
    Pq,
    /// ARIB STD-B67 (HLG)
    Hlg,
}

// 根拠: W3C WebCodecs 9.13 Video Matrix Coefficients
/// 行列係数
///
/// W3C WebCodecs の VideoMatrixCoefficients に対応する。
/// [`VideoColorPrimaries`] と同じく、このクレートの中では使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMatrixCoefficients {
    /// RGB (行列変換をしない)
    Rgb,
    /// BT.709 の行列係数
    Bt709,
    /// BT.601 の PAL の行列係数
    Bt470bg,
    /// BT.601 の NTSC の行列係数
    Smpte170m,
    /// BT.2020 の非定輝度の行列係数
    Bt2020Ncl,
}

// 根拠: W3C WebCodecs 9.9 Pixel Format
/// ピクセルフォーマット
///
/// W3C WebCodecs の VideoPixelFormat のうち I420 / I422 / I444 / NV12 / RGBA / BGRA に対応する。
/// RGB / BGR は WebCodecs にない webcodecs-py 独自のフォーマットで、
/// RGB はメモリ上で R, G, B の順、BGR は B, G, R の順に 1 画素 3 バイトで並ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoPixelFormat {
    /// Y, U, V の 3 プレーンで、U と V は縦横とも 2 分の 1 (4:2:0)
    I420,
    /// Y, U, V の 3 プレーンで、U と V は横だけ 2 分の 1 (4:2:2)
    I422,
    /// Y, U, V の 3 プレーンで、間引きなし (4:4:4)
    I444,
    /// Y と、U と V を交互に並べた UV の 2 プレーン (4:2:0)
    Nv12,
    /// メモリ上で R, G, B, A の順に並ぶ 1 プレーン
    Rgba,
    /// メモリ上で B, G, R, A の順に並ぶ 1 プレーン
    Bgra,
    /// メモリ上で R, G, B の順に並ぶ 1 プレーン
    Rgb,
    /// メモリ上で B, G, R の順に並ぶ 1 プレーン
    Bgr,
}

impl VideoPixelFormat {
    /// フォーマットの名前 ("I420" など) を返す
    pub fn name(self) -> &'static str {
        match self {
            Self::I420 => "I420",
            Self::I422 => "I422",
            Self::I444 => "I444",
            Self::Nv12 => "NV12",
            Self::Rgba => "RGBA",
            Self::Bgra => "BGRA",
            Self::Rgb => "RGB",
            Self::Bgr => "BGR",
        }
    }

    /// 名前 ("I420" など) からフォーマットを返す
    ///
    /// 名前は大文字と小文字を区別する。W3C WebCodecs の VideoPixelFormat にあって、このクレートが
    /// 対応していない名前 ("I420A" や "RGBX" など) は [`Error::NotSupported`] を返し、それ以外の
    /// 未知の名前は [`Error::InvalidArgument`] を返す。
    pub fn from_name(name: &str) -> Result<Self, Error> {
        match name {
            "I420" => Ok(Self::I420),
            "I422" => Ok(Self::I422),
            "I444" => Ok(Self::I444),
            "NV12" => Ok(Self::Nv12),
            "RGBA" => Ok(Self::Rgba),
            "BGRA" => Ok(Self::Bgra),
            "RGB" => Ok(Self::Rgb),
            "BGR" => Ok(Self::Bgr),
            // 根拠: W3C WebCodecs の 9.9 の enum VideoPixelFormat (将来の改訂で値が増える可能性がある)
            // 仕様の列挙にある値は WebIDL の変換では TypeError にならないため、
            // 未知の名前と区別して、対応していない形式として扱う
            "I420P10" | "I420P12" | "I420A" | "I420AP10" | "I420AP12" | "I422P10" | "I422P12"
            | "I422A" | "I422AP10" | "I422AP12" | "I444P10" | "I444P12" | "I444A" | "I444AP10"
            | "I444AP12" | "RGBX" | "BGRX" => Err(Error::NotSupported(format!(
                "unsupported pixel format: {name}"
            ))),
            _ => Err(Error::InvalidArgument(format!(
                "unknown pixel format: {name:?}"
            ))),
        }
    }

    /// プレーンの数
    pub fn plane_count(self) -> usize {
        match self {
            Self::I420 | Self::I422 | Self::I444 => 3,
            Self::Nv12 => 2,
            Self::Rgba | Self::Bgra | Self::Rgb | Self::Bgr => 1,
        }
    }

    /// R, G, B の値を画素ごとに持つフォーマットかどうか
    pub(crate) fn is_rgb(self) -> bool {
        match self {
            Self::Rgba | Self::Bgra | Self::Rgb | Self::Bgr => true,
            Self::I420 | Self::I422 | Self::I444 | Self::Nv12 => false,
        }
    }
}

// 根拠: W3C WebCodecs 9.8 Plane Layout
/// 1 プレーン分のバッファ上の配置
///
/// W3C WebCodecs の PlaneLayout に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneLayout {
    /// バッファの先頭からプレーンの先頭までのバイト数
    pub offset: u32,
    /// 1 行あたりのバイト数
    pub stride: u32,
}

// 根拠: W3C WebCodecs 9.4 VideoFrame Interface の VideoFrameBufferInit.visibleRect、
// 9.6 VideoFrame CopyTo() Options の VideoFrameCopyToOptions.rect、9.7 DOMRects in VideoFrame
/// 矩形
///
/// W3C WebCodecs で使う DOMRectInit / DOMRectReadOnly に対応する。
/// 値は仕様と同じく浮動小数点数で持ち、使う側で検証して整数に切り詰める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DomRect {
    /// 左端の x 座標
    pub x: f64,
    /// 上端の y 座標
    pub y: f64,
    /// 幅
    pub width: f64,
    /// 高さ
    pub height: f64,
}

// 根拠: W3C WebCodecs 9.10 Video Color Space Interface
/// 色空間
///
/// W3C WebCodecs の VideoColorSpaceInit に対応する。
/// 仕様は各値を列挙型で持つが、既存の Python の API が任意の文字列を受け付けて保持するため、
/// 利用者が指定した文字列をそのまま保持する。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VideoColorSpace {
    /// 色域 (例: "bt709")
    pub primaries: Option<String>,
    /// 伝達特性 (例: "bt709")
    pub transfer: Option<String>,
    /// 行列係数 (例: "bt709")
    pub matrix: Option<String>,
    /// フルレンジかどうか
    pub full_range: Option<bool>,
}
