use super::*;

fn fp64() -> Fp64 {
    Fp64::from_index(0).expect("o polinômio 0 existe")
}

#[test]
fn the_fingerprint_of_nothing_is_the_seed_polynomial() {
    assert_eq!(fp64().new_fp(), 0x9114_98ae_0e66_bad6);
}

#[test]
fn an_index_outside_the_table_has_no_polynomial() {
    assert!(Fp64::from_index(131).is_none());
    assert!(Fp64::from_index(130).is_some());
}

#[test]
fn extending_by_an_int_is_extending_by_its_four_bytes_low_first() {
    let fp64 = fp64();
    let by_bytes = [0x78u8, 0x56, 0x34, 0x12]
        .iter()
        .fold(fp64.new_fp(), |fp, &b| fp64.step_table(fp, b));
    assert_eq!(fp64.extend_int(fp64.new_fp(), 0x1234_5678), by_bytes);
}

#[test]
fn a_char_enters_by_its_low_byte_only() {
    let fp64 = fp64();
    assert_eq!(
        fp64.extend_char(fp64.new_fp(), 0x0141),
        fp64.extend_char(fp64.new_fp(), 0x0041)
    );
}

#[test]
fn a_string_is_its_utf16_units() {
    let fp64 = fp64();
    let by_units = "aé😀"
        .encode_utf16()
        .fold(fp64.new_fp(), |fp, unit| fp64.step_table(fp, unit as u8));
    assert_eq!(fp64.extend_str(fp64.new_fp(), "aé😀"), by_units);
}

fn by_bytes(fp64: &Fp64, mut fp: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        fp = fp64.step_table(fp, byte);
    }
    fp
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next() >> 24) as u8).collect()
    }
}

#[test]
fn wide_steps_equal_the_byte_path_for_every_length_up_to_64_and_every_start_state() {
    let fp64 = fp64();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for len in 0..=64 {
        for prefix in 0..16 {
            let start = by_bytes(&fp64, fp64.new_fp(), &rng.bytes(prefix));
            let data = rng.bytes(len);
            assert_eq!(
                fp64.extend_bytes(start, &data),
                by_bytes(&fp64, start, &data),
                "length {len} after a prefix of {prefix} bytes"
            );
        }
    }
}

#[test]
fn wide_steps_equal_the_byte_path_on_random_inputs_up_to_4_kib() {
    let fp64 = fp64();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..4000 {
        let start = rng.next();
        let len = (rng.next() % 4097) as usize;
        let data = rng.bytes(len);
        assert_eq!(
            fp64.extend_bytes(start, &data),
            by_bytes(&fp64, start, &data)
        );
    }
}

#[test]
fn the_empty_input_leaves_the_fingerprint_alone() {
    let fp64 = fp64();
    assert_eq!(fp64.extend_bytes(fp64.new_fp(), &[]), fp64.new_fp());
    assert_eq!(fp64.extend_str(fp64.new_fp(), ""), fp64.new_fp());
}

#[test]
fn int_long_and_kind_with_int_equal_the_byte_path_from_any_state() {
    let fp64 = fp64();
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for _ in 0..20_000 {
        let start = rng.next();
        let int = rng.next() as i32;
        let long = rng.next() as i64;
        let kind = (rng.next() >> 8) as u8;
        assert_eq!(
            fp64.extend_int(start, int),
            by_bytes(&fp64, start, &int.to_le_bytes())
        );
        assert_eq!(
            fp64.extend_long(start, long),
            by_bytes(&fp64, start, &long.to_le_bytes())
        );
        let mut five = vec![kind];
        five.extend_from_slice(&int.to_le_bytes());
        assert_eq!(
            fp64.extend_byte_int(start, kind, int),
            by_bytes(&fp64, start, &five)
        );
        assert_eq!(
            fp64.extend_byte_byte(start, kind, b't'),
            by_bytes(&fp64, start, &[kind, b't'])
        );
    }
}

#[test]
fn a_string_of_any_length_equals_its_units_by_the_byte_path() {
    let fp64 = fp64();
    let mut rng = Rng(0x94D0_49BB_1331_11EB);
    for len in 0..=40 {
        let text: String = (0..len)
            .map(|_| char::from_u32(0x20 + (rng.next() % 0x2000) as u32).unwrap_or('?'))
            .collect();
        let start = rng.next();
        let by_units = text
            .encode_utf16()
            .fold(start, |fp, unit| fp64.step_table(fp, unit as u8));
        assert_eq!(fp64.extend_str(start, &text), by_units, "length {len}");
    }
}

#[test]
fn all_131_polys_match_table_and_frozen_string_cache() {
    let _gate = tla_intern::exclusive();
    tla_intern::reset();
    let samples = [
        "",
        "a",
        "ab",
        "abc",
        "abcd",
        "floor",
        "direction",
        "doorsOpen",
        "Stationary",
        "a_very_long_identifier_for_gf2_linearity_verification_1234567890",
        "aé😀",
    ];
    let toks: Vec<(tla_intern::Tok, &str)> = samples
        .iter()
        .map(|&s| (tla_intern::intern(s), s))
        .collect();
    let mut rng = Rng(0x517C_C1B7_2722_0A95);
    for idx in 0..POLYS.len() {
        let fp = Fp64::from_index(idx).expect("poly");
        fp.freeze_interned();
        for &(tok, text) in &toks {
            let start = rng.next();
            let expected = {
                let mut ref_fp = fp.step_table(start, crate::kind::STRINGVALUE);
                let u16_len = text.encode_utf16().count() as i32;
                for b in u16_len.to_le_bytes() {
                    ref_fp = fp.step_table(ref_fp, b);
                }
                for u in text.encode_utf16() {
                    ref_fp = fp.step_table(ref_fp, u as u8);
                }
                ref_fp
            };
            assert_eq!(
                fp.extend_str_tok(start, tok),
                expected,
                "poly {idx} text {text:?}"
            );
        }
        let late = tla_intern::intern("late_dynamic_string");
        let start = rng.next();
        assert_eq!(
            fp.extend_str_tok(start, late),
            fp.extend_string_value(start, "late_dynamic_string")
        );
    }
}
