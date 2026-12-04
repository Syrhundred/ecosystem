//! Строго типизированные идентификаторы. На проводе — UUID в lowercase-hex
//! с дефисами; невалидная строка отвергается уже при десериализации.

use std::fmt;

use serde::{Deserialize, Serialize};

/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, только `[0-9a-f]`.
pub fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, &c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

macro_rules! uuid_newtype {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Новый случайный UUID v4.
            pub fn random() -> Self {
                Self(uuid::Uuid::new_v4().hyphenated().to_string())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// 16 сырых байт (для бинарного заголовка FILE_CHUNK).
            pub fn to_bytes(&self) -> [u8; 16] {
                *uuid::Uuid::parse_str(&self.0).expect("validated on construction").as_bytes()
            }

            pub fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(uuid::Uuid::from_bytes(bytes).hyphenated().to_string())
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;
            fn try_from(s: String) -> Result<Self, Self::Error> {
                if is_uuid(&s) {
                    Ok(Self(s))
                } else {
                    Err(format!("expected lowercase UUID, got {s:?}"))
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::try_from(s.to_owned())
            }
        }

        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

uuid_newtype!(
    /// Стабильный идентификатор устройства.
    DeviceId
);
uuid_newtype!(
    /// Идентификатор сообщения.
    MessageId
);
uuid_newtype!(
    /// Идентификатор передачи файлов.
    TransferId
);

/// Lowercase-hex SHA-256 (64 символа).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Hex(String);

impl Sha256Hex {
    pub fn from_digest(digest: &[u8]) -> Self {
        Self(to_hex(digest))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Sha256Hex {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        if s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            Ok(Self(s))
        } else {
            Err("expected lowercase hex SHA-256".into())
        }
    }
}

impl From<Sha256Hex> for String {
    fn from(v: Sha256Hex) -> String {
        v.0
    }
}

impl fmt::Display for Sha256Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_validation() {
        assert!(is_uuid("3f2a8c10-6a51-4c1e-9b3d-2f6e7a8b9c0d"));
        assert!(!is_uuid("3F2A8C10-6A51-4C1E-9B3D-2F6E7A8B9C0D"));
        assert!(!is_uuid("3f2a8c10-6a51-4c1e-9b3d-2f6e7a8b9c0"));
        assert!(!is_uuid("3f2a8c10x6a51-4c1e-9b3d-2f6e7a8b9c0d"));
        assert!(is_uuid(DeviceId::random().as_str()));
    }

    #[test]
    fn bytes_roundtrip() {
        let id = TransferId::random();
        assert_eq!(TransferId::from_bytes(id.to_bytes()), id);
    }
}
