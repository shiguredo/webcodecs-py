//! プレーンレイアウトの計算と、プレーンを詰めて並べたピクセルデータのバッファ
//! (libyuv によるフォーマット変換とスケーリングを含む)

// プレーンレイアウトの計算は W3C WebCodecs (Editor's Draft, 19 November 2026) の 9.4.6 の
// 「Compute Layout and Allocation Size」に、各プレーンの間引きの比率は 9.9 Pixel Format に従う。
// 仕様は今後の改訂で変わる可能性がある。
// フォーマット変換とスケーリングには libyuv を使う。

use std::fmt;

use shiguredo_libyuv::{
    AbgrImage, AbgrImageMut, ArgbImage, FilterMode, I420Image, I420ImageMut, I422Image, I444Image,
    ImageSize, Nv12Image, Nv12ImageMut, RawImage, RawImageMut, Rgb24Image,
};

use crate::error::Error;
use crate::types::{PlaneLayout, VideoPixelFormat};

/// libyuv のスケーリング関数が受け付ける入力の幅と高さの最大値
///
/// libyuv の I420Scale と ScalePlane は、これを超える幅か高さの入力を -1 を返して拒否する。
/// I422 / I444 から I420 への変換も色差プレーンを ScalePlane で縮小するため、色差プレーンの寸法に同じ上限がある。
const MAX_SCALE_SOURCE_SIZE: u32 = 32768;

/// プレーンの間引きの比率と 1 サンプルあたりのバイト数
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlaneSampling {
    /// 横方向の間引きの比率
    pub(crate) horizontal: u32,
    /// 縦方向の間引きの比率
    pub(crate) vertical: u32,
    /// 1 サンプル (NV12 の UV は U と V の組) あたりのバイト数
    sample_bytes: u32,
}

/// `format` の `plane_index` 番目のプレーンの間引きの比率と 1 サンプルあたりのバイト数を返す
///
/// `plane_index` はプレーン数より小さいことを呼び出し側で保証する。
pub(crate) fn plane_sampling(format: VideoPixelFormat, plane_index: usize) -> PlaneSampling {
    // 間引きの比率は W3C WebCodecs の 9.9 が各フォーマットに定める sub-sampling factor に従う
    let (horizontal, vertical, sample_bytes) = match (format, plane_index) {
        (
            VideoPixelFormat::I420
            | VideoPixelFormat::I422
            | VideoPixelFormat::I444
            | VideoPixelFormat::Nv12,
            0,
        ) => (1, 1, 1),
        (VideoPixelFormat::I420, _) => (2, 2, 1),
        (VideoPixelFormat::I422, _) => (2, 1, 1),
        (VideoPixelFormat::I444, _) => (1, 1, 1),
        // UV プレーンは 1 サンプルに U と V の 2 バイトを持つ
        (VideoPixelFormat::Nv12, _) => (2, 2, 2),
        (VideoPixelFormat::Rgba | VideoPixelFormat::Bgra, _) => (1, 1, 4),
        (VideoPixelFormat::Rgb | VideoPixelFormat::Bgr, _) => (1, 1, 3),
    };
    PlaneSampling {
        horizontal,
        vertical,
        sample_bytes,
    }
}

/// 整数の矩形
///
/// VideoFrame が検証した矩形か、[`Rect::full`] で作ったバッファ全体の矩形を表す。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rect {
    /// 左端の x 座標
    pub(crate) x: u32,
    /// 上端の y 座標
    pub(crate) y: u32,
    /// 幅
    pub(crate) width: u32,
    /// 高さ
    pub(crate) height: u32,
}

impl Rect {
    /// 原点から始まる幅 `width`、高さ `height` の矩形を返す
    pub(crate) fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}

/// 1 プレーン分の計算済みのレイアウト
///
/// W3C WebCodecs の computed plane layout に対応する。
/// `source_*` は元のプレーンのどこを読むかを、`destination_*` は書き込み先のどこに置くかを表す。
#[derive(Debug, Clone, Copy)]
pub(crate) struct ComputedPlaneLayout {
    /// 元のプレーンで矩形の上端にあたる行
    source_top: usize,
    /// 矩形に含まれる行数
    source_height: usize,
    /// 元のプレーンの行の先頭から矩形の左端までのバイト数
    source_left_bytes: usize,
    /// 矩形の 1 行分のバイト数
    source_width_bytes: usize,
    /// 書き込み先の先頭からプレーンの先頭までのバイト数
    pub(crate) destination_offset: usize,
    /// 書き込み先の 1 行あたりのバイト数
    pub(crate) destination_stride: usize,
}

