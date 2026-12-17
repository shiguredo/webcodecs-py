//! video_scaler の PBT
//!
//! 期待値の計算方法は W3C WebCodecs では定められていないため、libyuv の C 実装と同じ式で求める。
//! libyuv の SIMD 実装 (NEON / SSSE3 / AVX2) も、ここで使う経路では C 実装と同じ値になる。

use std::cell::Cell;

use webcodecs_core::error::Error;
use webcodecs_core::types::VideoPixelFormat;
use webcodecs_core::video_frame::{VideoFrame, VideoFrameBufferInit};
use webcodecs_core::video_scaler::{scale_to_i420, scale_to_nv12};
use webcodecs_core_pbt::{SEED_ENV, assert_gates};

/// すべてのピクセルフォーマット
const FORMATS: [VideoPixelFormat; 8] = [
    VideoPixelFormat::I420,
    VideoPixelFormat::I422,
    VideoPixelFormat::I444,
    VideoPixelFormat::Nv12,
    VideoPixelFormat::Rgba,
    VideoPixelFormat::Bgra,
    VideoPixelFormat::Rgb,
    VideoPixelFormat::Bgr,
];

/// R, G, B の値を画素ごとに持つフォーマット
const RGB_FORMATS: [VideoPixelFormat; 4] = [
    VideoPixelFormat::Rgba,
    VideoPixelFormat::Bgra,
    VideoPixelFormat::Rgb,
    VideoPixelFormat::Bgr,
];

/// YUV のフォーマット
const YUV_FORMATS: [VideoPixelFormat; 4] = [
    VideoPixelFormat::I420,
    VideoPixelFormat::I422,
    VideoPixelFormat::I444,
    VideoPixelFormat::Nv12,
];

/// 一色の画素の値
#[derive(Debug, Clone, Copy)]
enum Color {
    /// YUV のフォーマットの Y, U, V の値
    Yuv([u8; 3]),
    /// RGB 系のフォーマットの R, G, B, A の値
    Rgba([u8; 4]),
}

/// 1 つのプレーンの画素と寸法
#[derive(Debug, PartialEq)]
struct Plane {
    /// 行の余りなしで並べた画素
    data: Vec<u8>,
    /// 幅 (画素数)
    width: usize,
    /// 高さ (行数)
    height: usize,
}

impl Plane {
    /// `data` の `offset` から幅 `width`、高さ `height` のプレーンを切り出す
    fn slice(data: &[u8], offset: usize, width: usize, height: usize) -> Self {
        Self {
            data: data[offset..offset + width * height].to_vec(),
            width,
            height,
        }
    }

    /// (`column`, `row`) の画素を u32 で返す
    fn at(&self, column: usize, row: usize) -> u32 {
        u32::from(self.data[row * self.width + column])
    }

    /// 縦横とも 2 分の 1 にしたプレーンを返す
    ///
    /// 出力の各画素は、対応する 2x2 の画素の平均を四捨五入した値 ((a + b + c + d + 2) >> 2) になる。
    /// libyuv の ScaleRowDown2Box_C と同じ式。幅と高さは偶数でなければならない。
    fn halve(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let data = (0..height)
            .flat_map(|row| (0..width).map(move |column| (row, column)))
            .map(|(row, column)| {
                let sum = self.at(column * 2, row * 2)
                    + self.at(column * 2 + 1, row * 2)
                    + self.at(column * 2, row * 2 + 1)
                    + self.at(column * 2 + 1, row * 2 + 1);
                ((sum + 2) >> 2) as u8
            })
            .collect();
        Self {
            data,
            width,
            height,
        }
    }

