//! Passwords generated for an administrator to hand over (`generate_password`).

use crate::platform::CoreError;

/// How many characters a generated password has.
pub const GENERATED_PASSWORD_LENGTH: usize = 16;
/// The web's: unambiguous letters, digits and symbols.
const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*";

/// One byte mapped into the charset, rejecting the values that would favour the start of it.
fn pick(byte: u8) -> Option<char> {
    let limit = 256 - 256 % CHARSET.len();
    let value = usize::from(byte);
    (value < limit).then(|| CHARSET[value % CHARSET.len()] as char)
}

/// A password from the OS's random source, without a weaker source to fall back on.
pub fn generate_password() -> Result<String, CoreError> {
    let mut password = String::with_capacity(GENERATED_PASSWORD_LENGTH);
    let mut bytes = [0u8; 32];
    while password.len() < GENERATED_PASSWORD_LENGTH {
        getrandom::fill(&mut bytes).map_err(|error| CoreError::Failed {
            message: format!("no random source: {error}"),
        })?;
        for byte in bytes {
            if let Some(character) = pick(byte) {
                password.push(character);
                if password.len() == GENERATED_PASSWORD_LENGTH {
                    break;
                }
            }
        }
    }
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn generated_passwords_have_the_length_and_charset() {
        let password = generate_password().unwrap();
        assert_eq!(password.len(), GENERATED_PASSWORD_LENGTH);
        assert!(password.bytes().all(|byte| CHARSET.contains(&byte)));
    }

    #[test]
    fn pick_uses_every_character_equally() {
        let mut counts = HashMap::new();
        for byte in u8::MIN..=u8::MAX {
            if let Some(character) = pick(byte) {
                *counts.entry(character).or_insert(0usize) += 1;
            }
        }
        let expected = 256 / CHARSET.len();
        assert_eq!(256 % CHARSET.len(), 0);
        assert_eq!(counts.len(), CHARSET.len());
        for &byte in CHARSET {
            assert_eq!(counts.get(&char::from(byte)), Some(&expected));
        }
    }

    #[test]
    fn two_generated_passwords_differ() {
        assert_ne!(generate_password().unwrap(), generate_password().unwrap());
    }
}
