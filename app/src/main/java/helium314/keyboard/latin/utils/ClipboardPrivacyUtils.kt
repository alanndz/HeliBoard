// SPDX-License-Identifier: GPL-3.0-only
package helium314.keyboard.latin.utils

/**
 * Helper for detecting sensitive clipboard contents (OTPs, Luhn-valid payment cards,
 * JWTs, PEM/SSH private key headers, and common API/bearer secret tokens) so previews can be
 * masked in the suggestion strip and excluded from quick-pinning.
 *
 * Delegates to the native Rust `biancaboard_core` library via [ClipboardPrivacyNative] when bundled,
 * falling back seamlessly to the pure-Kotlin rules when the native library is unavailable
 * (such as during JVM unit tests).
 */
object ClipboardPrivacyUtils {
    const val MASKED_PLACEHOLDER = "••••••"

    private val OTP_REGEX = Regex("^\\d{4,8}$")
    private val GROUPED_OTP_REGEX = Regex("^\\d{3}[\\s-]\\d{3}$")
    private val CARD_CANDIDATE_REGEX = Regex("^\\d[\\d\\s-]{11,26}\\d$")
    private val JWT_REGEX = Regex("^eyJ[A-Za-z0-9_-]{4,}\\.[A-Za-z0-9_-]{4,}\\.[A-Za-z0-9_-]{4,}$")
    private val PRIVATE_KEY_HEADER_REGEX = Regex("-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----")
    private val BEARER_TOKEN_REGEX = Regex("(?i)^Bearer\\s+[A-Za-z0-9._~+/=-]{16,}$")
    private val KNOWN_SECRET_TOKEN_REGEX = Regex(
        "^(?:" +
            "gh[pousr]_[A-Za-z0-9]{20,}" +
            "|github_pat_[A-Za-z0-9_]{20,}" +
            "|sk-(?:ant-|proj-|svcacct-)?[A-Za-z0-9_-]{20,}" +
            "|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}" +
            "|(?:AKIA|ASIA)[0-9A-Z]{16}" +
            "|xox[baprs]-[A-Za-z0-9-]{10,}" +
            "|AIza[0-9A-Za-z_-]{35}" +
            "|glpat-[A-Za-z0-9_-]{20,}" +
            "|npm_[A-Za-z0-9]{30,}" +
            "|pypi-[A-Za-z0-9_-]{20,}" +
            "|\\d{8,10}:[A-Za-z0-9_-]{35}" +
            ")$"
    )

    fun isSensitiveText(text: CharSequence?): Boolean {
        if (text.isNullOrBlank()) return false
        val trimmed = text.toString().trim()
        ClipboardPrivacyNative.isSensitiveText(trimmed)?.let { return it }
        return isOtpCode(trimmed)
            || isPaymentCardNumber(trimmed)
            || isJwtToken(trimmed)
            || isPrivateKey(trimmed)
            || isSecretToken(trimmed)
    }

    fun isOtpCode(text: String): Boolean {
        val trimmed = text.trim()
        return OTP_REGEX.matches(trimmed) || GROUPED_OTP_REGEX.matches(trimmed)
    }

    fun isPaymentCardNumber(text: String): Boolean {
        val trimmed = text.trim()
        if (!CARD_CANDIDATE_REGEX.matches(trimmed)) return false
        val digits = buildString(trimmed.length) {
            for (ch in trimmed) {
                if (ch in '0'..'9') append(ch)
            }
        }
        return isValidLuhn(digits)
    }

    fun isValidLuhn(digits: String): Boolean {
        if (digits.length !in 13..19) return false
        var allZero = true
        var sum = 0
        var doubleDigit = false
        for (i in digits.length - 1 downTo 0) {
            val ch = digits[i]
            if (ch !in '0'..'9') return false
            var d = ch - '0'
            if (d != 0) allZero = false
            if (doubleDigit) {
                d *= 2
                if (d > 9) d -= 9
            }
            sum += d
            doubleDigit = !doubleDigit
        }
        return !allZero && sum % 10 == 0
    }

    fun isJwtToken(text: String): Boolean {
        val trimmed = text.trim()
        val candidate = if (trimmed.startsWith("Bearer ", ignoreCase = true)) {
            trimmed.substring(7).trim()
        } else {
            trimmed
        }
        return JWT_REGEX.matches(candidate)
    }

    fun isPrivateKey(text: String): Boolean = PRIVATE_KEY_HEADER_REGEX.containsMatchIn(text)

    fun isSecretToken(text: String): Boolean {
        val trimmed = text.trim()
        return BEARER_TOKEN_REGEX.matches(trimmed) || KNOWN_SECRET_TOKEN_REGEX.matches(trimmed)
    }

    fun maskSensitiveText(text: CharSequence?): String =
        if (text.isNullOrEmpty()) "" else MASKED_PLACEHOLDER
}
