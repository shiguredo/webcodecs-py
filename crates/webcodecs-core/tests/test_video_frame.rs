//! video_frame の単体テスト
//!
//! PBT で扱いにくい、具体的な寸法での期待値、エラーの経路、仕様由来の振る舞いを検証する。
//! 矩形の切り出し、layout の読み書き、rotation の正規化は pbt/tests/prop_video_frame.rs で検証する。

#[path = "helpers/video.rs"]
mod helpers;

use helpers::{ALL_FORMATS, bt709_color_space, pattern};
use webcodecs_core::error::Error;
use webcodecs_core::types::{DomRect, PlaneLayout, VideoPixelFormat};
use webcodecs_core::video_frame::{VideoFrame, VideoFrameBufferInit, VideoFrameCopyToOptions};

/// ピクセルフォーマットと、期待する各プレーンの (offset, stride) と必要なバイト数の組
type LayoutCase = (VideoPixelFormat, &'static [(u32, u32)], usize);

/// `plane` から `top` 行目、行頭から `left_bytes` バイト目を左上とする矩形を取り出す
fn extract(
    plane: &[u8],
    stride: usize,
    top: usize,
    left_bytes: usize,
    rows: usize,
    row_bytes: usize,
) -> Vec<u8> {
    (0..rows)
        .flat_map(|row| {
            let start = (top + row) * stride + left_bytes;
            plane[start..start + row_bytes].iter().copied()
        })
        .collect()
}

/// 既定の設定で VideoFrame を作る
fn new_frame(format: VideoPixelFormat, width: u32, height: u32, data: &[u8]) -> VideoFrame {
    VideoFrame::new(data, VideoFrameBufferInit::new(format, width, height, 0))
        .expect("VideoFrame の作成に成功すること")
}

/// copy_to して書き込んだデータと配置を返す
fn copy(frame: &VideoFrame, options: &VideoFrameCopyToOptions) -> (Vec<u8>, Vec<PlaneLayout>) {
    let size = frame
        .allocation_size(options)
        .expect("allocation_size が成功すること");
    let mut destination = vec![0; size];
    let layouts = frame
        .copy_to(&mut destination, options)
        .expect("copy_to が成功すること");
    (destination, layouts)
}

/// 配置を (offset, stride) の組にする
fn layout_pairs(layouts: &[PlaneLayout]) -> Vec<(u32, u32)> {
    layouts
        .iter()
        .map(|layout| (layout.offset, layout.stride))
        .collect()
}

/// 矩形を作る
fn rect(x: f64, y: f64, width: f64, height: f64) -> DomRect {
    DomRect {
        x,
        y,
        width,
        height,
    }
}

/// 64x64 の I420 で、各プレーンの行に 16 バイトの余りを持たせた layout (Y の stride 80、U / V の stride 48)
fn padded_i420_layout() -> Vec<PlaneLayout> {
    vec![
        PlaneLayout {
            offset: 0,
            stride: 80,
        },
        PlaneLayout {
            offset: 80 * 64,
            stride: 48,
        },
        PlaneLayout {
            offset: 80 * 64 + 48 * 32,
            stride: 48,
        },
    ]
}

/// [`padded_i420_layout`] の終端 (V の offset + stride × 32 行)
///
/// 詰めて並べた 64x64 の I420 の 6144 バイトより大きい。
const PADDED_I420_SIZE: usize = 80 * 64 + 48 * 32 * 2;

/// 64x64 の I420 のプレーンを重ならないように `count` 個並べた layout
fn i420_layout_with_planes(count: u32) -> Vec<PlaneLayout> {
    (0..count)
        .map(|index| PlaneLayout {
            offset: index * 4096,
            stride: 64,
        })
        .collect()
}

/// 4x4 のフレームの各プレーンを詰めて並べたときのバイト数
///
/// W3C WebCodecs の 9.9 節「Pixel Format」の各プレーンの寸法から求める。
fn packed_size_4x4(format: VideoPixelFormat) -> usize {
    match format {
        VideoPixelFormat::I420 | VideoPixelFormat::Nv12 => 16 + 4 + 4,
        VideoPixelFormat::I422 => 16 + 8 + 8,
        VideoPixelFormat::I444 => 16 * 3,
        VideoPixelFormat::Rgba | VideoPixelFormat::Bgra => 16 * 4,
        VideoPixelFormat::Rgb | VideoPixelFormat::Bgr => 16 * 3,
    }
}

/// エラーが InvalidArgument であることを確かめ、メッセージを返す
fn assert_invalid_argument<T: std::fmt::Debug>(result: Result<T, Error>, case: &str) -> String {
    match result {
        Err(Error::InvalidArgument(message)) => message,
        other => panic!("{case}: InvalidArgument を期待したが {other:?} だった"),
    }
}

#[test]
fn plane_layout_for_each_pixel_format() {
    // 640x480 のフレームを options なしで copy_to したときの配置と、必要なバイト数を確かめる
    // 期待値は W3C WebCodecs の 9.9 節「Pixel Format」の各プレーンの寸法から求める
    let cases: [LayoutCase; 8] = [
        (
            VideoPixelFormat::I420,
            &[(0, 640), (307_200, 320), (384_000, 320)],
            460_800,
        ),
        (
            VideoPixelFormat::I422,
            &[(0, 640), (307_200, 320), (460_800, 320)],
            614_400,
        ),
        (
            VideoPixelFormat::I444,
            &[(0, 640), (307_200, 640), (614_400, 640)],
            921_600,
        ),
        (VideoPixelFormat::Nv12, &[(0, 640), (307_200, 640)], 460_800),
        (VideoPixelFormat::Rgba, &[(0, 2560)], 1_228_800),
        (VideoPixelFormat::Bgra, &[(0, 2560)], 1_228_800),
        (VideoPixelFormat::Rgb, &[(0, 1920)], 921_600),
        (VideoPixelFormat::Bgr, &[(0, 1920)], 921_600),
    ];
    for (format, expected_layouts, expected_size) in cases {
        let data = pattern(expected_size, 7);
        let frame = new_frame(format, 640, 480, &data);
        let (copied, layouts) = copy(&frame, &VideoFrameCopyToOptions::default());
        assert_eq!(
            layout_pairs(&layouts),
            expected_layouts,
            "{format:?} の配置が仕様どおりであること"
        );
        assert_eq!(
            copied.len(),
            expected_size,
            "{format:?} の必要なバイト数が仕様どおりであること"
        );
        // 隙間なく並べたデータ全体を渡したので、そのままの内容が書き込まれる
        assert_eq!(
            copied, data,
            "{format:?} のデータ全体がそのまま書き込まれること"
        );
        // plane / plane_dimensions も同じ配置を指すこと
        for (plane_index, &(offset, stride)) in expected_layouts.iter().enumerate() {
            let (rows, row_bytes) = frame
                .plane_dimensions(plane_index)
                .expect("plane_dimensions が成功すること");
            assert_eq!(row_bytes, stride as usize, "{format:?} の行のバイト数");
            let plane = frame.plane(plane_index).expect("plane が成功すること");
            let offset = offset as usize;
            assert_eq!(
                plane,
                &data[offset..offset + rows * row_bytes],
                "{format:?} の {plane_index} 番目のプレーンの内容"
            );
        }
    }
}

#[test]
fn odd_resolution_rounds_up_chroma_size() {
    // 奇数の寸法では、色差プレーンの幅と高さを切り上げで求める
    // 641x480 の I420 は、色差が 321x240 になり全体は 461760 バイトになる
    // C++ 実装の式 (width × height + 2 × (width × height / 4)) で求めると 461520 バイトになり、
    // 色差の幅を切り捨てるとストライドは 320 になってしまう
    let frame = new_frame(VideoPixelFormat::I420, 641, 480, &pattern(461_760, 1));
    let (_, layouts) = copy(&frame, &VideoFrameCopyToOptions::default());
    assert_eq!(
        layout_pairs(&layouts),
        [(0, 641), (307_680, 321), (384_720, 321)]
    );

    // C++ 実装の式で求めたバイト数のデータは足りない
    assert_invalid_argument(
        VideoFrame::new(
            &pattern(461_520, 1),
            VideoFrameBufferInit::new(VideoPixelFormat::I420, 641, 480, 0),
        ),
        "C++ 実装の式で求めたバイト数のデータ",
    );

    // 641x481 の NV12 は UV が 241 行で、1 行は 321 組の U と V の 642 バイトになる
    let frame = new_frame(VideoPixelFormat::Nv12, 641, 481, &pattern(463_043, 2));
    let (_, layouts) = copy(&frame, &VideoFrameCopyToOptions::default());
    assert_eq!(layout_pairs(&layouts), [(0, 641), (308_321, 642)]);

    // 641x481 の I422 は色差が 321x481 になる
    let frame = new_frame(VideoPixelFormat::I422, 641, 481, &pattern(617_123, 3));
    let (_, layouts) = copy(&frame, &VideoFrameCopyToOptions::default());
    assert_eq!(
        layout_pairs(&layouts),
        [(0, 641), (308_321, 321), (462_722, 321)]
    );
}

#[test]
fn visible_rect_does_not_shift_plane_offsets() {
    // visible_rect を指定しても、データは coded サイズで並んでいるものとして読む
    // coded 1920x1080 の I420 では U は 2073600 バイト目から始まる
    // visible_rect の寸法 (1280x720) で求めると 921600 バイト目になり、Y を読んでしまう
    let data = pattern(1920 * 1080 * 3 / 2, 5);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 1920, 1080, 0);
    init.visible_rect = Some(rect(320.0, 180.0, 1280.0, 720.0));
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");

    assert_eq!(
        frame.plane(1).expect("plane が成功すること"),
        &data[2_073_600..2_073_600 + 960 * 540],
        "U プレーンは coded サイズの Y の直後から始まること"
    );
    assert_eq!(
        frame.plane(2).expect("plane が成功すること"),
        &data[2_592_000..],
        "V プレーンは coded サイズの U の直後から始まること"
    );
    assert_eq!(frame.visible_rect(), rect(320.0, 180.0, 1280.0, 720.0));
    // display サイズを省略すると visible_rect の寸法になる
    assert_eq!((frame.display_width(), frame.display_height()), (1280, 720));
}

