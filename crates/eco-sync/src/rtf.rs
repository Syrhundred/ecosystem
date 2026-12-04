//! RTF → простой текст.
//!
//! «Получить буфер обмена» в «Командах» iOS отдаёт **форматированный** вариант
//! содержимого, то есть RTF. Его байты — валидный UTF-8, поэтому в
//! [`crate::shortcuts::content_from_bytes`] он проходил проверку на текст, и в
//! буфер компьютера вместо «LOREM IPSUM» попадала строка
//! `{\rtf1\ansi…LOREM IPSUM}`.
//!
//! Полноценный парсер RTF здесь не нужен и только мешал бы: команда присылает
//! короткий фрагмент, от которого требуется одно — текст. Поэтому разбираются
//! группы, управляющие слова и escape-последовательности, а оформление
//! отбрасывается вместе с группами-«назначениями» (таблицы шрифтов, картинки).

/// Группы, чьё содержимое не является текстом документа. `\*` помечает то же
/// самое для расширений, которых мы не знаем.
const IGNORED_DESTINATIONS: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "listtable",
    "listoverridetable",
    "filetbl",
    "revtbl",
    "rsidtbl",
    "xmlnstbl",
    "latentstyles",
    "info",
    "pict",
    "object",
    "themedata",
    "colorschememapping",
    "datastore",
    "generator",
    "header",
    "footer",
    "footnote",
    "annotation",
];

/// Верхняя половина cp1252: от Latin-1 она отличается только диапазоном
/// 0x80–0x9F, и именно её объявляет iOS (`\ansicpg1252`).
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}',
    '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}',
    '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Сигнатура RTF: спецификация требует начинать документ с `{\rtf<версия>`.
pub fn looks_like_rtf(bytes: &[u8]) -> bool {
    bytes.starts_with(br"{\rtf")
}

/// Состояние группы: наследуется вложенными и восстанавливается на `}`.
#[derive(Clone, Copy)]
struct Group {
    /// Сколько символов запасного представления идёт после `\uN` (`\ucN`).
    uc: usize,
    /// Группа не даёт текста.
    ignored: bool,
}

/// Накопитель текста. Вынесен отдельно, потому что после `\uN` нужно молча
/// съесть запасное представление символа, а оно выглядит как обычный текст.
struct Out {
    text: String,
    skip: usize,
}

impl Out {
    /// Символ из тела документа: попадает под пропуск после `\uN`.
    fn push(&mut self, c: char, ignored: bool) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if !ignored {
            self.text.push(c);
        }
    }

    /// Результат управляющего слова (`\par`, `\uN`, `\emdash`): сам по себе
    /// запасным представлением не является, поэтому пропуск его не касается.
    fn emit(&mut self, c: char, ignored: bool) {
        if !ignored {
            self.text.push(c);
        }
    }
}