impl ComputedPlaneLayout {
    /// 書き込み先でプレーンが終わる位置 (offset + stride × 行数)
    fn destination_end(self) -> usize {
        self.destination_offset + self.destination_stride * self.source_height
    }
}

/// 全プレーン分の計算済みのレイアウトと、必要なバッファの大きさ
///
/// W3C WebCodecs の combined buffer layout に対応する。
pub(crate) struct CombinedLayout {
    /// プレーンごとのレイアウト
    pub(crate) planes: Vec<ComputedPlaneLayout>,
    /// 書き込み先に必要なバイト数
    pub(crate) allocation_size: usize,
}

/// 矩形 `rect` を `format` で書き込むときのレイアウトと必要なバイト数を計算する
///
/// `layout` を省略すると、プレーンを順に隙間なく並べる。
/// 次の場合は [`Error::InvalidArgument`] を返す。
///
/// - `layout` の要素数がフォーマットのプレーン数と異なる
/// - `layout` の stride が矩形の 1 行分のバイト数より小さい
/// - プレーンの終端 (offset + stride × 行数) が u32 の最大値を超える
/// - プレーン同士が重なる
///
/// `rect` は、プレーンの大きさが u32 の最大値以下に収まるバッファの中にあることを呼び出し側で保証する。
pub(crate) fn compute_layout(
    rect: Rect,
    format: VideoPixelFormat,
    layout: Option<&[PlaneLayout]>,
) -> Result<CombinedLayout, Error> {
    let plane_count = format.plane_count();
    if let Some(layout) = layout
        && layout.len() != plane_count
    {
        return Err(Error::InvalidArgument(format!(
            "layout must have {plane_count} planes for {}, got {}",
            format.name(),
            layout.len()
        )));
    }

    let mut planes: Vec<ComputedPlaneLayout> = Vec::new();
    // 各プレーンの終端の最大値で、planeEnd と同じく u32 の最大値以下になる
    let mut allocation_size: u64 = 0;
    for plane_index in 0..plane_count {
        let sampling = plane_sampling(format, plane_index);
        // 仕様の手順どおり sourceTop / sourceHeight / sourceWidthBytes は切り上げ、sourceLeftBytes は切り捨てで求める。
        // 呼び出し側が矩形の x / y を間引きの比率の倍数に揃えるため、x / y の丸めの向きは結果に影響しない
        let source_top = rect.y.div_ceil(sampling.vertical);
        let source_height = u64::from(rect.height.div_ceil(sampling.vertical));
        let source_left_bytes =
            u64::from(rect.x / sampling.horizontal) * u64::from(sampling.sample_bytes);
        let source_width_bytes =
            u64::from(rect.width.div_ceil(sampling.horizontal)) * u64::from(sampling.sample_bytes);

        let (destination_offset, destination_stride) = match layout {
            Some(layout) => {
                let plane_layout = layout[plane_index];
                if u64::from(plane_layout.stride) < source_width_bytes {
                    return Err(Error::InvalidArgument(format!(
                        "layout stride of plane {plane_index} is too small: {} < {source_width_bytes}",
                        plane_layout.stride
                    )));
                }
                (
                    u64::from(plane_layout.offset),
                    u64::from(plane_layout.stride),
                )
            }
            None => (allocation_size, source_width_bytes),
        };

        // 仕様は planeSize (stride × 行数) と planeEnd (planeSize + offset) が unsigned long (u32) の
        // 最大値を超える場合をエラーにする。planeEnd は planeSize 以上なので planeEnd だけを確かめる。
        // layout を省略した場合の stride は矩形の 1 行分のバイト数で u32 を超え得るため、桁あふれを確かめて求める
        let max_end = u64::from(u32::MAX);
        let plane_end = destination_stride
            .checked_mul(source_height)
            .and_then(|plane_size| plane_size.checked_add(destination_offset))
            .filter(|&plane_end| plane_end <= max_end)
            .ok_or_else(|| {
                Error::InvalidArgument(format!(
                    "plane {plane_index} exceeds the maximum buffer size {max_end}: \
                     offset {destination_offset} + stride {destination_stride} * rows {source_height}"
                ))
            })?;

        // destination_* と source_height / source_width_bytes は planeEnd 以下なので u32 に収まる。
        // source_top / source_left_bytes は、rect が u32 に収まるバッファの中にあるという前提で u32 に収まる
        let plane = ComputedPlaneLayout {
            source_top: to_usize(u64::from(source_top)),
            source_height: to_usize(source_height),
            source_left_bytes: to_usize(source_left_bytes),
            source_width_bytes: to_usize(source_width_bytes),
            destination_offset: to_usize(destination_offset),
            destination_stride: to_usize(destination_stride),
        };
        allocation_size = allocation_size.max(plane_end);
        let plane_end = to_usize(plane_end);
        for (earlier_index, earlier) in planes.iter().enumerate() {
            if plane.destination_offset < earlier.destination_end()
                && earlier.destination_offset < plane_end
            {
                return Err(Error::InvalidArgument(format!(
                    "plane {plane_index} ({}..{plane_end}) overlaps plane {earlier_index} ({}..{})",
                    plane.destination_offset,
                    earlier.destination_offset,
                    earlier.destination_end()
                )));
            }
        }
        planes.push(plane);
    }

    Ok(CombinedLayout {
        planes,
        allocation_size: to_usize(allocation_size),
    })
}

