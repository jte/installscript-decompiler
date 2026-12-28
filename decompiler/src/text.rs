//! The code page of a script's strings.
//!
//! The compiler copies string literals from the source byte for byte, so they
//! are in the ANSI code page of the machine the script was written on, and
//! nothing in the file says which one that was. The frontends read every
//! string as Windows-1252, which gives each byte a character of its own and
//! so loses nothing. Once the script is parsed, [`apply`] settles on a code
//! page (the caller's, or a guess from the strings themselves) and decodes
//! them again.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{
    BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS, UTF_8, WINDOWS_874, WINDOWS_1250, WINDOWS_1251,
    WINDOWS_1252, WINDOWS_1253, WINDOWS_1254, WINDOWS_1255, WINDOWS_1256, WINDOWS_1257,
    WINDOWS_1258,
};

use crate::Result;
use crate::debug::Section;
use crate::script::{Arg, Script};

/// The code page a script's strings were decoded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub name: &'static str,
    /// Guessed from the strings, as opposed to named by the caller.
    pub detected: bool,
}

/// How the frontends read a string before its code page is known.
pub fn provisional(bytes: &[u8]) -> String {
    WINDOWS_1252
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

/// The bytes a [`provisional`] string was read from.
fn original(s: &str) -> Vec<u8> {
    WINDOWS_1252.encode(s).0.into_owned()
}

/// Finds a code page by name: `windows-1251`, `cp1251`, `1251`, `shift_jis`…
pub fn lookup(label: &str) -> Result<&'static Encoding> {
    let label = label.trim();
    let lower = label.to_ascii_lowercase();
    let digits = ["windows-", "cp", "ms", ""]
        .iter()
        .find_map(|p| lower.strip_prefix(p))
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    let by_number = digits.and_then(|d| match d {
        "874" => Some(WINDOWS_874),
        "932" => Some(SHIFT_JIS),
        "936" => Some(GBK),
        "949" => Some(EUC_KR),
        "950" => Some(BIG5),
        "65001" => Some(UTF_8),
        _ => Encoding::for_label(format!("windows-{d}").as_bytes()),
    });
    by_number
        .or_else(|| Encoding::for_label(label.as_bytes()))
        // Strings are stored as bytes; these are not byte encodings.
        .filter(|e| e.is_ascii_compatible())
        .ok_or_else(|| {
            format!(
                "Unknown text encoding {label:?}. Use a code page such as windows-1251, \
windows-1250, shift_jis, gbk, big5 or euc-kr."
            )
        })
}

/// The Windows code page for the script a guess points to. The detector
/// also knows the ISO, DOS and Unix encodings of each script, which
/// InstallShield, a Windows program, never wrote.
fn ansi_code_page(guess: &'static Encoding) -> &'static Encoding {
    match guess.name() {
        "KOI8-R" | "KOI8-U" | "IBM866" | "ISO-8859-5" => WINDOWS_1251,
        "ISO-8859-2" | "ISO-8859-16" => WINDOWS_1250,
        "ISO-8859-7" => WINDOWS_1253,
        "ISO-8859-8" | "ISO-8859-8-I" => WINDOWS_1255,
        "ISO-8859-6" => WINDOWS_1256,
        "ISO-8859-4" | "ISO-8859-13" => WINDOWS_1257,
        "EUC-JP" | "ISO-2022-JP" => SHIFT_JIS,
        "gb18030" => GBK,
        _ => {
            let ansi = [
                WINDOWS_874,
                WINDOWS_1250,
                WINDOWS_1251,
                WINDOWS_1253,
                WINDOWS_1254,
                WINDOWS_1255,
                WINDOWS_1256,
                WINDOWS_1257,
                WINDOWS_1258,
                SHIFT_JIS,
                GBK,
                EUC_KR,
                BIG5,
                // A script saved as UTF-8 compiles to UTF-8 strings.
                UTF_8,
            ];
            if ansi.contains(&guess) {
                guess
            } else {
                WINDOWS_1252
            }
        }
    }
}

/// The code page of a string from InstallShield's own script library. It is
/// linked into most setups and names the setup types in German and Japanese
/// (標準, ｶｽﾀﾑ, ｺﾝﾊﾟｸﾄ, すべて) whatever language the setup itself is in, so
/// these say nothing about the rest of the script.
fn runtime_string(bytes: &[u8]) -> Option<&'static Encoding> {
    match bytes {
        b"Vollst\xe4ndig" => Some(WINDOWS_1252),
        b"SSL certificate common name (host name field) is incorrect\x97for example, if you \
entered www.server.com and the common name on the certificate says www.different.com." => {
            Some(WINDOWS_1252)
        }
        b"\x95\x57\x8f\x80"
        | b"\xb6\xbd\xc0\xd1"
        | b"\xba\xdd\xca\xdf\xb8\xc4"
        | b"\x82\xb7\x82\xd7\x82\xc4" => Some(SHIFT_JIS),
        _ => None,
    }
}

