// SPDX-License-Identifier: GPL-3.0-only

//! Pure-Rust native core for BiancaBoard (clipboard privacy + dictionary/proximity/suggestion engine).
//!
//! Exports `libbiancaboard_core.so` (`cdylib` for `ClipboardPrivacyNative`) and `rlib`
//! consumed directly by the pure-Rust `jni-latinime` crate (`libjni_latinime.so`).

pub mod char_utils;
pub mod defines;
pub mod dict_reader;
pub mod dict_utils;
pub mod dictionary;
pub mod edit_distance;
pub mod forgetting_curve;
pub mod geometry;
pub mod os_utils;
pub mod probability_utils;
pub mod proximity;
pub mod suggest_engine;
pub mod suggest_policy;
pub mod v402_dict;
pub mod ver4_dict;

#[cfg(target_os = "android")]
use jni::{
    objects::{JClass, JString},
    sys::{jboolean, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};

/// Returns `true` if `text` matches any sensitive clipboard pattern:
/// standalone/grouped OTP codes, Luhn-valid payment card numbers, JWTs,
/// PEM/SSH/PGP private key headers, or Bearer / known API secret tokens.
pub fn is_sensitive_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    is_otp_code(trimmed)
        || is_payment_card_number(trimmed)
        || is_jwt_token(trimmed)
        || is_private_key(trimmed)
        || is_bearer_or_secret_token(trimmed)
}

/// Detects standalone 4-8 ASCII digit OTP codes or grouped `NNN-NNN` / `NNN NNN` codes.
pub fn is_otp_code(text: &str) -> bool {
    let bytes = text.trim().as_bytes();
    if (4..=8).contains(&bytes.len()) && bytes.iter().all(|b| b.is_ascii_digit()) {
        return true;
    }
    bytes.len() == 7
        && bytes[0..3].iter().all(|b| b.is_ascii_digit())
        && (bytes[3] == b'-' || bytes[3].is_ascii_whitespace())
        && bytes[4..7].iter().all(|b| b.is_ascii_digit())
}

/// Detects 13-19 digit payment card numbers (allowing ASCII whitespace/hyphens between digits,
/// raw length 13..=28, starting and ending with a digit), rejecting all-zero inputs and verifying
/// with the Luhn checksum.
pub fn is_payment_card_number(text: &str) -> bool {
    let bytes = text.trim().as_bytes();
    if !(13..=28).contains(&bytes.len()) {
        return false;
    }
    if !bytes[0].is_ascii_digit() || !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }

    let mut digits = [0u8; 19];
    let mut count = 0usize;
    for &b in bytes {
        if b.is_ascii_digit() {
            if count >= digits.len() {
                return false;
            }
            digits[count] = b;
            count += 1;
        } else if b != b'-' && !b.is_ascii_whitespace() {
            return false;
        }
    }
    is_valid_luhn(&digits[..count])
}

/// Validates a slice of 13-19 ASCII digits using the Luhn algorithm, rejecting all-zero sequences.
pub fn is_valid_luhn(digits: &[u8]) -> bool {
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let mut all_zero = true;
    let mut sum: u32 = 0;
    let mut double_digit = false;
    for &b in digits.iter().rev() {
        if !b.is_ascii_digit() {
            return false;
        }
        let mut d = (b - b'0') as u32;
        if d != 0 {
            all_zero = false;
        }
        if double_digit {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        double_digit = !double_digit;
    }
    !all_zero && sum % 10 == 0
}

/// Detects JWT tokens (`eyJ<4+>.<4+>.<4+>` in base64url), with an optional case-insensitive
/// `Bearer ` prefix.
pub fn is_jwt_token(text: &str) -> bool {
    let trimmed = text.trim();
    let candidate = strip_ascii_prefix_ignore_case(trimmed, "Bearer ")
        .map(str::trim)
        .unwrap_or(trimmed);

    if !candidate.starts_with("eyJ") {
        return false;
    }

    let mut parts = candidate.split('.');
    let Some(header) = parts.next() else {
        return false;
    };
    let Some(payload) = parts.next() else {
        return false;
    };
    let Some(signature) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }

    // Header starts with "eyJ" followed by at least 4 base64url chars (total >= 7).
    header.len() >= 7
        && payload.len() >= 4
        && signature.len() >= 4
        && header.bytes().all(is_url_safe_token_byte)
        && payload.bytes().all(is_url_safe_token_byte)
        && signature.bytes().all(is_url_safe_token_byte)
}

