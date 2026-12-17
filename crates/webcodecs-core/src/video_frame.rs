//! バッファから作る VideoFrame

// 根拠資料は W3C WebCodecs (<https://w3c.github.io/webcodecs/>) の Editor's Draft (19 November 2026) の
// 9.4 VideoFrame Interface で、各関数の直前に対応する節と手順の名前を書く。
// 節の番号や手順は今後の改訂で変わる可能性がある。

use crate::error::Error;
use crate::frame_buffer::{self, CombinedLayout, Conversion, FrameBuffer, Rect};
use crate::types::{DomRect, PlaneLayout, VideoColorSpace, VideoPixelFormat};

/// バッファから VideoFrame を作るときの設定
///
/// W3C WebCodecs の VideoFrameBufferInit に対応する。
/// `metadata` は任意の Python オブジェクトを含むため持たない。
#[derive(Debug, Clone)]
pub struct VideoFrameBufferInit {
    /// ピクセルフォーマット
    pub format: VideoPixelFormat,
    /// データ全体の幅
    pub coded_width: u32,
    /// データ全体の高さ
    pub coded_height: u32,
    /// タイムスタンプ (マイクロ秒)
    pub timestamp: i64,
    /// 表示時間 (マイクロ秒)
    ///
    /// 仕様は省略を許すが、既存の Python の API は省略した場合を 0 として扱うため、0 で表す。
    pub duration: u64,
    /// データ上のプレーンの配置
    ///
    /// 省略するとプレーンを順に隙間なく並べたものとして扱う。
    pub layout: Option<Vec<PlaneLayout>>,
    /// coded サイズの中で表示に使う領域
    ///
    /// x / y は整数で指定し、幅と高さは小数部分を切り捨てて保持する。省略するとデータ全体を表示に使う。
    pub visible_rect: Option<DomRect>,
    /// 表示するときの幅
    ///
    /// `display_height` と一緒に指定する。省略すると [`VideoFrame::new`] が visible_rect と rotation から求める。
    pub display_width: Option<u32>,
    /// 表示するときの高さ
    ///
    /// `display_width` と一緒に指定する。省略すると [`VideoFrame::new`] が visible_rect と rotation から求める。
    pub display_height: Option<u32>,
    /// 色空間
    ///
    /// 省略すると色空間を持たないフレームになる。既存の Python の API が省略した色空間を None として返すため、
    /// 仕様の「Pick Color Space」による既定値は当てはめない。
    pub color_space: Option<VideoColorSpace>,
    /// 表示するときに時計回りに回転する角度
    ///
    /// 仕様は double だが、既存の Python の API が整数で受け取るため u32 で持つ。
    /// [`VideoFrame::new`] が 0 / 90 / 180 / 270 のいずれかに正規化する。
    pub rotation: u32,
    /// 表示するときに、回転の後で左右を反転するかどうか
    pub flip: bool,
}

impl VideoFrameBufferInit {
    /// 必須の項目だけを指定し、それ以外を既定値にした設定を返す
    pub fn new(
        format: VideoPixelFormat,
        coded_width: u32,
        coded_height: u32,
        timestamp: i64,
    ) -> Self {
        Self {
            format,
            coded_width,
            coded_height,
            timestamp,
            duration: 0,
            layout: None,
            visible_rect: None,
            display_width: None,
            display_height: None,
            color_space: None,
            rotation: 0,
            flip: false,
        }
    }
}