/// Guesses the code page of `strings`, all of which have non-ASCII bytes.
fn detect(strings: &[&[u8]]) -> &'static Encoding {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    for s in strings {
        detector.feed(s, false);
        detector.feed(b"\n", false);
    }
    detector.feed(b"", true);
    let guess = ansi_code_page(detector.guess(None, Utf8Detection::Allow));
    // A wrong guess shows as bytes that are no character in that code page;
    // Windows-1252 at least keeps every byte apart.
    let malformed = |s: &&[u8]| guess.decode_without_bom_handling(s).1;
    if strings.iter().any(malformed) {
        WINDOWS_1252
    } else {
        guess
    }
}

/// The strings of `script` that hold text: literals, and the paths recorded
/// by debug symbols. Names are identifiers, which are ASCII.
fn strings(script: &mut Script) -> Vec<&mut String> {
    let mut out = Vec::new();
    for f in &mut script.fns {
        for a in f.bbs.iter_mut().flat_map(|bb| &mut bb.actions) {
            for arg in &mut a.args {
                if let Arg::Str(s) = arg {
                    out.push(s);
                }
            }
        }
    }
    if let Section::External(path) = &mut script.debug_section {
        out.push(path);
    }
    if let Some(info) = &mut script.debug {
        out.extend(info.files.iter_mut());
    }
    out
}