    /// 高さだけを 2 分の 1 にしたプレーンを返す
    ///
    /// 出力の各画素は、縦に並ぶ 2 画素の平均を切り上げた値 ((a + b + 1) >> 1) になる。
    /// libyuv の ScalePlaneVertical が 2 行のちょうど中間を InterpolateRow で求める値と同じ。
    /// 高さは偶数でなければならない。
    fn halve_height(&self) -> Self {
        let height = self.height / 2;
        let data = (0..height)
            .flat_map(|row| (0..self.width).map(move |column| (row, column)))
            .map(|(row, column)| {
                ((self.at(column, row * 2) + self.at(column, row * 2 + 1) + 1) >> 1) as u8
            })
            .collect();
        Self {
            data,
            width: self.width,
            height,
        }
    }
}

/// YUV のフォーマットのデータを Y, U, V のプレーンに分ける
///
/// NV12 は交互に並ぶ U と V を別々のプレーンに分ける。幅と高さは偶数でなければならない。
fn yuv_planes(format: VideoPixelFormat, data: &[u8], width: usize, height: usize) -> [Plane; 3] {
    let luma = width * height;
    let y = Plane::slice(data, 0, width, height);
    let (chroma_width, chroma_height) = match format {
        VideoPixelFormat::I420 | VideoPixelFormat::Nv12 => (width / 2, height / 2),
        VideoPixelFormat::I422 => (width / 2, height),
        VideoPixelFormat::I444 => (width, height),
        other => panic!("YUV でないフォーマット {other:?} を渡した"),
    };
    let chroma = chroma_width * chroma_height;
    if format == VideoPixelFormat::Nv12 {
        let uv = &data[luma..luma + chroma * 2];
        let deinterleave = |first: usize| Plane {
            data: uv.iter().skip(first).step_by(2).copied().collect(),
            width: chroma_width,
            height: chroma_height,
        };
        [y, deinterleave(0), deinterleave(1)]
    } else {
        [
            y,
            Plane::slice(data, luma, chroma_width, chroma_height),
            Plane::slice(data, luma + chroma, chroma_width, chroma_height),
        ]
    }
}

/// I420 のフレームの Y, U, V の各プレーンを返す
fn i420_planes(frame: &VideoFrame) -> Result<[Plane; 3], Error> {
    let width = frame.coded_width() as usize;
    let height = frame.coded_height() as usize;
    Ok([
        Plane::slice(frame.plane(0)?, 0, width, height),
        Plane::slice(frame.plane(1)?, 0, width.div_ceil(2), height.div_ceil(2)),
        Plane::slice(frame.plane(2)?, 0, width.div_ceil(2), height.div_ceil(2)),
    ])
}

/// NV12 のフレームの Y プレーンと UV プレーンが、`expected` の Y, U, V のプレーンと同じ値であることを確かめる
fn assert_nv12_matches(nv12: &VideoFrame, expected: &[Plane; 3], case: &str) -> Result<(), Error> {
    assert_eq!(nv12.plane(0)?, expected[0].data, "{case} の NV12 の Y");
    let uv: Vec<u8> = expected[1]
        .data
        .iter()
        .zip(&expected[2].data)
        .flat_map(|(&u, &v)| [u, v])
        .collect();
    assert_eq!(nv12.plane(1)?, uv, "{case} の NV12 の UV");
    Ok(())
}

