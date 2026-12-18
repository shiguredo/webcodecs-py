#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // 任意のバイト列で panic せず Result で戻ることを確かめる
    let _ = webcodecs_core::hevc::parse_hevc_description(data);
});