// 根拠: 9.6 VideoFrame CopyTo() Options
/// VideoFrame の copy_to / allocation_size の設定
///
/// W3C WebCodecs の VideoFrameCopyToOptions に対応する。
/// 変換先の色空間を指定する `colorSpace` は、変換を BT.601 の limited range の係数で行い
/// 色空間を考慮しないため持たない。
#[derive(Debug, Clone, Default)]
pub struct VideoFrameCopyToOptions {
    /// コピーする領域
    ///
    /// coded サイズの座標で指定し、省略するとフレームの visible_rect の領域をコピーする。
    /// `format` で変換する場合も、変換前のフレームの coded サイズの座標で指定する。
    /// 仕様の copyTo() は RGB 系への変換で「Convert to RGB frame」が作る、visible_rect を原点とする
    /// フレームの座標で rect を解釈し直すため、visible_rect の原点が 0 でないフレームでは仕様と異なる
    /// 領域になる。フォーマットの指定によって同じ rect が別の領域を指さないよう、変換しない場合の座標にそろえている。
    pub rect: Option<DomRect>,
    /// 書き込み先のプレーンの配置
    ///
    /// 書き込むフォーマットのプレーンの数だけ指定し、省略するとプレーンを順に隙間なく並べる。
    pub layout: Option<Vec<PlaneLayout>>,
    /// 書き込むピクセルフォーマット
    ///
    /// 省略するとフレームのフォーマットのまま書き込む。
    /// 仕様は RGBA / RGBX / BGRA / BGRX への変換だけを定めるが、既存の Python の API に合わせて
    /// I420 から NV12 / RGBA / RGB と、NV12 / RGBA / BGRA / RGB から I420 の 7 通りの変換に対応する。
    /// フレームと同じフォーマットも受け付け、その場合は変換しない。
    /// 変換は BT.601 の limited range の係数で行い、フレームの色空間は考慮しない。
    pub format: Option<VideoPixelFormat>,
}

/// 映像の 1 フレーム
///
/// W3C WebCodecs の VideoFrame に対応する。
/// ピクセルデータは coded サイズのプレーンを順に隙間なく並べて保持する。
///
/// - coded サイズ: ピクセルデータ全体の幅と高さ
/// - visible_rect: coded サイズの中で表示に使う領域。エンコーダーはこの領域を符号化する
/// - display サイズ: 表示するときの幅と高さ。visible_rect の領域を拡大・縮小し、rotation で回転した大きさを表す
#[derive(Debug)]
pub struct VideoFrame {
    format: VideoPixelFormat,
    coded_width: u32,
    coded_height: u32,
    visible_rect: Rect,
    display_width: u32,
    display_height: u32,
    timestamp: i64,
    duration: u64,
    color_space: Option<VideoColorSpace>,
    rotation: u32,
    flip: bool,
    /// close するまで保持するピクセルデータ
    buffer: Option<FrameBuffer>,
}

impl VideoFrame {
    // 根拠: 9.4.2 の VideoFrame コンストラクタ (`VideoFrame(data, init)`) と、9.4.6 の
    // 「valid VideoFrameBufferInit」「Parse Visible Rect」「Verify Rect Offset Alignment」「Parse Rotation」
    /// バッファから VideoFrame を作る
    ///
    /// `data` は `init.layout` の配置で読み、`init.layout` を省略した場合はプレーンを順に
    /// 隙間なく並べたものとして読む。どちらも coded サイズのプレーンを読み、`data` の残りは使わない。
    /// rotation は最も近い 90 の倍数 (ちょうど中間なら大きい方) を 360 で割った余りに正規化する。
    /// display サイズを省略した場合は visible_rect の寸法にし、rotation が 90 / 270 なら幅と高さを入れ替える。
    ///
    /// 次の場合は [`Error::InvalidArgument`] を返す。
    ///
    /// - coded_width / coded_height が 0
    /// - display_width と display_height の片方だけを指定した、またはどちらかが 0
    /// - visible_rect が負か非有限の値を含む、幅か高さが 0、coded サイズからはみ出す、
    ///   x / y が整数でないか各プレーンの間引きの比率の倍数でない、または幅か高さを切り捨てると 0 になる
    /// - layout のプレーン数がフォーマットと異なる、stride が 1 行分に足りない、
    ///   またはプレーン同士が重なる
    /// - プレーンの終端が u32 の最大値を超える
    /// - `data` が必要なバイト数より小さい
    pub fn new(data: &[u8], init: VideoFrameBufferInit) -> Result<Self, Error> {
        if init.coded_width == 0 || init.coded_height == 0 {
            return Err(Error::InvalidArgument(format!(
                "coded_width and coded_height must be greater than 0, got {}x{}",
                init.coded_width, init.coded_height
            )));
        }
        let display_size = parse_display_size(init.display_width, init.display_height)?;

        let coded_rect = Rect::full(init.coded_width, init.coded_height);
        let visible_rect = parse_visible_rect(
            "visible_rect",
            init.visible_rect,
            coded_rect,
            coded_rect,
            init.format,
        )?;

        // データの配置は visible_rect に関係なく coded サイズ全体で計算する
        let source_layout =
            frame_buffer::compute_layout(coded_rect, init.format, init.layout.as_deref())?;
        if data.len() < source_layout.allocation_size {
            return Err(Error::InvalidArgument(format!(
                "data is too small for {} {}x{}: {} < {}",
                init.format.name(),
                init.coded_width,
                init.coded_height,
                data.len(),
                source_layout.allocation_size
            )));
        }
        let buffer = FrameBuffer::from_layout(
            init.format,
            init.coded_width,
            init.coded_height,
            data,
            &source_layout,
        );

        let rotation = parse_rotation(init.rotation);
        let (display_width, display_height) = display_size.unwrap_or_else(|| {
            default_display_size(visible_rect.width, visible_rect.height, rotation)
        });

        Ok(Self {
            format: init.format,
            coded_width: init.coded_width,
            coded_height: init.coded_height,
            visible_rect,
            display_width,
            display_height,
            timestamp: init.timestamp,
            duration: init.duration,
            color_space: init.color_space,
            rotation,
            flip: init.flip,
            buffer: Some(buffer),
        })
    }