/// u32 の範囲に収まることを確かめた値を usize に変換する
///
/// `source_top` と `source_left_bytes` は、`rect` が u32 の範囲に収まるバッファの中にあるという
/// `compute_layout` の前提によって u32 の範囲に収まる。
fn to_usize(value: u64) -> usize {
    usize::try_from(value).expect("value within u32 range must fit in usize")
}

/// 行単位のコピーで読む位置または書く位置
struct RowCursor {
    /// バッファの先頭から最初の行の先頭までのバイト数
    offset: usize,
    /// 1 行あたりのバイト数
    stride: usize,
}

/// `rows` 行分、1 行あたり `row_bytes` バイトを `source` から `destination` へコピーする
///
/// 呼び出し側は、両方のバッファが指定した範囲を含むことをレイアウトの計算で保証する。
fn copy_rows(
    source: &[u8],
    source_at: RowCursor,
    destination: &mut [u8],
    destination_at: RowCursor,
    row_bytes: usize,
    rows: usize,
) {
    for row in 0..rows {
        let source_start = source_at.offset + row * source_at.stride;
        let destination_start = destination_at.offset + row * destination_at.stride;
        destination[destination_start..destination_start + row_bytes]
            .copy_from_slice(&source[source_start..source_start + row_bytes]);
    }
}

/// フォーマット変換の変換先
#[derive(Debug, Clone, Copy)]
pub(crate) enum Conversion {
    /// I420 への変換
    ToI420,
    /// NV12 への変換
    ToNv12,
    /// RGBA への変換
    ToRgba,
    /// RGB への変換
    ToRgb,
}

impl Conversion {
    /// VideoFrame の copy_to で `source` から `target` へ変換するときの変換を返す
    ///
    /// 同じフォーマットどうしは変換しないので None を返す。変換は既存の Python の API と同じく、
    /// I420 から NV12 / RGBA / RGB と、NV12 / RGBA / BGRA / RGB から I420 の 7 通りに対応し、
    /// それ以外の組み合わせは [`Error::NotSupported`] を返す。
    pub(crate) fn find(
        source: VideoPixelFormat,
        target: VideoPixelFormat,
    ) -> Result<Option<Self>, Error> {
        match (source, target) {
            _ if source == target => Ok(None),
            (
                VideoPixelFormat::Nv12
                | VideoPixelFormat::Rgba
                | VideoPixelFormat::Bgra
                | VideoPixelFormat::Rgb,
                VideoPixelFormat::I420,
            ) => Ok(Some(Self::ToI420)),
            (VideoPixelFormat::I420, VideoPixelFormat::Nv12) => Ok(Some(Self::ToNv12)),
            (VideoPixelFormat::I420, VideoPixelFormat::Rgba) => Ok(Some(Self::ToRgba)),
            (VideoPixelFormat::I420, VideoPixelFormat::Rgb) => Ok(Some(Self::ToRgb)),
            _ => Err(Error::NotSupported(format!(
                "unsupported format conversion: {} to {}",
                source.name(),
                target.name()
            ))),
        }
    }
}