#[test]
fn copy_to_with_format_without_rect_targets_visible_rect() {
    // format を指定して rect を省略した場合も visible_rect の領域だけを変換する
    // visible_rect の内側を白、外側を黒にした I420 を RGBA に変換し、黒が混ざらないことを確かめる
    let (width, height) = (64usize, 32usize);
    let mut data = vec![16u8; width * height];
    for row in 8..24 {
        data[row * width + 16..row * width + 48].fill(235);
    }
    // 色差は全体を無彩色にする
    data.extend(vec![128u8; (width / 2) * (height / 2) * 2]);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 64, 32, 0);
    init.visible_rect = Some(rect(16.0, 8.0, 32.0, 16.0));
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");

    let options = VideoFrameCopyToOptions {
        format: Some(VideoPixelFormat::Rgba),
        ..Default::default()
    };
    let (copied, layouts) = copy(&frame, &options);
    assert_eq!(layout_pairs(&layouts), [(0, 128)]);
    assert_eq!(copied.len(), 32 * 16 * 4);
    assert!(
        copied
            .chunks_exact(4)
            .all(|pixel| pixel == [255, 255, 255, 255]),
        "visible_rect の内側の白だけが書き込まれること"
    );
}

#[test]
fn copy_to_with_format_applies_rect_and_layout() {
    // format を指定した copy_to でも rect と layout を適用する
    // 左半分を赤、右半分を白にした RGBA の右半分を、行の余りのある I420 に書き込む
    let (width, height) = (32usize, 16usize);
    let mut data = Vec::new();
    for _ in 0..height {
        for column in 0..width {
            if column < 16 {
                data.extend([255, 0, 0, 255]);
            } else {
                data.extend([255, 255, 255, 255]);
            }
        }
    }
    let frame = new_frame(VideoPixelFormat::Rgba, 32, 16, &data);
    let layout = vec![
        PlaneLayout {
            offset: 0,
            stride: 20,
        },
        PlaneLayout {
            offset: 320,
            stride: 10,
        },
        PlaneLayout {
            offset: 400,
            stride: 10,
        },
    ];
    let options = VideoFrameCopyToOptions {
        rect: Some(rect(16.0, 0.0, 16.0, 16.0)),
        layout: Some(layout.clone()),
        format: Some(VideoPixelFormat::I420),
    };
    let size = frame
        .allocation_size(&options)
        .expect("allocation_size が成功すること");
    // 16x16 の I420 は Y が 16 行、U / V が 8 行なので、最も後ろにある V の終端 400 + 10 × 8 = 480 が必要な大きさになる
    assert_eq!(size, 480);
    let mut destination = vec![0xEE; size];
    let layouts = frame
        .copy_to(&mut destination, &options)
        .expect("copy_to が成功すること");
    assert_eq!(layouts, layout);

    // rect の白だけを変換するので、Y は白 (235)、U と V は無彩色 (128) になる
    let y = extract(&destination, 20, 0, 0, 16, 16);
    let u = extract(&destination[320..], 10, 0, 0, 8, 8);
    let v = extract(&destination[400..], 10, 0, 0, 8, 8);
    assert!(y.iter().all(|&value| value == 235), "Y が白であること");
    assert!(u.iter().all(|&value| value == 128), "U が無彩色であること");
    assert!(v.iter().all(|&value| value == 128), "V が無彩色であること");
    // layout の行の余りは書き換えない
    assert!(destination[16..20].iter().all(|&byte| byte == 0xEE));
}