    /// visible_rect の領域を切り出したバッファを `transform` で変換し、新しいフレームを作る
    ///
    /// 新しいフレームは `transform` が返したバッファの全体を coded サイズと visible_rect にし、
    /// display サイズは [`VideoFrame::new`] の既定値と同じ規則で求める。
    /// ピクセルは回転も反転もしていないため、timestamp / duration / rotation / flip はこのフレームから
    /// 引き継ぐ。color_space は `converted_color_space` で求める。
    /// close 済みの場合は [`Error::InvalidState`] を返し、`transform` のエラーはそのまま返す。
    pub(crate) fn map_visible(
        &self,
        transform: impl FnOnce(FrameBuffer) -> Result<FrameBuffer, Error>,
    ) -> Result<Self, Error> {
        let visible = self.buffer()?.crop(self.visible_rect);
        let buffer = transform(visible)?;
        let width = buffer.width();
        let height = buffer.height();
        let (display_width, display_height) = default_display_size(width, height, self.rotation);
        Ok(Self {
            format: buffer.format(),
            coded_width: width,
            coded_height: height,
            visible_rect: Rect::full(width, height),
            display_width,
            display_height,
            timestamp: self.timestamp,
            duration: self.duration,
            color_space: converted_color_space(
                self.format,
                buffer.format(),
                self.color_space.as_ref(),
            ),
            rotation: self.rotation,
            flip: self.flip,
            buffer: Some(buffer),
        })
    }

    /// ピクセルフォーマット
    pub fn format(&self) -> VideoPixelFormat {
        self.format
    }

    /// データ全体の幅
    pub fn coded_width(&self) -> u32 {
        self.coded_width
    }

    /// データ全体の高さ
    pub fn coded_height(&self) -> u32 {
        self.coded_height
    }

    /// coded サイズの中で表示に使う領域
    pub fn visible_rect(&self) -> DomRect {
        DomRect {
            x: f64::from(self.visible_rect.x),
            y: f64::from(self.visible_rect.y),
            width: f64::from(self.visible_rect.width),
            height: f64::from(self.visible_rect.height),
        }
    }

    /// 表示するときの幅
    pub fn display_width(&self) -> u32 {
        self.display_width
    }

    /// 表示するときの高さ
    pub fn display_height(&self) -> u32 {
        self.display_height
    }

    /// タイムスタンプ (マイクロ秒)
    pub fn timestamp(&self) -> i64 {
        self.timestamp
    }

    /// 表示時間 (マイクロ秒)
    pub fn duration(&self) -> u64 {
        self.duration
    }

    /// 色空間
    pub fn color_space(&self) -> Option<&VideoColorSpace> {
        self.color_space.as_ref()
    }