/// 詰めて並べたバッファの 1 プレーン分の配置
#[derive(Debug, Clone, Copy)]
struct PackedPlane {
    /// バッファの先頭からプレーンの先頭までのバイト数
    offset: usize,
    /// 1 行あたりのバイト数 (行の間に隙間はない)
    stride: usize,
    /// 行数
    rows: usize,
}

impl PackedPlane {
    /// プレーン全体のバイト数
    fn len(self) -> usize {
        self.stride * self.rows
    }
}

/// プレーンを順に隙間なく並べたピクセルデータ
#[derive(Clone)]
pub(crate) struct FrameBuffer {
    format: VideoPixelFormat,
    width: u32,
    height: u32,
    planes: Vec<PackedPlane>,
    data: Vec<u8>,
}

// ピクセルデータ全体を出力しないよう、データはバイト数だけを出力する
impl fmt::Debug for FrameBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameBuffer")
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("planes", &self.planes)
            .field("data_len", &self.data.len())
            .finish()
    }
}

impl FrameBuffer {
    /// すべて 0 で埋めたバッファを作る
    ///
    /// プレーンの終端が u32 の最大値を超える場合は [`Error::InvalidArgument`] を返す。
    fn zeroed(format: VideoPixelFormat, width: u32, height: u32) -> Result<Self, Error> {
        let layout = compute_layout(Rect::full(width, height), format, None)?;
        let planes = layout
            .planes
            .iter()
            .map(|plane| PackedPlane {
                offset: plane.destination_offset,
                stride: plane.destination_stride,
                rows: plane.source_height,
            })
            .collect();
        Ok(Self {
            format,
            width,
            height,
            planes,
            data: vec![0; layout.allocation_size],
        })
    }

    /// `source` を `source_layout` に従って読み、詰めて並べたバッファを作る
    ///
    /// `source_layout` は `Rect::full(width, height)` と `format` から計算したもので、その書き込み先の
    /// 配置 (`destination_*`) を `source` 上の各プレーンの位置として読む。仕様のコンストラクタも、同じ
    /// 「Compute Layout and Allocation Size」で data 上のプレーンの配置を求める。
    /// `source` が `source_layout.allocation_size` バイト以上あることを呼び出し側で保証する。
    pub(crate) fn from_layout(
        format: VideoPixelFormat,
        width: u32,
        height: u32,
        source: &[u8],
        source_layout: &CombinedLayout,
    ) -> Self {
        // 詰めて並べた各プレーンは source_layout の同じプレーン以下の大きさで、source_layout のプレーンは
        // 重ならずに u32 の範囲に収まるため、詰めて並べた全体も u32 の範囲に収まる
        let mut buffer = Self::zeroed(format, width, height)
            .expect("packed layout of a validated source layout must fit in u32");
        for (source_plane, plane) in source_layout.planes.iter().zip(&buffer.planes) {
            copy_rows(
                source,
                RowCursor {
                    offset: source_plane.destination_offset,
                    stride: source_plane.destination_stride,
                },
                &mut buffer.data,
                RowCursor {
                    offset: plane.offset,
                    stride: plane.stride,
                },
                plane.stride,
                plane.rows,
            );
        }
        buffer
    }

    /// ピクセルフォーマット
    pub(crate) fn format(&self) -> VideoPixelFormat {
        self.format
    }

    /// 幅
    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// 高さ
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// `plane_index` 番目のプレーンのデータとストライド
    ///
    /// `plane_index` はプレーン数より小さいことを呼び出し側で保証する。
    pub(crate) fn plane(&self, plane_index: usize) -> (&[u8], usize) {
        let plane = self.planes[plane_index];
        (
            &self.data[plane.offset..plane.offset + plane.len()],
            plane.stride,
        )
    }

    /// `plane_index` 番目のプレーンの書き込み可能なデータとストライド
    ///
    /// `plane_index` はプレーン数より小さいことを呼び出し側で保証する。
    pub(crate) fn plane_mut(&mut self, plane_index: usize) -> (&mut [u8], usize) {
        let plane = self.planes[plane_index];
        (
            &mut self.data[plane.offset..plane.offset + plane.len()],
            plane.stride,
        )
    }

    /// `plane_index` 番目のプレーンの行数と 1 行あたりのバイト数
    ///
    /// `plane_index` はプレーン数より小さいことを呼び出し側で保証する。
    pub(crate) fn plane_dimensions(&self, plane_index: usize) -> (usize, usize) {
        let plane = self.planes[plane_index];
        (plane.rows, plane.stride)
    }