/// Detects PEM, OpenSSH, and PGP private key headers anywhere inside `text`:
/// `-----BEGIN [A-Z0-9 ]*PRIVATE KEY( BLOCK)?-----`.
pub fn is_private_key(text: &str) -> bool {
    const BEGIN_MARKER: &str = "-----BEGIN ";
    const END_MARKER: &str = "-----";

    let mut rest = text;
    while let Some(start_idx) = rest.find(BEGIN_MARKER) {
        let after_begin = &rest[start_idx + BEGIN_MARKER.len()..];
        if let Some(end_idx) = after_begin.find(END_MARKER) {
            let label = &after_begin[..end_idx];
            if label
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' ')
                && (label.ends_with("PRIVATE KEY") || label.ends_with("PRIVATE KEY BLOCK"))
            {
                return true;
            }
        }
        rest = after_begin;
    }
    false
}

/// Detects case-insensitive `Bearer <token>` (16+ chars) and known API/service secret token
/// prefixes matching `ClipboardPrivacyUtils.kt`.
pub fn is_bearer_or_secret_token(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    // (?i)^Bearer\s+[A-Za-z0-9._~+/=-]{16,}$
    if let Some(after_bearer) = strip_ascii_prefix_ignore_case(trimmed, "Bearer") {
        let bytes = after_bearer.as_bytes();
        let ws_len = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
        if ws_len > 0 {
            let token = &bytes[ws_len..];
            if token.len() >= 16 && token.iter().all(|&b| is_bearer_token_byte(b)) {
                return true;
            }
        }
    }

    let bytes = trimmed.as_bytes();

    // gh[pousr]_[A-Za-z0-9]{20,}
    if bytes.len() >= 24
        && bytes[0] == b'g'
        && bytes[1] == b'h'
        && matches!(bytes[2], b'p' | b'o' | b'u' | b's' | b'r')
        && bytes[3] == b'_'
        && bytes[4..].iter().all(|b| b.is_ascii_alphanumeric())
    {
        return true;
    }

    // github_pat_[A-Za-z0-9_]{20,}
    if let Some(rest) = trimmed.strip_prefix("github_pat_") {
        if rest.len() >= 20 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return true;
        }
    }

    // sk-(?:ant-|proj-|svcacct-)?[A-Za-z0-9_-]{20,}
    // Note: optional sub-prefixes contain only [A-Za-z0-9_-], so matching rest.len() >= 20
    // in [A-Za-z0-9_-] is exact set-equivalent to the regex.
    if let Some(rest) = trimmed.strip_prefix("sk-") {
        if rest.len() >= 20 && rest.bytes().all(is_url_safe_token_byte) {
            return true;
        }
    }

    // (?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}
    for prefix in ["sk_live_", "sk_test_", "rk_live_", "rk_test_"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            if rest.len() >= 16 && rest.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return true;
            }
        }
    }

    // (?:AKIA|ASIA)[0-9A-Z]{16}
    for prefix in ["AKIA", "ASIA"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            if rest.len() == 16
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
            {
                return true;
            }
        }
    }

    // xox[baprs]-[A-Za-z0-9-]{10,}
    if bytes.len() >= 15
        && bytes[0] == b'x'
        && bytes[1] == b'o'
        && bytes[2] == b'x'
        && matches!(bytes[3], b'b' | b'a' | b'p' | b'r' | b's')
        && bytes[4] == b'-'
        && bytes[5..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return true;
    }

    // AIza[0-9A-Za-z_-]{35}
    if let Some(rest) = trimmed.strip_prefix("AIza") {
        if rest.len() == 35 && rest.bytes().all(is_url_safe_token_byte) {
            return true;
        }
    }

    // glpat-[A-Za-z0-9_-]{20,}
    if let Some(rest) = trimmed.strip_prefix("glpat-") {
        if rest.len() >= 20 && rest.bytes().all(is_url_safe_token_byte) {
            return true;
        }
    }

    // npm_[A-Za-z0-9]{30,}
    if let Some(rest) = trimmed.strip_prefix("npm_") {
        if rest.len() >= 30 && rest.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return true;
        }
    }

    // pypi-[A-Za-z0-9_-]{20,}
    if let Some(rest) = trimmed.strip_prefix("pypi-") {
        if rest.len() >= 20 && rest.bytes().all(is_url_safe_token_byte) {
            return true;
        }
    }

    // \d{8,10}:[A-Za-z0-9_-]{35} (Telegram-style bot token)
    if let Some((left, right)) = trimmed.split_once(':') {
        if (8..=10).contains(&left.len())
            && left.bytes().all(|b| b.is_ascii_digit())
            && right.len() == 35
            && right.bytes().all(is_url_safe_token_byte)
        {
            return true;
        }
    }

    false
}

