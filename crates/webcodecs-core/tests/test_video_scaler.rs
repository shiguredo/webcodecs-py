//! video_scaler の単体テスト
//!
//! エンコーダーに渡す I420 / NV12 への変換とスケーリングを、具体的な寸法と色で検証する。

#[path = "helpers/video.rs"]
mod helpers;

use helpers::{ALL_FORMATS, bt709_color_space, pattern};
use webcodecs_core::error::Error;
use webcodecs_core::types::{DomRect, VideoColorSpace, VideoPixelFormat};
use webcodecs_core::video_frame::{VideoFrame, VideoFrameBufferInit};
use webcodecs_core::video_scaler::{scale_to_i420, scale_to_nv12};

/// 全体を白にした `format` のデータを作る
///
/// YUV は Y = 235、U = V = 128 (BT.601 の limited range の白)、RGB 系は全チャンネル 255 にする。
fn white(format: VideoPixelFormat, width: usize, height: usize) -> Vec<u8> {
    let luma = width * height;
    let chroma = width.div_ceil(2) * height.div_ceil(2);
    match format {
        VideoPixelFormat::I420 | VideoPixelFormat::Nv12 => {
            let mut data = vec![235; luma];
            data.extend(vec![128; chroma * 2]);
            data
        }
        VideoPixelFormat::I422 => {
            let mut data = vec![235; luma];
            data.extend(vec![128; width.div_ceil(2) * height * 2]);
            data
        }
        VideoPixelFormat::I444 => {
            let mut data = vec![235; luma];
            data.extend(vec![128; luma * 2]);
            data
        }
        VideoPixelFormat::Rgba | VideoPixelFormat::Bgra => vec![255; luma * 4],
        VideoPixelFormat::Rgb | VideoPixelFormat::Bgr => vec![255; luma * 3],
    }
}

/// 全プレーンの全バイトが期待値と一致することを確かめる
///
/// `expected` はプレーンごとの値で、plane_index の順に並べる。
fn assert_planes(frame: &VideoFrame, expected: &[u8], case: &str) {
    for (plane_index, &value) in expected.iter().enumerate() {
        let plane = frame.plane(plane_index).expect("plane が成功すること");
        let mismatch = plane.iter().find(|&&byte| byte != value);
        assert!(
            mismatch.is_none(),
            "{case}: plane_index {plane_index} の値が {value} でなく {mismatch:?} を含む"
        );
    }
}

/// 期待する寸法と各プレーンの行数と 1 行あたりのバイト数を確かめる
fn assert_size(frame: &VideoFrame, width: u32, height: u32, case: &str) {
    assert_eq!(
        (frame.coded_width(), frame.coded_height()),
        (width, height),
        "{case}: coded サイズ"
    );
    let (width, height) = (width as usize, height as usize);
    let expected: Vec<(usize, usize)> = match frame.format() {
        VideoPixelFormat::I420 => vec![
            (height, width),
            (height.div_ceil(2), width.div_ceil(2)),
            (height.div_ceil(2), width.div_ceil(2)),
        ],
        VideoPixelFormat::Nv12 => {
            vec![(height, width), (height.div_ceil(2), width.div_ceil(2) * 2)]
        }
        other => panic!("{case}: I420 / NV12 以外のフォーマット {other:?} が返った"),
    };
    for (plane_index, expected_size) in expected.into_iter().enumerate() {
        assert_eq!(
            frame
                .plane_dimensions(plane_index)
                .expect("plane_dimensions が成功すること"),
            expected_size,
            "{case}: {plane_index} 番目のプレーンの寸法"
        );
    }
}