#[test]
fn rgb_uses_memory_byte_order() {
    // RGBA / BGRA / RGB は、メモリ上でそれぞれ R, G, B, A / B, G, R, A / R, G, B の順として扱う。
    // R, G, B, A がすべて異なる値の色 (R 200、G 100、B 50、A 255) を使い、どのバイトを取り違えても
    // 結果が変わるようにする。純赤のように R と A が同じ値の色は、R, G, B, A を A, B, G, R と取り違えても
    // 同じ値になり、取り違えを検出できない。
    // 期待値は libyuv の BT.601 の limited range の 8 ビットの係数の式から求めた値:
    // Y = (66R + 129G + 25B + 0x1080) >> 8 = 123、U = (112B - 74G - 38R + 0x8000) >> 8 = 91、
    // V = (112R - 94G - 18B + 0x8000) >> 8 = 175
    // BGR から I420 への変換は copy_to の対応範囲に含まれないため、test_video_scaler で確かめる
    let cases: [(VideoPixelFormat, &[u8]); 3] = [
        (VideoPixelFormat::Rgba, &[200, 100, 50, 255]),
        (VideoPixelFormat::Bgra, &[50, 100, 200, 255]),
        (VideoPixelFormat::Rgb, &[200, 100, 50]),
    ];
    let options = VideoFrameCopyToOptions {
        format: Some(VideoPixelFormat::I420),
        ..Default::default()
    };
    for (format, pixel) in cases {
        let data: Vec<u8> = pixel
            .iter()
            .copied()
            .cycle()
            .take(pixel.len() * 16)
            .collect();
        let frame = new_frame(format, 4, 4, &data);
        let (copied, _) = copy(&frame, &options);
        assert_eq!(copied[..16], [123; 16], "{format:?} の Y");
        assert_eq!(copied[16..20], [91; 4], "{format:?} の U");
        assert_eq!(copied[20..], [175; 4], "{format:?} の V");
    }

    // 同じ色の I420 を RGB / RGBA に変換すると、メモリ上で R, G, B (, A) の順になる。
    // YUV から RGB への変換は丸めを含むため、元の色との差は 2 までを許す。A は常に 255 になる
    let mut data = vec![123u8; 16];
    data.extend([91u8; 4]);
    data.extend([175u8; 4]);
    let frame = new_frame(VideoPixelFormat::I420, 4, 4, &data);
    let (rgb, _) = copy(
        &frame,
        &VideoFrameCopyToOptions {
            format: Some(VideoPixelFormat::Rgb),
            ..Default::default()
        },
    );
    let (rgba, _) = copy(
        &frame,
        &VideoFrameCopyToOptions {
            format: Some(VideoPixelFormat::Rgba),
            ..Default::default()
        },
    );
    let near = |actual: &[u8], expected: [u8; 3]| {
        actual
            .iter()
            .zip(expected)
            .all(|(&actual, expected)| actual.abs_diff(expected) <= 2)
    };
    for (rgb_pixel, rgba_pixel) in rgb.chunks_exact(3).zip(rgba.chunks_exact(4)) {
        assert!(near(rgb_pixel, [200, 100, 50]), "RGB の画素: {rgb_pixel:?}");
        assert!(
            near(&rgba_pixel[..3], [200, 100, 50]),
            "RGBA の画素: {rgba_pixel:?}"
        );
        assert_eq!(rgba_pixel[3], 255, "RGBA の A: {rgba_pixel:?}");
    }
}

