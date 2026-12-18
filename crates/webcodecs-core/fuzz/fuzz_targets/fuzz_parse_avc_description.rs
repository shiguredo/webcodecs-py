#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // 任意のバイト列で panic せず Result で戻ることを確かめる
    let _ = webcodecs_core::avc::parse_avc_description(data);
});
