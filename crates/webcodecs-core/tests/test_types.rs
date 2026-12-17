//! types の単体テスト

use webcodecs_core::error::Error;
use webcodecs_core::types::VideoPixelFormat;

#[test]
fn pixel_format_names() {
    // 名前は既存の Python の API が受け付ける文字列と同じで、名前とフォーマットは 1 対 1 に対応する
    let expected = [
        (VideoPixelFormat::I420, "I420"),
        (VideoPixelFormat::I422, "I422"),
        (VideoPixelFormat::I444, "I444"),
        (VideoPixelFormat::Nv12, "NV12"),
        (VideoPixelFormat::Rgba, "RGBA"),
        (VideoPixelFormat::Bgra, "BGRA"),
        (VideoPixelFormat::Rgb, "RGB"),
        (VideoPixelFormat::Bgr, "BGR"),
    ];
    for (format, name) in expected {
        assert_eq!(format.name(), name, "{name} の名前");
        assert_eq!(
            VideoPixelFormat::from_name(name).expect("既知の名前を読めること"),
            format,
            "{name} から読んだフォーマット"
        );
    }

    // W3C WebCodecs の 9.9 の VideoPixelFormat にあって対応していない名前は、対応していない形式として
    // NotSupported になる。仕様の列挙を写した表で、実装の対応表とは独立に持つ
    let unsupported = [
        "I420P10", "I420P12", "I420A", "I420AP10", "I420AP12", "I422P10", "I422P12", "I422A",
        "I422AP10", "I422AP12", "I444P10", "I444P12", "I444A", "I444AP10", "I444AP12", "RGBX",
        "BGRX",
    ];
    for name in unsupported {
        match VideoPixelFormat::from_name(name) {
            Err(Error::NotSupported(message)) => {
                assert_eq!(message, format!("unsupported pixel format: {name}"))
            }
            other => panic!("{name:?}: NotSupported を期待したが {other:?} だった"),
        }
    }

    // 名前は大文字と小文字を区別し、仕様の列挙にない名前は InvalidArgument になる。
    // 空文字列も見分けられるよう、メッセージの名前は引用符で囲む
    for (name, expected) in [
        ("i420", r#"unknown pixel format: "i420""#),
        ("nv12", r#"unknown pixel format: "nv12""#),
        ("rgbx", r#"unknown pixel format: "rgbx""#),
        ("", r#"unknown pixel format: """#),
    ] {
        match VideoPixelFormat::from_name(name) {
            Err(Error::InvalidArgument(message)) => assert_eq!(message, expected),
            other => panic!("{name:?}: InvalidArgument を期待したが {other:?} だった"),
        }
    }
}
