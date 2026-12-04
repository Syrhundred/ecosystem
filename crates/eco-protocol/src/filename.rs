//! Санитизация имён файлов из `FileMeta.name` — они приходят из сети и
//! недоверенны. Алгоритм идентичен `packages/protocol/src/filename.ts`
//! (векторы: `fixtures/protocol/filename-vectors.json`):
//!
//! 1. Берём последний компонент пути (разделители `/` и `\`).
//! 2. Управляющие символы (U+0000–U+001F, U+007F) и `<>:"|?*` → `_`.
//! 3. Обрезаем пробелы (только U+0020) с обеих сторон и точки справа
//!    (Windows молча их отбрасывает, что даёт коллизии имён).
//! 4. Больше 200 байт UTF-8 → укорачиваем основу по границе символа,
//!    сохраняя расширение (последняя `.` не в начале, расширение ≤ 20 байт),
//!    затем снова шаг 3.
//! 5. Пусто, `.` или `..` → `file`.
//! 6. Зарезервированные в Windows имена (`CON`, `NUL`, `COM1`…, по части до
//!    первой точки, без учёта регистра) → префикс `_`.

pub const MAX_NAME_BYTES: usize = 200;
const MAX_EXT_BYTES: usize = 20;

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn sanitize_file_name(input: &str) -> String {
    let last = input.rsplit(['/', '\\']).next().unwrap_or("");

    let replaced: String = last
        .chars()
        .map(|c| if (c as u32) < 0x20 || c == '\u{7f}' || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();

    let mut name = trim(&replaced).to_owned();
    if name.len() > MAX_NAME_BYTES {
        name = trim(&truncate(&name)).to_owned();
    }
    if name.is_empty() || name == "." || name == ".." {
        name = "file".into();
    }

    let stem = name.split('.').next().unwrap_or("");
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        name.insert(0, '_');
    }
    name
}

fn trim(s: &str) -> &str {
    s.trim_matches(' ').trim_end_matches(['.', ' '])
}

fn truncate(name: &str) -> String {
    let ext = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= MAX_EXT_BYTES => &name[i..],
        _ => "",
    };
    let stem = &name[..name.len() - ext.len()];
    let budget = MAX_NAME_BYTES - ext.len();
    let mut cut = 0;
    for (i, c) in stem.char_indices() {
        if i + c.len_utf8() > budget {
            break;
        }
        cut = i + c.len_utf8();
    }
    format!("{}{ext}", &stem[..cut])
}