    /// 表示するときに時計回りに回転する角度 (0 / 90 / 180 / 270)
    pub fn rotation(&self) -> u32 {
        self.rotation
    }

    /// 表示するときに、回転の後で左右を反転するかどうか
    pub fn flip(&self) -> bool {
        self.flip
    }

    /// close 済みかどうか
    pub fn is_closed(&self) -> bool {
        self.buffer.is_none()
    }

    // 根拠: 9.4.6 の「Close VideoFrame」
    /// ピクセルデータを解放する
    ///
    /// close した後にピクセルデータを使う操作は [`Error::InvalidState`] を返す。
    /// 仕様は close で寸法などを 0 にするが、既存の Python の API に合わせて、close した後もそれらは元の値を返す。
    pub fn close(&mut self) {
        self.buffer = None;
    }

    // 根拠: 9.4.5 の clone() と、9.4.6 の「Clone VideoFrame」
    /// 同じ内容の新しいフレームを返す
    ///
    /// close 済みの場合は [`Error::InvalidState`] を返す。
    pub fn try_clone(&self) -> Result<Self, Error> {
        let buffer = self.buffer()?.clone();
        Ok(Self {
            format: self.format,
            coded_width: self.coded_width,
            coded_height: self.coded_height,
            visible_rect: self.visible_rect,
            display_width: self.display_width,
            display_height: self.display_height,
            timestamp: self.timestamp,
            duration: self.duration,
            color_space: self.color_space.clone(),
            rotation: self.rotation,
            flip: self.flip,
            buffer: Some(buffer),
        })
    }

    /// `plane_index` 番目のプレーンのデータ
    ///
    /// プレーンは coded サイズで、行と行の間に隙間はない。
    /// 行数と 1 行あたりのバイト数は [`VideoFrame::plane_dimensions`] で取得する。
    /// close 済みの場合は [`Error::InvalidState`]、`plane_index` がプレーン数以上の場合は
    /// [`Error::InvalidArgument`] を返す。
    pub fn plane(&self, plane_index: usize) -> Result<&[u8], Error> {
        let buffer = self.buffer()?;
        check_plane_index(self.format, plane_index)?;
        Ok(buffer.plane(plane_index).0)
    }

    /// `plane_index` 番目のプレーンの書き込み可能なデータ
    ///
    /// エラーの条件は [`VideoFrame::plane`] と同じ。
    pub fn plane_mut(&mut self, plane_index: usize) -> Result<&mut [u8], Error> {
        let format = self.format;
        let buffer = self.buffer.as_mut().ok_or_else(closed_error)?;
        check_plane_index(format, plane_index)?;
        Ok(buffer.plane_mut(plane_index).0)
    }

    /// `plane_index` 番目のプレーンの行数と 1 行あたりのバイト数
    ///
    /// エラーの条件は [`VideoFrame::plane`] と同じ。
    pub fn plane_dimensions(&self, plane_index: usize) -> Result<(usize, usize), Error> {
        let buffer = self.buffer()?;
        check_plane_index(self.format, plane_index)?;
        Ok(buffer.plane_dimensions(plane_index))
    }

    // 根拠: 9.4.5 の allocationSize()
    /// [`VideoFrame::copy_to`] に必要な書き込み先のバイト数を返す
    ///
    /// `options` の扱いは [`VideoFrame::copy_to`] と同じ。エラーの条件も、`destination` の大きさと
    /// libyuv の処理の失敗を除いて [`VideoFrame::copy_to`] と同じ。
    pub fn allocation_size(&self, options: &VideoFrameCopyToOptions) -> Result<usize, Error> {
        // allocationSize() の手順 1 は close 済みのフレームを InvalidStateError にする。
        // parse_copy_to_options はピクセルデータを読まないため、ここで close 済みかを確かめる
        self.buffer()?;
        let parsed = self.parse_copy_to_options(options)?;
        Ok(parsed.layout.allocation_size)
    }

