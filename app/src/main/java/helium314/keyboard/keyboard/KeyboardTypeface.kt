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

    private val lock = Any()

    private var cachedCustomTypeface: Typeface? = null
    private var cachedCustomFontFamily: FontFamily? = null
    @Volatile
    private var customTypefaceLoaded = false
    @Volatile
    private var cachedCustomTypefaceIsWp = false

    private var cachedEmojiTypeface: Typeface? = null
    @Volatile
    private var emojiTypefaceLoaded = false

    private fun isWindowsPhoneStyle(context: Context): Boolean {
        return runCatching {
            context.prefs().getString(Settings.PREF_THEME_STYLE, Defaults.PREF_THEME_STYLE) ==
                KeyboardTheme.STYLE_WINDOWS_PHONE
        }.getOrDefault(false)
    }

    private fun loadCustomTypeface(context: Context, isWpStyle: Boolean): Typeface? {
        val userFont = runCatching {
            val file = Settings.getCustomFontFile(context)
            if (file.exists()) Typeface.createFromFile(file) else null
        }.getOrNull()
        if (userFont != null) return userFont
        if (!isWpStyle) return null
        return runCatching {
            Typeface.createFromAsset(context.assets, WP_DEFAULT_FONT_ASSET)
        }.getOrNull()
    }

    private fun loadCustomEmojiTypeface(context: Context): Typeface? {
        return runCatching {
            Typeface.createFromFile(Settings.getCustomEmojiFontFile(context))
        }.getOrNull()
    }

    @JvmStatic
    fun customTypeface(): Typeface? {
        val context = Settings.getCurrentContext() ?: return cachedCustomTypeface
        val isWpStyle = isWindowsPhoneStyle(context)
        if (customTypefaceLoaded && cachedCustomTypefaceIsWp == isWpStyle) return cachedCustomTypeface
        synchronized(lock) {
            if (!customTypefaceLoaded || cachedCustomTypefaceIsWp != isWpStyle) {
                cachedCustomTypeface = loadCustomTypeface(context, isWpStyle)
                cachedCustomFontFamily = cachedCustomTypeface?.let(::FontFamily)
                cachedCustomTypefaceIsWp = isWpStyle
                customTypefaceLoaded = true
            }
            return cachedCustomTypeface
        }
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
            customTypefaceLoaded = false
            cachedCustomTypefaceIsWp = false
            cachedEmojiTypeface = null
            emojiTypefaceLoaded = false
        }
    }
}
