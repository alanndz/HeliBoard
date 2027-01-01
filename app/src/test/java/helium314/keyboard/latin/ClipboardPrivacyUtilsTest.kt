// SPDX-License-Identifier: GPL-3.0-only
package helium314.keyboard.latin

import helium314.keyboard.latin.utils.ClipboardPrivacyUtils
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class ClipboardPrivacyUtilsTest {

    @Test fun detectsStandaloneOtpCodes() {
        assertTrue(ClipboardPrivacyUtils.isOtpCode("1234"))
        assertTrue(ClipboardPrivacyUtils.isOtpCode("482910"))
        assertTrue(ClipboardPrivacyUtils.isOtpCode("12345678"))
        assertTrue(ClipboardPrivacyUtils.isOtpCode("123-456"))
        assertTrue(ClipboardPrivacyUtils.isOtpCode("123 456"))
        assertTrue(ClipboardPrivacyUtils.isSensitiveText("  654321  "))

        assertFalse(ClipboardPrivacyUtils.isOtpCode("123"))
        assertFalse(ClipboardPrivacyUtils.isOtpCode("123456789"))
        assertFalse(ClipboardPrivacyUtils.isOtpCode("Order 123456"))
        assertFalse(ClipboardPrivacyUtils.isOtpCode("2026-01-02"))
    }

    @Test fun detectsLuhnValidPaymentCardsOnly() {
        assertTrue(ClipboardPrivacyUtils.isPaymentCardNumber("4111111111111111"))
        assertTrue(ClipboardPrivacyUtils.isPaymentCardNumber("4111 1111 1111 1111"))
        assertTrue(ClipboardPrivacyUtils.isPaymentCardNumber("5555-5555-5555-4444"))
        assertTrue(ClipboardPrivacyUtils.isPaymentCardNumber("3782 822463 10005"))
        assertTrue(ClipboardPrivacyUtils.isSensitiveText("4111 1111 1111 1111"))

        assertFalse(ClipboardPrivacyUtils.isPaymentCardNumber("4111 1111 1111 1112"))
        assertFalse(ClipboardPrivacyUtils.isPaymentCardNumber("0000 0000 0000 0000"))
        assertFalse(ClipboardPrivacyUtils.isPaymentCardNumber("411111111111"))
        assertFalse(ClipboardPrivacyUtils.isPaymentCardNumber("41111111111111111111"))
        assertFalse(ClipboardPrivacyUtils.isPaymentCardNumber("Card: 4111 1111 1111 1111"))
    }

    @Test fun detectsJwtTokens() {
        val sampleJwt = listOf(
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            "dGVzdF9zaWduYXR1cmVfdmFsdWU"
        ).joinToString(".")
        assertTrue(ClipboardPrivacyUtils.isJwtToken(sampleJwt))
        assertTrue(ClipboardPrivacyUtils.isJwtToken("Bearer $sampleJwt"))
        assertTrue(ClipboardPrivacyUtils.isSensitiveText(sampleJwt))

        assertFalse(ClipboardPrivacyUtils.isJwtToken("eyJhbGciOiJIUzI1NiJ9.onlytwoparts"))
        assertFalse(ClipboardPrivacyUtils.isJwtToken("not.a.jwt"))
    }

    @Test fun detectsPemAndSshPrivateKeyHeaders() {
        val rsaHeader = "-----BEGIN " + "RSA PRIVATE KEY-----"
        val opensshHeader = "-----BEGIN " + "OPENSSH PRIVATE KEY-----"
        val pgpHeader = "-----BEGIN " + "PGP PRIVATE KEY BLOCK-----"
        val publicKeyHeader = "-----BEGIN " + "PUBLIC KEY-----"

        assertTrue(ClipboardPrivacyUtils.isPrivateKey("$rsaHeader\nMIIEowIBAAKCAQEA..."))
        assertTrue(ClipboardPrivacyUtils.isPrivateKey(opensshHeader))
        assertTrue(ClipboardPrivacyUtils.isPrivateKey(pgpHeader))
        assertTrue(ClipboardPrivacyUtils.isSensitiveText(rsaHeader))

        assertFalse(ClipboardPrivacyUtils.isPrivateKey(publicKeyHeader))
    }

    @Test fun detectsSecretAndBearerTokens() {
        val bearer = "Bearer " + "a1B2c3D4".repeat(3)
        val ghToken = "ghp" + "_" + "a".repeat(36)
        val apiKey = "sk-" + "b".repeat(24)
        val awsKey = "AKIA" + "0123456789ABCDEF"

        assertTrue(ClipboardPrivacyUtils.isSecretToken(bearer))
        assertTrue(ClipboardPrivacyUtils.isSecretToken(ghToken))
        assertTrue(ClipboardPrivacyUtils.isSecretToken(apiKey))
        assertTrue(ClipboardPrivacyUtils.isSecretToken(awsKey))
        assertTrue(ClipboardPrivacyUtils.isSensitiveText(bearer))

        assertFalse(ClipboardPrivacyUtils.isSecretToken("Bearer short"))
        assertFalse(ClipboardPrivacyUtils.isSecretToken("Bearer with spaces in between words"))
    }

    @Test fun ignoresNormalChatAndText() {
        assertFalse(ClipboardPrivacyUtils.isSensitiveText(null))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText(""))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("   "))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("Hello world, how are you?"))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("Halo, besok rapat jam 14:30 ya"))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("https://example.com/docs/guide"))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("user@example.com"))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("+62 812 3456 7890"))
        assertFalse(ClipboardPrivacyUtils.isSensitiveText("Order #482910 has shipped"))
    }

    @Test fun masksSensitiveTextConsistently() {
        assertEquals("", ClipboardPrivacyUtils.maskSensitiveText(null))
        assertEquals("", ClipboardPrivacyUtils.maskSensitiveText(""))
        assertEquals(ClipboardPrivacyUtils.MASKED_PLACEHOLDER, ClipboardPrivacyUtils.maskSensitiveText("482910"))
        assertEquals(ClipboardPrivacyUtils.MASKED_PLACEHOLDER, ClipboardPrivacyUtils.maskSensitiveText("4111 1111 1111 1111"))
    }
}