/// 入力の寸法と、出力の寸法の一覧の組
type ScaleCase = ((u32, u32), &'static [(u32, u32)]);

#[test]
fn scale_each_format_to_i420_and_nv12() {
    // すべてのピクセルフォーマットを、縮小、拡大、同じ寸法、奇数の寸法で I420 と NV12 にする
    // 入力も偶数の 320x240 と奇数の 15x9 の両方を使う
    // 出力の寸法と各プレーンの寸法、白一色の入力が白のままであること、引き継ぐ属性を確かめる
    let cases: [ScaleCase; 2] = [
        (
            (320, 240),
            &[(160, 120), (640, 480), (320, 240), (161, 121)],
        ),
        ((15, 9), &[(15, 9), (8, 5), (30, 18), (1, 1)]),
    ];
    for format in ALL_FORMATS {
        for &((input_width, input_height), outputs) in &cases {
            let data = white(format, input_width as usize, input_height as usize);
            let mut init = VideoFrameBufferInit::new(format, input_width, input_height, 1234);
            init.duration = 33_333;
            init.color_space = Some(bt709_color_space());
            init.rotation = 90;
            init.flip = true;
            let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
            // RGB 系から YUV への変換は BT.601 の limited range で行うため、行列係数と full_range が変わる
            let expected_color_space = if matches!(
                format,
                VideoPixelFormat::Rgba
                    | VideoPixelFormat::Bgra
                    | VideoPixelFormat::Rgb
                    | VideoPixelFormat::Bgr
            ) {
                VideoColorSpace {
                    matrix: Some("smpte170m".to_owned()),
                    full_range: Some(false),
                    ..bt709_color_space()
                }
            } else {
                bt709_color_space()
            };
            for &(width, height) in outputs {
                let case =
                    format!("{format:?} の {input_width}x{input_height} を {width}x{height} へ");

                let i420 =
                    scale_to_i420(&frame, width, height).expect("I420 への変換が成功すること");
                assert_eq!(i420.format(), VideoPixelFormat::I420, "{case}");
                assert_size(&i420, width, height, &case);
                assert_planes(&i420, &[235, 128, 128], &case);
                // ピクセルは回転も反転もしないので、rotation と flip は引き継ぎ、
                // display サイズは rotation 90 に合わせて出力の幅と高さを入れ替える
                assert_eq!(i420.timestamp(), 1234, "{case}");
                assert_eq!(i420.duration(), 33_333, "{case}");
                assert_eq!(i420.rotation(), 90, "{case}");
                assert!(i420.flip(), "{case}");
                assert_eq!(
                    (i420.display_width(), i420.display_height()),
                    (height, width),
                    "{case}"
                );
                assert_eq!(i420.color_space(), Some(&expected_color_space), "{case}");

                let nv12 =
                    scale_to_nv12(&frame, width, height).expect("NV12 への変換が成功すること");
                assert_eq!(nv12.format(), VideoPixelFormat::Nv12, "{case}");
                assert_size(&nv12, width, height, &case);
                assert_planes(&nv12, &[235, 128], &case);
                assert_eq!(nv12.rotation(), 90, "{case}");
                assert_eq!(nv12.color_space(), Some(&expected_color_space), "{case}");
            }
        }
    }
}

#[test]
fn rgb_and_bgr_use_memory_byte_order() {
    // RGB はメモリ上で R, G, B の順、BGR は B, G, R の順として扱う
    // 純赤を I420 に変換すると Y, U, V = 82, 90, 239 になる
    // R と B を取り違えると、純青の 41, 239, 110 になる
    for (format, pixel) in [
        (VideoPixelFormat::Rgb, [255u8, 0, 0]),
        (VideoPixelFormat::Bgr, [0u8, 0, 255]),
    ] {
        let data: Vec<u8> = pixel.iter().copied().cycle().take(3 * 16 * 16).collect();
        let frame = VideoFrame::new(&data, VideoFrameBufferInit::new(format, 16, 16, 0))
            .expect("VideoFrame の作成に成功すること");
        let i420 = scale_to_i420(&frame, 16, 16).expect("I420 への変換が成功すること");
        assert_planes(&i420, &[82, 90, 239], &format!("{format:?} の純赤"));
        let nv12 = scale_to_nv12(&frame, 16, 16).expect("NV12 への変換が成功すること");
        assert!(
            nv12.plane(0)
                .expect("plane が成功すること")
                .iter()
                .all(|&value| value == 82),
            "{format:?} の純赤の Y"
        );
        assert!(
            nv12.plane(1)
                .expect("plane が成功すること")
                .chunks_exact(2)
                .all(|uv| uv == [90, 239]),
            "{format:?} の純赤の UV"
        );
    }
}

#[test]
fn crop_visible_rect_without_scaling() {
    // coded 1920x1088、visible_rect 1920x1080、出力 1920x1080 では下の 8 行を切り落とすだけで、
    // スケーリングはしない。そのため出力は入力の上 1080 行とビット単位で一致する
    let data = pattern(1920 * 1088 * 3 / 2, 3);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 1920, 1088, 0);
    init.visible_rect = Some(DomRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    });
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    let y_size = 1920 * 1088;
    let chroma_size = 960 * 544;
    let source_y = &data[..1920 * 1080];
    let source_u = &data[y_size..y_size + 960 * 540];
    let source_v = &data[y_size + chroma_size..y_size + chroma_size + 960 * 540];

    let i420 = scale_to_i420(&frame, 1920, 1080).expect("I420 への変換が成功すること");
    assert_eq!(i420.plane(0).expect("plane が成功すること"), source_y);
    assert_eq!(i420.plane(1).expect("plane が成功すること"), source_u);
    assert_eq!(i420.plane(2).expect("plane が成功すること"), source_v);

    // NV12 は U と V を交互に並べる
    let nv12 = scale_to_nv12(&frame, 1920, 1080).expect("NV12 への変換が成功すること");
    assert_eq!(nv12.plane(0).expect("plane が成功すること"), source_y);
    let expected_uv: Vec<u8> = source_u
        .iter()
        .zip(source_v)
        .flat_map(|(&u, &v)| [u, v])
        .collect();
    assert_eq!(
        nv12.plane(1).expect("plane が成功すること"),
        expected_uv.as_slice()
    );
}