/// `format` の一色のフレームのデータを作る
///
/// YUV のフォーマットには `Color::Yuv` を、RGB 系のフォーマットには `Color::Rgba` を渡す。
fn uniform_data(format: VideoPixelFormat, width: u32, height: u32, color: Color) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let luma = width * height;
    let half_width = width.div_ceil(2);
    let half_height = height.div_ceil(2);
    match (format, color) {
        (VideoPixelFormat::I420, Color::Yuv([y, u, v])) => [
            vec![y; luma],
            vec![u; half_width * half_height],
            vec![v; half_width * half_height],
        ]
        .concat(),
        (VideoPixelFormat::I422, Color::Yuv([y, u, v])) => [
            vec![y; luma],
            vec![u; half_width * height],
            vec![v; half_width * height],
        ]
        .concat(),
        (VideoPixelFormat::I444, Color::Yuv([y, u, v])) => {
            [vec![y; luma], vec![u; luma], vec![v; luma]].concat()
        }
        (VideoPixelFormat::Nv12, Color::Yuv([y, u, v])) => {
            [vec![y; luma], [u, v].repeat(half_width * half_height)].concat()
        }
        // RGBA / BGRA / RGB / BGR はメモリ上で名前の順に並ぶ
        (VideoPixelFormat::Rgba, Color::Rgba([r, g, b, a])) => [r, g, b, a].repeat(luma),
        (VideoPixelFormat::Bgra, Color::Rgba([r, g, b, a])) => [b, g, r, a].repeat(luma),
        (VideoPixelFormat::Rgb, Color::Rgba([r, g, b, _])) => [r, g, b].repeat(luma),
        (VideoPixelFormat::Bgr, Color::Rgba([r, g, b, _])) => [b, g, r].repeat(luma),
        _ => panic!("{format:?} に合わない色 {color:?} を渡した"),
    }
}

/// `format` に合う一色の画素の値を選ぶ
fn sample_color(ctx: &mut noprop::TestCaseContext, format: VideoPixelFormat) -> Color {
    if RGB_FORMATS.contains(&format) {
        Color::Rgba(noprop::sample_bytes::<4>(ctx))
    } else {
        Color::Yuv(noprop::sample_bytes::<3>(ctx))
    }
}

/// I420 のフレームの Y, U, V の各プレーンがすべて 1 つの値であれば、その値を返す
fn uniform_i420(frame: &VideoFrame) -> Option<[u8; 3]> {
    let mut values = [0; 3];
    for (plane_index, value) in values.iter_mut().enumerate() {
        let plane = frame.plane(plane_index).expect("plane が成功すること");
        let first = plane[0];
        if plane.iter().any(|&byte| byte != first) {
            return None;
        }
        *value = first;
    }
    Some(values)
}

/// 寸法を選ぶ
///
/// 最小の 1 と 2、奇数の 3、最大値の `max` を境界値として 1/4 の確率で選ぶ。
fn sample_size(ctx: &mut noprop::TestCaseContext, max: u32) -> u32 {
    noprop::sample_with_boundaries(ctx, &[1, 2, 3, max], noprop::Ratio::one_nth(4), |ctx| {
        noprop::sample_u32_in(ctx, 1..=max)
    })
}

/// カバレッジゲートの回数を 1 増やす
fn count(cases: &Cell<usize>) {
    cases.set(cases.get() + 1);
}

/// フォーマットごとのカバレッジゲートを確かめる
fn assert_format_gates(
    formats: &[VideoPixelFormat],
    format_cases: &[Cell<usize>],
    runner: &noprop::Runner,
) {
    let names: Vec<String> = formats.iter().map(|format| format!("{format:?}")).collect();
    let gates: Vec<(&Cell<usize>, &str)> = format_cases
        .iter()
        .zip(&names)
        .map(|(cases, name)| (cases, name.as_str()))
        .collect();
    assert_gates(&gates, runner);
}

/// 出力の coded サイズが `width` x `height` で、各プレーンの行数と 1 行のバイト数が
/// W3C WebCodecs の 9.9 節「Pixel Format」の寸法と一致することを確かめる
///
/// 縦か横の一方だけが目標の寸法になった時点でスケーリングを打ち切ると、ここで検出する。
fn assert_output_size(frame: &VideoFrame, width: u32, height: u32, case: &str) {
    assert_eq!(
        (frame.coded_width(), frame.coded_height()),
        (width, height),
        "{case}: coded サイズ"
    );
    let (width, height) = (width as usize, height as usize);
    let chroma = (height.div_ceil(2), width.div_ceil(2));
    let expected = match frame.format() {
        VideoPixelFormat::I420 => vec![(height, width), chroma, chroma],
        VideoPixelFormat::Nv12 => vec![(height, width), (chroma.0, chroma.1 * 2)],
        other => panic!("{case}: I420 / NV12 以外のフォーマット {other:?} が返った"),
    };
    for (plane_index, expected) in expected.into_iter().enumerate() {
        assert_eq!(
            frame
                .plane_dimensions(plane_index)
                .expect("plane_dimensions が成功すること"),
            expected,
            "{case}: {plane_index} 番目のプレーンの寸法"
        );
    }
}

