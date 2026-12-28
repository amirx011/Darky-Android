#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    darky_app::fuzz_api::helper_decode_request(data);
    darky_app::fuzz_api::helper_decode_response(data);

    let lossy = String::from_utf8_lossy(data);
    darky_app::fuzz_api::helper_parse_shell_words(&lossy);
    darky_app::fuzz_api::helper_arguments(&lossy);
});