#[test]
fn crop_visible_rect_offset_before_scaling() {
    // visible_rect の x / y を含めて切り出してから寸法を合わせる
    // visible_rect の内側を白、外側を黒にしておき、縮小した結果に黒が混ざらないことを確かめる
    let (width, height) = (64usize, 32usize);
    let visible = DomRect {
        x: 16.0,
        y: 8.0,
        width: 32.0,
        height: 16.0,
    };

    // I420 は Y だけを塗り分け、色差は全体を無彩色にする
    let mut i420 = vec![16u8; width * height];
    for row in 8..24 {
        i420[row * width + 16..row * width + 48].fill(235);
    }
    i420.extend(vec![128u8; width * height / 2]);

    // RGBA は内側を白、外側を黒にする
    let mut rgba = Vec::new();
    for row in 0..height {
        for column in 0..width {
            let inside = (8..24).contains(&row) && (16..48).contains(&column);
            rgba.extend(if inside {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            });
        }
    }

    for (format, data) in [
        (VideoPixelFormat::I420, i420),
        (VideoPixelFormat::Rgba, rgba),
    ] {
        let mut init = VideoFrameBufferInit::new(format, 64, 32, 0);
        init.visible_rect = Some(visible);
        let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
        let scaled = scale_to_i420(&frame, 16, 8).expect("I420 への変換が成功すること");
        assert_planes(
            &scaled,
            &[235, 128, 128],
            &format!("{format:?} の visible_rect"),
        );
    }
}