#[test]
fn scaling_keeps_uniform_color() -> noprop::TestResult {
    // 一色のフレームは、どの寸法にスケーリングしても指定した寸法になり、すべての画素が同じ値のまま残る
    //
    // - YUV のフォーマットは、生成した Y / U / V の値と完全に一致する。I422 / I444 の色差を I420 に
    //   間引いても、同じ値の平均は同じ値になる
    // - RGB 系のフォーマットは、同じ寸法のまま I420 に変換した値と完全に一致する
    // - U と V には別々に選んだ値を入れるため、U と V の取り違えも検出する
    // - NV12 の UV プレーンは U と V を交互に並べる
    //
    // 寸法は元が 1..=600、出力が 1..=1200 で、境界値を 1/4 の確率で選ぶ。各ゲートの確率は、この分布で
    // 縦と横を独立に選ぶとして求めた値で、256 ケースで 1 度も到達しない確率はどれも 1e-60 未満になる
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 縮小を 2 回以上に分ける (縦か横の出力が元の半分の切り上げより小さい) のは p ≈ 0.42
    let multi_step_cases = Cell::new(0usize);
    // 縦と横の一方を拡大し、もう一方を縮小するのは p ≈ 0.43
    let mixed_cases = Cell::new(0usize);
    // U と V が異なる YUV のフォーマットは、YUV のフォーマットが p = 1/2、U と V が異なるのが p = 255/256 で、
    // p ≈ 1/2
    let distinct_chroma_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let format = noprop::sample_choice(ctx, &FORMATS);
        let source_width = sample_size(ctx, 600);
        let source_height = sample_size(ctx, 600);
        let width = sample_size(ctx, 1200);
        let height = sample_size(ctx, 1200);
        let color = sample_color(ctx, format);

        let data = uniform_data(format, source_width, source_height, color);
        let frame = VideoFrame::new(
            &data,
            VideoFrameBufferInit::new(format, source_width, source_height, 0),
        )?;
        let case = format!(
            "{format:?} の {color:?} の {source_width}x{source_height} から {width}x{height}"
        );
        let expected = match color {
            Color::Yuv(values) => values,
            Color::Rgba(_) => {
                let converted = scale_to_i420(&frame, source_width, source_height)?;
                uniform_i420(&converted)
                    .unwrap_or_else(|| panic!("{case}: 一色の RGB を変換した結果が一色でない"))
            }
        };

        let i420 = scale_to_i420(&frame, width, height)?;
        assert_output_size(&i420, width, height, &format!("{case} の I420"));
        assert_eq!(uniform_i420(&i420), Some(expected), "{case} の I420");
        let nv12 = scale_to_nv12(&frame, width, height)?;
        assert_output_size(&nv12, width, height, &format!("{case} の NV12"));
        let [y, u, v] = expected;
        assert!(
            nv12.plane(0)?.iter().all(|&byte| byte == y),
            "{case} の NV12 の Y"
        );
        assert!(
            nv12.plane(1)?.chunks_exact(2).all(|uv| uv == [u, v]),
            "{case} の NV12 の UV"
        );

        if source_width.div_ceil(2) > width || source_height.div_ceil(2) > height {
            count(&multi_step_cases);
        }
        if (width > source_width && height < source_height)
            || (width < source_width && height > source_height)
        {
            count(&mixed_cases);
        }
        if matches!(color, Color::Yuv(_)) && u != v {
            count(&distinct_chroma_cases);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&multi_step_cases, "縮小を 2 回以上に分ける"),
            (&mixed_cases, "縦と横で拡大と縮小が混ざる"),
            (&distinct_chroma_cases, "U と V が異なる YUV のフォーマット"),
        ],
        &runner,
    );
    Ok(())
}