/// Decodes the strings of a freshly parsed script as `encoding`, or as the
/// code page they appear to be in.
pub fn apply(script: &mut Script, encoding: Option<&'static Encoding>) {
    let mut texts = strings(script);
    texts.retain(|s| !s.is_ascii());
    if texts.is_empty() {
        return;
    }
    let mut own = Vec::new();
    for text in texts {
        let bytes = original(text);
        match runtime_string(&bytes) {
            Some(known) => *text = known.decode_without_bom_handling(&bytes).0.into_owned(),
            None => own.push((text, bytes)),
        }
    }
    if own.is_empty() {
        return;
    }
    let chosen = encoding.unwrap_or_else(|| {
        let raw: Vec<&[u8]> = own.iter().map(|(_, bytes)| bytes.as_slice()).collect();
        detect(&raw)
    });
    if chosen != WINDOWS_1252 {
        for (text, bytes) in own {
            *text = chosen.decode_without_bom_handling(&bytes).0.into_owned();
        }
    }
    script.text = Some(Used {
        name: chosen.name(),
        detected: encoding.is_none(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code page detected for `strings` once they are stored in `encoding`.
    fn detected(encoding: &'static Encoding, strings: &[&str]) -> &'static str {
        let bytes: Vec<Vec<u8>> = strings
            .iter()
            .map(|s| {
                let (bytes, _, unmappable) = encoding.encode(s);
                assert!(!unmappable, "{s} is not {}", encoding.name());
                bytes.into_owned()
            })
            .collect();
        let bytes: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
        detect(&bytes).name()
    }

    #[test]
    fn provisional_decoding_is_reversible() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(original(&provisional(&all)), all);
    }

    #[test]
    fn detects_code_pages() {
        let cases: [(&'static Encoding, &[&str]); 14] = [
            (WINDOWS_1251, &["Настройка видео", "Установка игры"]),
            (WINDOWS_1251, &["Да", "Нет", "Отмена"]),
            (
                WINDOWS_1250,
                &["Wybierz folder docelowy", "Zakończ", "Proszę czekać"],
            ),
            (
                WINDOWS_1250,
                &["Pokračovat", "Zrušit", "Instalace byla dokončena"],
            ),
            (WINDOWS_1253, &["Εγκατάσταση", "Άκυρο"]),
            (
                WINDOWS_1254,
                &["Kurulum tamamlandı", "İleri", "Vazgeç", "Lütfen bekleyiniz"],
            ),
            (WINDOWS_1255, &["התקנה", "ביטול"]),
            (WINDOWS_1256, &["تثبيت البرنامج", "إلغاء"]),
            (WINDOWS_874, &["ติดตั้งโปรแกรม", "ยกเลิก"]),
            (
                SHIFT_JIS,
                &["インストール先のフォルダを選択してください。", "キャンセル"],
            ),
            (GBK, &["请选择安装目录", "安装程序", "取消"]),
            (BIG5, &["請選擇安裝目錄", "安裝程式", "取消"]),
            (EUC_KR, &["설치를 계속하시겠습니까?", "취소"]),
            (UTF_8, &["Настройка видео"]),
        ];
        for (encoding, strings) in cases {
            assert_eq!(detected(encoding, strings), encoding.name(), "{strings:?}");
        }
    }

    #[test]
    fn western_scripts_stay_western() {
        let cases: [&[&str]; 8] = [
            &[
                "Möchten Sie die Installation jetzt abbrechen?",
                "Zurück",
                "Schließen",
            ],
            &[
                "Sélectionnez le répertoire de destination",
                "Terminé",
                "< Précédent",
            ],
            &["Instalación", "¿Desea continuar?", "Atrás"],
            &["Instalação concluída", "Não"],
            &["Fortsätt", "Nästa >"],
            &["Installazione già completata", "Sì"],
            &["Copyright © 1999 Acme"],
            &["Acme™ Setup", "½"],
        ];
        for strings in cases {
            assert_eq!(
                detected(WINDOWS_1252, strings),
                "windows-1252",
                "{strings:?}"
            );
        }
    }

    #[test]
    fn runtime_library_strings_keep_their_own_code_page() {
        for (bytes, text) in [
            (&b"Vollst\xe4ndig"[..], "Vollständig"),
            (b"\x95\x57\x8f\x80", "標準"),
            (b"\xb6\xbd\xc0\xd1", "ｶｽﾀﾑ"),
            (b"\xba\xdd\xca\xdf\xb8\xc4", "ｺﾝﾊﾟｸﾄ"),
            (b"\x82\xb7\x82\xd7\x82\xc4", "すべて"),
        ] {
            let encoding = runtime_string(bytes).unwrap();
            assert_eq!(encoding.decode_without_bom_handling(bytes).0, text);
        }
    }

    #[test]
    fn finds_code_pages_by_name() {
        for (label, name) in [
            ("windows-1251", "windows-1251"),
            ("CP1251", "windows-1251"),
            ("1250", "windows-1250"),
            ("932", "Shift_JIS"),
            ("cp936", "GBK"),
            ("sjis", "Shift_JIS"),
            ("utf-8", "UTF-8"),
        ] {
            assert_eq!(lookup(label).unwrap().name(), name, "{label}");
        }
        assert!(lookup("klingon").is_err());
        assert!(lookup("utf-16le").is_err());
    }
}