#[test]
fn scale_rejects_invalid_size_and_closed_frame() {
    // 出力の幅か高さが 0 の場合と出力が大きすぎる場合は InvalidArgument、close 済みの場合は InvalidState になる
    let data = white(VideoPixelFormat::I420, 16, 16);
    let mut frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I420, 16, 16, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    for (width, height) in [(0, 16), (16, 0)] {
        let expected = format!("scale target size must be greater than 0, got {width}x{height}");
        for (name, result) in [
            ("I420", scale_to_i420(&frame, width, height)),
            ("NV12", scale_to_nv12(&frame, width, height)),
        ] {
            match result {
                Err(Error::InvalidArgument(message)) => assert_eq!(message, expected),
                other => panic!(
                    "{width}x{height} への {name} のスケーリング: InvalidArgument を期待したが {other:?} だった"
                ),
            }
        }
    }
    // 出力のプレーンの終端が u32 の最大値を超える寸法は、確保する前に InvalidArgument になる
    // どの寸法も Y プレーンだけで u32 の最大値を超える
    for (width, height) in [(1 << 31, 1 << 31), (u32::MAX, u32::MAX), (65_536, 65_536)] {
        assert!(
            matches!(
                scale_to_i420(&frame, width, height),
                Err(Error::InvalidArgument(_))
            ),
            "{width}x{height} への I420 のスケーリング"
        );
        assert!(
            matches!(
                scale_to_nv12(&frame, width, height),
                Err(Error::InvalidArgument(_))
            ),
            "{width}x{height} への NV12 のスケーリング"
        );
    }

    // close 済みであることを出力の寸法より先に確かめる
    frame.close();
    assert!(matches!(
        scale_to_i420(&frame, 0, 0),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        scale_to_i420(&frame, 16, 16),
        Err(Error::InvalidState(_))
    ));
    assert!(matches!(
        scale_to_nv12(&frame, 16, 16),
        Err(Error::InvalidState(_))
    ));
}

#[test]
fn scaling_source_larger_than_libyuv_limit_is_not_supported() {
    // libyuv のスケーリング関数は幅か高さが 32768 を超える入力を拒否するため、スケーリングが必要な場合は
    // NotSupported になる。I420 の同じ寸法への変換は libyuv のスケーリングを使わないため成功する
    let (width, height) = (32_769u32, 2u32);
    let data = white(VideoPixelFormat::I420, width as usize, height as usize);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I420, width, height, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    match scale_to_i420(&frame, 16, 2) {
        Err(Error::NotSupported(message)) => {
            assert_eq!(message, "scale source size exceeds 32768x32768: 32769x2")
        }
        other => panic!("NotSupported を期待したが {other:?} だった"),
    }
    assert!(matches!(
        scale_to_nv12(&frame, 16, 2),
        Err(Error::NotSupported(_))
    ));
    let same_size = scale_to_i420(&frame, width, height).expect("同じ寸法への変換が成功すること");
    assert_planes(&same_size, &[235, 128, 128], "32769x2 を同じ寸法へ");

    // 32768 ちょうどはスケーリングできる
    let data = white(VideoPixelFormat::I420, 32_768, 2);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I420, 32_768, 2, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    let scaled = scale_to_i420(&frame, 16, 2).expect("32768x2 のスケーリングが成功すること");
    assert_size(&scaled, 16, 2, "32768x2 を 16x2 へ");
    assert_planes(&scaled, &[235, 128, 128], "32768x2 を 16x2 へ");

    // 高さも同じく 32768 を超えると NotSupported になり、32768 ちょうどはスケーリングできる
    let data = white(VideoPixelFormat::I420, 2, 32_769);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I420, 2, 32_769, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    match scale_to_i420(&frame, 2, 16) {
        Err(Error::NotSupported(message)) => {
            assert_eq!(message, "scale source size exceeds 32768x32768: 2x32769")
        }
        other => panic!("NotSupported を期待したが {other:?} だった"),
    }
    let data = white(VideoPixelFormat::I420, 2, 32_768);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I420, 2, 32_768, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    let scaled = scale_to_i420(&frame, 2, 16).expect("2x32768 のスケーリングが成功すること");
    assert_size(&scaled, 2, 16, "2x32768 を 2x16 へ");
    assert_planes(&scaled, &[235, 128, 128], "2x32768 を 2x16 へ");
}