#[test]
fn halving_matches_two_by_two_average() -> noprop::TestResult {
    // 縦横ともちょうど 2^k 分の 1 (k = 1..=3) に縮小すると、Y / U / V の各プレーンは、2x2 の画素の平均を
    // 四捨五入する操作を k 回繰り返した値とビット単位で一致する。縮小は 1 回あたり 2 分の 1 に分けて行い、
    // libyuv はちょうど 2 分の 1 の縮小を 2x2 の平均で求めるため
    //
    // 幅と高さを 2^(k+1) の倍数にして、色差プレーンも各回でちょうど 2 分の 1 になるようにする。
    // 画素は乱数で埋め、読む位置や丸め方の誤りを検出する
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // k は 1..=3 から一様に選ぶので、各 k は p = 1/3 で、(2/3)^128 ≈ 2.9e-23
    let steps_cases = [1, 2, 3].map(|_| Cell::new(0usize));
    let mut runner = noprop::Runner::new(seed);
    runner.run(128, |ctx| {
        let steps = noprop::sample_usize_in(ctx, 1..=3);
        let unit = 1usize << (steps + 1);
        let width = unit * noprop::sample_usize_in(ctx, 1..=6);
        let height = unit * noprop::sample_usize_in(ctx, 1..=6);
        let data = noprop::sample_bytes_vec(ctx, width * height * 3 / 2);
        let frame = VideoFrame::new(
            &data,
            VideoFrameBufferInit::new(VideoPixelFormat::I420, width as u32, height as u32, 0),
        )?;
        let case = format!("{width}x{height} の 2^{steps} 分の 1");

        let mut expected = yuv_planes(VideoPixelFormat::I420, &data, width, height);
        for _ in 0..steps {
            expected = expected.map(|plane| plane.halve());
        }
        let (target_width, target_height) = ((width >> steps) as u32, (height >> steps) as u32);
        let i420 = scale_to_i420(&frame, target_width, target_height)?;
        assert_eq!(i420_planes(&i420)?, expected, "{case} の I420");
        let nv12 = scale_to_nv12(&frame, target_width, target_height)?;
        assert_nv12_matches(&nv12, &expected, &case)?;

        count(&steps_cases[steps - 1]);
        Ok(())
    })?;
    assert_gates(
        &[
            (&steps_cases[0], "2 分の 1"),
            (&steps_cases[1], "4 分の 1"),
            (&steps_cases[2], "8 分の 1"),
        ],
        &runner,
    );
    Ok(())
}