    // 根拠: 9.4.5 の copyTo() と、9.4.6 の「Parse VideoFrameCopyToOptions」
    /// ピクセルデータを `destination` に書き込み、書き込んだプレーンの配置を返す
    ///
    /// `options.rect` の領域を `options.layout` の配置で書き込む。`options.format` を指定すると、
    /// rect の領域を切り出して変換してから書き込む。`destination` のうち配置の外のバイトは書き換えない。
    ///
    /// 返す配置の stride は書き込み先の 1 行あたりのバイト数で、layout で指定した値と同じになる。
    /// 仕様の copyTo() の手順は stride に矩形の 1 行分のバイト数を入れるが、9.8 の PlaneLayout の定義と
    /// 既存の Python の API に合わせて書き込み先の値を返す。
    ///
    /// 次の場合はエラーを返し、`destination` を書き換えない。
    ///
    /// - close 済み ([`Error::InvalidState`])
    /// - rect が [`VideoFrame::new`] の visible_rect と同じ条件を満たさない ([`Error::InvalidArgument`])
    /// - 対応していないフォーマットの変換を指定した ([`Error::NotSupported`])
    /// - layout のプレーン数が書き込むフォーマットと異なる、stride が 1 行分に足りない、
    ///   プレーン同士が重なる、またはプレーンの終端が u32 の最大値を超える ([`Error::InvalidArgument`])
    /// - `destination` が必要なバイト数より小さい ([`Error::InvalidArgument`])
    /// - 変換で libyuv の処理が失敗した ([`Error::Libyuv`])
    pub fn copy_to(
        &self,
        destination: &mut [u8],
        options: &VideoFrameCopyToOptions,
    ) -> Result<Vec<PlaneLayout>, Error> {
        let buffer = self.buffer()?;
        let parsed = self.parse_copy_to_options(options)?;
        if destination.len() < parsed.layout.allocation_size {
            return Err(Error::InvalidArgument(format!(
                "destination is too small: {} < {}",
                destination.len(),
                parsed.layout.allocation_size
            )));
        }

        match parsed.conversion {
            None => buffer.copy_rect_into(&parsed.layout, destination),
            Some(conversion) => buffer
                .crop(parsed.rect)
                .convert(conversion)?
                .copy_rect_into(&parsed.layout, destination),
        }

        // 9.4.5 の copyTo() の手順が stride に入れる sourceWidthBytes ではなく、書き込み先の stride を返す
        Ok(parsed
            .layout
            .planes
            .iter()
            .map(|plane| PlaneLayout {
                offset: to_u32(plane.destination_offset),
                stride: to_u32(plane.destination_stride),
            })
            .collect())
    }

    /// close していなければピクセルデータを返す
    fn buffer(&self) -> Result<&FrameBuffer, Error> {
        self.buffer.as_ref().ok_or_else(closed_error)
    }

    // 根拠: 9.4.6 の「Parse VideoFrameCopyToOptions」
    /// copy_to / allocation_size の設定を検証し、対象の領域と書き込み先の配置を求める
    ///
    /// 仕様は format の指定を RGBA / RGBX / BGRA / BGRX への変換に限るが、[`Conversion::find`] の
    /// 組み合わせとフレームと同じフォーマットを受け付ける。
    fn parse_copy_to_options(
        &self,
        options: &VideoFrameCopyToOptions,
    ) -> Result<ParsedCopyToOptions, Error> {
        // 手順 1: rect を省略したときの領域は visible_rect とする
        let rect = parse_visible_rect(
            "rect",
            options.rect,
            self.visible_rect,
            Rect::full(self.coded_width, self.coded_height),
            self.format,
        )?;
        let format = options.format.unwrap_or(self.format);
        let conversion = Conversion::find(self.format, format)?;
        let layout_rect = if conversion.is_some() {
            // 変換したバッファは rect の領域だけを持つため、読む位置はその原点になる
            Rect::full(rect.width, rect.height)
        } else {
            rect
        };
        let layout = frame_buffer::compute_layout(layout_rect, format, options.layout.as_deref())?;
        Ok(ParsedCopyToOptions {
            rect,
            conversion,
            layout,
        })
    }
}

/// 検証した copy_to / allocation_size の設定
struct ParsedCopyToOptions {
    /// フレームの中の対象の領域
    rect: Rect,
    /// フォーマットを変換する場合の変換
    conversion: Option<Conversion>,
    /// 書き込み先の配置
    ///
    /// 変換する場合は、変換して rect の領域だけを持つバッファから読む配置になる。
    layout: CombinedLayout,
}

