#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tla_metal::{available, HashKernel};
use tla_value::Fp64;

#[test]
fn metal_extend_bytes_matches_the_host_fp64() {
    if !available() {
        return;
    }
    let fp64 = Fp64::from_index(0).expect("poly 0");
    let mut kernel = HashKernel::new(&fp64).expect("hash kernel");
    let payloads: [&[u8]; 4] = [
        &[],
        &[1, 2, 3],
        &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0xaa, 0xbb],
    ];
    let mut bytes = Vec::new();
    let mut offsets = vec![0u32];
    let mut expected = Vec::new();
    for payload in payloads {
        bytes.extend_from_slice(payload);
        offsets.push(bytes.len() as u32);
        expected.push(fp64.extend_bytes(fp64.new_fp(), payload));
    }
    let mut got = Vec::new();
    kernel.hash_batch(&bytes, &offsets, &mut got).expect("hash");
    assert_eq!(got, expected);
}
