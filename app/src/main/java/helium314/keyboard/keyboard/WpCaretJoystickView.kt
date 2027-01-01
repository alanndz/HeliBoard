// SPDX-License-Identifier: GPL-3.0-only
package helium314.keyboard.keyboard

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.Handler
import android.os.Looper
import android.util.AttributeSet
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.core.graphics.ColorUtils
import helium314.keyboard.event.HapticEvent
import helium314.keyboard.keyboard.internal.keyboard_parser.floris.KeyCode
import helium314.keyboard.latin.AudioAndHapticFeedbackManager
import helium314.keyboard.latin.common.ColorType
import helium314.keyboard.latin.common.Constants
import helium314.keyboard.latin.settings.Defaults
import helium314.keyboard.latin.settings.Settings
import helium314.keyboard.latin.utils.isBrightColor
import helium314.keyboard.latin.utils.prefs
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * Lightweight Windows Phone 8.1 / 10 precision caret joystick overlay.
 * Renders a compact matte circular puck with an accent center dot that shifts in the drag
 * direction and dispatches continuous 4-way cursor movement through [KeyboardActionListener].
 */
class WpCaretJoystickView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0
) : View(context, attrs, defStyleAttr) {

    var keyboardActionListener: KeyboardActionListener? = null

    private val density = resources.displayMetrics.density
    private val puckRadiusPx = PUCK_DIAMETER_DP * 0.5f * density
    private val haloGapPx = HALO_GAP_DP * density
    private val dotRadiusPx = CENTER_DOT_DIAMETER_DP * 0.5f * density
    private val maxKnobOffsetPx = MAX_KNOB_OFFSET_DP * density
    private val deadzonePx = DEADZONE_DP * density
    private val maxSpeedDistancePx = MAX_SPEED_DISTANCE_DP * density

    private val haloPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val ringPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.25f * density
    }
    private val dotPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }

    private val handler = Handler(Looper.getMainLooper())
    private var isDragging = false
    private var downRawX = 0f
    private var downRawY = 0f
    private var knobOffsetX = 0f
    private var knobOffsetY = 0f
    private var activeKeyCode = 0
    private var repeatIntervalMs = MAX_REPEAT_INTERVAL_MS

    private val repeatRunnable = object : Runnable {
        override fun run() {
            if (!isDragging || activeKeyCode == 0) return
            dispatchCursorStep(activeKeyCode)
            handler.postDelayed(this, repeatIntervalMs)
        }
    }

    /**
     * Positions this joystick cleanly over the junction between the left Shift, `&123`, and `,`
     * keys on alpha/symbol layouts when [KeyboardTheme.STYLE_WINDOWS_PHONE] is active, and hides
     * it cleanly on all other styles or panels.
     */
    private fun isJoystickEnabled(): Boolean =
        Settings.getValues().mColors.themeStyle == KeyboardTheme.STYLE_WINDOWS_PHONE &&
            context.prefs().getBoolean(Settings.PREF_WP_CARET_JOYSTICK, Defaults.PREF_WP_CARET_JOYSTICK)

    fun updatePositionForKeyboard(keyboard: Keyboard?, offsetLeft: Int = 0, offsetTop: Int = 0) {
        if (!isJoystickEnabled() || keyboard == null || !keyboard.mId.element.isAlphaOrSymbol) {
            stopDragging()
            visibility = GONE
            return
        }

        val lp = layoutParams as? ViewGroup.MarginLayoutParams ?: return
        val viewWidth = if (lp.width > 0) lp.width else (TOUCH_SIZE_DP * density).toInt()
        val viewHeight = if (lp.height > 0) lp.height else (TOUCH_SIZE_DP * density).toInt()

        val symbolKey = keyboard.sortedKeys.firstOrNull {
            it.code == KeyCode.SYMBOL || it.code == KeyCode.ALPHA || it.code == KeyCode.SYMBOL_ALPHA
        }
        val shiftKey = keyboard.mShiftKeys.firstOrNull()

        val anchorX: Float
        val anchorY: Float
        if (symbolKey != null) {
            // Junction between bottom-left &123 and the adjacent key (comma / emoji / space)
            anchorX = symbolKey.x + symbolKey.width + symbolKey.horizontalGap * 0.5f
            anchorY = if (shiftKey != null && shiftKey.y < symbolKey.y) {
                (shiftKey.y + shiftKey.height + symbolKey.y) * 0.5f
            } else {
                symbolKey.y - keyboard.mVerticalGap * 0.5f
            }
        } else if (shiftKey != null) {
            anchorX = shiftKey.x + shiftKey.width + shiftKey.horizontalGap * 0.5f
            anchorY = shiftKey.y + shiftKey.height + keyboard.mVerticalGap * 0.5f
        } else {
            anchorX = keyboard.mOccupiedWidth * 0.15f
            anchorY = keyboard.mOccupiedHeight * 0.75f
        }

        val maxLeft = max(0, keyboard.mOccupiedWidth - viewWidth)
        val maxTop = max(0, keyboard.mOccupiedHeight - viewHeight)
        val newLeft = offsetLeft + (anchorX - viewWidth * 0.5f).toInt().coerceIn(0, maxLeft)
        val newTop = offsetTop + (anchorY - viewHeight * 0.5f).toInt().coerceIn(0, maxTop)

        if (lp.leftMargin != newLeft || lp.topMargin != newTop) {
            lp.leftMargin = newLeft
            lp.topMargin = newTop
            layoutParams = lp
        }
        visibility = VISIBLE
        invalidate()
    }

    fun cancelDrag() {
        stopDragging()
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val colors = Settings.getValues().mColors
        if (colors.themeStyle != KeyboardTheme.STYLE_WINDOWS_PHONE) return

        val cx = width * 0.5f
        val cy = height * 0.5f
        val radius = min(puckRadiusPx, min(cx, cy) - ringPaint.strokeWidth)
        if (radius <= 0f) return

        val accentColor = colors.get(ColorType.ACTION_KEY_BACKGROUND)
        val mainBackgroundColor = colors.get(ColorType.MAIN_BACKGROUND)
        val isLightTheme = isBrightColor(mainBackgroundColor)

        // Carve a crisp circular gap around the puck so surrounding key corners look notched,
        // not awkwardly overlapped.
        haloPaint.color = mainBackgroundColor
        val haloRadius = min(radius + haloGapPx, min(cx, cy))
        canvas.drawCircle(cx, cy, haloRadius, haloPaint)

        bgPaint.color = if (isLightTheme) COLOR_PUCK_LIGHT else COLOR_PUCK_DARK
        ringPaint.color = if (isDragging) {
            accentColor
        } else {
            ColorUtils.setAlphaComponent(if (isLightTheme) Color.BLACK else Color.WHITE, 96)
        }
        dotPaint.color = accentColor

        canvas.drawCircle(cx, cy, radius, bgPaint)
        canvas.drawCircle(cx, cy, radius - ringPaint.strokeWidth * 0.5f, ringPaint)
        canvas.drawCircle(cx + knobOffsetX, cy + knobOffsetY, dotRadiusPx, dotPaint)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (visibility != VISIBLE || !isJoystickEnabled()) {
            stopDragging()
            return false
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downRawX = event.rawX
                downRawY = event.rawY
                knobOffsetX = 0f
                knobOffsetY = 0f
                activeKeyCode = 0
                isDragging = true
                parent?.requestDisallowInterceptTouchEvent(true)
                AudioAndHapticFeedbackManager.getInstance().performHapticFeedback(this, HapticEvent.KEY_PRESS)
                invalidate()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (!isDragging) return false
                val dx = event.rawX - downRawX
                val dy = event.rawY - downRawY
                val distance = hypot(dx, dy)

                if (distance > 0f) {
                    val clamped = min(distance, maxKnobOffsetPx)
                    val scale = clamped / distance
                    knobOffsetX = dx * scale
                    knobOffsetY = dy * scale
                } else {
                    knobOffsetX = 0f
                    knobOffsetY = 0f
                }

                if (distance < deadzonePx) {
                    if (activeKeyCode != 0) {
                        activeKeyCode = 0
                        handler.removeCallbacks(repeatRunnable)
                    }
                } else {
                    val newKeyCode = resolveDirectionKeyCode(dx, dy)
                    val fraction = ((distance - deadzonePx) / max(1f, maxSpeedDistancePx - deadzonePx)).coerceIn(0f, 1f)
                    repeatIntervalMs = (MAX_REPEAT_INTERVAL_MS - (MAX_REPEAT_INTERVAL_MS - MIN_REPEAT_INTERVAL_MS) * fraction).toLong()
                    if (newKeyCode != activeKeyCode) {
                        activeKeyCode = newKeyCode
                        handler.removeCallbacks(repeatRunnable)
                        dispatchCursorStep(activeKeyCode)
                        handler.postDelayed(repeatRunnable, INITIAL_REPEAT_DELAY_MS)
                    }
                }
                invalidate()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                stopDragging()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    private fun resolveDirectionKeyCode(dx: Float, dy: Float): Int {
        val absX = abs(dx)
        val absY = abs(dy)
        val isCurrentlyHorizontal = activeKeyCode == KeyCode.ARROW_LEFT || activeKeyCode == KeyCode.ARROW_RIGHT
        val isCurrentlyVertical = activeKeyCode == KeyCode.ARROW_UP || activeKeyCode == KeyCode.ARROW_DOWN
        val horizontalDominant = when {
            isCurrentlyHorizontal -> absX * AXIS_HYSTERESIS >= absY
            isCurrentlyVertical -> absX > absY * AXIS_HYSTERESIS
            else -> absX >= absY
        }
        return if (horizontalDominant) {
            if (dx < 0f) KeyCode.ARROW_LEFT else KeyCode.ARROW_RIGHT
        } else {
            if (dy < 0f) KeyCode.ARROW_UP else KeyCode.ARROW_DOWN
        }
    }

    private fun dispatchCursorStep(keyCode: Int) {
        val listener = keyboardActionListener ?: return
        listener.onCodeInput(keyCode, Constants.NOT_A_COORDINATE, Constants.NOT_A_COORDINATE, false)
        AudioAndHapticFeedbackManager.getInstance().performHapticFeedback(this, HapticEvent.GESTURE_MOVE)
    }

    private fun stopDragging() {
        handler.removeCallbacks(repeatRunnable)
        val changed = isDragging || knobOffsetX != 0f || knobOffsetY != 0f || activeKeyCode != 0
        isDragging = false
        activeKeyCode = 0
        knobOffsetX = 0f
        knobOffsetY = 0f
        parent?.requestDisallowInterceptTouchEvent(false)
        if (changed) invalidate()
    }

    override fun onDetachedFromWindow() {
        stopDragging()
        super.onDetachedFromWindow()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility != VISIBLE) {
            stopDragging()
        }
    }

    companion object {
        private const val TOUCH_SIZE_DP = 30f
        private const val PUCK_DIAMETER_DP = 20f
        private const val HALO_GAP_DP = 3.5f
        private const val CENTER_DOT_DIAMETER_DP = 5.6f
        private const val MAX_KNOB_OFFSET_DP = 4.6f
        private const val DEADZONE_DP = 8f
        private const val MAX_SPEED_DISTANCE_DP = 44f
        private const val AXIS_HYSTERESIS = 1.2f
        private const val INITIAL_REPEAT_DELAY_MS = 210L
        private const val MAX_REPEAT_INTERVAL_MS = 175L
        private const val MIN_REPEAT_INTERVAL_MS = 45L
        private const val COLOR_PUCK_DARK = 0xFF222222.toInt()
        private const val COLOR_PUCK_LIGHT = 0xFFE0E0E0.toInt()
    }
}