/// close 済みであることを表すエラーを作る
fn closed_error() -> Error {
    Error::InvalidState("VideoFrame is closed".to_owned())
}

/// `plane_index` が `format` のプレーン数より小さいことを確かめる
fn check_plane_index(format: VideoPixelFormat, plane_index: usize) -> Result<(), Error> {
    let plane_count = format.plane_count();
    if plane_index >= plane_count {
        return Err(Error::InvalidArgument(format!(
            "plane_index out of range for {}: {plane_index} >= {plane_count}",
            format.name()
        )));
    }
    Ok(())
}

/// display_width と display_height を検証する
///
/// 両方を省略した場合は None を返す。
fn parse_display_size(
    display_width: Option<u32>,
    display_height: Option<u32>,
) -> Result<Option<(u32, u32)>, Error> {
    match (display_width, display_height) {
        (None, None) => Ok(None),
        (Some(width), Some(height)) => {
            if width == 0 || height == 0 {
                return Err(Error::InvalidArgument(format!(
                    "display_width and display_height must be greater than 0, got {width}x{height}"
                )));
            }
            Ok(Some((width, height)))
        }
        (Some(width), None) => Err(Error::InvalidArgument(format!(
            "display_height must be specified together with display_width (display_width: {width})"
        ))),
        (None, Some(height)) => Err(Error::InvalidArgument(format!(
            "display_width must be specified together with display_height (display_height: {height})"
        ))),
    }
}

/// display サイズを省略したときの display サイズを返す
///
/// 表示する領域の寸法にし、rotation が 90 / 270 なら幅と高さを入れ替える。
fn default_display_size(width: u32, height: u32, rotation: u32) -> (u32, u32) {
    if rotation == 90 || rotation == 270 {
        (height, width)
    } else {
        (width, height)
    }
}

/// `source` のフレームを `target` に変換したフレームの色空間を返す
///
/// RGB 系から YUV 系への変換は BT.601 の limited range の係数で行うため、行列係数を smpte170m、
/// full_range を false にする。色域と伝達特性は変換で変わらないため引き継ぐ。
/// YUV 系どうしの変換とスケーリングは色の値の意味を変えないため、色空間をそのまま引き継ぐ。
fn converted_color_space(
    source: VideoPixelFormat,
    target: VideoPixelFormat,
    color_space: Option<&VideoColorSpace>,
) -> Option<VideoColorSpace> {
    if source.is_rgb() && !target.is_rgb() {
        let color_space = color_space.cloned().unwrap_or_default();
        Some(VideoColorSpace {
            matrix: Some("smpte170m".to_owned()),
            full_range: Some(false),
            ..color_space
        })
    } else {
        color_space.cloned()
    }
}

// 根拠: 9.4.6 の「Parse Visible Rect」と「Verify Rect Offset Alignment」
/// `field` の矩形を検証して整数の矩形にする
///
/// `override_rect` を省略すると `default_rect` を返す。指定した矩形は `coded_rect` に収まらなければならない。
/// `field` はエラーメッセージに使う項目名 ("visible_rect" / "rect")。
fn parse_visible_rect(
    field: &str,
    override_rect: Option<DomRect>,
    default_rect: Rect,
    coded_rect: Rect,
    format: VideoPixelFormat,
) -> Result<Rect, Error> {
    let rect = match override_rect {
        None => default_rect,
        Some(rect) => parse_override_rect(field, rect, coded_rect, format)?,
    };
    for plane_index in 0..format.plane_count() {
        let sampling = frame_buffer::plane_sampling(format, plane_index);
        if !rect.x.is_multiple_of(sampling.horizontal) || !rect.y.is_multiple_of(sampling.vertical)
        {
            return Err(rect_offset_alignment_error(
                field,
                f64::from(rect.x),
                f64::from(rect.y),
                format,
            ));
        }
    }
    Ok(rect)
}