/// Достаёт из RTF простой текст. Неизвестная разметка молча отбрасывается:
/// лучше отдать текст без оформления, чем ничего.
pub fn to_plain_text(src: &str) -> String {
    let mut out = Out { text: String::new(), skip: 0 };
    let mut stack = vec![Group { uc: 1, ignored: false }];
    // Кодовая страница для `\'hh`; до объявления считаем cp1252 — её шлёт iOS.
    let mut codepage: i64 = 1252;
    // Эмодзи приходят парой суррогатов (`\u-10179 ?\u-8704 ?`), старший ждёт младшего.
    let mut pending_high: Option<u32> = None;
    let mut chars = src.chars().peekable();

    while let Some(c) = chars.next() {
        let top = *stack.last().expect("stack is never empty");
        match c {
            '{' => {
                out.skip = 0;
                stack.push(top);
            }
            '}' => {
                out.skip = 0;
                if stack.len() > 1 {
                    stack.pop();
                }
            }
            // Переводы строк в разметке — оформление исходника, а не текст:
            // перенос абзаца выражается через `\par`.
            '\r' | '\n' => {}
            '\\' => match chars.peek().copied() {
                Some(next) if next.is_ascii_alphabetic() => {
                    let mut word = String::new();
                    while let Some(&c) = chars.peek() {
                        if c.is_ascii_alphabetic() {
                            word.push(c);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let mut digits = String::new();
                    if chars.peek() == Some(&'-') {
                        digits.push('-');
                        chars.next();
                    }
                    while let Some(&c) = chars.peek() {
                        if c.is_ascii_digit() {
                            digits.push(c);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    // Единственный пробел после слова — разделитель, не текст.
                    if chars.peek() == Some(&' ') {
                        chars.next();
                    }
                    let param = digits.parse::<i64>().ok();
                    apply_word(&word, param, stack.last_mut().unwrap(), &mut out, &mut codepage, &mut pending_high);
                }
                Some(escaped) => {
                    chars.next();
                    match escaped {
                        '\\' | '{' | '}' => out.push(escaped, top.ignored),
                        '\'' => {
                            let hex: String = (0..2).filter_map(|_| chars.next()).collect();
                            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                                out.push(decode_byte(byte, codepage), top.ignored);
                            }
                        }
                        // `\*` — «эту группу можно не понимать»: так помечают
                        // расширения вроде `{\*\generator …}`.
                        '*' => stack.last_mut().unwrap().ignored = true,
                        '~' => out.push('\u{00A0}', top.ignored),
                        '_' => out.push('\u{2011}', top.ignored),
                        // Мягкий перенос — подсказка вёрстке, в тексте его нет.
                        '-' => {}
                        // `\` перед переводом строки — то же, что `\par`.
                        '\r' | '\n' => out.emit('\n', top.ignored),
                        _ => {}
                    }
                }
                None => {}
            },
            _ => out.push(c, top.ignored),
        }
    }

    out.text
}

/// Управляющее слово. Всё, что не про текст (шрифты, отступы, цвета),
/// сюда не попадает и отбрасывается вызывающим.
fn apply_word(word: &str, param: Option<i64>, group: &mut Group, out: &mut Out, codepage: &mut i64, pending_high: &mut Option<u32>) {
    let ignored = group.ignored;
    match word {
        "par" | "line" | "sect" | "page" => out.emit('\n', ignored),
        "tab" => out.emit('\t', ignored),
        "emdash" => out.emit('\u{2014}', ignored),
        "endash" => out.emit('\u{2013}', ignored),
        "lquote" => out.emit('\u{2018}', ignored),
        "rquote" => out.emit('\u{2019}', ignored),
        "ldblquote" => out.emit('\u{201C}', ignored),
        "rdblquote" => out.emit('\u{201D}', ignored),
        "bullet" => out.emit('\u{2022}', ignored),
        "ansicpg" => *codepage = param.unwrap_or(1252),
        "uc" => group.uc = param.unwrap_or(1).max(0) as usize,
        "u" => {
            // Параметр — знаковое 16-битное: значения выше 0x7FFF приходят
            // отрицательными.
            let raw = param.unwrap_or(0);
            let code = if raw < 0 { (raw + 65536) as u32 } else { raw as u32 };
            match code {
                0xD800..=0xDBFF => *pending_high = Some(code),
                0xDC00..=0xDFFF => {
                    if let Some(high) = pending_high.take() {
                        let combined = 0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00);
                        if let Some(c) = char::from_u32(combined) {
                            out.emit(c, ignored);
                        }
                    }
                }
                _ => {
                    // Старший суррогат без младшего — битая последовательность,
                    // её нечем восстановить.
                    *pending_high = None;
                    if let Some(c) = char::from_u32(code) {
                        out.emit(c, ignored);
                    }
                }
            }
            out.skip = group.uc;
        }
        _ if IGNORED_DESTINATIONS.contains(&word) => group.ignored = true,
        _ => {}
    }
}

/// `\'hh` — байт в объявленной кодовой странице. Поддержана та, которую шлёт
/// iOS; для остальных остаётся Latin-1, где байт совпадает с кодом символа.
fn decode_byte(byte: u8, codepage: i64) -> char {
    if codepage == 1252 && (0x80..=0x9F).contains(&byte) {
        CP1252_HIGH[(byte - 0x80) as usize]
    } else {
        byte as char
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_signature() {
        assert!(looks_like_rtf(br"{\rtf1\ansi}"));
        assert!(!looks_like_rtf(b"{\"json\": 1}"));
        assert!(!looks_like_rtf(b"LOREM IPSUM"));
    }

    /// То, что реально прислали «Команды» с iPhone.
    #[test]
    fn extracts_text_from_ios_clipboard() {
        let rtf = concat!(
            "{\\rtf1\\ansi\\ansicpg1252\\cocoartf2870\n",
            "\\cocoatextscaling1\\cocoaplatform1{\\fonttbl\\f0\\fnil\\fcharset0 .SFUI-Regular;}\n",
            "\\f0 \\cf0 LOREM IPSUM}"
        );
        assert_eq!(to_plain_text(rtf), "LOREM IPSUM");
    }

    #[test]
    fn keeps_paragraphs_and_tabs() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi first\par second\tab third}"), "first\nsecond\tthird");
    }

    #[test]
    fn unescapes_braces_and_backslash() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi \{a\\b\}}"), "{a\\b}");
    }

    /// Кириллица приходит как `\uN` с запасным `?`, который нельзя показывать.
    #[test]
    fn decodes_unicode_escapes() {
        let rtf = r"{\rtf1\ansi\ansicpg1252 \u1055 ?\u1088 ?\u1080 ?\u1074 ?\u1077 ?\u1090 ?}";
        assert_eq!(to_plain_text(rtf), "Привет");
    }

    /// Эмодзи — пара суррогатов UTF-16.
    #[test]
    fn combines_surrogate_pairs() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi \u-10179 ?\u-8576 ?}"), "🚀");
    }

    #[test]
    fn respects_uc_skip_length() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi\uc3 \u1055 ???!}"), "П!");
    }

    #[test]
    fn decodes_cp1252_bytes() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi\ansicpg1252 caf\'e9 \'97 \'80}"), "café — €");
    }

    /// Таблицы шрифтов и `\*`-расширения не должны попадать в текст.
    #[test]
    fn drops_destination_groups() {
        let rtf = r"{\rtf1\ansi{\fonttbl\f0\fnil Helvetica;}{\*\generator Riched20 10.0;}\f0 body}";
        assert_eq!(to_plain_text(rtf), "body");
    }

    /// Группа кончилась — отбрасывание вместе с ней.
    #[test]
    fn ignored_group_does_not_leak_outward() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi a{\fonttbl Helvetica;}b}"), "ab");
    }

    #[test]
    fn survives_truncated_input() {
        assert_eq!(to_plain_text(r"{\rtf1\ansi tail\"), "tail");
        assert_eq!(to_plain_text(r"{\rtf1\ansi \'"), "");
        assert_eq!(to_plain_text(""), "");
    }
}
