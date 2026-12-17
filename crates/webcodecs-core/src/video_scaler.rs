//! エンコーダーに渡す I420 / NV12 のフレームを作るための切り出し、スケーリング、変換

// W3C WebCodecs (Editor's Draft, 19 November 2026) の 7.8 VideoEncoderConfig は、visible width /
// visible height が width / height と異なる VideoFrame をエンコーダーがスケーリングしなければならない
// (MUST) とする。仕様は今後の改訂で変わる可能性がある。
// そのためエンコーダーは、入力フレームの visible_rect の領域を切り出し、configure の解像度へ
// スケーリングし、I420 または NV12 に変換したものを符号化する。

use crate::error::Error;
use crate::frame_buffer::{Conversion, FrameBuffer};
use crate::video_frame::VideoFrame;

/// `frame` の visible_rect の領域を切り出し、幅 `width`、高さ `height` にスケーリングした I420 のフレームを返す
///
/// 切り出した領域の寸法が指定と同じ場合はスケーリングしない。スケーリングは I420 に変換してから行い、
/// 縮小は 1 回あたり縦横とも 2 分の 1 までに分けて、libyuv のバイリニア補間で行う。拡大は縮小が終わる回に
/// まとめて行う。ただし libyuv は縮小率によって次の処理に切り替える。
///
/// - 縦横ともちょうど 2 分の 1 の縮小は、2x2 の画素の平均で求める
/// - 縦横ともちょうど 4 分の 3 の縮小は、4 画素から 3 画素を固定の重みで求める専用の処理で行う
/// - 幅が 1 のプレーン (幅 1 の Y と、幅 2 以下のフレームの色差) は補間せず、中心を合わせた位置を
///   切り捨てた画素を選ぶ
///
/// RGB 系のフォーマットは BT.601 の limited range の係数で変換する。
///
/// 返すフレームは coded サイズと visible_rect が出力の寸法になり、display サイズは
/// [`VideoFrame::new`] の既定値と同じ規則で出力の寸法と rotation から求める。
/// ピクセルは回転も反転もしないため、timestamp / duration / rotation / flip は `frame` から引き継ぐ。
/// color_space も引き継ぐが、RGB 系から変換した場合は行列係数を smpte170m、full_range を false にする。
/// color_space を省略した RGB 系のフレームからは、この 2 つだけを指定した色空間を持つフレームになる。
///
/// 次の場合はエラーを返す。
///
/// - `frame` が close 済み ([`Error::InvalidState`])
/// - 幅か高さが 0 ([`Error::InvalidArgument`])
/// - 出力のプレーンの終端が u32 の最大値を超える ([`Error::InvalidArgument`])
/// - スケーリングが必要で、visible_rect の幅か高さが 32768 を超える ([`Error::NotSupported`])
/// - I422 / I444 で、visible_rect の色差プレーンの幅か高さが 32768 を超える ([`Error::NotSupported`])
/// - libyuv の処理が失敗した ([`Error::Libyuv`])
pub fn scale_to_i420(frame: &VideoFrame, width: u32, height: u32) -> Result<VideoFrame, Error> {
    frame.map_visible(|visible| scale_and_convert(visible, width, height, Conversion::ToI420))
}

/// `frame` の visible_rect の領域を切り出し、幅 `width`、高さ `height` にスケーリングした NV12 のフレームを返す
///
/// I420 にしてから NV12 に並べ替える。それ以外は [`scale_to_i420`] と同じで、エラーの条件も同じ。
pub fn scale_to_nv12(frame: &VideoFrame, width: u32, height: u32) -> Result<VideoFrame, Error> {
    frame.map_visible(|visible| scale_and_convert(visible, width, height, Conversion::ToNv12))
}

/// `visible` を幅 `width`、高さ `height` にスケーリングし、`conversion` で変換したバッファを返す
fn scale_and_convert(
    visible: FrameBuffer,
    width: u32,
    height: u32,
    conversion: Conversion,
) -> Result<FrameBuffer, Error> {
    // 寸法が同じならスケーリングを省く。補間による値の変化を避けて元の値をそのまま残し、
    // libyuv のスケーリングの入力の上限 (32768) も受けないようにするため。
    // visible の寸法は 1 以上なので、0 の寸法は scale_into_i420 が拒否する
    let resized = if visible.width() == width && visible.height() == height {
        visible
    } else {
        visible.scale_into_i420(width, height)?
    };
    resized.convert(conversion)
}