    /// `layout` が示す矩形を読み、`layout` の書き込み先の配置で `destination` に書き込む
    ///
    /// `layout` はこのバッファの中の矩形とこのバッファのフォーマットから計算したもので、
    /// `destination` が `layout.allocation_size` バイト以上あることを呼び出し側で保証する。
    pub(crate) fn copy_rect_into(&self, layout: &CombinedLayout, destination: &mut [u8]) {
        for (source_plane, plane) in self.planes.iter().zip(&layout.planes) {
            copy_rows(
                &self.data,
                RowCursor {
                    offset: source_plane.offset
                        + plane.source_top * source_plane.stride
                        + plane.source_left_bytes,
                    stride: source_plane.stride,
                },
                destination,
                RowCursor {
                    offset: plane.destination_offset,
                    stride: plane.destination_stride,
                },
                plane.source_width_bytes,
                plane.source_height,
            );
        }
    }

    /// 矩形 `rect` を切り出した新しいバッファを返す
    ///
    /// `rect` はこのバッファの中にあることを呼び出し側で保証する。
    pub(crate) fn crop(&self, rect: Rect) -> Self {
        // 切り出したバッファの各プレーンはこのバッファのプレーン以下の大きさなので、u32 の範囲に収まる
        let layout = compute_layout(rect, self.format, None)
            .expect("layout of a rect inside a validated buffer must fit in u32");
        let mut cropped = Self::zeroed(self.format, rect.width, rect.height)
            .expect("packed layout of a rect inside a validated buffer must fit in u32");
        self.copy_rect_into(&layout, &mut cropped.data);
        cropped
    }

    /// `conversion` の変換先のフォーマットに変換したバッファを返す
    ///
    /// I420 以外から NV12 / RGBA / RGB へは、I420 に変換してから変換する。
    /// YUV と RGB の間の変換は、libyuv の既定の BT.601 の limited range の係数で行い、色空間は考慮しない。
    /// 変換先のプレーンの終端が u32 の最大値を超える場合は [`Error::InvalidArgument`]、
    /// libyuv の処理が失敗した場合は [`Error::Libyuv`] を返す。
    pub(crate) fn convert(self, conversion: Conversion) -> Result<Self, Error> {
        let i420 = self.into_i420()?;
        match conversion {
            Conversion::ToI420 => Ok(i420),
            Conversion::ToNv12 => {
                i420.write_from_i420(VideoPixelFormat::Nv12, |source, destination, size| {
                    shiguredo_libyuv::i420_to_nv12(source, &mut destination.nv12_mut(), size)
                })
            }
            Conversion::ToRgba => {
                i420.write_from_i420(VideoPixelFormat::Rgba, |source, destination, size| {
                    let (data, stride) = destination.plane_mut(0);
                    shiguredo_libyuv::i420_to_abgr(source, &mut AbgrImageMut { data, stride }, size)
                })
            }
            Conversion::ToRgb => {
                i420.write_from_i420(VideoPixelFormat::Rgb, |source, destination, size| {
                    let (data, stride) = destination.plane_mut(0);
                    shiguredo_libyuv::i420_to_raw(source, &mut RawImageMut { data, stride }, size)
                })
            }
        }
    }