/// 指定された矩形を検証し、整数の矩形にする
///
/// `rect` は coded サイズの矩形 `coded_rect` に収まらなければならない。
fn parse_override_rect(
    field: &str,
    rect: DomRect,
    coded_rect: Rect,
    format: VideoPixelFormat,
) -> Result<Rect, Error> {
    let (coded_width, coded_height) = (coded_rect.width, coded_rect.height);
    let values = [rect.x, rect.y, rect.width, rect.height];
    if values
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::InvalidArgument(format!(
            "{field} values must be finite and non-negative, got {}",
            describe_rect(rect)
        )));
    }
    if rect.width == 0.0 || rect.height == 0.0 {
        return Err(Error::InvalidArgument(format!(
            "{field} width and height must be greater than 0, got {}",
            describe_rect(rect)
        )));
    }
    // 仕様のとおり値を切り詰めずに比べる。有限の値どうしの和が無限大になっても、coded サイズより
    // 大きいためエラーになる
    if rect.x + rect.width > f64::from(coded_width)
        || rect.y + rect.height > f64::from(coded_height)
    {
        return Err(Error::InvalidArgument(format!(
            "{field} {} exceeds coded size {coded_width}x{coded_height}",
            describe_rect(rect)
        )));
    }
    // 「Verify Rect Offset Alignment」は x / y が各プレーンの間引きの比率の倍数であることを求める。
    // どのフォーマットも先頭のプレーンの比率は 1 のため、x / y は整数でなければならない。
    // 9.7 の NOTE は DOMRectInit の小数を切り捨てるとし、Chromium も切り捨ててから位置揃えを確かめるが、
    // ここでは手順の文言どおり、切り捨てる前の値で確かめる
    if rect.x.fract() != 0.0 || rect.y.fract() != 0.0 {
        return Err(rect_offset_alignment_error(field, rect.x, rect.y, format));
    }
    // coded サイズ以下であることを確かめたので、切り捨てた値は u32 に収まる。
    // 仕様のコンストラクタは visible_rect の幅と高さを切り捨てて [[visible width]] / [[visible height]] にし、
    // copyTo() の rect も「Compute Layout and Allocation Size」で切り捨てて使う。そのため仕様どおりでも、
    // 切り捨てて 0 になる幅と高さからは、空の visible_rect と 0 の display サイズのフレームや、
    // 何も書き込まない copy_to ができてしまう。使い道のない状態を作らないよう、仕様と異なりエラーにする
    let truncate = |value: f64| value as u32;
    let parsed = Rect {
        x: truncate(rect.x),
        y: truncate(rect.y),
        width: truncate(rect.width),
        height: truncate(rect.height),
    };
    if parsed.width == 0 || parsed.height == 0 {
        return Err(Error::InvalidArgument(format!(
            "{field} width and height must be at least 1 after truncation, got {}",
            describe_rect(rect)
        )));
    }
    Ok(parsed)
}

/// エラーメッセージに使う矩形の表記 ("(x, y, width, height)") を返す
fn describe_rect(rect: DomRect) -> String {
    format!("({}, {}, {}, {})", rect.x, rect.y, rect.width, rect.height)
}

/// 矩形の位置が間引きの比率の倍数でないことを表すエラーを作る
fn rect_offset_alignment_error(field: &str, x: f64, y: f64, format: VideoPixelFormat) -> Error {
    Error::InvalidArgument(format!(
        "{field} offset ({x}, {y}) is not aligned to the subsampling of {}",
        format.name()
    ))
}

// 根拠: 9.4.6 の「Parse Rotation」
/// 回転角度を 0 / 90 / 180 / 270 に正規化する
///
/// 最も近い 90 の倍数 (ちょうど中間なら大きい方) にしてから 360 で割った余りにする。
fn parse_rotation(rotation: u32) -> u32 {
    // u32 の最大値に 45 を足しても桁あふれしないよう u64 で計算する
    let aligned = (u64::from(rotation) + 45) / 90 * 90;
    u32::try_from(aligned % 360).expect("value below 360 must fit in u32")
}

/// レイアウトの計算で u32 に収まることを確かめた値を u32 にする
fn to_u32(value: usize) -> u32 {
    u32::try_from(value).expect("layout value checked against u32::MAX must fit in u32")
}
