//! video_frame の PBT

use std::cell::Cell;

use webcodecs_core::types::{DomRect, PlaneLayout, VideoPixelFormat};
use webcodecs_core::video_frame::{VideoFrame, VideoFrameBufferInit, VideoFrameCopyToOptions};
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

/// 書き込み先の初期値
///
/// copy_to が書き込まない行の余りとプレーンの間の隙間に、この値が残ることを確かめる。
const SENTINEL: u8 = 0xEE;

/// プレーンの間引きの比率と 1 サンプルあたりのバイト数
///
/// W3C WebCodecs (Editor's Draft, 19 November 2026) の 9.9 Pixel Format の各フォーマットの説明から、
/// 実装とは別に書き起こしたもの。RGB / BGR は webcodecs-py 独自の 1 画素 3 バイトのフォーマット。
#[derive(Debug, Clone, Copy)]
struct Sampling {
    horizontal: u32,
    vertical: u32,
    sample_bytes: u32,
}

/// `format` の各プレーンの間引きの比率と 1 サンプルあたりのバイト数を返す
fn samplings(format: VideoPixelFormat) -> Vec<Sampling> {
    let sampling = |horizontal, vertical, sample_bytes| Sampling {
        horizontal,
        vertical,
        sample_bytes,
    };
    match format {
        VideoPixelFormat::I420 => vec![sampling(1, 1, 1), sampling(2, 2, 1), sampling(2, 2, 1)],
        VideoPixelFormat::I422 => vec![sampling(1, 1, 1), sampling(2, 1, 1), sampling(2, 1, 1)],
        VideoPixelFormat::I444 => vec![sampling(1, 1, 1); 3],
        VideoPixelFormat::Nv12 => vec![sampling(1, 1, 1), sampling(2, 2, 2)],
        VideoPixelFormat::Rgba | VideoPixelFormat::Bgra => vec![sampling(1, 1, 4)],
        VideoPixelFormat::Rgb | VideoPixelFormat::Bgr => vec![sampling(1, 1, 3)],
    }
}

/// フレームの幅と高さを選ぶ
///
/// 最小の 1 と 2、色差プレーンの切り上げが効く奇数の 3 と 63、最大値の 64 を境界値として 1/4 の確率で選ぶ。
fn sample_dimension(ctx: &mut noprop::TestCaseContext) -> u32 {
    noprop::sample_with_boundaries(
        ctx,
        &[1u32, 2, 3, 63, 64],
        noprop::Ratio::one_nth(4),
        |ctx| noprop::sample_u32_in(ctx, 1..=64),
    )
}

/// 生成したプレーンの配置
struct SampledLayout {
    /// API に渡す配置 (省略する場合は None)
    given: Option<Vec<PlaneLayout>>,
    /// 実際に使われる配置
    effective: Vec<PlaneLayout>,
    /// 必要なバイト数
    allocation_size: usize,
    /// 行の余りかプレーンの間の隙間があるかどうか
    padded: bool,
    /// 2 つ以上のプレーンをプレーン番号と逆の順に置いたかどうか
    reversed: bool,
}

/// 各プレーンの (行数, 1 行のバイト数) から、プレーンの配置を生成する
///
/// 1/3 ずつの確率で、配置を省略する (隙間なく順に並ぶ)、行の余りとプレーンの間の隙間を入れて順に置く、
/// 行の余りとプレーンの間の隙間を入れて逆順に置く、のいずれかにする。
/// 余りと隙間はそれぞれ 0 から 8 バイトで、0 になることもある。
fn sample_layout(ctx: &mut noprop::TestCaseContext, planes: &[(usize, usize)]) -> SampledLayout {
    let kind = noprop::sample_usize_in(ctx, 0..=2);
    if kind == 0 {
        let mut effective = Vec::new();
        let mut offset = 0;
        for &(rows, row_bytes) in planes {
            effective.push(plane_layout(offset, row_bytes));
            offset += rows * row_bytes;
        }
        return SampledLayout {
            given: None,
            effective,
            allocation_size: offset,
            padded: false,
            reversed: false,
        };
    }

    // 1 プレーンのフォーマットは逆順にしても順に置いたのと同じになる
    let reversed = kind == 2 && planes.len() > 1;
    let mut order: Vec<usize> = (0..planes.len()).collect();
    if reversed {
        order.reverse();
    }
    let mut effective = vec![plane_layout(0, 0); planes.len()];
    let mut padded = false;
    let mut cursor = 0;
    for plane_index in order {
        let (rows, row_bytes) = planes[plane_index];
        let gap = noprop::sample_usize_in(ctx, 0..=8);
        let stride = row_bytes + noprop::sample_usize_in(ctx, 0..=8);
        padded |= gap > 0 || stride > row_bytes;
        let offset = cursor + gap;
        effective[plane_index] = plane_layout(offset, stride);
        cursor = offset + stride * rows;
    }
    SampledLayout {
        given: Some(effective.clone()),
        effective,
        // 最後に置いたプレーンの終端が最も後ろにある
        allocation_size: cursor,
        padded,
        reversed,
    }
}

