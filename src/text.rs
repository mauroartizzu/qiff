//! Reading and writing text files without damaging them: byte order marks and non-UTF-8
//! encodings survive a load and save unchanged (B03).

/// How a file's bytes map to text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// Fallback for bytes that are not valid UTF-8 (a superset of Latin-1).
    Windows1252,
}

/// The encoding plus whether the file starts with a byte order mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub bom: bool,
}

impl Default for Format {
    fn default() -> Self {
        Format {
            encoding: Encoding::Utf8,
            bom: false,
        }
    }
}

impl Format {
    pub fn name(&self) -> &'static str {
        match (self.encoding, self.bom) {
            (Encoding::Utf8, false) => "UTF-8",
            (Encoding::Utf8, true) => "UTF-8 with BOM",
            (Encoding::Utf16Le, _) => "UTF-16 LE",
            (Encoding::Utf16Be, _) => "UTF-16 BE",
            (Encoding::Windows1252, _) => "Windows-1252",
        }
    }
}

pub struct Decoded {
    pub text: String,
    pub format: Format,
    /// Some bytes could not be decoded and were replaced, so saving would damage the file.
    pub lossy: bool,
}

const BOM_UTF8: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Detects a BOM, then UTF-8, then falls back to Windows-1252.
pub fn decode(bytes: &[u8]) -> Decoded {
    let (encoding, bom, body) = if let Some(rest) = bytes.strip_prefix(&BOM_UTF8) {
        (Encoding::Utf8, true, rest)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (Encoding::Utf16Le, true, rest)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (Encoding::Utf16Be, true, rest)
    } else if std::str::from_utf8(bytes).is_ok() {
        (Encoding::Utf8, false, bytes)
    } else {
        (Encoding::Windows1252, false, bytes)
    };
    let (text, lossy) = match encoding {
        Encoding::Utf8 => match std::str::from_utf8(body) {
            Ok(text) => (text.to_owned(), false),
            Err(_) => (String::from_utf8_lossy(body).into_owned(), true),
        },
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|pair| match encoding {
                    Encoding::Utf16Le => u16::from_le_bytes([pair[0], pair[1]]),
                    _ => u16::from_be_bytes([pair[0], pair[1]]),
                })
                .collect();
            let text = String::from_utf16(&units);
            let odd = body.len() % 2 != 0;
            match text {
                Ok(text) => (text, odd),
                Err(_) => (String::from_utf16_lossy(&units), true),
            }
        }
        Encoding::Windows1252 => {
            let (text, had_errors) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(body);
            (text.into_owned(), had_errors)
        }
    };
    Decoded {
        text,
        format: Format { encoding, bom },
        lossy,
    }
}

/// The inverse of [`decode`]. Fails instead of writing replacement characters.
pub fn encode(text: &str, format: &Format) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() + 4);
    match format.encoding {
        Encoding::Utf8 => {
            if format.bom {
                out.extend(BOM_UTF8);
            }
            out.extend(text.as_bytes());
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let little = format.encoding == Encoding::Utf16Le;
            if format.bom {
                out.extend(if little { [0xFF, 0xFE] } else { [0xFE, 0xFF] });
            }
            for unit in text.encode_utf16() {
                out.extend(if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
        }
        Encoding::Windows1252 => {
            let (bytes, _, unmappable) = encoding_rs::WINDOWS_1252.encode(text);
            if unmappable {
                return Err(
                    "contains characters Windows-1252 cannot represent; save it as UTF-8 instead"
                        .into(),
                );
            }
            out.extend(bytes.iter());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8]) -> Decoded {
        let d = decode(bytes);
        assert_eq!(encode(&d.text, &d.format).unwrap(), bytes, "{:?}", d.format);
        d
    }

    #[test]
    fn every_encoding_round_trips_byte_for_byte() {
        let utf16 = |text: &str, le: bool| {
            let mut out = if le {
                vec![0xFF, 0xFE]
            } else {
                vec![0xFE, 0xFF]
            };
            for u in text.encode_utf16() {
                out.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
            }
            out
        };
        assert_eq!(round_trip(b"plain\r\ntext\n").format.name(), "UTF-8");
        assert_eq!(
            round_trip(b"\xEF\xBB\xBFbom\n").format.name(),
            "UTF-8 with BOM"
        );
        assert_eq!(
            round_trip(&utf16("héllo 😀\n", true)).format.name(),
            "UTF-16 LE"
        );
        assert_eq!(
            round_trip(&utf16("héllo\n", false)).format.name(),
            "UTF-16 BE"
        );
        let latin = round_trip(b"caf\xE9 \x93quoted\x94\n");
        assert_eq!(latin.format.name(), "Windows-1252");
        assert_eq!(latin.text, "café \u{201C}quoted\u{201D}\n");
        assert!(!latin.lossy);
        assert!(round_trip(b"").format == Format::default());
    }

    #[test]
    fn damaged_utf16_is_flagged_lossy_and_unencodable_text_is_refused() {
        assert!(decode(&[0xFF, 0xFE, 0x00, 0xD8]).lossy, "lone surrogate");
        assert!(decode(&[0xFF, 0xFE, 0x41, 0x00, 0x42]).lossy, "odd length");
        let latin = Format {
            encoding: Encoding::Windows1252,
            bom: false,
        };
        assert!(encode("日本", &latin).is_err());
    }
}