#[test]
fn copy_to_with_format_conversion_layouts() {
    // 変換後のフォーマットの配置で書き込む。期待値は 9.9 Pixel Format の各プレーンの寸法から求める。
    // 変換先が I420 の配置は plane_layout_for_each_pixel_format の I420 と同じなので、I420 から変換する 3 通りを確かめる
    let data = pattern(320 * 240 * 3 / 2, 19);
    let frame = new_frame(VideoPixelFormat::I420, 320, 240, &data);
    let cases: [LayoutCase; 3] = [
        (VideoPixelFormat::Nv12, &[(0, 320), (76_800, 320)], 115_200),
        (VideoPixelFormat::Rgba, &[(0, 1280)], 307_200),
        (VideoPixelFormat::Rgb, &[(0, 960)], 230_400),
    ];
    for (format, expected_layouts, expected_size) in cases {
        let (copied, layouts) = copy(
            &frame,
            &VideoFrameCopyToOptions {
                format: Some(format),
                ..Default::default()
            },
        );
        assert_eq!(layout_pairs(&layouts), expected_layouts, "{format:?}");
        assert_eq!(copied.len(), expected_size, "{format:?}");
    }
}

#[test]
fn unsupported_conversion_is_error() {
    // 変換は既存の Python の API と同じく、I420 から NV12 / RGBA / RGB と、NV12 / RGBA / BGRA / RGB から I420 の
    // 7 通りに対応する。同じフォーマットの指定は変換せずに受け付ける。
    // 8 x 8 のすべての組み合わせで、それ以外は allocation_size と copy_to の両方が NotSupported になることを確かめる
    use VideoPixelFormat::{Bgra, I420, Nv12, Rgb, Rgba};
    let supported = |source: VideoPixelFormat, target: VideoPixelFormat| {
        source == target
            || matches!(
                (source, target),
                (Nv12 | Rgba | Bgra | Rgb, I420) | (I420, Nv12 | Rgba | Rgb)
            )
    };
    for source in ALL_FORMATS {
        let frame = new_frame(source, 4, 4, &pattern(packed_size_4x4(source), 0));
        for target in ALL_FORMATS {
            let options = VideoFrameCopyToOptions {
                format: Some(target),
                ..Default::default()
            };
            let case = format!("{source:?} から {target:?}");
            if supported(source, target) {
                let size = frame.allocation_size(&options).unwrap_or_else(|error| {
                    panic!("{case}: allocation_size が {error:?} になった")
                });
                let mut destination = vec![0; size];
                frame
                    .copy_to(&mut destination, &options)
                    .unwrap_or_else(|error| panic!("{case}: copy_to が {error:?} になった"));
            } else {
                assert!(
                    matches!(frame.allocation_size(&options), Err(Error::NotSupported(_))),
                    "{case}: allocation_size が NotSupported になること"
                );
                // 4x4 のどのフォーマットも収まる大きさの書き込み先でも、変換の組み合わせでエラーになる
                let mut destination = vec![0; 4 * 4 * 4];
                assert!(
                    matches!(
                        frame.copy_to(&mut destination, &options),
                        Err(Error::NotSupported(_))
                    ),
                    "{case}: copy_to が NotSupported になること"
                );
            }
        }
    }
}

#[test]
fn copy_to_with_format_aligns_rect_to_source_format() {
    // 9.4.6 の「Parse VideoFrameCopyToOptions」の手順 4 は、rect の位置揃えを変換先ではなく
    // フレームのフォーマット ([[format]]) で確かめる。
    // I420 は色差が縦横とも 2 分の 1 のため、RGBA へ変換する場合も x が奇数の rect はエラーになる
    let frame = new_frame(VideoPixelFormat::I420, 64, 64, &pattern(64 * 64 * 3 / 2, 0));
    let options = VideoFrameCopyToOptions {
        rect: Some(rect(1.0, 0.0, 32.0, 32.0)),
        format: Some(VideoPixelFormat::Rgba),
        ..Default::default()
    };
    let message = assert_invalid_argument(frame.allocation_size(&options), "I420 の奇数の x");
    assert_eq!(
        message,
        "rect offset (1, 0) is not aligned to the subsampling of I420"
    );

    // RGBA は間引きがないため、I420 へ変換する場合も奇数の位置と寸法の rect を受け付ける。
    // 31x31 の I420 は Y が 961 バイト、U と V が 16x16 で 256 バイトずつ
    let frame = new_frame(VideoPixelFormat::Rgba, 64, 64, &pattern(64 * 64 * 4, 0));
    let options = VideoFrameCopyToOptions {
        rect: Some(rect(1.0, 1.0, 31.0, 31.0)),
        format: Some(VideoPixelFormat::I420),
        ..Default::default()
    };
    assert_eq!(
        frame
            .allocation_size(&options)
            .expect("RGBA の奇数の rect を I420 に変換できること"),
        31 * 31 + 16 * 16 * 2
    );
}

#[test]
fn rect_offset_alignment_uses_each_axis_subsampling() {
    // 9.4.6 の「Verify Rect Offset Alignment」は、プレーンごとに x を横の間引き (sampleWidth)、
    // y を縦の間引き (sampleHeight) の倍数か確かめる。
    // I422 は色差を横だけ 2 分の 1 にするため、奇数の x はエラーになり、奇数の y は受け付ける
    let data = pattern(64 * 64 * 2, 0);
    let init_with_visible_rect = |x: f64, y: f64| {
        let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I422, 64, 64, 0);
        init.visible_rect = Some(rect(x, y, 32.0, 32.0));
        init
    };
    let message = assert_invalid_argument(
        VideoFrame::new(&data, init_with_visible_rect(1.0, 0.0)),
        "I422 の visible_rect の奇数の x",
    );
    assert_eq!(
        message,
        "visible_rect offset (1, 0) is not aligned to the subsampling of I422"
    );
    VideoFrame::new(&data, init_with_visible_rect(0.0, 1.0))
        .expect("I422 の visible_rect の奇数の y を受け付けること");

    // copy_to の rect も同じ規則で確かめる
    let frame = new_frame(VideoPixelFormat::I422, 64, 64, &data);
    let options_with_rect = |x: f64, y: f64| VideoFrameCopyToOptions {
        rect: Some(rect(x, y, 32.0, 32.0)),
        ..Default::default()
    };
    let message = assert_invalid_argument(
        frame.allocation_size(&options_with_rect(1.0, 0.0)),
        "I422 の rect の奇数の x",
    );
    assert_eq!(
        message,
        "rect offset (1, 0) is not aligned to the subsampling of I422"
    );
    // 32x32 の I422 は Y が 32x32 で 1024 バイト、U と V が 16x32 で 512 バイトずつ
    assert_eq!(
        frame
            .allocation_size(&options_with_rect(0.0, 1.0))
            .expect("I422 の rect の奇数の y を受け付けること"),
        32 * 32 + 16 * 32 * 2
    );
}