#[test]
fn chroma_larger_than_libyuv_limit_is_not_supported() {
    // libyuv の I422 / I444 から I420 への変換は色差プレーンを ScalePlane で縮小するため、
    // 寸法を変えない変換でも、色差プレーンの幅か高さが 32768 を超えると NotSupported になる
    for (format, width, height, message) in [
        (
            VideoPixelFormat::I444,
            32_769,
            2,
            "I444 chroma plane size exceeds 32768x32768: 32769x2",
        ),
        (
            VideoPixelFormat::I422,
            2,
            32_769,
            "I422 chroma plane size exceeds 32768x32768: 1x32769",
        ),
        (
            // 色差プレーンの幅は切り上げで求めるため、奇数の幅 65537 の I422 は色差が 32769 になる
            VideoPixelFormat::I422,
            65_537,
            2,
            "I422 chroma plane size exceeds 32768x32768: 32769x2",
        ),
    ] {
        let data = white(format, width as usize, height as usize);
        let frame = VideoFrame::new(&data, VideoFrameBufferInit::new(format, width, height, 0))
            .expect("VideoFrame の作成に成功すること");
        match scale_to_i420(&frame, width, height) {
            Err(Error::NotSupported(actual)) => assert_eq!(actual, message),
            other => {
                panic!("{format:?} の {width}x{height}: NotSupported を期待したが {other:?} だった")
            }
        }
        assert!(
            matches!(
                scale_to_nv12(&frame, width, height),
                Err(Error::NotSupported(_))
            ),
            "{format:?} の {width}x{height} の NV12"
        );
    }

    // I422 の色差プレーンは幅が半分なので、幅 65536 (色差は 32768) なら変換できる
    let data = white(VideoPixelFormat::I422, 65_536, 2);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I422, 65_536, 2, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    let converted = scale_to_i420(&frame, 65_536, 2).expect("I422 の 65536x2 の変換が成功すること");
    assert_planes(&converted, &[235, 128, 128], "I422 の 65536x2 を同じ寸法へ");

    // 上限はちょうど 32768 を含むため、色差プレーンの高さが 32768 の I444 は変換できる
    let data = white(VideoPixelFormat::I444, 2, 32_768);
    let frame = VideoFrame::new(
        &data,
        VideoFrameBufferInit::new(VideoPixelFormat::I444, 2, 32_768, 0),
    )
    .expect("VideoFrame の作成に成功すること");
    let converted = scale_to_i420(&frame, 2, 32_768).expect("I444 の 2x32768 の変換が成功すること");
    assert_planes(&converted, &[235, 128, 128], "I444 の 2x32768 を同じ寸法へ");
}

#[test]
fn mixed_upscale_and_downscale_stays_within_libyuv_limit() {
    // 縦と横で拡大と縮小が混ざる場合は、縮小が終わる回まで拡大する軸を据え置く。
    // 先に拡大すると、途中の寸法が libyuv の入力の上限 32768 を超えて失敗する。
    // 4x1 から 1x32769 は、先に拡大すると 2x32769 を入力にする回ができる
    for ((input_width, input_height), (width, height)) in [
        ((4, 1), (1, 32_769)),
        ((2, 8), (32_770, 2)),
        ((100, 2), (10, 40_000)),
    ] {
        let case = format!("{input_width}x{input_height} を {width}x{height} へ");
        let data = white(VideoPixelFormat::I420, input_width, input_height);
        let frame = VideoFrame::new(
            &data,
            VideoFrameBufferInit::new(
                VideoPixelFormat::I420,
                input_width as u32,
                input_height as u32,
                0,
            ),
        )
        .expect("VideoFrame の作成に成功すること");
        let scaled = scale_to_i420(&frame, width, height)
            .unwrap_or_else(|error| panic!("{case}: スケーリングが失敗した: {error}"));
        assert_size(&scaled, width, height, &case);
        assert_planes(&scaled, &[235, 128, 128], &case);
    }
}