    /// I420 に変換したバッファを返す
    ///
    /// すべてのピクセルフォーマットに対応し、I420 はそのまま返す。
    /// I422 / I444 の色差プレーンの幅か高さが 32768 を超える場合は [`Error::NotSupported`] を返す。
    fn into_i420(self) -> Result<Self, Error> {
        if matches!(self.format, VideoPixelFormat::I422 | VideoPixelFormat::I444) {
            self.check_chroma_scale_size()?;
        }
        // libyuv の 4 バイトの画素の名前は、リトルエンディアンの 32 ビット値として読んだときの
        // 上位からの並びを表すため、メモリ上の並びとは逆になる (libyuv の docs/formats.md)。
        // 3 バイトの画素の RGB24 はメモリ上で B, G, R、RAW は R, G, B の順に並ぶ。
        // そのためメモリ上で R, G, B, A の順の RGBA は ABGR、B, G, R, A の順の BGRA は ARGB、
        // R, G, B の順の RGB は RAW、B, G, R の順の BGR は RGB24 として扱う
        match self.format {
            VideoPixelFormat::I420 => Ok(self),
            VideoPixelFormat::I422 => self.write_i420(|source, i420, size| {
                shiguredo_libyuv::i422_to_i420(&source.i422(), i420, size)
            }),
            VideoPixelFormat::I444 => self.write_i420(|source, i420, size| {
                shiguredo_libyuv::i444_to_i420(&source.i444(), i420, size)
            }),
            VideoPixelFormat::Nv12 => self.write_i420(|source, i420, size| {
                shiguredo_libyuv::nv12_to_i420(&source.nv12(), i420, size)
            }),
            VideoPixelFormat::Rgba => self.write_i420(|source, i420, size| {
                let (data, stride) = source.plane(0);
                shiguredo_libyuv::abgr_to_i420(&AbgrImage { data, stride }, i420, size)
            }),
            VideoPixelFormat::Bgra => self.write_i420(|source, i420, size| {
                let (data, stride) = source.plane(0);
                shiguredo_libyuv::argb_to_i420(&ArgbImage { data, stride }, i420, size)
            }),
            VideoPixelFormat::Rgb => self.write_i420(|source, i420, size| {
                let (data, stride) = source.plane(0);
                shiguredo_libyuv::raw_to_i420(&RawImage { data, stride }, i420, size)
            }),
            VideoPixelFormat::Bgr => self.write_i420(|source, i420, size| {
                let (data, stride) = source.plane(0);
                shiguredo_libyuv::rgb24_to_i420(&Rgb24Image { data, stride }, i420, size)
            }),
        }
    }

    /// libyuv の I422 / I444 から I420 への変換が色差プレーンの縮小に使う ScalePlane が、
    /// このバッファの色差プレーンの寸法を受け付けることを確かめる
    ///
    /// 受け付けない場合は [`Error::NotSupported`] を返す。
    fn check_chroma_scale_size(&self) -> Result<(), Error> {
        let sampling = plane_sampling(self.format, 1);
        let chroma_width = self.width.div_ceil(sampling.horizontal);
        let chroma_height = self.height.div_ceil(sampling.vertical);
        if chroma_width > MAX_SCALE_SOURCE_SIZE || chroma_height > MAX_SCALE_SOURCE_SIZE {
            return Err(Error::NotSupported(format!(
                "{} chroma plane size exceeds {MAX_SCALE_SOURCE_SIZE}x{MAX_SCALE_SOURCE_SIZE}: \
                 {chroma_width}x{chroma_height}",
                self.format.name()
            )));
        }
        Ok(())
    }

    /// I420 に変換し、幅 `width`、高さ `height` にスケーリングしたバッファを返す
    ///
    /// 縮小は 1 回あたり縦横とも 2 分の 1 までに分けて、libyuv のバイリニア補間で行う。
    /// 拡大は縮小が終わる回にまとめて行う。各回の具体的な処理は libyuv が縮小率で選ぶ
    /// ([`crate::video_scaler::scale_to_i420`] を参照)。
    ///
    /// 次の場合はエラーを返す。
    ///
    /// - `width` か `height` が 0 ([`Error::InvalidArgument`])
    /// - このバッファの幅か高さが 32768 を超える ([`Error::NotSupported`])
    /// - 出力のプレーンの終端が u32 の最大値を超える ([`Error::InvalidArgument`])
    /// - libyuv の処理が失敗した ([`Error::Libyuv`])
    pub(crate) fn scale_into_i420(self, width: u32, height: u32) -> Result<Self, Error> {
        // 0 の寸法は縮小の回が終わらなくなるため、最初に拒否する
        if width == 0 || height == 0 {
            return Err(Error::InvalidArgument(format!(
                "scale target size must be greater than 0, got {width}x{height}"
            )));
        }
        if self.width > MAX_SCALE_SOURCE_SIZE || self.height > MAX_SCALE_SOURCE_SIZE {
            return Err(Error::NotSupported(format!(
                "scale source size exceeds {MAX_SCALE_SOURCE_SIZE}x{MAX_SCALE_SOURCE_SIZE}: {}x{}",
                self.width, self.height
            )));
        }
        // libyuv の 4 バイトの画素のバイリニア補間は、合計が 127 の重みを掛けて 128 で割るため値が小さくなり、
        // 一色の 255 は 253 になる。3 バイトの画素をスケーリングする RGBScale は shiguredo_libyuv が公開していない。
        // スケーリングした結果は I420 か NV12 にするため、どのフォーマットも先に I420 に変換してからスケーリングする
        let mut current = self.into_i420()?;
        // libyuv のボックスフィルター (FilterMode::Box) は、1 つの出力画素に集める入力画素の数の逆数を
        // 65536 倍して整数に切り捨てて使うため値が小さくなり、集める数が 65536 を超えると 0 になる。
        // さらに縦に 258 画素以上を集めると、行ごとの合計を持つ 16 ビットの値が桁あふれし得る。
        // バイリニア補間は 1 回の縮小が 2 分の 1 を超えると読み飛ばす画素が出るため、縮小を 1 回あたり
        // 2 分の 1 までに分ける。縦横ともちょうど 2 分の 1 の縮小は、libyuv が 2x2 の平均で求め、
        // 縦横ともちょうど 4 分の 3 の縮小は、4 画素から 3 画素を固定の重みで求める専用の処理で行う
        while current.width != width || current.height != height {
            let (step_width, step_height) =
                next_scale_step((current.width, current.height), (width, height));
            current = current.scale_i420_step(step_width, step_height)?;
        }
        Ok(current)
    }