#[test]
fn new_rejects_invalid_init() {
    // VideoFrameBufferInit の検査で失敗する組み合わせはすべて InvalidArgument になる
    let data = pattern(64 * 64 * 3 / 2, 0);
    let base = VideoFrameBufferInit::new(VideoPixelFormat::I420, 64, 64, 0);
    let with = |change: &dyn Fn(&mut VideoFrameBufferInit)| {
        let mut init = base.clone();
        change(&mut init);
        init
    };
    let cases: Vec<(&str, VideoFrameBufferInit)> = vec![
        ("coded_width が 0", with(&|init| init.coded_width = 0)),
        ("coded_height が 0", with(&|init| init.coded_height = 0)),
        (
            "display_width だけを指定",
            with(&|init| init.display_width = Some(64)),
        ),
        (
            "display_height だけを指定",
            with(&|init| init.display_height = Some(64)),
        ),
        (
            "display_width が 0",
            with(&|init| {
                init.display_width = Some(0);
                init.display_height = Some(64);
            }),
        ),
        (
            "display_height が 0",
            with(&|init| {
                init.display_width = Some(64);
                init.display_height = Some(0);
            }),
        ),
        (
            "visible_rect が負",
            with(&|init| init.visible_rect = Some(rect(-2.0, 0.0, 32.0, 32.0))),
        ),
        (
            // 負の値の検査の境界。-0.5 は後の小数部の検査でも拒否されるため、整数の -1 で確かめる
            "visible_rect の y が -1",
            with(&|init| init.visible_rect = Some(rect(0.0, -1.0, 32.0, 32.0))),
        ),
        (
            "visible_rect が NaN",
            with(&|init| init.visible_rect = Some(rect(0.0, 0.0, f64::NAN, 32.0))),
        ),
        (
            "visible_rect が正の無限大",
            with(&|init| init.visible_rect = Some(rect(0.0, 0.0, 32.0, f64::INFINITY))),
        ),
        (
            "visible_rect の幅が 0",
            with(&|init| init.visible_rect = Some(rect(0.0, 0.0, 0.0, 32.0))),
        ),
        (
            "visible_rect が coded サイズからはみ出す",
            with(&|init| init.visible_rect = Some(rect(34.0, 0.0, 32.0, 32.0))),
        ),
        (
            "visible_rect の x が色差の間引きの比率の倍数でない",
            with(&|init| init.visible_rect = Some(rect(1.0, 0.0, 32.0, 32.0))),
        ),
        (
            "visible_rect の y が色差の間引きの比率の倍数でない",
            with(&|init| init.visible_rect = Some(rect(0.0, 3.0, 32.0, 32.0))),
        ),
        (
            "layout のプレーン数がフォーマットと異なる",
            with(&|init| {
                init.layout = Some(vec![PlaneLayout {
                    offset: 0,
                    stride: 64,
                }])
            }),
        ),
        (
            "layout の stride が 1 行分に足りない",
            with(&|init| {
                init.layout = Some(vec![
                    PlaneLayout {
                        offset: 0,
                        stride: 63,
                    },
                    PlaneLayout {
                        offset: 4096,
                        stride: 32,
                    },
                    PlaneLayout {
                        offset: 5120,
                        stride: 32,
                    },
                ])
            }),
        ),
        (
            "layout のプレーン同士が重なる",
            with(&|init| {
                init.layout = Some(vec![
                    PlaneLayout {
                        offset: 0,
                        stride: 64,
                    },
                    PlaneLayout {
                        offset: 4000,
                        stride: 32,
                    },
                    PlaneLayout {
                        offset: 5120,
                        stride: 32,
                    },
                ])
            }),
        ),
        (
            // 9.4.6 の「Compute Layout and Allocation Size」は、終端がもう一方の先頭以下なら重ならないとし、
            // 1 バイトでも重なれば TypeError にする。U (4095..5119) が Y (0..4096) の最後の 1 バイトに重なる
            "layout の後のプレーンの先頭が前のプレーンの最後の 1 バイトに重なる",
            with(&|init| {
                init.layout = Some(vec![
                    PlaneLayout {
                        offset: 0,
                        stride: 64,
                    },
                    PlaneLayout {
                        offset: 4095,
                        stride: 32,
                    },
                    PlaneLayout {
                        offset: 5120,
                        stride: 32,
                    },
                ])
            }),
        ),
        (
            // U (1..1025) の最後の 1 バイトが Y (1024..5120) の先頭に重なる
            "layout の後のプレーンの最後の 1 バイトが前のプレーンの先頭に重なる",
            with(&|init| {
                init.layout = Some(vec![
                    PlaneLayout {
                        offset: 1024,
                        stride: 64,
                    },
                    PlaneLayout {
                        offset: 1,
                        stride: 32,
                    },
                    PlaneLayout {
                        offset: 5120,
                        stride: 32,
                    },
                ])
            }),
        ),
        (
            "layout の要素数がプレーン数より多い",
            with(&|init| init.layout = Some(i420_layout_with_planes(4))),
        ),
        (
            // 直前のプレーンとだけ比べる実装では見逃す、離れたプレーンとの重なり
            "layout の plane 2 が plane 0 とだけ重なる",
            with(&|init| {
                init.layout = Some(vec![
                    PlaneLayout {
                        offset: 0,
                        stride: 64,
                    },
                    PlaneLayout {
                        offset: 4096,
                        stride: 32,
                    },
                    PlaneLayout {
                        offset: 100,
                        stride: 32,
                    },
                ])
            }),
        ),
    ];
    for (case, init) in cases {
        assert_invalid_argument(VideoFrame::new(&data, init), case);
    }

    // 行の余りのある layout では、詰めて並べた大きさではなく layout の終端までのデータが必要になる
    let padded = with(&|init| init.layout = Some(padded_i420_layout()));
    assert_invalid_argument(
        VideoFrame::new(&vec![0; PADDED_I420_SIZE - 1], padded.clone()),
        "行の余りのある layout でデータが 1 バイト足りない",
    );
    VideoFrame::new(&vec![0; PADDED_I420_SIZE], padded)
        .expect("行の余りのある layout の終端までのデータで VideoFrame の作成に成功すること");

    // visible_rect のエラーは項目名 visible_rect で、copy_to の rect のエラーは項目名 rect で報告する
    let message = assert_invalid_argument(
        VideoFrame::new(
            &data,
            with(&|init| init.visible_rect = Some(rect(34.0, 0.0, 32.0, 32.0))),
        ),
        "visible_rect のメッセージ",
    );
    assert_eq!(
        message,
        "visible_rect (34, 0, 32, 32) exceeds coded size 64x64"
    );
    let frame = VideoFrame::new(&data, base.clone()).expect("VideoFrame の作成に成功すること");
    let message = assert_invalid_argument(
        frame.allocation_size(&VideoFrameCopyToOptions {
            rect: Some(rect(1.0, 0.0, 32.0, 32.0)),
            ..Default::default()
        }),
        "rect のメッセージ",
    );
    assert_eq!(
        message,
        "rect offset (1, 0) is not aligned to the subsampling of I420"
    );

    // データが必要なバイト数より 1 バイト少ない
    assert_invalid_argument(
        VideoFrame::new(&data[..data.len() - 1], base.clone()),
        "データが 1 バイト足りない",
    );
    // データが必要なバイト数より多い場合は先頭から読む
    let mut longer = data.clone();
    longer.push(0);
    let frame = VideoFrame::new(&longer, base).expect("VideoFrame の作成に成功すること");
    assert_eq!(copy(&frame, &VideoFrameCopyToOptions::default()).0, data);
}