/// u32 に収まる値から PlaneLayout を作る
fn plane_layout(offset: usize, stride: usize) -> PlaneLayout {
    PlaneLayout {
        offset: u32::try_from(offset).expect("テストの配置は u32 に収まること"),
        stride: u32::try_from(stride).expect("テストの配置は u32 に収まること"),
    }
}

/// `format` で幅 `width`、高さ `height` の各プレーンの (行数, 1 行のバイト数) を返す
fn plane_sizes(format: VideoPixelFormat, width: u32, height: u32) -> Vec<(usize, usize)> {
    samplings(format)
        .iter()
        .map(|sampling| {
            (
                height.div_ceil(sampling.vertical) as usize,
                (width.div_ceil(sampling.horizontal) * sampling.sample_bytes) as usize,
            )
        })
        .collect()
}

/// 隙間なく並べた配置 (プレーンを順に置き、行の余りもない) を返す
fn packed_layout(planes: &[(usize, usize)]) -> Vec<PlaneLayout> {
    let mut offset = 0;
    planes
        .iter()
        .map(|&(rows, row_bytes)| {
            let layout = plane_layout(offset, row_bytes);
            offset += rows * row_bytes;
            layout
        })
        .collect()
}

/// 矩形 (`x`, `y`, `width`, `height`) を、`layout` の配置の `data` から各プレーンの行ごとに切り出す
///
/// 各プレーンの行と列の範囲は、矩形の始点と終点を間引きの比率で割って求める。
/// 実装は矩形の長さから求めるため、別の式で検証することになる。
fn extract_rect(
    format: VideoPixelFormat,
    data: &[u8],
    layout: &[PlaneLayout],
    rect: (u32, u32, u32, u32),
) -> Vec<Vec<Vec<u8>>> {
    let (x, y, width, height) = rect;
    samplings(format)
        .iter()
        .zip(layout)
        .map(|(sampling, plane)| {
            let first_row = (y / sampling.vertical) as usize;
            let end_row = (y + height).div_ceil(sampling.vertical) as usize;
            let first_byte = (x / sampling.horizontal * sampling.sample_bytes) as usize;
            let end_byte =
                ((x + width).div_ceil(sampling.horizontal) * sampling.sample_bytes) as usize;
            (first_row..end_row)
                .map(|row| {
                    let start = plane.offset as usize + row * plane.stride as usize;
                    data[start + first_byte..start + end_byte].to_vec()
                })
                .collect()
        })
        .collect()
}

/// 各プレーンの行の (行数, 1 行のバイト数) を返す
fn row_sizes(planes: &[Vec<Vec<u8>>]) -> Vec<(usize, usize)> {
    planes
        .iter()
        .map(|rows| (rows.len(), rows[0].len()))
        .collect()
}

/// 各プレーンの行を `layout` の配置で置いたバッファを返す
///
/// 行を置かない位置は `SENTINEL` のままにする。
fn place_rows(planes: &[Vec<Vec<u8>>], layout: &SampledLayout) -> Vec<u8> {
    let mut buffer = vec![SENTINEL; layout.allocation_size];
    for (rows, plane) in planes.iter().zip(&layout.effective) {
        for (index, row) in rows.iter().enumerate() {
            let start = plane.offset as usize + index * plane.stride as usize;
            buffer[start..start + row.len()].copy_from_slice(row);
        }
    }
    buffer
}

