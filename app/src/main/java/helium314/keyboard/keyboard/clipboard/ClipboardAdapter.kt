// SPDX-License-Identifier: GPL-3.0-only

package helium314.keyboard.keyboard.clipboard

import android.annotation.SuppressLint
import android.graphics.Typeface
import android.util.TypedValue
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.TextView
import androidx.annotation.StringRes
import androidx.recyclerview.widget.RecyclerView
import androidx.recyclerview.widget.StaggeredGridLayoutManager
import helium314.keyboard.keyboard.KeyboardTypeface
import helium314.keyboard.latin.ClipboardHistoryEntry
import helium314.keyboard.latin.ClipboardHistoryManager
import helium314.keyboard.latin.R
import helium314.keyboard.latin.common.ColorType
import helium314.keyboard.latin.settings.Settings

class ClipboardAdapter(
       val clipboardLayoutParams: ClipboardLayoutParams,
       val keyEventListener: OnKeyEventListener
) : RecyclerView.Adapter<RecyclerView.ViewHolder>() {

    private sealed class ClipboardListItem {
        data class Header(@StringRes val titleResId: Int, val isPinnedSection: Boolean) : ClipboardListItem()
        data class Entry(val entry: ClipboardHistoryEntry) : ClipboardListItem()
    }

    var clipboardHistoryManager: ClipboardHistoryManager? = null

    var pinnedIconResId = 0
    var itemBackgroundId = 0
    var itemTypeFace: Typeface? = null
    var itemTextColor = 0
    var itemTextSize = 0f

    private var displayItems: List<ClipboardListItem> = emptyList()

    private fun buildDisplayItems(): List<ClipboardListItem> {
        val entries = clipboardHistoryManager?.getHistoryEntries() ?: return emptyList()
        if (entries.isEmpty()) return emptyList()
        val pinned = entries.filter { it.isPinned }
        val recent = entries.filter { !it.isPinned }
        val items = ArrayList<ClipboardListItem>(entries.size + 2)
        val pinnedFirst = Settings.getValues()?.mClipboardHistoryPinnedFirst != false
        if (pinnedFirst) {
            if (pinned.isNotEmpty()) {
                items.add(ClipboardListItem.Header(R.string.clipboard_section_pinned, true))
                pinned.forEach { items.add(ClipboardListItem.Entry(it)) }
            }
            if (recent.isNotEmpty()) {
                items.add(ClipboardListItem.Header(R.string.clipboard_section_recent, false))
                recent.forEach { items.add(ClipboardListItem.Entry(it)) }
            }
        } else {
            if (recent.isNotEmpty()) {
                items.add(ClipboardListItem.Header(R.string.clipboard_section_recent, false))
                recent.forEach { items.add(ClipboardListItem.Entry(it)) }
            }
            if (pinned.isNotEmpty()) {
                items.add(ClipboardListItem.Header(R.string.clipboard_section_pinned, true))
                pinned.forEach { items.add(ClipboardListItem.Entry(it)) }
            }
        }
        return items
    }

    @SuppressLint("NotifyDataSetChanged")
    fun refreshItems(notify: Boolean = true) {
        displayItems = buildDisplayItems()
        if (notify) notifyDataSetChanged()
    }

    fun canSwipeRemove(adapterPosition: Int): Boolean {
        val item = displayItems.getOrNull(adapterPosition) as? ClipboardListItem.Entry ?: return false
        return !item.entry.isPinned
    }

    fun getEntryIdAt(adapterPosition: Int): Long? =
        (displayItems.getOrNull(adapterPosition) as? ClipboardListItem.Entry)?.entry?.id

    fun findAdapterPositionForCachePosition(cachePosition: Int): Int {
        val entry = clipboardHistoryManager?.getHistoryEntry(cachePosition) ?: return RecyclerView.NO_POSITION
        return displayItems.indexOfFirst { it is ClipboardListItem.Entry && it.entry.id == entry.id }
    }

    override fun getItemViewType(position: Int): Int = when (displayItems[position]) {
        is ClipboardListItem.Header -> VIEW_TYPE_HEADER
        is ClipboardListItem.Entry -> VIEW_TYPE_ENTRY
    }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): RecyclerView.ViewHolder {
        val inflater = LayoutInflater.from(parent.context)
        return when (viewType) {
            VIEW_TYPE_HEADER -> {
                val view = inflater.inflate(R.layout.clipboard_section_header, parent, false)
                HeaderViewHolder(view)
            }
            else -> {
                val view = inflater.inflate(R.layout.clipboard_entry_key, parent, false)
                EntryViewHolder(view)
            }
        }
    }

    override fun onBindViewHolder(holder: RecyclerView.ViewHolder, position: Int) {
        when (val item = displayItems[position]) {
            is ClipboardListItem.Header -> (holder as HeaderViewHolder).bind(item)
            is ClipboardListItem.Entry -> (holder as EntryViewHolder).setContent(item.entry)
        }
    }

    override fun getItemCount() = displayItems.size

    private inner class HeaderViewHolder(view: View) : RecyclerView.ViewHolder(view) {
        private val titleView: TextView = view.findViewById(R.id.clipboard_section_header_title)

        fun bind(header: ClipboardListItem.Header) {
            (itemView.layoutParams as? StaggeredGridLayoutManager.LayoutParams)?.isFullSpan = true
            titleView.setText(header.titleResId)
            if (itemTypeFace != null) {
                titleView.typeface = itemTypeFace
            } else {
                KeyboardTypeface.applyToTextView(titleView)
            }
            if (itemTextSize > 0f) {
                titleView.setTextSize(TypedValue.COMPLEX_UNIT_PX, itemTextSize * 0.82f)
            }
            val colors = Settings.getValues().mColors
            titleView.setTextColor(
                colors.get(if (header.isPinnedSection) ColorType.CLIPBOARD_PIN else ColorType.KEY_HINT_TEXT)
            )
        }
    }

    inner class EntryViewHolder(
            view: View
    ) : RecyclerView.ViewHolder(view), View.OnClickListener, View.OnTouchListener, View.OnLongClickListener {

        private val pinnedIconView: ImageView
        private val contentTextView: TextView
        private val contentImageView: ImageView

        init {
            view.apply {
                setOnClickListener(this@EntryViewHolder)
                setOnTouchListener(this@EntryViewHolder)
                setOnLongClickListener(this@EntryViewHolder)
                setBackgroundResource(itemBackgroundId)
                isHapticFeedbackEnabled = false
            }
            Settings.getValues().mColors.setBackground(view, ColorType.KEY_BACKGROUND)
            pinnedIconView = view.findViewById<ImageView>(R.id.clipboard_entry_pinned_icon).apply {
                visibility = View.GONE
                setImageResource(pinnedIconResId)
            }
            contentTextView = view.findViewById<TextView>(R.id.clipboard_entry_text_content).apply {
                typeface = itemTypeFace
                setTextColor(itemTextColor)
                setTextSize(TypedValue.COMPLEX_UNIT_PX, itemTextSize)
            }
            contentImageView = view.findViewById(R.id.clipboard_entry_image_content)
            clipboardLayoutParams.setItemProperties(view)
            val colors = Settings.getValues().mColors
            colors.setColor(pinnedIconView, ColorType.CLIPBOARD_PIN)
        }

        fun setContent(historyEntry: ClipboardHistoryEntry?) {
            if (historyEntry == null) return
            (itemView.layoutParams as? StaggeredGridLayoutManager.LayoutParams)?.isFullSpan = false
            itemView.tag = historyEntry.id
            if (historyEntry.filename != null) {
                historyEntry.setImageAndDescription(contentImageView, contentTextView)
            } else {
                contentTextView.text = historyEntry.text?.take(1000) // truncate displayed text for performance reasons
            }
            pinnedIconView.visibility = if (historyEntry.isPinned) View.VISIBLE else View.GONE
            contentImageView.visibility = if (historyEntry.filename != null) View.VISIBLE else View.GONE
            contentTextView.visibility = if (contentTextView.text.isNullOrEmpty()) View.GONE else View.VISIBLE
        }

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouch(view: View, event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                keyEventListener.onKeyDown(view.tag as Long)
            }
            return false
        }

        override fun onClick(view: View) {
            keyEventListener.onKeyUp(view.tag as Long)
        }

        override fun onLongClick(view: View): Boolean {
            clipboardHistoryManager?.toggleClipPinned(view.tag as Long)
            return true
        }
    }

    companion object {
        private const val VIEW_TYPE_HEADER = 0
        private const val VIEW_TYPE_ENTRY = 1
    }
}