#[test]
fn copy_to_rejects_invalid_options() {
    // copy_to / allocation_size の設定の誤りはエラーになる
    let frame = new_frame(VideoPixelFormat::I420, 64, 64, &pattern(64 * 64 * 3 / 2, 0));
    let cases: Vec<(&str, VideoFrameCopyToOptions)> = vec![
        (
            "rect が coded サイズからはみ出す",
            VideoFrameCopyToOptions {
                rect: Some(rect(0.0, 0.0, 66.0, 64.0)),
                ..Default::default()
            },
        ),
        (
            "rect の x が色差の間引きの比率の倍数でない",
            VideoFrameCopyToOptions {
                rect: Some(rect(3.0, 0.0, 32.0, 32.0)),
                ..Default::default()
            },
        ),
        (
            "layout のプレーン数が書き込むフォーマットと異なる",
            VideoFrameCopyToOptions {
                layout: Some(vec![PlaneLayout {
                    offset: 0,
                    stride: 256,
                }]),
                ..Default::default()
            },
        ),
        (
            "layout の要素数が書き込むフォーマットのプレーン数より多い",
            VideoFrameCopyToOptions {
                layout: Some(i420_layout_with_planes(4)),
                ..Default::default()
            },
        ),
    ];
    for (case, options) in cases {
        assert_invalid_argument(frame.allocation_size(&options), case);
        let mut destination = vec![0; 1 << 16];
        assert_invalid_argument(frame.copy_to(&mut destination, &options), case);
    }

    // 書き込み先が 1 バイト足りない
    let mut destination = vec![0; 64 * 64 * 3 / 2 - 1];
    assert_invalid_argument(
        frame.copy_to(&mut destination, &VideoFrameCopyToOptions::default()),
        "書き込み先が 1 バイト足りない",
    );
    // 行の余りのある layout では、詰めて並べた大きさではなく layout の終端までの書き込み先が必要になる
    let options = VideoFrameCopyToOptions {
        layout: Some(padded_i420_layout()),
        ..Default::default()
    };
    let mut destination = vec![0; PADDED_I420_SIZE - 1];
    assert_invalid_argument(
        frame.copy_to(&mut destination, &options),
        "行の余りのある layout で書き込み先が 1 バイト足りない",
    );
    let mut destination = vec![0; PADDED_I420_SIZE];
    frame
        .copy_to(&mut destination, &options)
        .expect("行の余りのある layout の終端までの書き込み先への copy_to が成功すること");
}