    /// I420 のこのバッファを、幅 `width`、高さ `height` に libyuv の FilterMode::Bilinear で 1 回スケーリングしたバッファを返す
    fn scale_i420_step(&self, width: u32, height: u32) -> Result<Self, Error> {
        let mut destination = Self::zeroed(VideoPixelFormat::I420, width, height)?;
        let destination_size = destination.image_size();
        shiguredo_libyuv::i420_scale(
            &self.i420(),
            self.image_size(),
            &mut destination.i420_mut(),
            destination_size,
            FilterMode::Bilinear,
        )?;
        Ok(destination)
    }

    /// I420 のバッファを用意し、`write` でこのバッファの内容を書き込んで返す
    fn write_i420(
        &self,
        write: impl FnOnce(
            &Self,
            &mut I420ImageMut<'_>,
            ImageSize,
        ) -> Result<(), shiguredo_libyuv::Error>,
    ) -> Result<Self, Error> {
        let mut destination = Self::zeroed(VideoPixelFormat::I420, self.width, self.height)?;
        write(self, &mut destination.i420_mut(), self.image_size())?;
        Ok(destination)
    }

    /// `target` のバッファを用意し、I420 のこのバッファの内容を `write` で書き込んで返す
    ///
    /// `convert` が I420 に変換したバッファにだけ使う。
    fn write_from_i420(
        &self,
        target: VideoPixelFormat,
        write: impl FnOnce(&I420Image<'_>, &mut Self, ImageSize) -> Result<(), shiguredo_libyuv::Error>,
    ) -> Result<Self, Error> {
        let mut destination = Self::zeroed(target, self.width, self.height)?;
        write(&self.i420(), &mut destination, self.image_size())?;
        Ok(destination)
    }

    /// libyuv に渡す画像の寸法
    fn image_size(&self) -> ImageSize {
        ImageSize::new(self.width as usize, self.height as usize)
    }

    /// 3 プレーンのデータとストライドを返す
    fn three_planes(&self) -> [(&[u8], usize); 3] {
        [self.plane(0), self.plane(1), self.plane(2)]
    }

    /// 3 プレーンの書き込み可能なデータとストライドを返す
    ///
    /// プレーンは隙間なく順に並んでいるため、先頭から順に分割する。
    fn three_planes_mut(&mut self) -> [(&mut [u8], usize); 3] {
        let [first, second, third] = [self.planes[0], self.planes[1], self.planes[2]];
        let (y, rest) = self.data.split_at_mut(first.len());
        let (u, v) = rest.split_at_mut(second.len());
        [(y, first.stride), (u, second.stride), (v, third.stride)]
    }

    fn i420(&self) -> I420Image<'_> {
        let [(y, y_stride), (u, u_stride), (v, v_stride)] = self.three_planes();
        I420Image {
            y,
            y_stride,
            u,
            u_stride,
            v,
            v_stride,
        }
    }

