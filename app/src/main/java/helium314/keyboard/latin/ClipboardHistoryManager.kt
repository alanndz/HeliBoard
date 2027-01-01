// SPDX-License-Identifier: GPL-3.0-only

package helium314.keyboard.latin

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.text.InputType
import android.text.TextUtils
import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.ImageView
import androidx.core.content.ContextCompat
import androidx.core.view.inputmethod.InputContentInfoCompat
import androidx.core.view.isGone
import androidx.core.view.isVisible
import helium314.keyboard.compat.AppWorkarounds
import helium314.keyboard.compat.ClipboardManagerCompat
import helium314.keyboard.compat.isDeviceLocked
import helium314.keyboard.compat.isUserLocked
import helium314.keyboard.event.Event
import helium314.keyboard.event.HapticEvent
import helium314.keyboard.keyboard.KeyboardTheme
import helium314.keyboard.keyboard.KeyboardTypeface
import helium314.keyboard.keyboard.internal.KeyboardIconsSet
import helium314.keyboard.keyboard.internal.keyboard_parser.floris.KeyCode
import helium314.keyboard.latin.common.ColorType
import helium314.keyboard.latin.common.Colors
import helium314.keyboard.latin.common.Constants
import helium314.keyboard.latin.common.isValidNumber
import helium314.keyboard.latin.database.ClipboardDao
import helium314.keyboard.latin.databinding.ClipboardSuggestionBinding
import helium314.keyboard.latin.settings.Defaults
import helium314.keyboard.latin.settings.Settings
import helium314.keyboard.latin.utils.ClipboardPrivacyUtils
import helium314.keyboard.latin.utils.InputTypeUtils
import helium314.keyboard.latin.utils.Log
import helium314.keyboard.latin.utils.ToolbarKey
import helium314.keyboard.latin.utils.prefs
import kotlinx.coroutines.GlobalScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class ClipboardHistoryManager(
        private val latinIME: LatinIME
) : ClipboardManager.OnPrimaryClipChangedListener {

    private var clipboardManager: ClipboardManager? = null
    private var clipboardSuggestionView: View? = null
    private var clipboardDao: ClipboardDao? = null
    private var tempPrimaryClip = false

    fun onCreate() {
        clipboardManager = runCatching {
            latinIME.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        }.getOrNull()
        runCatching { clipboardManager?.addPrimaryClipChangedListener(this) }
            .onFailure { Log.w(TAG, "could not register clipboard listener", it) }
        if (!isUserLocked(latinIME)) {
            clipboardDao = ClipboardDao.getInstance(latinIME)
            if (latinIME.mSettings.current?.mClipboardHistoryEnabled == true)
                fetchPrimaryClip()
        }
    }

    fun onDestroy() {
        runCatching { clipboardManager?.removePrimaryClipChangedListener(this) }
    }

    private fun getClipboardDao(): ClipboardDao? {
        if (isUserLocked(latinIME)) return null
        if (clipboardDao == null) {
            clipboardDao = ClipboardDao.getInstance(latinIME)
        }
        return clipboardDao
    }

    override fun onPrimaryClipChanged() {
        // Make sure we read clipboard content only if history settings is set
        if (latinIME.mSettings.current?.mClipboardHistoryEnabled == true) {
            fetchPrimaryClip()
            dontShowCurrentSuggestion = false
        }
    }

    private fun isCurrentInputSensitive(): Boolean {
        if (latinIME.currentInputConnection == null) return false
        val editorInfo = latinIME.currentInputEditorInfo ?: return false
        val adjustedType = AppWorkarounds.adjustInputType(editorInfo.inputType, editorInfo.packageName)
        if (InputTypeUtils.isAnyPasswordInputType(adjustedType)) return true
        val inputAttributes = latinIME.mSettings.current?.mInputAttributes ?: return false
        return inputAttributes.isSameInputType(editorInfo) && inputAttributes.mIsPasswordField
    }

    // todo for later
    //  setting whether to store sensitive clip data?
    //  care about other clip items than first?
    private fun fetchPrimaryClip() {
        if (tempPrimaryClip) return // avoid updating history
        if (isUserLocked(latinIME)) return
        val cm = clipboardManager ?: return
        val clipData = runCatching { cm.primaryClip }.getOrNull() ?: return
        if (clipData.itemCount == 0) return
        val clipItem = clipData.getItemAt(0) ?: return
        val description = clipData.description ?: return
        if (ClipboardManagerCompat.isClipSensitive(description)) return
        if (isCurrentInputSensitive()) return
        val dao = getClipboardDao() ?: return
        val timeStamp = ClipboardManagerCompat.getClipTimestamp(clipData)

        if (description.hasMimeType("text/*")) {
            val content = clipItem.coerceToText(latinIME)
            if (TextUtils.isEmpty(content)) return
            dao.addClip(timeStamp, false, content.toString())
        } else if (maySaveFromUri(clipItem.uri, latinIME)) {
            dao.addClipUri(timeStamp, false, clipItem.uri, description, latinIME)
        }
    }

    fun getPrimaryClipIfText(): String? {
        if (tempPrimaryClip) return null // avoid updating history
        if (isUserLocked(latinIME)) return null
        val cm = clipboardManager ?: return null
        val clipData = runCatching { cm.primaryClip }.getOrNull() ?: return null
        if (clipData.itemCount == 0) return null
        val clipItem = clipData.getItemAt(0) ?: return null
        return if (clipData.description?.hasMimeType("text/*") == true)
            clipItem.coerceToText(latinIME).toString().takeIf { it.isNotEmpty() }
        else null
    }

    // fallback method because in some apps there is no supported mime type and commitContend does nothing,
    // but KeyEvent.KEYCODE_PASTE for pasting from primary clip works fine
    // (actually we do change the primary clip, but (try to) revert immediately)
    fun pasteWithoutChangingClips(content: InputContentInfoCompat) {
        val cm = clipboardManager ?: return
        Log.d(TAG, "trying fallback pasting with system clipboard")
        val primaryClip = runCatching { cm.primaryClip }.getOrNull()
        val tempClip = ClipData(content.description, ClipData.Item(content.contentUri))
        tempPrimaryClip = true
        cm.setPrimaryClip(tempClip)
        latinIME.onEvent(Event.createSoftwareKeypressEvent(KeyCode.CLIPBOARD_PASTE, 0,
            Constants.NOT_A_COORDINATE, Constants.NOT_A_COORDINATE, false))
        tempPrimaryClip = false
        if (primaryClip == null)
            return
        // we need to wait a little before switching back to the original primary clip
        // a. it can happen that we switch back before the pasting has started, in that case we only past the primary clip
        // b. if we switch while the clip is pasted, it might crash the app (tested with joplin and logseq)
        // todo: replacing the current primary clip is far from ideal, try finding a different way
        GlobalScope.launch {
            delay(500)
            try {
                cm.setPrimaryClip(primaryClip)
            } catch (e: Exception) {
                Log.i(TAG, "could not go back to old primary clip", e)
                // happens wen the clip was a file
                // try to find it in out clipboard entries
                val clip = getClipboardDao()?.getAllSnapshot()?.firstOrNull { it.timeStamp == ClipboardManagerCompat.getClipTimestamp(primaryClip) }
                if (clip?.filename != null)
                    cm.setPrimaryClip(ClipData(
                        ClipDescription(clip.text, clip.mimeTypes?.toTypedArray()),
                        ClipData.Item(clip.getContentUri(latinIME))
                    ))
                else if (clip != null)
                    cm.setPrimaryClip(ClipData(
                        ClipDescription("", arrayOf("text/*")),
                        ClipData.Item(clip.text)
                    ))
            }
        }
    }

    fun toggleClipPinned(id: Long) {
        getClipboardDao()?.togglePinned(id)
    }

    fun clearHistory() {
        getClipboardDao()?.clearNonPinned()
        clipboardManager?.let { ClipboardManagerCompat.clearPrimaryClip(it) }
        removeClipboardSuggestion()
    }

    fun canRemove(index: Int) = getClipboardDao()?.isPinned(index) == false

    fun removeEntry(index: Int) {
        if (canRemove(index))
            getClipboardDao()?.deleteClipAt(index)
    }

    fun removeEntryById(id: Long): Boolean = getClipboardDao()?.deleteClipById(id) == true

    fun sortHistoryEntries() {
        getClipboardDao()?.sort()
    }

    // We do not want to update history while user is visualizing it, so we check retention only
    // when history is about to be shown
    fun prepareClipboardHistory() = getClipboardDao()?.clearOldClips(true)

    fun getHistorySize() = getClipboardDao()?.count() ?: 0

    fun getHistoryEntries(): List<ClipboardHistoryEntry> = getClipboardDao()?.getAllSnapshot() ?: emptyList()

    fun getHistoryEntry(position: Int) = getClipboardDao()?.getAt(position)

    fun getHistoryEntryContent(id: Long) = getClipboardDao()?.get(id)

    fun setHistoryChangeListener(listener: ClipboardDao.Listener?) {
        getClipboardDao()?.listener = listener
    }

    private fun isClipSensitive(description: ClipDescription?, inputType: Int, text: CharSequence?): Boolean {
        if (ClipboardManagerCompat.isClipSensitive(description)) return true
        if (InputTypeUtils.isAnyPasswordInputType(inputType)) return true
        return !TextUtils.isEmpty(text) && ClipboardPrivacyUtils.isSensitiveText(text)
    }

    private fun applyPinButtonVisuals(pinButton: ImageView, isPinned: Boolean, colors: Colors) {
        if (isPinned) {
            colors.setColor(pinButton, ColorType.CLIPBOARD_PIN)
            pinButton.alpha = 1.0f
            pinButton.contentDescription = latinIME.getString(R.string.clipboard_unpin_clip)
        } else {
            colors.setColor(pinButton, ColorType.CLIPBOARD_SUGGESTION_ICON)
            pinButton.alpha = 0.75f
            pinButton.contentDescription = latinIME.getString(R.string.clipboard_pin_clip)
        }
    }

    fun getClipboardSuggestionView(editorInfo: EditorInfo?, parent: ViewGroup?): View? {
        // maybe no need to create a new view
        // but a cache has to consider a few possible changes, so better don't implement without need
        clipboardSuggestionView = null

        // get the content, or return null
        val settingsValues = latinIME.mSettings.current ?: return null
        if (!settingsValues.mSuggestClipboardContent) return null
        if (dontShowCurrentSuggestion) return null
        if (parent == null) return null
        if (isUserLocked(latinIME) || isDeviceLocked(latinIME)) return null
        val cm = clipboardManager ?: return null
        val clipData = runCatching { cm.primaryClip }.getOrNull() ?: return null
        if (clipData.itemCount == 0) return null
        val clipItem = clipData.getItemAt(0) ?: return null
        val description = clipData.description
        val hasText = description?.hasMimeType("text/*") == true
        val hasImage = description?.hasMimeType("image/*") == true && clipItem.uri != null
        if (!hasText && !hasImage) return null
        val timeStamp = ClipboardManagerCompat.getClipTimestamp(clipData)
        if (System.currentTimeMillis() - timeStamp > RECENT_TIME_MILLIS) return null
        val content = clipItem.coerceToText(latinIME)

        val inputType = editorInfo?.inputType ?: InputType.TYPE_NULL
        val isClipExplicitlySensitive = ClipboardManagerCompat.isClipSensitive(description)
        val isSensitive = isClipSensitive(description, inputType, if (hasText) content else null)
        if (hasImage && !hasText && isClipExplicitlySensitive) return null

        // create the view
        val binding = ClipboardSuggestionBinding.inflate(LayoutInflater.from(latinIME), parent, false)
        val textView = binding.clipboardSuggestionText
        val clipIcon = KeyboardIconsSet.instance.getIconDrawable(ToolbarKey.PASTE.name.lowercase())
        clipIcon?.setBounds(0, 0, textView.lineHeight, textView.lineHeight) // scale the icon to the text
        textView.setCompoundDrawablesRelative(clipIcon, null, null, null)
        if (hasText) {
            if (TextUtils.isEmpty(content)) return null
            if (InputTypeUtils.isNumberInputType(inputType) && !content.isValidNumber()) return null
            val shortenedContent = content.take(200) // for display only
            KeyboardTypeface.applyToTextView(textView)
            textView.text = if (isSensitive) ClipboardPrivacyUtils.maskSensitiveText(shortenedContent) else shortenedContent
        }
        val onClickListener = View.OnClickListener {
            dontShowCurrentSuggestion = true
            if (hasText) latinIME.onTextInput(content.toString())
            else latinIME.onEvent(Event.createSoftwareKeypressEvent(KeyCode.CLIPBOARD_PASTE, 0,
                Constants.NOT_A_COORDINATE, Constants.NOT_A_COORDINATE, false))
            AudioAndHapticFeedbackManager.getInstance().performHapticAndAudioFeedback(KeyCode.NOT_SPECIFIED, it, HapticEvent.KEY_PRESS)
            binding.root.isGone = true
        }
        textView.setOnClickListener(onClickListener)

        if (hasImage) {
            if (InputTypeUtils.isNumberInputType(inputType)) return null
            val imageView = binding.clipboardSuggestionImage
            imageView.isVisible = true
            try {
                imageView.setImageURI(clipItem.uri)
            } catch (e: Exception) {
                Log.w(TAG, "error setting clipboard image", e) // happens with SecurityException: Permission Denial
                return null
            }
            imageView.setOnClickListener(onClickListener)
        }

        val colors = settingsValues.mColors
        val pinButton = binding.clipboardSuggestionPin
        val dao = if (!isSensitive && settingsValues.mClipboardHistoryEnabled) getClipboardDao() else null
        if (dao != null && (hasText || (hasImage && description != null && maySaveFromUri(clipItem.uri, latinIME)))) {
            pinButton.isVisible = true
            pinButton.scaleX = 0.8f
            pinButton.scaleY = 0.8f
            val initiallyPinned = if (hasText) dao.isTextPinned(content.toString()) else dao.isTimestampPinned(timeStamp)
            applyPinButtonVisuals(pinButton, initiallyPinned, colors)
            pinButton.setOnClickListener {
                val nowPinned = if (hasText) {
                    dao.toggleOrAddPinnedText(timeStamp, content.toString())
                } else {
                    val uri = clipItem.uri
                    if (uri != null && description != null) {
                        dao.toggleOrAddPinnedUri(timeStamp, uri, description, latinIME) ?: false
                    } else false
                }
                applyPinButtonVisuals(pinButton, nowPinned, colors)
                AudioAndHapticFeedbackManager.getInstance().performHapticAndAudioFeedback(KeyCode.NOT_SPECIFIED, it, HapticEvent.KEY_PRESS)
            }
        } else {
            pinButton.isGone = true
        }

        val closeButton = binding.clipboardSuggestionClose
        closeButton.setImageDrawable(KeyboardIconsSet.instance.getIconDrawable(ToolbarKey.CLOSE_HISTORY.name.lowercase()))
        // don't, because this makes the button harder to hit (but the size is nice)
        // closeButton.layoutParams.width = textView.lineHeight // scale the icon to the text
        // closeButton.layoutParams.height = textView.lineHeight
        // just shrink the image a little, but don't change button size
        closeButton.scaleX = 0.8f
        closeButton.scaleY = 0.8f
        closeButton.setOnClickListener { removeClipboardSuggestion() }

        if (colors.themeStyle == KeyboardTheme.STYLE_WINDOWS_PHONE) {
            ContextCompat.getDrawable(latinIME, R.drawable.clipboard_suggestion_background_wp)?.mutate()?.let {
                binding.root.background = it
            }
        }
        textView.setTextColor(colors.get(ColorType.KEY_TEXT))
        clipIcon?.let { colors.setColor(it, ColorType.CLIPBOARD_SUGGESTION_ICON) }
        colors.setColor(closeButton, ColorType.REMOVE_SUGGESTION_ICON)
        colors.setBackground(binding.root, ColorType.CLIPBOARD_SUGGESTION_BACKGROUND)

        clipboardSuggestionView = binding.root
        return clipboardSuggestionView
    }

    private fun removeClipboardSuggestion() {
        dontShowCurrentSuggestion = true
        val csv = clipboardSuggestionView ?: return
        if (csv.parent != null && !csv.isGone) {
            // clipboard view is shown ->
            latinIME.setNeutralSuggestionStrip()
            latinIME.mHandler.postResumeSuggestions(false)
        }
        csv.isGone = true
    }

    companion object {
        private val TAG = "ClipboardHistoryManager"

        // avoid showing the current suggestion because it has been dismissed or pasted
        private var dontShowCurrentSuggestion: Boolean = false

        const val RECENT_TIME_MILLIS = 3 * 60 * 1000L // 3 minutes (for clipboard suggestions)

        private fun maySaveFromUri(uri: Uri?, context: Context): Boolean {
            val maxSize = context.prefs().getInt(Settings.PREF_CLIPBOARD_FILES_SIZE_LIMIT, Defaults.PREF_CLIPBOARD_FILES_SIZE_LIMIT)
            val saveUriData = context.prefs().getBoolean(Settings.PREF_CLIPBOARD_USE_FILES, Defaults.PREF_CLIPBOARD_USE_FILES)
            if (uri == null || !saveUriData) return false
            try {
                context.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null).use {
                    if (it?.moveToFirst() != true) return false
                    val size = it.getLong(0)
                    return size <= maxSize * 1000000 // maxSize is megabytes
                }
            } catch (e: Exception) {
                Log.w(TAG, "error checking clip size", e) // happens with SecurityException: Permission Denial
                return false
            }
        }
    }
}