#[test]
fn rect_is_validated_before_truncation() {
    // visible_rect と copy_to の rect は、W3C WebCodecs の 9.4.6 節「Parse Visible Rect」のとおり
    // 切り詰める前の値で coded サイズと比べる。「Verify Rect Offset Alignment」により x / y は
    // 先頭のプレーンの間引きの比率 1 の倍数、つまり整数でなければならない。
    // 切り捨てた幅か高さが 0 になる場合もエラーにする。
    // 整数に変換してから足すと桁あふれする巨大な値でも、panic せずにエラーを返すことも確かめる
    let data = pattern(64 * 64 * 4, 0);
    let two_pow_63 = 9_223_372_036_854_775_808.0;
    let cases = [
        ("x が 1e30", rect(1e30, 0.0, 32.0, 32.0)),
        ("x と幅が 2^63", rect(two_pow_63, 0.0, two_pow_63, 32.0)),
        ("y と高さが 2^63", rect(0.0, two_pow_63, 32.0, two_pow_63)),
        ("幅が f64 の最大値", rect(0.0, 0.0, f64::MAX, 32.0)),
        ("x と幅の和が無限大", rect(f64::MAX, 0.0, f64::MAX, 32.0)),
        (
            "切り捨てる前の幅が coded サイズを超える",
            rect(0.0, 0.0, 64.5, 32.0),
        ),
        (
            "切り捨てる前の y と高さの和が coded サイズを超える",
            rect(0.0, 32.0, 16.0, 32.25),
        ),
        ("x が整数でない", rect(0.5, 0.0, 32.0, 32.0)),
        ("y が整数でない", rect(0.0, 0.25, 32.0, 32.0)),
        ("幅を切り捨てると 0", rect(0.0, 0.0, 0.5, 32.0)),
        ("高さを切り捨てると 0", rect(0.0, 0.0, 32.0, 0.9)),
    ];
    // RGBA は間引きがないため、整数の x / y はどれも間引きの比率の倍数になる
    let frame = new_frame(VideoPixelFormat::Rgba, 64, 64, &data);
    for (case, value) in cases {
        let mut init = VideoFrameBufferInit::new(VideoPixelFormat::Rgba, 64, 64, 0);
        init.visible_rect = Some(value);
        assert_invalid_argument(VideoFrame::new(&data, init), case);

        let options = VideoFrameCopyToOptions {
            rect: Some(value),
            ..Default::default()
        };
        assert_invalid_argument(frame.allocation_size(&options), case);
        let mut destination = vec![0; data.len()];
        assert_invalid_argument(frame.copy_to(&mut destination, &options), case);
    }

    // x / y が整数で収まっていれば、幅と高さの小数部は切り捨てる
    let fractional = rect(8.0, 4.0, 16.9, 8.5);
    let options = VideoFrameCopyToOptions {
        rect: Some(fractional),
        ..Default::default()
    };
    assert_eq!(
        frame
            .allocation_size(&options)
            .expect("allocation_size が成功すること"),
        16 * 8 * 4
    );
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::Rgba, 64, 64, 0);
    init.visible_rect = Some(fractional);
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    assert_eq!(frame.visible_rect(), rect(8.0, 4.0, 16.0, 8.0));
}

#[test]
fn layout_exceeding_u32_is_error() {
    // W3C WebCodecs の 9.4.6 節「Compute Layout and Allocation Size」は、プレーンの大きさか終端が
    // unsigned long (u32) の最大値を超える layout をエラーにする
    let frame = new_frame(VideoPixelFormat::I420, 4, 4, &pattern(24, 0));
    let layout = |y_offset: u32, y_stride: u32| {
        Some(vec![
            PlaneLayout {
                offset: y_offset,
                stride: y_stride,
            },
            PlaneLayout {
                offset: 0,
                stride: 2,
            },
            PlaneLayout {
                offset: 4,
                stride: 2,
            },
        ])
    };
    // Y は 4 行なので、終端は offset + stride * 4 になる
    let cases = [
        (
            "Y の終端が u32 の最大値より 1 大きい",
            layout(u32::MAX - 15, 4),
        ),
        ("Y の大きさが u32 の最大値を超える", layout(8, u32::MAX / 2)),
    ];
    for (case, layout) in cases {
        let options = VideoFrameCopyToOptions {
            layout,
            ..Default::default()
        };
        let message = assert_invalid_argument(frame.allocation_size(&options), case);
        assert!(
            message.contains("exceeds the maximum buffer size"),
            "{case}: 想定外のメッセージ {message}"
        );
        let mut destination = vec![0; 64];
        assert_invalid_argument(frame.copy_to(&mut destination, &options), case);
    }

    // 終端がちょうど u32 の最大値なら受け付け、必要なバイト数は u32 の最大値になる
    let options = VideoFrameCopyToOptions {
        layout: layout(u32::MAX - 16, 4),
        ..Default::default()
    };
    assert_eq!(
        frame
            .allocation_size(&options)
            .expect("allocation_size が成功すること"),
        u32::MAX as usize
    );
}

#[test]
fn coded_size_exceeding_u32_is_error() {
    // coded サイズから求めたプレーンの大きさが u32 の最大値を超える場合は、data の長さより先にエラーになる
    // I420 の 65536x65536 は Y が 2^32 バイト、RGBA の 32768x32768 は 2^32 バイトになる
    // RGBA の 2^31 x 2^31 と u32 の最大値の寸法は、1 行のバイト数と行数の積が u64 でも桁あふれする
    for (format, width, height) in [
        (VideoPixelFormat::I420, 65_536, 65_536),
        (VideoPixelFormat::Rgba, 32_768, 32_768),
        (VideoPixelFormat::Rgba, 1 << 31, 1 << 31),
        (VideoPixelFormat::Rgba, u32::MAX, u32::MAX),
    ] {
        let case = format!("{format:?} の {width}x{height}");
        let message = assert_invalid_argument(
            VideoFrame::new(&[], VideoFrameBufferInit::new(format, width, height, 0)),
            &case,
        );
        assert!(
            message.contains("exceeds the maximum buffer size"),
            "{case}: 想定外のメッセージ {message}"
        );
    }
}

#[test]
fn explicit_display_size_is_not_swapped() {
    // 指定した display サイズは rotation に関係なくそのまま使う
    // 省略した場合に rotation に合わせて入れ替えることは PBT で検証する
    let data = pattern(640 * 480 * 3 / 2, 0);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 640, 480, 0);
    init.rotation = 90;
    init.display_width = Some(320);
    init.display_height = Some(240);
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    assert_eq!(frame.rotation(), 90);
    assert_eq!((frame.display_width(), frame.display_height()), (320, 240));
}