    fn i420_mut(&mut self) -> I420ImageMut<'_> {
        let [(y, y_stride), (u, u_stride), (v, v_stride)] = self.three_planes_mut();
        I420ImageMut {
            y,
            y_stride,
            u,
            u_stride,
            v,
            v_stride,
        }
    }

    fn i422(&self) -> I422Image<'_> {
        let [(y, y_stride), (u, u_stride), (v, v_stride)] = self.three_planes();
        I422Image {
            y,
            y_stride,
            u,
            u_stride,
            v,
            v_stride,
        }
    }

    fn i444(&self) -> I444Image<'_> {
        let [(y, y_stride), (u, u_stride), (v, v_stride)] = self.three_planes();
        I444Image {
            y,
            y_stride,
            u,
            u_stride,
            v,
            v_stride,
        }
    }

    fn nv12(&self) -> Nv12Image<'_> {
        let (y, y_stride) = self.plane(0);
        let (uv, uv_stride) = self.plane(1);
        Nv12Image {
            y,
            y_stride,
            uv,
            uv_stride,
        }
    }

    fn nv12_mut(&mut self) -> Nv12ImageMut<'_> {
        let [first, second] = [self.planes[0], self.planes[1]];
        let (y, uv) = self.data.split_at_mut(first.len());
        Nv12ImageMut {
            y,
            y_stride: first.stride,
            uv,
            uv_stride: second.stride,
        }
    }
}

/// 縮小を 1 回あたり 2 分の 1 までに分けたときの、幅と高さが `current` の次の寸法を返す
///
/// 拡大する軸は、縮小する軸がすべて目標の寸法になる回まで今の寸法のまま据え置く。
/// 先に拡大すると、途中の寸法が libyuv の入力の上限 (32768) を超えて失敗したり、
/// 大きな途中のバッファを作ったりするため。縮小する軸が無い場合は 1 回で `target` にする。
fn next_scale_step(current: (u32, u32), target: (u32, u32)) -> (u32, u32) {
    // 縮小する軸は 2 分の 1 か目標の寸法の大きい方にし、拡大する軸と変えない軸は今の寸法のまま据え置く
    let shrink = |current: u32, target: u32| {
        if target < current {
            target.max(current.div_ceil(2))
        } else {
            current
        }
    };
    let step = (shrink(current.0, target.0), shrink(current.1, target.1));
    // 縮小する軸がすべて目標の寸法になる回で、拡大する軸もまとめて目標の寸法にする
    if step.0 <= target.0 && step.1 <= target.1 {
        target
    } else {
        step
    }
}

#[cfg(test)]
mod tests {
    use super::next_scale_step;

    // 縮小を 2 分の 1 ずつに分ける規則は、一色の画像では結果に現れず、公開 API からは観測しにくい。
    // そのため private な next_scale_step を、縦横それぞれ 1..=32 の元の寸法と目標の寸法の
    // すべての組み合わせで確かめる
    #[test]
    fn next_scale_step_halves_at_most_and_enlarges_last() {
        const MAX: u32 = 32;
        for source in (1..=MAX).flat_map(|width| (1..=MAX).map(move |height| (width, height))) {
            for target in (1..=MAX).flat_map(|width| (1..=MAX).map(move |height| (width, height))) {
                let mut current = source;
                // 32 から 1 までの縮小は 2 分の 1 ずつで 5 回かかる。拡大は縮小が終わる回にまとめて行うため、
                // どの組み合わせも 5 回以内で終わる
                for _ in 0..5 {
                    if current == target {
                        break;
                    }
                    let step = next_scale_step(current, target);
                    let shrinking = |current: u32, target: u32| target < current;
                    let still_shrinking = (shrinking(current.0, target.0) && step.0 != target.0)
                        || (shrinking(current.1, target.1) && step.1 != target.1);
                    for (axis, current, step, target) in [
                        ("幅", current.0, step.0, target.0),
                        ("高さ", current.1, step.1, target.1),
                    ] {
                        let case =
                            format!("{source:?} から {target:?} の途中の {current} の {axis}");
                        if step < current {
                            // 縮小は 1 回あたり 2 分の 1 までで、目標の寸法を下回らない
                            assert!(
                                step * 2 >= current,
                                "{case}: {step} は 2 分の 1 を超える縮小"
                            );
                            assert!(step >= target, "{case}: {step} は目標の寸法を下回る");
                        } else if step > current {
                            // 拡大は目標の寸法へ 1 回で行い、縮小する軸がすべて目標の寸法になる回まで待つ
                            assert_eq!(step, target, "{case}: 拡大は目標の寸法へ 1 回で行う");
                            assert!(!still_shrinking, "{case}: 縮小が終わる前に拡大した");
                        }
                    }
                    current = step;
                }
                assert_eq!(
                    current, target,
                    "{source:?} から {target:?} に 5 回以内で届くこと"
                );
            }
        }
    }
}
