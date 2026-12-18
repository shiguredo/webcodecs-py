#![no_main]

use libfuzzer_sys::fuzz_target;
use webcodecs_core::nal::LengthSize;

fuzz_target!(|data: &[u8]| {
    // 長さの幅 1 / 2 / 4 のすべてで、任意のバイト列が panic しないことを確かめる
    for length_size in [
        LengthSize::OneByte,
        LengthSize::TwoBytes,
        LengthSize::FourBytes,
    ] {
        let _ = webcodecs_core::nal::annexb_to_length_prefixed(data, length_size);
    }
});