#[test]
fn closed_frame_rejects_pixel_access() {
    // close したフレームのピクセルデータを使う操作は InvalidState になる
    let mut frame = new_frame(VideoPixelFormat::I420, 4, 4, &pattern(24, 0));
    assert!(!frame.is_closed(), "close する前は閉じていないこと");
    frame.close();
    assert!(frame.is_closed(), "close した後は閉じていること");
    let options = VideoFrameCopyToOptions::default();
    let mut destination = vec![0; 24];
    assert!(matches!(frame.plane(0), Err(Error::InvalidState(_))));
    assert!(matches!(frame.plane_mut(0), Err(Error::InvalidState(_))));
    assert!(matches!(
        frame.plane_dimensions(0),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        frame.allocation_size(&options),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        frame.copy_to(&mut destination, &options),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(frame.try_clone(), Err(Error::InvalidState(_))));
    // close 済みであることを plane_index の範囲より先に確かめる
    assert!(matches!(frame.plane(3), Err(Error::InvalidState(_))));
    assert!(matches!(frame.plane_mut(3), Err(Error::InvalidState(_))));
    assert!(matches!(
        frame.plane_dimensions(3),
        Err(Error::InvalidState(_))
    ));
}

#[test]
fn closed_frame_keeps_attributes() {
    // 仕様の「Close VideoFrame」は寸法などを 0 にするが、既存の Python の API に合わせて、
    // close した後も属性は元の値を返す
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 64, 32, 1000);
    init.duration = 33_333;
    init.visible_rect = Some(rect(16.0, 8.0, 32.0, 16.0));
    init.color_space = Some(bt709_color_space());
    init.rotation = 180;
    init.flip = true;
    let mut frame = VideoFrame::new(&pattern(64 * 32 * 3 / 2, 0), init)
        .expect("VideoFrame の作成に成功すること");
    frame.close();
    assert_eq!(frame.format(), VideoPixelFormat::I420);
    assert_eq!((frame.coded_width(), frame.coded_height()), (64, 32));
    assert_eq!(frame.visible_rect(), rect(16.0, 8.0, 32.0, 16.0));
    assert_eq!((frame.display_width(), frame.display_height()), (32, 16));
    assert_eq!(frame.timestamp(), 1000);
    assert_eq!(frame.duration(), 33_333);
    assert_eq!(frame.color_space(), Some(&bt709_color_space()));
    assert_eq!(frame.rotation(), 180);
    assert!(frame.flip());
}

#[test]
fn try_clone_copies_pixels() {
    // try_clone は属性とピクセルデータを複製し、複製への書き込みは元のフレームに影響しない
    let data = pattern(64 * 32 * 3 / 2, 37);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 64, 32, 1000);
    init.duration = 33_333;
    init.color_space = Some(bt709_color_space());
    init.visible_rect = Some(rect(16.0, 8.0, 32.0, 16.0));
    init.display_width = Some(48);
    init.display_height = Some(24);
    init.rotation = 90;
    init.flip = true;
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    let mut cloned = frame.try_clone().expect("try_clone が成功すること");
    assert_eq!(cloned.format(), VideoPixelFormat::I420);
    assert_eq!((cloned.coded_width(), cloned.coded_height()), (64, 32));
    assert_eq!((cloned.display_width(), cloned.display_height()), (48, 24));
    assert_eq!(cloned.timestamp(), 1000);
    assert_eq!(cloned.duration(), 33_333);
    assert_eq!(cloned.visible_rect(), frame.visible_rect());
    assert_eq!(cloned.rotation(), 90);
    assert!(cloned.flip());
    assert_eq!(cloned.color_space(), Some(&bt709_color_space()));
    assert_eq!(
        cloned.plane(0).expect("plane が成功すること"),
        frame.plane(0).expect("plane が成功すること")
    );

    cloned
        .plane_mut(0)
        .expect("plane_mut が成功すること")
        .fill(200);
    assert!(
        frame
            .plane(0)
            .expect("plane が成功すること")
            .iter()
            .any(|&value| value != 200),
        "複製への書き込みが元のフレームに影響しないこと"
    );
}

#[test]
fn plane_mut_writes_are_visible() {
    // plane_mut で各プレーンに書いた値は、plane と copy_to で読める。
    // plane_mut が後ろのプレーンまで返すと先に書いた値を上書きするため、後ろのプレーンから順に書く
    let mut frame = new_frame(VideoPixelFormat::I420, 4, 4, &[0; 24]);
    for (plane_index, value, len) in [(2, 30, 4), (1, 20, 4), (0, 10, 16)] {
        let plane = frame
            .plane_mut(plane_index)
            .expect("plane_mut が成功すること");
        assert_eq!(plane.len(), len, "{plane_index} 番目のプレーンの長さ");
        plane.fill(value);
    }
    for (plane_index, expected) in [(0, [10; 16].as_slice()), (1, &[20; 4]), (2, &[30; 4])] {
        assert_eq!(
            frame.plane(plane_index).expect("plane が成功すること"),
            expected,
            "{plane_index} 番目のプレーン"
        );
    }
    let mut expected = vec![10; 16];
    expected.extend([20; 4]);
    expected.extend([30; 4]);
    assert_eq!(
        copy(&frame, &VideoFrameCopyToOptions::default()).0,
        expected
    );
}

#[test]
fn plane_index_out_of_range_is_error() {
    // プレーン数以上の plane_index はエラーになる
    let mut frame = new_frame(VideoPixelFormat::Nv12, 4, 4, &pattern(24, 0));
    assert_invalid_argument(frame.plane(2), "NV12 の plane_index 2 の plane");
    assert_invalid_argument(
        frame.plane_dimensions(2),
        "NV12 の plane_index 2 の plane_dimensions",
    );
    let message = assert_invalid_argument(frame.plane_mut(2), "NV12 の plane_index 2 の plane_mut");
    assert_eq!(message, "plane_index out of range for NV12: 2 >= 2");
}

#[test]
fn video_frame_types_are_send_and_sync() {
    // Python のオブジェクトに入れてワーカースレッドへ渡せるよう、Send と Sync であることをコンパイル時に確かめる
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<VideoFrame>();
    assert_send_sync::<VideoFrameBufferInit>();
    assert_send_sync::<VideoFrameCopyToOptions>();
}
