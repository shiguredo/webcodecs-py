//! error の単体テスト

use shiguredo_libyuv::ImageSize;
use webcodecs_core::error::Error;

#[test]
fn display_is_message() {
    // Python の例外のメッセージに使えるよう、Display は各 variant が持つメッセージをそのまま返す
    let cases = [
        (
            Error::InvalidState("VideoFrame is closed".to_owned()),
            "VideoFrame is closed",
        ),
        (
            Error::InvalidArgument("plane_index out of range: 3 >= 3".to_owned()),
            "plane_index out of range: 3 >= 3",
        ),
        (
            Error::NotSupported("Invalid AV1 profile: 9".to_owned()),
            "Invalid AV1 profile: 9",
        ),
        (
            Error::Aborted("AudioEncoder flush was aborted by reset or close".to_owned()),
            "AudioEncoder flush was aborted by reset or close",
        ),
        (
            Error::Encoding("Opus decoding failed: corrupted stream".to_owned()),
            "Opus decoding failed: corrupted stream",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(error.to_string(), expected, "{error:?} の Display");
    }
}

#[test]
fn libyuv_error_display_includes_libyuv_message() {
    // 検証を通った後の libyuv の失敗は公開 API からは 2^31 バイト以上の入力でしか起きないため、
    // 実際に失敗する libyuv の呼び出し (ソースのストライドが幅より短い CopyPlane) でエラーを得る
    let libyuv_error = shiguredo_libyuv::copy_plane(&[], 0, &mut [], 0, ImageSize::new(1, 1))
        .expect_err("ストライドが幅より短い CopyPlane は失敗すること");
    let libyuv_message = libyuv_error.to_string();
    assert!(
        libyuv_message.contains("CopyPlane"),
        "libyuv のエラーのメッセージが失敗した関数を含むこと: {libyuv_message}"
    );

    // Display は libyuv のエラーの内容を含む
    let error = Error::from(libyuv_error);
    assert_eq!(error.to_string(), format!("libyuv error: {libyuv_message}"));
    // 内容を Display に含めるため、連鎖するエラーとしては返さず、表示する側で同じ内容が二重に出ないようにする
    assert!(
        std::error::Error::source(&error).is_none(),
        "Libyuv は source を持たないこと"
    );
}

#[test]
fn worker_thread_error_display_includes_io_error() {
    // スレッドを起動できなかったことを示す接頭辞に続けて、OS のエラーの内容を含む
    let io_error = std::io::Error::new(std::io::ErrorKind::OutOfMemory, "out of memory");
    let error = Error::WorkerThread(io_error);
    assert_eq!(
        error.to_string(),
        "failed to spawn worker thread: out of memory"
    );
    // Libyuv と同じく、内容を Display に含めるため source は返さない
    assert!(
        std::error::Error::source(&error).is_none(),
        "WorkerThread は source を持たないこと"
    );
}

#[test]
fn error_is_send_and_sync() {
    // Python の例外に変換するまでにスレッドをまたげるよう、Send と Sync であることをコンパイル時に確かめる
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Error>();
}