/// 整数の矩形 (x, y, 幅, 高さ)
type IntRect = (u32, u32, u32, u32);

/// 間引きの比率の倍数の位置から始まる、幅 `width`、高さ `height` のフレームの中の矩形を選ぶ
///
/// `horizontal` / `vertical` は x / y を揃える比率で、矩形を (x, y, 幅, 高さ) で返す。
fn sample_aligned_rect(
    ctx: &mut noprop::TestCaseContext,
    width: u32,
    height: u32,
    horizontal: u32,
    vertical: u32,
) -> IntRect {
    let x = noprop::sample_u32_in(ctx, 0..=(width - 1) / horizontal) * horizontal;
    let y = noprop::sample_u32_in(ctx, 0..=(height - 1) / vertical) * vertical;
    let rect_width = noprop::sample_u32_in(ctx, 1..=width - x);
    let rect_height = noprop::sample_u32_in(ctx, 1..=height - y);
    (x, y, rect_width, rect_height)
}

/// init の visible_rect と copy_to の rect の組
#[derive(Debug, Clone, Copy)]
struct SampledRects {
    /// init の visible_rect (省略する場合は None)
    visible_rect: Option<IntRect>,
    /// copy_to の rect (省略する場合は None)
    rect: Option<IntRect>,
}

impl SampledRects {
    /// copy_to が切り出す矩形を返す
    ///
    /// W3C WebCodecs の 9.4.6 の「Parse VideoFrameCopyToOptions」は、copy_to の rect を visible_rect と同じ
    /// coded サイズの座標で読み、rect を省略した場合は visible_rect を使う (手順 1 から 4)。
    /// そのため両方を指定した場合は、visible_rect の位置に関係なく rect の領域を切り出す。
    fn effective(self) -> IntRect {
        self.rect
            .or(self.visible_rect)
            .expect("rect か visible_rect の少なくとも一方を指定していること")
    }

    /// 両方を指定し、visible_rect が原点から始まらず、rect と異なるかどうかを返す
    ///
    /// rect を visible_rect からの相対位置として読む誤りは、この場合にだけ結果が変わる。
    fn has_distinct_offset_visible_rect(self) -> bool {
        match (self.visible_rect, self.rect) {
            (Some(visible_rect), Some(rect)) => {
                (visible_rect.0 > 0 || visible_rect.1 > 0) && visible_rect != rect
            }
            _ => false,
        }
    }
}

/// init の visible_rect と copy_to の rect を選ぶ
///
/// 1/3 ずつの確率で、copy_to の rect だけ、init の visible_rect だけ、両方を指定する。
/// 両方を指定する場合は、それぞれを独立に [`sample_aligned_rect`] で選ぶ。
fn sample_rects(
    ctx: &mut noprop::TestCaseContext,
    width: u32,
    height: u32,
    horizontal: u32,
    vertical: u32,
) -> SampledRects {
    let kind = noprop::sample_usize_in(ctx, 0..=2);
    let sample = |ctx: &mut noprop::TestCaseContext| {
        sample_aligned_rect(ctx, width, height, horizontal, vertical)
    };
    match kind {
        0 => SampledRects {
            visible_rect: None,
            rect: Some(sample(ctx)),
        },
        1 => SampledRects {
            visible_rect: Some(sample(ctx)),
            rect: None,
        },
        _ => SampledRects {
            visible_rect: Some(sample(ctx)),
            rect: Some(sample(ctx)),
        },
    }
}

/// 整数の矩形を DomRect にする
fn dom_rect((x, y, width, height): IntRect) -> DomRect {
    DomRect {
        x: f64::from(x),
        y: f64::from(y),
        width: f64::from(width),
        height: f64::from(height),
    }
}

/// フレームを `target` に変換したデータを返す
fn convert(frame: &VideoFrame, target: VideoPixelFormat) -> Vec<u8> {
    let options = VideoFrameCopyToOptions {
        format: Some(target),
        ..Default::default()
    };
    let size = frame
        .allocation_size(&options)
        .expect("allocation_size が成功すること");
    let mut destination = vec![0; size];
    frame
        .copy_to(&mut destination, &options)
        .expect("copy_to が成功すること");
    destination
}