#[test]
fn yuv_formats_convert_to_i420_by_chroma_average() -> noprop::TestResult {
    // YUV のフォーマットを同じ寸法の I420 にすると、Y はそのまま残り、色差は次のようになる
    //
    // - I420: そのまま残る
    // - NV12: 交互に並ぶ U と V を分けた値になる
    // - I444: 2x2 の画素の平均を四捨五入した値になる (libyuv が色差を ScalePlane で縦横とも
    //   2 分の 1 にするため)
    // - I422: 縦に並ぶ 2 画素の平均を切り上げた値になる (libyuv が色差を ScalePlane で縦だけ
    //   2 分の 1 にするため)
    //
    // 幅と高さは偶数にする。I422 の幅は 4 以上にして、色差プレーンの幅を 2 以上にする。
    // 色差プレーンの幅が 1 のとき、libyuv は補間せず、縦に並ぶ 2 画素のうち上の画素を選ぶ
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 各フォーマットは p = 1/4 で選ばれ、(3/4)^256 ≈ 1.0e-32
    let format_cases = YUV_FORMATS.map(|_| Cell::new(0usize));
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let format_index = noprop::sample_usize_in(ctx, 0..=YUV_FORMATS.len() - 1);
        let format = YUV_FORMATS[format_index];
        let min_half_width = if format == VideoPixelFormat::I422 {
            2
        } else {
            1
        };
        let width = 2 * noprop::sample_usize_in(ctx, min_half_width..=24);
        let height = 2 * noprop::sample_usize_in(ctx, 1..=24);
        let size = match format {
            VideoPixelFormat::I420 | VideoPixelFormat::Nv12 => width * height * 3 / 2,
            VideoPixelFormat::I422 => width * height * 2,
            _ => width * height * 3,
        };
        let data = noprop::sample_bytes_vec(ctx, size);
        let frame = VideoFrame::new(
            &data,
            VideoFrameBufferInit::new(format, width as u32, height as u32, 0),
        )?;
        let case = format!("{format:?} の {width}x{height}");

        let [y, u, v] = yuv_planes(format, &data, width, height);
        let expected = match format {
            VideoPixelFormat::I444 => [y, u.halve(), v.halve()],
            VideoPixelFormat::I422 => [y, u.halve_height(), v.halve_height()],
            _ => [y, u, v],
        };
        let i420 = scale_to_i420(&frame, width as u32, height as u32)?;
        assert_eq!(i420_planes(&i420)?, expected, "{case} の I420");
        let nv12 = scale_to_nv12(&frame, width as u32, height as u32)?;
        assert_nv12_matches(&nv12, &expected, &case)?;

        count(&format_cases[format_index]);
        Ok(())
    })?;
    assert_format_gates(&YUV_FORMATS, &format_cases, &runner);
    Ok(())
}

#[test]
fn rgb_formats_convert_with_bt601_limited_range() -> noprop::TestResult {
    // RGB 系のフォーマットは、メモリ上の並びどおりに R, G, B を読み、BT.601 の limited range の係数で
    // I420 に変換する。期待値は libyuv の C 実装 (RGBToY / RGBToU / RGBToV) と同じ 8 ビットの係数の式で求める。
    // 一色のフレームでは、色差を求める前の 2x2 の平均も同じ値になるため、式の値とビット単位で一致する
    // R と B の取り違えや、アルファを色として読む誤りを検出する
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 各フォーマットは p = 1/4 で選ばれ、(3/4)^512 ≈ 1.0e-64
    let format_cases = RGB_FORMATS.map(|_| Cell::new(0usize));
    let mut runner = noprop::Runner::new(seed);
    runner.run(512, |ctx| {
        let format_index = noprop::sample_usize_in(ctx, 0..=RGB_FORMATS.len() - 1);
        let format = RGB_FORMATS[format_index];
        let width = sample_size(ctx, 17);
        let height = sample_size(ctx, 17);
        let rgba = noprop::sample_bytes::<4>(ctx);
        let [r, g, b, _] = rgba.map(i32::from);
        let expected = [
            (66 * r + 129 * g + 25 * b + 0x1080) >> 8,
            (112 * b - 74 * g - 38 * r + 0x8000) >> 8,
            (112 * r - 94 * g - 18 * b + 0x8000) >> 8,
        ]
        .map(|value| u8::try_from(value).expect("BT.601 の式の値が 0..=255 に収まること"));

        let data = uniform_data(format, width, height, Color::Rgba(rgba));
        let frame = VideoFrame::new(&data, VideoFrameBufferInit::new(format, width, height, 0))?;
        let i420 = scale_to_i420(&frame, width, height)?;
        assert_eq!(
            uniform_i420(&i420),
            Some(expected),
            "{format:?} の一色の {rgba:?} ({width}x{height})"
        );

        count(&format_cases[format_index]);
        Ok(())
    })?;
    assert_format_gates(&RGB_FORMATS, &format_cases, &runner);
    Ok(())
}