#[inline]
fn is_url_safe_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

#[inline]
fn is_bearer_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

/// Strips an ASCII prefix ignoring ASCII case.
/// Safe to slice at `prefix.len()` because matching bytes are guaranteed pure ASCII.
fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes();
    let pbytes = prefix.as_bytes();
    if bytes.len() >= pbytes.len() && bytes[..pbytes.len()].eq_ignore_ascii_case(pbytes) {
        Some(&s[pbytes.len()..])
    } else {
        None
    }
}

/// Android JNI entry point for `helium314.keyboard.latin.utils.ClipboardPrivacyNative.nativeIsSensitiveText`.
///
/// Never panics across the JNI boundary: null references or JNI string-read errors safely
/// return `JNI_FALSE`.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_helium314_keyboard_latin_utils_ClipboardPrivacyNative_nativeIsSensitiveText<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    input: JString<'local>,
) -> jboolean {
    if input.is_null() {
        return JNI_FALSE;
    }
    let text: String = match env.get_string(&input) {
        Ok(java_str) => java_str.into(),
        Err(_) => return JNI_FALSE,
    };
    if is_sensitive_text(&text) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_standalone_and_grouped_otp_codes() {
        assert!(is_otp_code("1234"));
        assert!(is_otp_code("482910"));
        assert!(is_otp_code("12345678"));
        assert!(is_otp_code("123-456"));
        assert!(is_otp_code("123 456"));
        assert!(is_sensitive_text("  654321  "));

        assert!(!is_otp_code("123"));
        assert!(!is_otp_code("123456789"));
        assert!(!is_otp_code("Order 123456"));
        assert!(!is_otp_code("2026-01-02"));
        assert!(!is_otp_code(""));
    }

    #[test]
    fn detects_luhn_valid_payment_cards_only() {
        assert!(is_payment_card_number("4111111111111111"));
        assert!(is_payment_card_number("4111 1111 1111 1111"));
        assert!(is_payment_card_number("5555-5555-5555-4444"));
        assert!(is_payment_card_number("3782 822463 10005"));
        assert!(is_sensitive_text("4111 1111 1111 1111"));

        assert!(!is_payment_card_number("4111 1111 1111 1112"));
        assert!(!is_payment_card_number("0000 0000 0000 0000"));
        assert!(!is_payment_card_number("411111111111"));
        assert!(!is_payment_card_number("41111111111111111111"));
        assert!(!is_payment_card_number("Card: 4111 1111 1111 1111"));
        assert!(!is_payment_card_number("-4111111111111111"));
    }

    #[test]
    fn detects_jwt_tokens() {
        let sample_jwt = [
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            "dGVzdF9zaWduYXR1cmVfdmFsdWU",
        ]
        .join(".");
        let bearer_jwt = format!("Bearer {sample_jwt}");
        let lower_bearer_jwt = format!("bearer {sample_jwt}");

        assert!(is_jwt_token(&sample_jwt));
        assert!(is_jwt_token(&bearer_jwt));
        assert!(is_jwt_token(&lower_bearer_jwt));
        assert!(is_sensitive_text(&sample_jwt));

        assert!(!is_jwt_token("eyJhbGciOiJIUzI1NiJ9.onlytwoparts"));
        assert!(!is_jwt_token("not.a.jwt"));
        assert!(!is_jwt_token("eyJabcd.efgh.ijkl.extra"));
        assert!(!is_jwt_token("eyJabc.efgh.ijkl"));
    }

    #[test]
    fn detects_pem_ssh_and_pgp_private_key_headers() {
        let rsa_header = format!("{}RSA PRIVATE KEY-----", "-----BEGIN ");
        let openssh_header = format!("{}OPENSSH PRIVATE KEY-----", "-----BEGIN ");
        let pkcs8_header = format!("{}PRIVATE KEY-----", "-----BEGIN ");
        let pgp_header = format!("{}PGP PRIVATE KEY BLOCK-----", "-----BEGIN ");
        let public_key_header = format!("{}PUBLIC KEY-----", "-----BEGIN ");

        let multiline_rsa = format!("{rsa_header}\nMIIEowIBAAKCAQEA...");
        let public_then_private = format!("{public_key_header}\nAAAA...\n{rsa_header}\nBBBB...");

        assert!(is_private_key(&multiline_rsa));
        assert!(is_private_key(&openssh_header));
        assert!(is_private_key(&pkcs8_header));
        assert!(is_private_key(&pgp_header));
        assert!(is_private_key(&public_then_private));
        assert!(is_sensitive_text(&rsa_header));

        assert!(!is_private_key(&public_key_header));
        assert!(!is_private_key("-----BEGIN CERTIFICATE-----"));
    }

    #[test]
    fn detects_bearer_and_synthetic_secret_tokens() {
        // Construct all synthetic tokens dynamically so static secret scanners never flag tests.
        let bearer = format!("Bearer {}", "a1B2c3D4".repeat(3));
        let lower_bearer = format!("bearer   {}", "x9Y8z7W6".repeat(2));
        let gh_token = format!("{}_{}", "ghp", "a".repeat(36));
        let gh_pat = format!("{}_{}", "github_pat", "B".repeat(24));
        let sk_key = format!("{}{}", "sk-", "b".repeat(24));
        let sk_proj = format!("{}{}{}", "sk-", "proj-", "c".repeat(24));
        let stripe_key = format!("{}{}", "sk_test_", "d".repeat(20));
        let aws_key = format!("{}{}", "AKIA", "0123456789ABCDEF");
        let aws_temp = format!("{}{}", "ASIA", "FEDCBA9876543210");
        let slack_token = format!("{}{}", "xoxb-", "12345-abcde-67890");
        let google_key = format!("{}{}", "AIza", "e".repeat(35));
        let gitlab_pat = format!("{}{}", "glpat-", "f".repeat(20));
        let npm_token = format!("{}{}", "npm_", "g".repeat(30));
        let pypi_token = format!("{}{}", "pypi-", "h".repeat(24));
        let tg_token = format!("{}:{}", "123456789", "k".repeat(35));

        for token in [
            &bearer,
            &lower_bearer,
            &gh_token,
            &gh_pat,
            &sk_key,
            &sk_proj,
            &stripe_key,
            &aws_key,
            &aws_temp,
            &slack_token,
            &google_key,
            &gitlab_pat,
            &npm_token,
            &pypi_token,
            &tg_token,
        ] {
            assert!(
                is_bearer_or_secret_token(token),
                "expected synthetic token to match"
            );
            assert!(is_sensitive_text(token));
        }

        assert!(!is_bearer_or_secret_token("Bearer short"));
        assert!(!is_bearer_or_secret_token("Bearer with spaces in between words"));
        assert!(!is_bearer_or_secret_token("ghp_tooshort"));
        assert!(!is_bearer_or_secret_token("AKIA12345"));
        assert!(!is_bearer_or_secret_token("1234567:short"));
    }

    #[test]
    fn ignores_normal_chat_and_text() {
        assert!(!is_sensitive_text(""));
        assert!(!is_sensitive_text("   "));
        assert!(!is_sensitive_text("Hello world, how are you?"));
        assert!(!is_sensitive_text("Halo, besok rapat jam 14:30 ya"));
        assert!(!is_sensitive_text("https://example.com/docs/guide"));
        assert!(!is_sensitive_text("user@example.com"));
        assert!(!is_sensitive_text("+62 812 3456 7890"));
        assert!(!is_sensitive_text("Order #482910 has shipped"));
        assert!(!is_sensitive_text("Selamat pagi ☀️☕"));
    }
}