#[test]
fn i420_and_nv12_round_trip() -> noprop::TestResult {
    // I420 と NV12 は色差の並べ方だけが異なるため、相互に変換しても値は変わらない
    // I420 -> NV12 -> I420 と NV12 -> I420 -> NV12 の両方向で、元のデータとビット単位で一致することを確かめる
    // 並べ方の正しさは i420_nv12_copy_to_conversion_matches_reference で検証する
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 奇数の幅は、境界値 (p = 1/4) のうち 1 / 3 / 63 の 3/5 と、1..=64 (p = 3/4) の 1/2 から
    // p = 1/4 × 3/5 + 3/4 × 1/2 ≈ 0.53 で選ばれる。高さも同じ。(0.47)^256 は無視できる
    let odd_width_cases = Cell::new(0usize);
    let odd_height_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(256, |ctx| {
        let width = sample_dimension(ctx);
        let height = sample_dimension(ctx);
        let planes = plane_sizes(VideoPixelFormat::I420, width, height);
        let size = planes
            .iter()
            .map(|(rows, row_bytes)| rows * row_bytes)
            .sum();

        for (source_format, middle_format) in [
            (VideoPixelFormat::I420, VideoPixelFormat::Nv12),
            (VideoPixelFormat::Nv12, VideoPixelFormat::I420),
        ] {
            let data = noprop::sample_bytes_vec(ctx, size);
            let source = VideoFrame::new(
                &data,
                VideoFrameBufferInit::new(source_format, width, height, 0),
            )?;
            let middle_data = convert(&source, middle_format);
            let middle = VideoFrame::new(
                &middle_data,
                VideoFrameBufferInit::new(middle_format, width, height, 0),
            )?;
            assert_eq!(
                convert(&middle, source_format),
                data,
                "{source_format:?} から {middle_format:?} を経て {source_format:?} に戻す ({width}x{height})"
            );
        }

        if width % 2 == 1 {
            odd_width_cases.set(odd_width_cases.get() + 1);
        }
        if height % 2 == 1 {
            odd_height_cases.set(odd_height_cases.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&odd_width_cases, "奇数の幅"),
            (&odd_height_cases, "奇数の高さ"),
        ],
        &runner,
    );
    Ok(())
}

#[test]
fn i420_nv12_copy_to_conversion_matches_reference() -> noprop::TestResult {
    // I420 と NV12 の間の copy_to の変換は、rect の領域を切り出して色差の並べ方だけを変える
    //
    // - 参照実装は元のデータから rect の各プレーンを切り出し、I420 の U と V を交互に並べて NV12 の UV にする。
    //   NV12 から I420 へは、UV の偶数番目のバイトを U、奇数番目を V にする
    // - 矩形は copy_to の rect、init の visible_rect、その両方のいずれかで指定する ([`sample_rects`])。
    //   どれも coded サイズの座標で、色差の間引きの比率 2 の倍数に揃えて生成する
    // - 書き込み先は copy_to の layout (省略、余りと隙間あり、逆順) の配置で、書き込まない位置は元の値のまま残る
    // - allocation_size と copy_to が返す配置は、生成した配置と一致する
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 寸法は 1/4 の確率で境界値 1 / 2 / 3 / 63 / 64 を選び、それ以外は 1..=64 から一様に選ぶ。
    // 以下の p はこの分布から求めた値で、最も小さい p ≈ 0.3 でも、512 ケースで 1 度も選ばれない確率は
    // (0.7)^512 ≈ 1e-79 になる
    //
    // 奇数の矩形の幅と高さは、1..=(残りの幅) から選ぶため、それぞれ p ≈ 1/2
    let odd_rect_width_cases = Cell::new(0usize);
    let odd_rect_height_cases = Cell::new(0usize);
    // 原点から始まらない矩形は p ≈ 0.95
    let offset_rect_cases = Cell::new(0usize);
    // 両方を指定し、visible_rect が原点から始まらず rect と異なるのは、両方を指定する 1/3 から p ≈ 0.3
    let distinct_visible_rect_cases = Cell::new(0usize);
    // 余りのある書き込み先は、配置を指定する 2/3 から余りと隙間が全部 0 の場合を除いて p ≈ 0.6。
    // 逆順の書き込み先は p = 1/3
    let padded_destination_cases = Cell::new(0usize);
    let reversed_destination_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(512, |ctx| {
        let (source_format, target_format) = noprop::sample_choice(
            ctx,
            &[
                (VideoPixelFormat::I420, VideoPixelFormat::Nv12),
                (VideoPixelFormat::Nv12, VideoPixelFormat::I420),
            ],
        );
        let width = sample_dimension(ctx);
        let height = sample_dimension(ctx);
        let source_planes = plane_sizes(source_format, width, height);
        let size = source_planes
            .iter()
            .map(|(rows, row_bytes)| rows * row_bytes)
            .sum();
        let data = noprop::sample_bytes_vec(ctx, size);
        let rects = sample_rects(ctx, width, height, 2, 2);
        let rect = rects.effective();
        let mut init = VideoFrameBufferInit::new(source_format, width, height, 0);
        init.visible_rect = rects.visible_rect.map(dom_rect);
        let frame = VideoFrame::new(&data, init)?;

        // 参照実装: rect の各プレーンを切り出してから、色差の並べ方を変える
        let source_rows = extract_rect(source_format, &data, &packed_layout(&source_planes), rect);
        let target_rows = match source_format {
            VideoPixelFormat::I420 => {
                let uv = source_rows[1]
                    .iter()
                    .zip(&source_rows[2])
                    .map(|(u, v)| u.iter().zip(v).flat_map(|(&u, &v)| [u, v]).collect())
                    .collect();
                vec![source_rows[0].clone(), uv]
            }
            _ => {
                let pick = |parity: usize| -> Vec<Vec<u8>> {
                    source_rows[1]
                        .iter()
                        .map(|row| row.iter().skip(parity).step_by(2).copied().collect())
                        .collect()
                };
                vec![source_rows[0].clone(), pick(0), pick(1)]
            }
        };
        let destination_layout = sample_layout(ctx, &row_sizes(&target_rows));
        let expected = place_rows(&target_rows, &destination_layout);

        let options = VideoFrameCopyToOptions {
            rect: rects.rect.map(dom_rect),
            layout: destination_layout.given.clone(),
            format: Some(target_format),
        };
        let case =
            format!("{source_format:?} {width}x{height} の {rects:?} から {target_format:?}");
        assert_eq!(
            frame.allocation_size(&options)?,
            destination_layout.allocation_size,
            "{case} の allocation_size"
        );
        let mut destination = vec![SENTINEL; destination_layout.allocation_size];
        let layouts = frame.copy_to(&mut destination, &options)?;
        assert_eq!(layouts, destination_layout.effective, "{case} の返した配置");
        assert_eq!(destination, expected, "{case} の書き込んだデータ");

        let (x, y, rect_width, rect_height) = rect;
        let gates = [
            (rect_width % 2 == 1, &odd_rect_width_cases),
            (rect_height % 2 == 1, &odd_rect_height_cases),
            (x > 0 || y > 0, &offset_rect_cases),
            (
                rects.has_distinct_offset_visible_rect(),
                &distinct_visible_rect_cases,
            ),
            (destination_layout.padded, &padded_destination_cases),
            (destination_layout.reversed, &reversed_destination_cases),
        ];
        for (reached, cases) in gates {
            if reached {
                cases.set(cases.get() + 1);
            }
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&odd_rect_width_cases, "奇数の幅の矩形"),
            (&odd_rect_height_cases, "奇数の高さの矩形"),
            (&offset_rect_cases, "原点から始まらない矩形"),
            (
                &distinct_visible_rect_cases,
                "rect と、原点から始まらない別の visible_rect",
            ),
            (
                &padded_destination_cases,
                "余りと隙間のある copy_to の layout",
            ),
            (&reversed_destination_cases, "逆順の copy_to の layout"),
        ],
        &runner,
    );
    Ok(())
}

#[test]
fn copy_to_matches_reference() -> noprop::TestResult {
    // 生成したデータから矩形を直接切り出した参照実装と、copy_to の結果が一致することを確かめる
    //
    // - VideoFrame は init の layout (省略、余りと隙間あり、逆順) の配置でデータを読む
    // - 矩形は copy_to の rect、init の visible_rect、その両方のいずれかで指定する ([`sample_rects`])
    // - 書き込み先は copy_to の layout (省略、余りと隙間あり、逆順) の配置で、書き込まない位置は元の値のまま残る
    // - copy_to の format は省略するか、フレームと同じフォーマットを指定する
    // - allocation_size と copy_to が返す配置は、生成した配置と一致する
    //
    // 矩形の x / y は各プレーンの間引きの比率の倍数に揃えて生成する
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // 寸法は 1/4 の確率で境界値 1 / 2 / 3 / 63 / 64 を選び、それ以外は 1..=64 から一様に選ぶ。
    // 以下の p はこの分布から求めた値
    //
    // 間引きのあるフォーマット (I420 / I422 / NV12) は p = 3/8 で、そのうち矩形が原点から始まらないものが
    // 大半を占めるため p ≈ 0.36
    let offset_subsampled_cases = Cell::new(0usize);
    // visible_rect だけで指定するのは p = 1/3
    let visible_rect_cases = Cell::new(0usize);
    // 両方を指定し、visible_rect が原点から始まらず rect と異なるのは、両方を指定する 1/3 から p ≈ 0.3
    let distinct_visible_rect_cases = Cell::new(0usize);
    // 同じフォーマットを指定するのは p = 1/2
    let same_format_cases = Cell::new(0usize);
    // 余りのある配置は、配置を指定する 2/3 から余りと隙間が全部 0 の場合を除いて p ≈ 0.6
    let padded_source_cases = Cell::new(0usize);
    let padded_destination_cases = Cell::new(0usize);
    // 逆順の配置は、逆順を選ぶ 1/3 と 2 つ以上のプレーンを持つフォーマットの 1/2 から p = 1/6
    let reversed_source_cases = Cell::new(0usize);
    let reversed_destination_cases = Cell::new(0usize);
    // 最も小さい p = 1/6 でも、512 ケースで 1 度も選ばれない確率は (5/6)^512 ≈ 2.9e-41 で無視できる
    let mut runner = noprop::Runner::new(seed);
    runner.run(512, |ctx| {
        let format = noprop::sample_choice(ctx, &FORMATS);
        let planes = samplings(format);
        let width = sample_dimension(ctx);
        let height = sample_dimension(ctx);

        // init の layout とデータを生成する。行の余りとプレーンの間の隙間にも乱数が入る
        let source_layout = sample_layout(ctx, &plane_sizes(format, width, height));
        let data = noprop::sample_bytes_vec(ctx, source_layout.allocation_size);

        // すべてのプレーンの間引きの比率の倍数の位置から始まる矩形を選ぶ
        let horizontal = planes.iter().map(|sampling| sampling.horizontal).max();
        let vertical = planes.iter().map(|sampling| sampling.vertical).max();
        let horizontal = horizontal.expect("プレーンが 1 つ以上あること");
        let vertical = vertical.expect("プレーンが 1 つ以上あること");
        let rects = sample_rects(ctx, width, height, horizontal, vertical);
        let rect = rects.effective();
        let same_format = noprop::sample_bool(ctx);

        let mut init = VideoFrameBufferInit::new(format, width, height, 0);
        init.layout = source_layout.given.clone();
        init.visible_rect = rects.visible_rect.map(dom_rect);
        let frame = VideoFrame::new(&data, init)?;

        // 参照実装: 元の配置の各プレーンから矩形の範囲を切り出し、書き込み先の配置に置く
        let rows = extract_rect(format, &data, &source_layout.effective, rect);
        let destination_layout = sample_layout(ctx, &row_sizes(&rows));
        let expected = place_rows(&rows, &destination_layout);

        let options = VideoFrameCopyToOptions {
            rect: rects.rect.map(dom_rect),
            layout: destination_layout.given.clone(),
            format: same_format.then_some(format),
        };
        let case = format!("{format:?} {width}x{height} の {rects:?}");
        assert_eq!(
            frame.allocation_size(&options)?,
            destination_layout.allocation_size,
            "{case} の allocation_size"
        );
        let mut destination = vec![SENTINEL; destination_layout.allocation_size];
        let layouts = frame.copy_to(&mut destination, &options)?;
        assert_eq!(layouts, destination_layout.effective, "{case} の返した配置");
        assert_eq!(destination, expected, "{case} の書き込んだデータ");

        let (x, y, _, _) = rect;
        let gates = [
            (
                (horizontal > 1 || vertical > 1) && (x > 0 || y > 0),
                &offset_subsampled_cases,
            ),
            (rects.rect.is_none(), &visible_rect_cases),
            (
                rects.has_distinct_offset_visible_rect(),
                &distinct_visible_rect_cases,
            ),
            (same_format, &same_format_cases),
            (source_layout.padded, &padded_source_cases),
            (destination_layout.padded, &padded_destination_cases),
            (source_layout.reversed, &reversed_source_cases),
            (destination_layout.reversed, &reversed_destination_cases),
        ];
        for (reached, cases) in gates {
            if reached {
                cases.set(cases.get() + 1);
            }
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (
                &offset_subsampled_cases,
                "色差の間引きがあり原点から始まらない矩形",
            ),
            (&visible_rect_cases, "visible_rect だけで矩形を指定"),
            (
                &distinct_visible_rect_cases,
                "rect と、原点から始まらない別の visible_rect",
            ),
            (&same_format_cases, "同じフォーマットを指定"),
            (&padded_source_cases, "余りと隙間のある init の layout"),
            (
                &padded_destination_cases,
                "余りと隙間のある copy_to の layout",
            ),
            (&reversed_source_cases, "逆順の init の layout"),
            (&reversed_destination_cases, "逆順の copy_to の layout"),
        ],
        &runner,
    );
    Ok(())
}

#[test]
fn rotation_is_normalized_to_nearest_quarter_turn() -> noprop::TestResult {
    // rotation は最も近い 90 の倍数 (ちょうど中間なら大きい方) を 360 で割った余りになる
    // (W3C WebCodecs の 9.4.6 の「Parse Rotation」)
    // 参照実装は f64 の round (正の値ではちょうど中間を大きい方へ丸める) を使い、実装の整数演算とは別の式で求める
    // display サイズを省略した場合は、正規化した rotation が 90 / 270 のときだけ visible_rect の幅と高さを入れ替える
    let seed = noprop::seed_from_env_or_time(SEED_ENV)?;
    // ちょうど中間の値は、境界値 (p = 1/3) の 12 個中 5 個から p ≥ 5/36。(31/36)^1024 は無視できる
    let tie_cases = Cell::new(0usize);
    // 入れ替えるのは rotation が 45..=134 か 225..=314 (360 で割った余り) の場合で p ≈ 1/2
    let swapped_cases = Cell::new(0usize);
    let mut runner = noprop::Runner::new(seed);
    runner.run(1024, |ctx| {
        let rotation = noprop::sample_with_boundaries(
            ctx,
            &[0u32, 44, 45, 46, 90, 135, 225, 315, 359, 360, 405, u32::MAX],
            noprop::Ratio::one_nth(3),
            |ctx| {
                if noprop::sample_bool(ctx) {
                    noprop::sample_u32_in(ctx, 0..=720)
                } else {
                    noprop::sample_u32(ctx)
                }
            },
        );
        let expected = ((f64::from(rotation) / 90.0).round() as u64 * 90 % 360) as u32;

        // 幅と高さが異なる 4x2 の I420 で、入れ替えたかどうかを見分ける
        let mut init = VideoFrameBufferInit::new(VideoPixelFormat::I420, 4, 2, 0);
        init.rotation = rotation;
        let frame = VideoFrame::new(&[0; 12], init)?;
        assert_eq!(frame.rotation(), expected, "rotation {rotation} の正規化");
        let swapped = expected == 90 || expected == 270;
        let expected_display = if swapped { (2, 4) } else { (4, 2) };
        assert_eq!(
            (frame.display_width(), frame.display_height()),
            expected_display,
            "rotation {rotation} の display サイズ"
        );

        if rotation % 90 == 45 {
            tie_cases.set(tie_cases.get() + 1);
        }
        if swapped {
            swapped_cases.set(swapped_cases.get() + 1);
        }
        Ok(())
    })?;
    assert_gates(
        &[
            (&tie_cases, "ちょうど中間の rotation"),
            (&swapped_cases, "幅と高さを入れ替える rotation"),
        ],
        &runner,
    );
    Ok(())
}