#[test]
fn rgb_without_color_space_gets_bt601_matrix() {
    // color_space を省略した RGB 系のフレームを変換すると、変換に使った BT.601 の limited range を表す
    // 行列係数と full_range だけを持つ色空間になる。YUV のフレームは色空間を持たないまま変換する
    let expected = VideoColorSpace {
        primaries: None,
        transfer: None,
        matrix: Some("smpte170m".to_owned()),
        full_range: Some(false),
    };
    for format in ALL_FORMATS {
        let data = white(format, 4, 4);
        let frame = VideoFrame::new(&data, VideoFrameBufferInit::new(format, 4, 4, 0))
            .expect("VideoFrame の作成に成功すること");
        let expected = if matches!(
            format,
            VideoPixelFormat::Rgba
                | VideoPixelFormat::Bgra
                | VideoPixelFormat::Rgb
                | VideoPixelFormat::Bgr
        ) {
            Some(&expected)
        } else {
            None
        };
        let i420 = scale_to_i420(&frame, 2, 2).expect("I420 への変換が成功すること");
        assert_eq!(i420.color_space(), expected, "{format:?} の I420");
        let nv12 = scale_to_nv12(&frame, 4, 4).expect("NV12 への変換が成功すること");
        assert_eq!(nv12.color_space(), expected, "{format:?} の NV12");
    }

    // full range の RGB 系のフレームでも、変換した値は limited range になるため full_range を false にし、
    // 行列係数を smpte170m にする。色域と伝達特性はそのまま引き継ぐ
    let full_range = VideoColorSpace {
        primaries: Some("bt709".to_owned()),
        transfer: Some("iec61966-2-1".to_owned()),
        matrix: Some("rgb".to_owned()),
        full_range: Some(true),
    };
    let expected = VideoColorSpace {
        matrix: Some("smpte170m".to_owned()),
        full_range: Some(false),
        ..full_range.clone()
    };
    let data = white(VideoPixelFormat::Rgba, 4, 4);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::Rgba, 4, 4, 0);
    init.color_space = Some(full_range);
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    let i420 = scale_to_i420(&frame, 2, 2).expect("I420 への変換が成功すること");
    assert_eq!(
        i420.color_space(),
        Some(&expected),
        "full range の RGBA の I420"
    );
    let nv12 = scale_to_nv12(&frame, 4, 4).expect("NV12 への変換が成功すること");
    assert_eq!(
        nv12.color_space(),
        Some(&expected),
        "full range の RGBA の NV12"
    );
}

#[test]
fn output_frame_uses_output_size() {
    // 出力のフレームは coded サイズと visible_rect が出力の寸法になり、visible_rect の位置は引き継がない。
    // rotation が 0 の場合、display サイズは出力の寸法のまま入れ替えない
    let data = white(VideoPixelFormat::I420, 64, 32);
    let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 64, 32, 0);
    init.visible_rect = Some(DomRect {
        x: 16.0,
        y: 8.0,
        width: 32.0,
        height: 16.0,
    });
    let frame = VideoFrame::new(&data, init).expect("VideoFrame の作成に成功すること");
    for scaled in [
        scale_to_i420(&frame, 20, 10).expect("I420 への変換が成功すること"),
        scale_to_nv12(&frame, 20, 10).expect("NV12 への変換が成功すること"),
    ] {
        let format = scaled.format();
        assert_eq!(
            (scaled.coded_width(), scaled.coded_height()),
            (20, 10),
            "{format:?} の coded サイズ"
        );
        assert_eq!(
            scaled.visible_rect(),
            DomRect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 10.0,
            },
            "{format:?} の visible_rect"
        );
        assert_eq!(scaled.rotation(), 0, "{format:?} の rotation");
        assert_eq!(
            (scaled.display_width(), scaled.display_height()),
            (20, 10),
            "{format:?} の display サイズ"
        );
    }
}
