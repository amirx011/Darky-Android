#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let raw = String::from_utf8_lossy(data);
    darky_app::fuzz_api::config_json(&raw);
    darky_app::fuzz_api::keybar_properties(&raw);
    darky_app::fuzz_api::ssh_config(&raw);
});
