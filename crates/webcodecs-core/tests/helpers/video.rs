//! 映像のテストで共有するヘルパー

use webcodecs_core::types::{VideoColorSpace, VideoPixelFormat};

/// すべてのピクセルフォーマット
pub const ALL_FORMATS: [VideoPixelFormat; 8] = [
    VideoPixelFormat::I420,
    VideoPixelFormat::I422,
    VideoPixelFormat::I444,
    VideoPixelFormat::Nv12,
    VideoPixelFormat::Rgba,
    VideoPixelFormat::Bgra,
    VideoPixelFormat::Rgb,
    VideoPixelFormat::Bgr,
];

/// 位置ごとに値が変わる長さ `len` のデータを作る
///
/// 読む位置がずれると値が一致しなくなるように、周期 251 (素数) で値を並べる。
/// `seed` を変えると同じ長さでも別のデータになる。
pub fn pattern(len: usize, seed: usize) -> Vec<u8> {
    (0..len)
        .map(|index| ((index * 31 + seed) % 251) as u8)
        .collect()
}

/// 色域、伝達特性、行列係数がすべて bt709 で、limited range の色空間を返す
pub fn bt709_color_space() -> VideoColorSpace {
    VideoColorSpace {
        primaries: Some("bt709".to_owned()),
        transfer: Some("bt709".to_owned()),
        matrix: Some("bt709".to_owned()),
        full_range: Some(false),
    }
}
