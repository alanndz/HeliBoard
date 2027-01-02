// SPDX-License-Identifier: GPL-3.0-only
package helium314.keyboard.latin.utils

/**
 * Optional JNI bridge to the minimal pure-Rust core library (`libbiancaboard_core.so`).
 *
 * Returns `null` when the native library is absent (e.g., JVM unit tests or non-Android hosts)
 * so [ClipboardPrivacyUtils] seamlessly falls back to its pure-Kotlin implementation.
 */
object ClipboardPrivacyNative {
    private val isLoaded: Boolean by lazy {
        try {
            System.loadLibrary("biancaboard_core")
            true
        } catch (_: UnsatisfiedLinkError) {
            false
        } catch (_: SecurityException) {
            false
        }
    }

    fun isSensitiveText(text: String): Boolean? {
        if (!isLoaded) return null
        return try {
            nativeIsSensitiveText(text)
        } catch (_: UnsatisfiedLinkError) {
            null
        }
    }

    private external fun nativeIsSensitiveText(input: String): Boolean
}
