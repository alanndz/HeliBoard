// SPDX-License-Identifier: GPL-3.0-only

package helium314.keyboard.keyboard

import android.content.Context
import android.graphics.Typeface
import android.widget.TextView
import androidx.compose.ui.text.font.FontFamily
import helium314.keyboard.latin.common.isEmoji
import helium314.keyboard.latin.settings.Defaults
import helium314.keyboard.latin.settings.Settings
import helium314.keyboard.latin.utils.prefs

object KeyboardTypeface {
    private const val WP_DEFAULT_FONT_ASSET = "fonts/selawk.ttf"
    private const val BB10_BOLD_FONT_ASSET = "fonts/SourceSans3-Bold.ttf"
    private const val BB10_SEMIBOLD_FONT_ASSET = "fonts/SourceSans3-Semibold.ttf"
    private const val BB10_MEDIUM_FONT_ASSET = "fonts/SourceSans3-Medium.ttf"

    private val lock = Any()

    private var cachedCustomTypeface: Typeface? = null
    private var cachedCustomFontFamily: FontFamily? = null
    private var cachedBb10MediumTypeface: Typeface? = null
    @Volatile
    private var customTypefaceLoaded = false
    @Volatile
    private var cachedThemeStyle: String? = null

    private var cachedEmojiTypeface: Typeface? = null
    @Volatile
    private var emojiTypefaceLoaded = false

    private fun currentThemeStyle(context: Context): String {
        return runCatching {
            context.prefs().getString(Settings.PREF_THEME_STYLE, Defaults.PREF_THEME_STYLE)
                ?: Defaults.PREF_THEME_STYLE
        }.getOrDefault(Defaults.PREF_THEME_STYLE)
    }

    private fun loadCustomTypeface(context: Context, style: String): Typeface? {
        val userFont = runCatching {
            val file = Settings.getCustomFontFile(context)
            if (file.exists()) Typeface.createFromFile(file) else null
        }.getOrNull()
        if (userFont != null) return userFont
        return when (style) {
            KeyboardTheme.STYLE_WINDOWS_PHONE -> runCatching {
                Typeface.createFromAsset(context.assets, WP_DEFAULT_FONT_ASSET)
            }.getOrNull()
            KeyboardTheme.STYLE_BLACKBERRY_10 -> runCatching {
                Typeface.createFromAsset(context.assets, BB10_SEMIBOLD_FONT_ASSET)
            }.getOrNull() ?: runCatching {
                Typeface.createFromAsset(context.assets, BB10_BOLD_FONT_ASSET)
            }.getOrNull()
            else -> null
        }
    }

    private fun loadBb10MediumTypeface(context: Context): Typeface? {
        val userFont = runCatching {
            val file = Settings.getCustomFontFile(context)
            if (file.exists()) Typeface.createFromFile(file) else null
        }.getOrNull()
        if (userFont != null) return userFont
        return runCatching {
            Typeface.createFromAsset(context.assets, BB10_MEDIUM_FONT_ASSET)
        }.getOrNull()
    }

    private fun loadCustomEmojiTypeface(context: Context): Typeface? {
        return runCatching {
            Typeface.createFromFile(Settings.getCustomEmojiFontFile(context))
        }.getOrNull()
    }

    private fun ensureLoaded(context: Context, style: String) {
        if (customTypefaceLoaded && cachedThemeStyle == style) return
        synchronized(lock) {
            if (!customTypefaceLoaded || cachedThemeStyle != style) {
                cachedCustomTypeface = loadCustomTypeface(context, style)
                cachedCustomFontFamily = cachedCustomTypeface?.let(::FontFamily)
                cachedBb10MediumTypeface = if (style == KeyboardTheme.STYLE_BLACKBERRY_10) {
                    loadBb10MediumTypeface(context) ?: cachedCustomTypeface
                } else {
                    null
                }
                cachedThemeStyle = style
                customTypefaceLoaded = true
            }
        }
    }

    @JvmStatic
    fun customTypeface(): Typeface? {
        val context = Settings.getCurrentContext() ?: return cachedCustomTypeface
        val style = currentThemeStyle(context)
        ensureLoaded(context, style)
        return cachedCustomTypeface
    }

    @JvmStatic
    fun bb10MediumTypeface(): Typeface? {
        val context = Settings.getCurrentContext() ?: return cachedBb10MediumTypeface
        val style = currentThemeStyle(context)
        ensureLoaded(context, style)
        return cachedBb10MediumTypeface
    }

    @JvmStatic
    fun emojiTypeface(): Typeface? {
        if (emojiTypefaceLoaded) return cachedEmojiTypeface
        val context = Settings.getCurrentContext() ?: return null
        synchronized(lock) {
            if (!emojiTypefaceLoaded) {
                cachedEmojiTypeface = loadCustomEmojiTypeface(context)
                emojiTypefaceLoaded = true
            }
            return cachedEmojiTypeface
        }
    }

    @JvmStatic
    fun customFontFamily(): FontFamily? {
        customTypeface()
        return cachedCustomFontFamily
    }

    @JvmStatic
    fun resolve(
        text: CharSequence?,
        defaultTypeface: Typeface = Typeface.DEFAULT,
    ): Typeface {
        val emojiTypeface = emojiTypeface()
        return if (emojiTypeface != null && text != null && isEmoji(text)) {
            emojiTypeface
        } else {
            customTypeface() ?: defaultTypeface
        }
    }

    @JvmStatic
    fun resolveMedium(
        text: CharSequence?,
        defaultTypeface: Typeface = Typeface.DEFAULT,
    ): Typeface {
        val emojiTypeface = emojiTypeface()
        return if (emojiTypeface != null && text != null && isEmoji(text)) {
            emojiTypeface
        } else {
            bb10MediumTypeface() ?: customTypeface() ?: defaultTypeface
        }
    }

    @JvmStatic
    fun applyToTextView(textView: TextView) {
        applyToTextView(textView, textView.text, Typeface.DEFAULT)
    }

    @JvmStatic
    fun applyToTextView(textView: TextView, text: CharSequence?, defaultTypeface: Typeface) {
        textView.typeface = resolve(text, defaultTypeface = defaultTypeface)
    }

    @JvmStatic
    fun clearCache() {
        synchronized(lock) {
            cachedCustomTypeface = null
            cachedCustomFontFamily = null
            cachedBb10MediumTypeface = null
            customTypefaceLoaded = false
            cachedThemeStyle = null
            cachedEmojiTypeface = null
            emojiTypefaceLoaded = false
        }
    }
}
