//! Shared test inputs. The small fixtures are also committed under `tests/fixtures/`
//! (see `fixtures.rs`); the large one is only generated.

/// Name and exact bytes of every small fixture.
pub fn small_fixtures() -> Vec<(&'static str, Vec<u8>)> {
    let utf16 = |text: &str, little: bool, bom: bool| {
        let mut out = Vec::new();
        if bom {
            out.extend(if little { [0xFF, 0xFE] } else { [0xFE, 0xFF] });
        }
        for unit in text.encode_utf16() {
            out.extend(if little {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            });
        }
        out
    };
    let text = "first\nsecond\nthird\n";
    vec![
        ("lf.txt", text.as_bytes().to_vec()),
        ("crlf.txt", text.replace('\n', "\r\n").into_bytes()),
        ("cr.txt", text.replace('\n', "\r").into_bytes()),
        ("mixed.txt", b"lf\ncrlf\r\ncr\rlast".to_vec()),
        ("no_final_newline.txt", b"first\nsecond".to_vec()),
        ("empty.txt", Vec::new()),
        ("only_newlines.txt", b"\n\n\n".to_vec()),
        (
            "utf8_bom.txt",
            [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        ),
        ("utf16le.txt", utf16(text, true, true)),
        ("utf16be.txt", utf16(text, false, true)),
        ("latin1.txt", b"caf\xE9\nna\xEFve\n".to_vec()),
        ("tabs.txt", b"\tindent\n\t\ttwo\ntab\tinside\n".to_vec()),
        (
            "cjk.txt",
            "日本語のテキスト\n中文文本\n한국어\n".as_bytes().to_vec(),
        ),
        (
            "emoji.txt",
            "smile 😀\nfamily 👨‍👩‍👧\nflag 🇮🇹\n".as_bytes().to_vec(),
        ),
        ("binary.bin", vec![0, 1, 2, 0xFF, 0, 0x80, 0x7F, 0]),
    ]
}

/// 20,000 distinct lines, for size and speed checks (not committed).
pub fn lines_20k() -> String {
    (0..20_000)
        .map(|i| format!("line {i}: let value_{i} = compute({i});\n"))
        .collect()
}
