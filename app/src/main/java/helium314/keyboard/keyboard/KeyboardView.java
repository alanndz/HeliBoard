/*
 * Copyright (C) 2010 The Android Open Source Project
 * modified
 * SPDX-License-Identifier: Apache-2.0 AND GPL-3.0-only
 */

package helium314.keyboard.keyboard;

import static helium314.keyboard.keyboard.KeyboardTheme.STYLE_BLACKBERRY_10;
import static helium314.keyboard.keyboard.KeyboardTheme.STYLE_ROUNDED;
import static helium314.keyboard.keyboard.KeyboardTheme.STYLE_WINDOWS_PHONE;

import android.content.Context;
import android.content.res.TypedArray;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Paint.Align;
import android.graphics.Path;
import android.graphics.PorterDuff;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.NinePatchDrawable;
import android.text.TextUtils;
import android.util.AttributeSet;
import android.view.View;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import helium314.keyboard.keyboard.emoji.EmojiPageKeyboardView;
import helium314.keyboard.keyboard.internal.KeyDrawParams;
import helium314.keyboard.keyboard.internal.KeyVisualAttributes;
import helium314.keyboard.keyboard.internal.keyboard_parser.floris.KeyCode;
import helium314.keyboard.latin.R;
import helium314.keyboard.latin.common.ColorType;
import helium314.keyboard.latin.common.Colors;
import helium314.keyboard.latin.common.Constants;
import helium314.keyboard.latin.common.StringUtilsKt;
import helium314.keyboard.latin.settings.Settings;
import helium314.keyboard.latin.suggestions.MoreSuggestions;
import helium314.keyboard.latin.suggestions.MoreSuggestionsView;
import helium314.keyboard.latin.utils.ColorUtilKt;
import helium314.keyboard.latin.utils.TypefaceUtils;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.TreeMap;

/** A view that renders a virtual {@link Keyboard}. */
// todo: this ThemeStyle-dependent stuff really should not be in here!
public class KeyboardView extends View {
    // XML attributes
    private final KeyVisualAttributes mKeyVisualAttributes;
    // Default keyLabelFlags from {@link KeyboardTheme}.
    // Currently only "alignHintLabelToBottom" is supported.
    private final int mDefaultKeyLabelFlags;
    private final float mKeyHintLetterPadding;
    private final String mKeyPopupHintLetter;
    private final float mKeyPopupHintLetterPadding;
    private final float mKeyShiftedLetterHintPadding;
    private final float mKeyTextShadowRadius;
    private final float mVerticalCorrection;
    private final Drawable mKeyBackground;
    private final Drawable mFunctionalKeyBackground;
    private final Drawable mActionKeyBackground;
    private final Drawable mSpacebarBackground;
    private final float mSpacebarIconWidthRatio;
    private final Rect mKeyBackgroundPadding = new Rect();
    private static final float KET_TEXT_SHADOW_RADIUS_DISABLED = -1.0f;
    private static final int BB10_SEAM_COLOR = 0xFF000000;
    private static final int BB10_KEY_BASE_TOKEN = 0xFF232323;
    private static final int BB10_FUNC_BASE_TOKEN = 0xFF101010;
    private static final int[] BB10_KEY_GRADIENT = {
            0xFF2E2E2E, 0xFF282828, 0xFF262626, 0xFF252525, 0xFF242424
    };
    private static final float[] BB10_KEY_STOPS = {0f, 0.25f, 0.50f, 0.75f, 1f};
    private static final int[] BB10_SPACEBAR_GRADIENT = {
            0xFF353535, 0xFF2F2F2F, 0xFF2B2B2B
    };
    private static final float[] BB10_SPACEBAR_STOPS = {0f, 0.50f, 1f};
    private static final int BB10_SPACEBAR_INNER_BORDER = 0xFF454545;
    private static final int[] BB10_GLOBE_GRADIENT = {
            0xFF1E1E1E, 0xFF181818, 0xFF141414
    };
    private static final int[] BB10_PERIOD_GRADIENT = {
            0xFF242424, 0xFF1F1F1F, 0xFF1B1B1B
    };
    private static final float[] BB10_BOTTOM_MOD_STOPS = {0f, 0.50f, 1f};
    private static final int[] BB10_FUNC_GRADIENT = {
            0xFF191919, 0xFF101010, 0xFF090909, 0xFF040404
    };
    private static final float[] BB10_FUNC_STOPS = {0f, 0.22f, 0.65f, 1f};
    private static final int[] BB10_FUNC_TOP_BEVEL = {
            0xFF363636, 0xFF363636, 0x00363636, 0x00363636
    };
    private static final float[] BB10_TOP_BEVEL_STOPS = {0f, 0.04f, 0.14f, 1f};
    private static final float BB10_DIVIDER_HEIGHT_DP = 5.25f;
    private static final float BB10_DIVIDER_EDGE_DP = 1.0f;
    protected static final float BB10_SEAM_INSET_DP = 1.75f;
    private static final int BB10_DIVIDER_TOP_HIGHLIGHT = 0xFFDAD8D0;
    private static final int[] BB10_DIVIDER_BODY_GRADIENT = {
            0xFF8C8A84, 0xFF72706A
    };
    private static final int BB10_DIVIDER_BOTTOM_SHADOW = 0xFF282724;
    private static final int BB10_ACCENT = 0xFF00A8E8;
    private static final int BB10_CAT_LETTER = 0;
    private static final int BB10_CAT_SPACEBAR = 1;
    private static final int BB10_CAT_GLOBE = 2;
    private static final int BB10_CAT_PERIOD = 3;
    private static final int BB10_CAT_FUNC = 4;
    private static final int BB10_SHADER_PRESSED = 10;
    private static final int BB10_SHADER_FUNC_BEVEL = 11;
    private static final int BB10_SHADER_CUSTOM_KEY = 12;
    private static final int BB10_SHADER_CUSTOM_FUNC = 13;
    private static final int BB10_SHADER_DIVIDER = 14;
    private final Paint mBb10Paint = new Paint();
    private final RectF mBb10KeyRect = new RectF();
    private final RectF mBb10BevelRect = new RectF();
    private final Path mBb10KeyPath = new Path();
    private final HashMap<Long, LinearGradient> mBb10GradientCache = new HashMap<>();
    private int mBb10CachePaletteHash = 0;
    private final float mDensity;
    protected final Colors mColors;
    private float mKeyScaleForText;
    protected float mFontSizeMultiplier;
    protected float mHintFontSizeMultiplier;

    // The maximum key label width in the proportion to the key width.
    private static final float MAX_LABEL_RATIO = 0.90f;

    // Main keyboard
    // TODO: Consider having a dummy keyboard object to make this @NonNull
    @Nullable
    private Keyboard mKeyboard;
    @NonNull
    private final KeyDrawParams mKeyDrawParams = new KeyDrawParams();

    // Drawing
    /** True if all keys should be drawn */
    private boolean mInvalidateAllKeys;
    /** The keys that should be drawn */
    private final HashSet<Key> mInvalidatedKeys = new HashSet<>();
    /** The working rectangle for clipping */
    private final Rect mClipRect = new Rect();
    /** The keyboard bitmap buffer for faster updates */
    private Bitmap mOffscreenBuffer;
    /** Flag for whether the key hints should be displayed */
    private boolean mShowsHints;
    /** Scale for downscaling icons and fixed size backgrounds if keyboard height is set below 80% */
    private float mIconScaleFactor;
    /** The canvas for the above mutable keyboard bitmap */
    @NonNull
    private final Canvas mOffscreenCanvas = new Canvas();
    @NonNull
    private final Paint mPaint = new Paint();
    private final Paint.FontMetrics mFontMetrics = new Paint.FontMetrics();

    public KeyboardView(final Context context, final AttributeSet attrs) {
        this(context, attrs, R.attr.keyboardViewStyle);
    }

    public KeyboardView(final Context context, final AttributeSet attrs, final int defStyle) {
        super(context, attrs, defStyle);
        mColors = Settings.getValues().mColors;

        final TypedArray keyboardViewAttr = context.obtainStyledAttributes(attrs,
                R.styleable.KeyboardView, defStyle, R.style.KeyboardView);
        if (this instanceof MoreSuggestionsView)
            mKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.MORE_SUGGESTIONS_WORD_BACKGROUND);
        else if (this instanceof PopupKeysKeyboardView)
            mKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.POPUP_KEYS_BACKGROUND);
        else
            mKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.KEY_BACKGROUND);
        mKeyBackground.getPadding(mKeyBackgroundPadding);
        mFunctionalKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.FUNCTIONAL_KEY_BACKGROUND);
        mSpacebarBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.SPACE_BAR_BACKGROUND);
        if (this instanceof PopupKeysKeyboardView)
            mActionKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.ACTION_KEY_POPUP_KEYS_BACKGROUND);
        else
            mActionKeyBackground = mColors.selectAndColorDrawable(keyboardViewAttr, ColorType.ACTION_KEY_BACKGROUND);

        mSpacebarIconWidthRatio = keyboardViewAttr.getFloat(
                R.styleable.KeyboardView_spacebarIconWidthRatio, 1.0f);
        mKeyHintLetterPadding = keyboardViewAttr.getDimension(
                R.styleable.KeyboardView_keyHintLetterPadding, 0.0f);
        mKeyPopupHintLetter = Settings.getValues().mShowsPopupHints
                ? keyboardViewAttr.getString(R.styleable.KeyboardView_keyPopupHintLetter)
                : "";
        mKeyPopupHintLetterPadding = keyboardViewAttr.getDimension(
                R.styleable.KeyboardView_keyPopupHintLetterPadding, 0.0f);
        mKeyShiftedLetterHintPadding = keyboardViewAttr.getDimension(
                R.styleable.KeyboardView_keyShiftedLetterHintPadding, 0.0f);
        mKeyTextShadowRadius = keyboardViewAttr.getFloat(
                R.styleable.KeyboardView_keyTextShadowRadius, KET_TEXT_SHADOW_RADIUS_DISABLED);
        mVerticalCorrection = keyboardViewAttr.getDimension(
                R.styleable.KeyboardView_verticalCorrection, 0.0f);
        keyboardViewAttr.recycle();

        final TypedArray keyAttr = context.obtainStyledAttributes(attrs,
                R.styleable.Keyboard_Key, defStyle, R.style.KeyboardView);
        mDefaultKeyLabelFlags = keyAttr.getInt(R.styleable.Keyboard_Key_keyLabelFlags, 0);
        mKeyVisualAttributes = KeyVisualAttributes.newInstance(keyAttr);
        keyAttr.recycle();

        mPaint.setAntiAlias(true);
        mBb10Paint.setAntiAlias(true);
        mDensity = context.getResources().getDisplayMetrics().density;
        setFitsSystemWindows(true);
    }

    protected boolean isBb10Style() {
        return STYLE_BLACKBERRY_10.equals(mColors.getThemeStyle())
                && !(this instanceof MoreSuggestionsView)
                && !(this instanceof PopupKeysKeyboardView)
                && !(this instanceof EmojiPageKeyboardView);
    }

    protected boolean isBottomRowKey(@NonNull final Key key, @Nullable final Keyboard keyboard) {
        if (keyboard == null) return false;
        final int maxBottom = keyboard.mOccupiedHeight - Math.max(keyboard.mVerticalGap, (int) (10 * mDensity));
        return key.getY() + key.getHeight() >= maxBottom - keyboard.mMostCommonKeyHeight / 4;
    }

    private boolean isBb10MediumLabel(@NonNull final Key key, @NonNull final String label) {
        if ("?123".equals(label) || "&123".equals(label) || "ABC".equals(label) || "123".equals(label)) {
            return true;
        }
        return key.hasActionKeyBackground()
                || (key.hasFunctionalBackground() && label.length() > 1)
                || key.getCode() == KeyCode.ACTION_NEXT
                || key.getCode() == KeyCode.ACTION_PREVIOUS
                || key.getCode() == Constants.CODE_ENTER;
    }

    private int getBb10KeyCategory(@NonNull final Key key, @Nullable final Keyboard keyboard) {
        final int code = key.getCode();
        if (key.getBackgroundType() == Key.BACKGROUND_TYPE_SPACEBAR || code == Constants.CODE_SPACE) {
            return BB10_CAT_SPACEBAR;
        }
        if (key.hasActionKeyBackground()
                || code == KeyCode.SHIFT
                || code == KeyCode.CAPS_LOCK
                || code == KeyCode.DELETE
                || code == KeyCode.DELETE_WORD
                || code == KeyCode.SYMBOL_ALPHA
                || code == KeyCode.SYMBOL
                || code == KeyCode.ALPHA
                || code == KeyCode.SHIFT_ENTER
                || code == KeyCode.ACTION_NEXT
                || code == KeyCode.ACTION_PREVIOUS
                || code == Constants.CODE_ENTER) {
            return BB10_CAT_FUNC;
        }
        if (code == '.' && isBottomRowKey(key, keyboard)) {
            return BB10_CAT_PERIOD;
        }
        if (code == KeyCode.LANGUAGE_SWITCH
                || code == KeyCode.EMOJI
                || code == KeyCode.VOICE_INPUT
                || (code == ',' && isBottomRowKey(key, keyboard))) {
            return BB10_CAT_GLOBE;
        }
        return key.hasFunctionalBackground() ? BB10_CAT_FUNC : BB10_CAT_LETTER;
    }

    @NonNull
    private LinearGradient getCachedBb10Gradient(final int shaderKind, final float top, final float bottom,
            @NonNull final int[] colors, @Nullable final float[] stops) {
        final int topPx = Math.round(top) & 0xFFFF;
        final int bottomPx = Math.round(bottom) & 0xFFFF;
        final long cacheKey = (((long) shaderKind) << 32) | (((long) topPx) << 16) | bottomPx;
        LinearGradient grad = mBb10GradientCache.get(cacheKey);
        if (grad == null) {
            grad = new LinearGradient(0f, top, 0f, bottom, colors, stops, Shader.TileMode.CLAMP);
            mBb10GradientCache.put(cacheKey, grad);
        }
        return grad;
    }

    private void drawBb10Frets(@NonNull final Canvas canvas, @NonNull final Keyboard keyboard) {
        final TreeMap<Integer, Integer> rows = new TreeMap<>();
        for (final Key key : keyboard.getSortedKeys()) {
            if (key.isSpacer() && key.getBackgroundType() == Key.BACKGROUND_TYPE_EMPTY) continue;
            final int top = key.getY() + getPaddingTop();
            final int bottom = top + key.getHeight();
            final Integer existingBottom = rows.get(top);
            if (existingBottom == null || bottom > existingBottom) {
                rows.put(top, bottom);
            }
        }
        if (rows.isEmpty()) return;

        final int width = getWidth() > 0 ? getWidth() : keyboard.mOccupiedWidth + getPaddingLeft() + getPaddingRight();
        // Flat boxed metallic slat (5.25dp total): ~1dp #DAD8D0 top line, flat #8C8A84->#72706A body, ~1dp #282724 bottom line
        final int targetTotalPx = Math.max(3, Math.round(BB10_DIVIDER_HEIGHT_DP * mDensity));
        final List<int[]> bounds = new ArrayList<>(rows.size());
        for (final java.util.Map.Entry<Integer, Integer> e : rows.entrySet()) {
            bounds.add(new int[]{e.getKey(), e.getValue()});
        }

        // Top metallic divider above the first row (1.75dp seam above in mTopPadding, 1.75dp seam below via key insetV)
        final int firstTop = bounds.get(0)[0];
        if (firstTop > 0) {
            final int barTop = Math.max(getPaddingTop(), firstTop - targetTotalPx);
            drawSingleBb10Fret(canvas, width, barTop, firstTop);
        }

        // Metallic divider centered between every consecutive pair of rows (1.75dp seam above & below via key insetV; none below last row)
        for (int i = 0; i < bounds.size() - 1; i++) {
            final int gapTop = bounds.get(i)[1];
            final int gapBottom = bounds.get(i + 1)[0];
            if (gapBottom <= gapTop) continue;
            final int gapH = gapBottom - gapTop;
            final int barH = Math.min(targetTotalPx, gapH);
            final int barTop = gapTop + (gapH - barH) / 2;
            drawSingleBb10Fret(canvas, width, barTop, barTop + barH);
        }
    }

    private void drawSingleBb10Fret(@NonNull final Canvas canvas, final int width,
            final float barTop, final float barBottom) {
        if (barBottom <= barTop) return;
        final float totalH = barBottom - barTop;
        final float edgePx = Math.max(1f, Math.round(BB10_DIVIDER_EDGE_DP * mDensity));
        final float topLineH = Math.min(edgePx, Math.max(1f, totalH * 0.25f));
        final float bottomLineH = Math.min(edgePx, Math.max(1f, totalH * 0.25f));
        final float bodyTop = barTop + topLineH;
        final float bodyBottom = barBottom - bottomLineH;

        mBb10Paint.setStyle(Paint.Style.FILL);
        // 1. Crisp thin top highlight line (#DAD8D0, ~1dp)
        mBb10Paint.setShader(null);
        mBb10Paint.setColor(BB10_DIVIDER_TOP_HIGHLIGHT);
        canvas.drawRect(0f, barTop, width, bodyTop, mBb10Paint);

        // 2. Flat matte grey body (#8C8A84 -> #72706A)
        if (bodyBottom > bodyTop) {
            mBb10Paint.setShader(getCachedBb10Gradient(BB10_SHADER_DIVIDER, bodyTop, bodyBottom,
                    BB10_DIVIDER_BODY_GRADIENT, null));
            canvas.drawRect(0f, bodyTop, width, bodyBottom, mBb10Paint);
            mBb10Paint.setShader(null);
        }

        // 3. Crisp dark bottom shadow line (#282724, ~1dp)
        if (barBottom > bodyBottom) {
            mBb10Paint.setColor(BB10_DIVIDER_BOTTOM_SHADOW);
            canvas.drawRect(0f, bodyBottom, width, barBottom, mBb10Paint);
        }
    }

    private int adjustChannel(final int color, final float factor) {
        final int r = Math.min(255, Math.max(0, Math.round(Color.red(color) * factor)));
        final int g = Math.min(255, Math.max(0, Math.round(Color.green(color) * factor)));
        final int b = Math.min(255, Math.max(0, Math.round(Color.blue(color) * factor)));
        return Color.argb(Color.alpha(color), r, g, b);
    }

    @Nullable
    public KeyVisualAttributes getKeyVisualAttribute() {
        return mKeyVisualAttributes;
    }

    private static void blendAlpha(@NonNull final Paint paint, final int alpha) {
        final int color = paint.getColor();
        paint.setARGB((paint.getAlpha() * alpha) / Constants.Color.ALPHA_OPAQUE,
                Color.red(color), Color.green(color), Color.blue(color));
    }

    public void setHardwareAcceleratedDrawingEnabled(final boolean enabled) {
        if (!enabled) return;
        setLayerType(LAYER_TYPE_HARDWARE, null);
    }

    /**
     * Attaches a keyboard to this view. The keyboard can be switched at any time and the
     * view will re-layout itself to accommodate the keyboard.
     * @see Keyboard
     * @see #getKeyboard()
     * @param keyboard the keyboard to display in this view
     */
    public void setKeyboard(@NonNull final Keyboard keyboard) {
        if (keyboard instanceof MoreSuggestions) {
            mColors.setBackground(this, ColorType.MORE_SUGGESTIONS_BACKGROUND);
        } else if (keyboard instanceof PopupKeysKeyboard) {
            mColors.setBackground(this, ColorType.POPUP_KEYS_BACKGROUND);
        } else {
            // actual background color/drawable is applied to main_keyboard_frame
            setBackgroundColor(Color.TRANSPARENT);
        }

        mKeyboard = keyboard;
        mKeyScaleForText = (float) Math.sqrt(1 / Settings.getValues().mKeyboardHeightScale);
        int scale = Math.min(2 * keyboard.mMostCommonKeyWidth, keyboard.mMostCommonKeyHeight - keyboard.mVerticalGap);
        int scaledKeySize = (int) (scale * mKeyScaleForText);
        mKeyDrawParams.updateParams(scaledKeySize, mKeyVisualAttributes);
        mKeyDrawParams.updateParams(scaledKeySize, keyboard.mKeyVisualAttributes);
        invalidateAllKeys();
        requestLayout();
        mFontSizeMultiplier = mKeyboard.mId.getElement().isEmojiLayout()
                // In the case of EmojiKeyFit, the size of emojis is taken care of by the size of the keys
                ? (Settings.getValues().mEmojiKeyFit ? 1 : Settings.getValues().mFontSizeMultiplierEmoji)
                : Settings.getValues().mFontSizeMultiplier;
        mHintFontSizeMultiplier = Settings.getValues().mHintFontSizeMultiplier;
    }

    /**
     * Returns the current keyboard being displayed by this view.
     * @return the currently attached keyboard
     * @see #setKeyboard(Keyboard)
     */
    @Nullable
    public Keyboard getKeyboard() {
        return mKeyboard;
    }

    protected float getVerticalCorrection() {
        return mVerticalCorrection;
    }

    @NonNull
    protected KeyDrawParams getKeyDrawParams() {
        return mKeyDrawParams;
    }

    protected void updateKeyDrawParams(final int keyHeight) {
        mKeyDrawParams.updateParams(keyHeight, mKeyVisualAttributes);
    }

    @Override
    protected void onMeasure(final int widthMeasureSpec, final int heightMeasureSpec) {
        final Keyboard keyboard = getKeyboard();
        if (keyboard == null) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            return;
        }
        // The main keyboard expands to the entire this {@link KeyboardView}.
        final int width = keyboard.mOccupiedWidth + getPaddingLeft() + getPaddingRight();
        final int height = keyboard.mOccupiedHeight + getPaddingTop() + getPaddingBottom();
        setMeasuredDimension(width, height);
    }

    @Override
    protected void onDraw(@NonNull final Canvas canvas) {
        super.onDraw(canvas);
        if (canvas.isHardwareAccelerated()) {
            onDrawKeyboard(canvas);
            return;
        }

        final boolean bufferNeedsUpdates = mInvalidateAllKeys || !mInvalidatedKeys.isEmpty();
        if (bufferNeedsUpdates || mOffscreenBuffer == null) {
            if (maybeAllocateOffscreenBuffer()) {
                mInvalidateAllKeys = true;
                // TODO: Stop using the offscreen canvas even when in software rendering
                mOffscreenCanvas.setBitmap(mOffscreenBuffer);
            }
            onDrawKeyboard(mOffscreenCanvas);
        }
        canvas.drawBitmap(mOffscreenBuffer, 0.0f, 0.0f, null);
    }

    private boolean maybeAllocateOffscreenBuffer() {
        final int width = getWidth();
        final int height = getHeight();
        if (width == 0 || height == 0) {
            return false;
        }
        if (mOffscreenBuffer != null && mOffscreenBuffer.getWidth() == width
                && mOffscreenBuffer.getHeight() == height) {
            return false;
        }
        freeOffscreenBuffer();
        mOffscreenBuffer = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        return true;
    }

    private void freeOffscreenBuffer() {
        mOffscreenCanvas.setBitmap(null);
        mOffscreenCanvas.setMatrix(null);
        if (mOffscreenBuffer != null) {
            mOffscreenBuffer.recycle();
            mOffscreenBuffer = null;
        }
    }

    private void onDrawKeyboard(@NonNull final Canvas canvas) {
        final Keyboard keyboard = getKeyboard();
        if (keyboard == null) {
            return;
        }

        mShowsHints = Settings.getValues().mShowsHints;
        final float scale = Settings.getValues().mKeyboardHeightScale;
        mIconScaleFactor = scale < 0.8f ? scale + 0.2f : 1f;
        final Paint paint = mPaint;
        final Drawable background = getBackground();
        // Calculate clip region and set.
        final boolean drawAllKeys = mInvalidateAllKeys || mInvalidatedKeys.isEmpty();
        final boolean isHardwareAccelerated = canvas.isHardwareAccelerated();
        // TODO: Confirm if it's really required to draw all keys when hardware acceleration is on.
        final boolean bb10 = isBb10Style();
        if (drawAllKeys || isHardwareAccelerated) {
            if (bb10) {
                if (!isHardwareAccelerated) {
                    canvas.drawColor(Color.BLACK, PorterDuff.Mode.CLEAR);
                }
                mBb10Paint.setStyle(Paint.Style.FILL);
                mBb10Paint.setShader(null);
                final int mainBg = mColors.get(ColorType.MAIN_BACKGROUND);
                mBb10Paint.setColor(ColorUtilKt.isBrightColor(mainBg) ? mainBg : BB10_SEAM_COLOR);
                canvas.drawRect(0f, 0f, getWidth() > 0 ? getWidth() : keyboard.mOccupiedWidth,
                        getHeight() > 0 ? getHeight() : keyboard.mOccupiedHeight, mBb10Paint);
            } else if (!isHardwareAccelerated && background != null) {
                // Need to draw keyboard background on {@link #mOffscreenBuffer}.
                canvas.drawColor(Color.BLACK, PorterDuff.Mode.CLEAR);
                background.draw(canvas);
            }
            // Draw all keys.
            for (final Key key : keyboard.getSortedKeys()) {
                onDrawKey(key, canvas, paint);
            }
            if (bb10) {
                drawBb10Frets(canvas, keyboard);
            }
        } else {
            for (final Key key : mInvalidatedKeys) {
                if (!keyboard.hasKey(key)) {
                    continue;
                }
                if (bb10) {
                    final int x = key.getX() + getPaddingLeft();
                    final int y = key.getY() + getPaddingTop();
                    mClipRect.set(x, y, x + key.getWidth(), y + key.getHeight());
                    canvas.save();
                    canvas.clipRect(mClipRect);
                    mBb10Paint.setStyle(Paint.Style.FILL);
                    mBb10Paint.setShader(null);
                    final int mainBg = mColors.get(ColorType.MAIN_BACKGROUND);
                    mBb10Paint.setColor(ColorUtilKt.isBrightColor(mainBg) ? mainBg : BB10_SEAM_COLOR);
                    canvas.drawRect(mClipRect, mBb10Paint);
                    canvas.restore();
                } else if (background != null) {
                    // Need to redraw key's background on {@link #mOffscreenBuffer}.
                    final int x = key.getX() + getPaddingLeft();
                    final int y = key.getY() + getPaddingTop();
                    mClipRect.set(x, y, x + key.getWidth(), y + key.getHeight());
                    canvas.save();
                    canvas.clipRect(mClipRect);
                    canvas.drawColor(Color.BLACK, PorterDuff.Mode.CLEAR);
                    background.draw(canvas);
                    canvas.restore();
                }
                onDrawKey(key, canvas, paint);
            }
            if (bb10) {
                drawBb10Frets(canvas, keyboard);
            }
        }

        mInvalidatedKeys.clear();
        mInvalidateAllKeys = false;
    }

    private void onDrawKey(@NonNull final Key key, @NonNull final Canvas canvas,
            @NonNull final Paint paint) {
        final int keyDrawX = key.getDrawX() + getPaddingLeft();
        final int keyDrawY = key.getY() + getPaddingTop();
        canvas.translate(keyDrawX, keyDrawY);

        final KeyVisualAttributes attr = key.getVisualAttributes();
        // don't use the raw key height, linear font scaling with height is too extreme
        final KeyDrawParams params = mKeyDrawParams.mayCloneAndUpdateParams((int) (key.getHeight() * mKeyScaleForText), attr);
        params.mAnimAlpha = Constants.Color.ALPHA_OPAQUE;

        if (!key.isSpacer()) {
            final Drawable background = key.selectBackgroundDrawable(
                    mKeyBackground, mFunctionalKeyBackground, mSpacebarBackground, mActionKeyBackground);
            onDrawKeyBackground(key, canvas, background);
        }
        onDrawKeyTopVisuals(key, canvas, paint, params);

        canvas.translate(-keyDrawX, -keyDrawY);
    }

    // Draw key background.
    protected void onDrawKeyBackground(@NonNull final Key key, @NonNull final Canvas canvas,
            @NonNull final Drawable background) {
        final int keyWidth = key.getDrawWidth();
        final int keyHeight = key.getHeight();
        final Keyboard keyboard = getKeyboard();
        if (isBb10Style() && keyboard != null) {
            final int category = getBb10KeyCategory(key, keyboard);
            final boolean isDarkFuncKey = category == BB10_CAT_FUNC;
            final boolean bordered = mColors.getHasKeyBorders();
            final int keyBase = mColors.get(ColorType.KEY_BACKGROUND);
            final int funcBase = mColors.get(ColorType.FUNCTIONAL_KEY_BACKGROUND);
            final int accent = mColors.get(ColorType.ACTION_KEY_BACKGROUND);
            final boolean useAuthenticDarkPalette = keyBase == BB10_KEY_BASE_TOKEN
                    || funcBase == BB10_FUNC_BASE_TOKEN
                    || !ColorUtilKt.isBrightColor(keyBase);

            final int paletteHash = 31 * (31 * (31 * keyBase + funcBase) + accent) + (bordered ? 1 : 0);
            if (paletteHash != mBb10CachePaletteHash) {
                mBb10GradientCache.clear();
                mBb10CachePaletteHash = paletteHash;
            }

            // Uniform 4-sided pure black #000000 seam (1.75dp per side = 3.5dp between adjacent horizontal keys,
            // and 1.75dp separation between keys and the metallic row dividers above/below)
            final float seamInset = bordered ? BB10_SEAM_INSET_DP * mDensity : 0f;
            final float insetH = Math.min(seamInset, keyWidth * 0.25f);
            final float insetV = Math.min(seamInset, keyHeight * 0.25f);
            // Pill corner radius: 2.5dp using RectF + drawRoundRect/clipPath
            final float cornerRadius = bordered ? 2.5f * mDensity : 0f;

            // Paint solid pure #000000 seam background behind the pill keycap
            if (bordered && useAuthenticDarkPalette) {
                mBb10Paint.setStyle(Paint.Style.FILL);
                mBb10Paint.setShader(null);
                mBb10Paint.setColor(BB10_SEAM_COLOR);
                canvas.drawRect(0f, 0f, keyWidth, keyHeight, mBb10Paint);
            }

            mBb10KeyRect.set(insetH, insetV, keyWidth - insetH, keyHeight - insetV);

            mBb10Paint.setStyle(Paint.Style.FILL);
            if (key.isPressedOrLocked()) {
                mBb10Paint.setShader(getCachedBb10Gradient(BB10_SHADER_PRESSED, mBb10KeyRect.top, mBb10KeyRect.bottom,
                        new int[]{adjustChannel(accent, 0.45f), adjustChannel(accent, 0.22f)}, null));
            } else if (useAuthenticDarkPalette) {
                final int[] stops;
                final float[] positions;
                switch (category) {
                    case BB10_CAT_SPACEBAR:
                        stops = BB10_SPACEBAR_GRADIENT;
                        positions = BB10_SPACEBAR_STOPS;
                        break;
                    case BB10_CAT_GLOBE:
                        stops = BB10_GLOBE_GRADIENT;
                        positions = BB10_BOTTOM_MOD_STOPS;
                        break;
                    case BB10_CAT_PERIOD:
                        stops = BB10_PERIOD_GRADIENT;
                        positions = BB10_BOTTOM_MOD_STOPS;
                        break;
                    case BB10_CAT_FUNC:
                        stops = BB10_FUNC_GRADIENT;
                        positions = BB10_FUNC_STOPS;
                        break;
                    default:
                        stops = BB10_KEY_GRADIENT;
                        positions = BB10_KEY_STOPS;
                        break;
                }
                if (!bordered && !isDarkFuncKey) {
                    final int[] translucent = new int[stops.length];
                    for (int i = 0; i < stops.length; i++) {
                        translucent[i] = Color.argb(180, Color.red(stops[i]), Color.green(stops[i]), Color.blue(stops[i]));
                    }
                    mBb10Paint.setShader(getCachedBb10Gradient(category + 20, mBb10KeyRect.top, mBb10KeyRect.bottom,
                            translucent, positions));
                } else {
                    mBb10Paint.setShader(getCachedBb10Gradient(category, mBb10KeyRect.top, mBb10KeyRect.bottom,
                            stops, positions));
                }
            } else {
                final int base = isDarkFuncKey ? funcBase : keyBase;
                final int customKind = isDarkFuncKey ? BB10_SHADER_CUSTOM_FUNC : BB10_SHADER_CUSTOM_KEY;
                mBb10Paint.setShader(getCachedBb10Gradient(customKind, mBb10KeyRect.top, mBb10KeyRect.bottom,
                        new int[]{adjustChannel(base, 1.08f), adjustChannel(base, 0.85f)}, null));
            }

            if (cornerRadius > 0f) {
                mBb10KeyPath.reset();
                mBb10KeyPath.addRoundRect(mBb10KeyRect, cornerRadius, cornerRadius, Path.Direction.CW);
                canvas.save();
                canvas.clipPath(mBb10KeyPath);
                canvas.drawRoundRect(mBb10KeyRect, cornerRadius, cornerRadius, mBb10Paint);
            } else {
                canvas.drawRect(mBb10KeyRect, mBb10Paint);
            }
            mBb10Paint.setShader(null);

            if (key.isPressedOrLocked()) {
                mBb10Paint.setColor(accent);
                final float barH = Math.max(2f, 2f * mDensity);
                canvas.drawRect(mBb10KeyRect.left, mBb10KeyRect.top,
                        mBb10KeyRect.right, mBb10KeyRect.top + barH, mBb10Paint);
                final float strokeW = Math.max(1f, 0.8f * mDensity);
                mBb10Paint.setStyle(Paint.Style.STROKE);
                mBb10Paint.setStrokeWidth(strokeW);
                mBb10BevelRect.set(mBb10KeyRect);
                mBb10BevelRect.inset(strokeW * 0.5f, strokeW * 0.5f);
                if (cornerRadius > 0f) {
                    canvas.drawRoundRect(mBb10BevelRect, Math.max(1f, cornerRadius - strokeW * 0.5f),
                            Math.max(1f, cornerRadius - strokeW * 0.5f), mBb10Paint);
                } else {
                    canvas.drawRect(mBb10BevelRect, mBb10Paint);
                }
                mBb10Paint.setStyle(Paint.Style.FILL);
            } else if (bordered && useAuthenticDarkPalette) {
                if (category == BB10_CAT_SPACEBAR) {
                    // Subtle thin grey inner border on spacebar only (no glow)
                    final float strokeW = Math.max(1f, 1.0f * mDensity);
                    mBb10Paint.setStyle(Paint.Style.STROKE);
                    mBb10Paint.setStrokeWidth(strokeW);
                    mBb10Paint.setColor(BB10_SPACEBAR_INNER_BORDER);
                    mBb10BevelRect.set(mBb10KeyRect);
                    mBb10BevelRect.inset(strokeW * 0.5f, strokeW * 0.5f);
                    canvas.drawRoundRect(mBb10BevelRect, Math.max(1f, cornerRadius - strokeW * 0.5f),
                            Math.max(1f, cornerRadius - strokeW * 0.5f), mBb10Paint);
                    mBb10Paint.setStyle(Paint.Style.FILL);
                } else if (category == BB10_CAT_FUNC) {
                    // Thin #363636 top highlight on primary modifier/action keys
                    final float topStrokeW = Math.max(1f, 0.5f * mDensity);
                    mBb10Paint.setStyle(Paint.Style.STROKE);
                    mBb10Paint.setStrokeWidth(topStrokeW);
                    mBb10BevelRect.set(mBb10KeyRect);
                    mBb10BevelRect.inset(topStrokeW * 0.5f, topStrokeW * 0.5f);
                    mBb10Paint.setShader(getCachedBb10Gradient(BB10_SHADER_FUNC_BEVEL,
                            mBb10BevelRect.top, mBb10BevelRect.bottom,
                            BB10_FUNC_TOP_BEVEL, BB10_TOP_BEVEL_STOPS));
                    canvas.drawRoundRect(mBb10BevelRect, Math.max(1f, cornerRadius - topStrokeW * 0.5f),
                            Math.max(1f, cornerRadius - topStrokeW * 0.5f), mBb10Paint);
                    mBb10Paint.setShader(null);
                    mBb10Paint.setStyle(Paint.Style.FILL);
                }
            }

            if (cornerRadius > 0f) {
                canvas.restore();
            }
            return;
        }
        final int bgWidth, bgHeight, bgX, bgY;
        if (key.needsToKeepBackgroundAspectRatio(mDefaultKeyLabelFlags)
                // HACK: To disable expanding normal/functional key background.
                && !key.hasCustomActionLabel()) {
            bgWidth = (int) (background.getIntrinsicWidth() * mIconScaleFactor);
            bgHeight = (int) (background.getIntrinsicHeight() * mIconScaleFactor);
            bgX = (keyWidth - bgWidth) / 2;
            bgY = (keyHeight - bgHeight) / 2;
        } else {
            final Rect padding = mKeyBackgroundPadding;
            bgWidth = keyWidth + padding.left + padding.right;
            bgHeight = keyHeight + padding.top + padding.bottom;
            bgY = -padding.top;
            bgX = -padding.left;
        }
        background.setBounds(0, 0, bgWidth, bgHeight);
        canvas.translate(bgX, bgY);
        background.draw(canvas);
        canvas.translate(-bgX, -bgY);
    }

    // Draw key top visuals.
    protected void onDrawKeyTopVisuals(@NonNull final Key key, @NonNull final Canvas canvas,
            @NonNull final Paint paint, @NonNull final KeyDrawParams params) {
        final int keyWidth = key.getDrawWidth();
        final int keyHeight = key.getHeight();
        final float centerX = keyWidth * 0.5f;
        final float centerY = keyHeight * 0.5f;

        // Draw key label.
        final Keyboard keyboard = getKeyboard();
        final Drawable icon = (keyboard == null) ? null
                : key.getIcon(keyboard.mIconsSet, params.mAnimAlpha);
        float labelX = centerX;
        float labelBaseline = centerY;
        final String rawLabel = key.getLabel();
        final boolean isBb10 = isBb10Style();
        final String label;
        if (rawLabel == null) {
            label = null;
        } else if (mColors.getThemeStyle().equals(STYLE_WINDOWS_PHONE) && "?123".equals(rawLabel)) {
            label = "&123";
        } else if (isBb10 && rawLabel.length() == 1 && Character.isLetter(rawLabel.charAt(0))) {
            label = rawLabel.toUpperCase(Locale.getDefault());
        } else {
            label = rawLabel;
        }
        if (label != null) {
            if (isBb10 && isBb10MediumLabel(key, label)) {
                paint.setTypeface(KeyboardTypeface.resolveMedium(label, key.selectTypeface(params)));
            } else {
                paint.setTypeface(KeyboardTypeface.resolve(label, key.selectTypeface(params)));
            }
            paint.setTextSize(key.selectTextSize(params) * mFontSizeMultiplier);
            final float labelCharHeight = TypefaceUtils.getReferenceCharHeight(paint);
            final float labelCharWidth = TypefaceUtils.getReferenceCharWidth(paint);

            // Vertical label text alignment.
            labelBaseline = centerY + labelCharHeight / 2.0f;
            if (isBb10 && ".".equals(label) && isBottomRowKey(key, keyboard)) {
                // Shift the period slightly down so the small BB10 microphone icon sits comfortably above it.
                labelBaseline += keyHeight * 0.14f;
            }

            // Horizontal label text alignment
            if (key.isAlignLabelOffCenter() && mShowsHints) {
                // The label is placed off center of the key. Currently used only on "phone number" layout
                // to have letter hints shown nicely. We don't want to align it off center if hints are off.
                // use a non-negative number to avoid label starting left of the letter for high keyboard scale on holo phone layout
                labelX = Math.max(0f, centerX + params.mLabelOffCenterRatio * labelCharWidth);
                paint.setTextAlign(Align.LEFT);
            } else {
                labelX = centerX;
                paint.setTextAlign(Align.CENTER);
            }
            if (key.needsAutoXScale()) {
                final int width;
                if (key.needsToKeepBackgroundAspectRatio(mDefaultKeyLabelFlags)) {
                    // make sure the text stays inside bounds of background drawable
                    Drawable bg = key.selectBackgroundDrawable(mKeyBackground, mFunctionalKeyBackground, mSpacebarBackground, mActionKeyBackground);
                    width = Math.min(bg.getBounds().bottom, bg.getBounds().right);
                } else width = keyWidth;
                final float ratio = Math.min(1.0f, (width * MAX_LABEL_RATIO) / TypefaceUtils.getStringWidth(label, paint));
                if (key.needsAutoScale()) {
                    final float autoSize = paint.getTextSize() * ratio;
                    paint.setTextSize(autoSize);
                } else {
                    paint.setTextScaleX(ratio);
                }
            }

            final boolean isWpPressed = mColors.getThemeStyle().equals(STYLE_WINDOWS_PHONE)
                    && key.isPressedOrLocked()
                    && !(this instanceof MoreSuggestionsView);
            if (key.isEnabled()) {
                if (StringUtilsKt.isEmoji(label))
                    paint.setColor(key.selectTextColor(params) | 0xFF000000); // ignore alpha for emojis (though actually color isn't applied anyway and we could just set white)
                else if (isWpPressed)
                    paint.setColor(ColorUtilKt.isBrightColor(mColors.get(ColorType.ACTION_KEY_BACKGROUND)) ? Color.DKGRAY : Color.WHITE);
                else if (isBb10 && !ColorUtilKt.isBrightColor(mColors.get(ColorType.KEY_BACKGROUND)))
                    paint.setColor(Color.WHITE);
                else if (key.hasActionKeyBackground())
                    paint.setColor(mColors.get(ColorType.ACTION_KEY_ICON));
                else if (this instanceof EmojiPageKeyboardView)
                    paint.setColor(mColors.get(ColorType.EMOJI_KEY_TEXT));
                else if (this instanceof PopupKeysKeyboardView)
                    paint.setColor(mColors.get(ColorType.POPUP_KEY_TEXT));
                else
                    paint.setColor(key.selectTextColor(params));
                // Set a drop shadow for the text if the shadow radius is positive value.
                if (mKeyTextShadowRadius > 0.0f) {
                    paint.setShadowLayer(mKeyTextShadowRadius, 0.0f, 0.0f, params.mTextShadowColor);
                } else {
                    paint.clearShadowLayer();
                }
            } else {
                // Make label invisible
                paint.setColor(Color.TRANSPARENT);
                paint.clearShadowLayer();
            }
            blendAlpha(paint, params.mAnimAlpha);
            canvas.drawText(label, 0, label.length(), labelX, labelBaseline, paint);
            // Turn off drop shadow and reset x-scale.
            paint.clearShadowLayer();
            paint.setTextScaleX(1.0f);
        }

        // Draw hint label.
        String hintLabel = key.getHintLabel();
        Drawable hintIcon = (keyboard == null || !mShowsHints || hintLabel != null) ? null
                        : key.getHintIcon(keyboard.mIconsSet, params.mAnimAlpha);
        if (hintLabel != null && mShowsHints) {
            final boolean isWpStyle = mColors.getThemeStyle().equals(STYLE_WINDOWS_PHONE);
            final boolean isWpPressed = isWpStyle
                    && key.isPressedOrLocked()
                    && !(this instanceof MoreSuggestionsView);
            paint.setTextSize(key.selectHintTextSize(params) * mHintFontSizeMultiplier);
            paint.setColor(isWpPressed
                    ? (ColorUtilKt.isBrightColor(mColors.get(ColorType.ACTION_KEY_BACKGROUND)) ? Color.DKGRAY : Color.WHITE)
                    : key.selectHintTextColor(params));
            paint.setTypeface(KeyboardTypeface.resolve(hintLabel, Typeface.DEFAULT_BOLD));
            blendAlpha(paint, params.mAnimAlpha);
            final float labelCharHeight = TypefaceUtils.getReferenceCharHeight(paint);
            final float labelCharWidth = TypefaceUtils.getReferenceCharWidth(paint);
            final boolean isFunctionalKeyAndRoundedStyle = mColors.getThemeStyle().equals(STYLE_ROUNDED) && key.hasFunctionalBackground();
            final float hintX, hintBaseline;
            if (key.hasHintLabel()) {
                // The hint label is placed just right of the key label. Used mainly on
                // "phone number" layout.
                hintX = labelX + params.mHintLabelOffCenterRatio * labelCharWidth;
                if (key.isAlignHintLabelToBottom(mDefaultKeyLabelFlags)) {
                    hintBaseline = labelBaseline;
                } else {
                    hintBaseline = centerY + labelCharHeight / 2.0f;
                }
                paint.setTextAlign(Align.LEFT);
                // shrink hint label before it's off the key
                // looks bad, but still better than the alternative
                final float ratio = Math.min(1.0f, (keyWidth - hintX) * 0.95f / TypefaceUtils.getStringWidth(hintLabel, paint));
                final float autoSize = paint.getTextSize() * ratio;
                paint.setTextSize(autoSize);
            } else if (key.hasShiftedLetterHint()) {
                // The hint label is placed at top-right corner of the key. Used mainly on tablet.
                hintX = keyWidth - mKeyShiftedLetterHintPadding - labelCharWidth / 2.0f;
                paint.getFontMetrics(mFontMetrics);
                hintBaseline = -mFontMetrics.top;
                paint.setTextAlign(Align.CENTER);
            } else if (isWpStyle) {
                // Windows Phone 8.1 places phone hint letters/digits at the top-left corner of the tile.
                hintX = mKeyHintLetterPadding;
                hintBaseline = -paint.ascent() + mKeyHintLetterPadding * 0.5f;
                paint.setTextAlign(Align.LEFT);
            } else { // key.hasHintLetter()
                // The hint letter is placed at top-right corner of the key. Used mainly on phone.
                final float hintDigitWidth = TypefaceUtils.getReferenceDigitWidth(paint);
                final float hintLabelWidth = TypefaceUtils.getStringWidth(hintLabel, paint);
                hintBaseline = -paint.ascent();
                hintX = isFunctionalKeyAndRoundedStyle
                        ? keyWidth - hintBaseline
                        : keyWidth - mKeyHintLetterPadding - Math.max(hintDigitWidth, hintLabelWidth) / 2.0f;
                paint.setTextAlign(Align.CENTER);
            }
            final float adjustmentY = isFunctionalKeyAndRoundedStyle
                    ? hintBaseline * 0.5f
                    : params.mHintLabelVerticalAdjustment * labelCharHeight;
            canvas.drawText(hintLabel, 0, hintLabel.length(), hintX, hintBaseline + adjustmentY, paint);
        } else if (hintIcon != null) {
            int iconSize = (int) (key.selectHintTextSize(params) * mHintFontSizeMultiplier);
            final boolean isWpStyle = mColors.getThemeStyle().equals(STYLE_WINDOWS_PHONE);
            boolean isFunctionalKeyAndRoundedStyle = mColors.getThemeStyle().equals(STYLE_ROUNDED) && (key.hasFunctionalBackground() || key.hasActionKeyBackground());
            float hintX, hintBaseline;
            if (key.hasHintLabel()) {
                // The hint icon is placed just right of the key label. Used mainly on "phone number" layout.
                hintX = labelX + params.mHintLabelOffCenterRatio * iconSize;
                hintBaseline = centerY + iconSize / 2.0f;
            } else if (key.hasShiftedLetterHintIcon()) {
                // The hint label is placed at top-right corner of the key. Used mainly on tablet.
                hintX = keyWidth - mKeyShiftedLetterHintPadding - iconSize / 2.0f;
                paint.getFontMetrics(mFontMetrics);
                hintBaseline = -mFontMetrics.top;
            } else if (isWpStyle) {
                // Windows Phone 8.1 places hint icons at the top-left corner of the tile.
                hintX = mKeyHintLetterPadding;
                hintBaseline = mKeyHintLetterPadding * 0.5f;
            } else { // key.hasHintLetter()
                // The hint letter is placed at top-right corner of the key. Used mainly on phone.
                hintBaseline = 0;
                hintX = isFunctionalKeyAndRoundedStyle
                        ? keyWidth - iconSize * 1.5f
                        : keyWidth - mKeyHintLetterPadding - iconSize;
            }
            float adjustmentY = isFunctionalKeyAndRoundedStyle
                                      ? iconSize * 0.5f
                                      : params.mHintLabelVerticalAdjustment * iconSize;
            final boolean isWpPressed = isWpStyle
                    && key.isPressedOrLocked()
                    && !(this instanceof MoreSuggestionsView);
            final int hintIconColor = isWpPressed
                    ? (ColorUtilKt.isBrightColor(mColors.get(ColorType.ACTION_KEY_BACKGROUND)) ? Color.DKGRAY : Color.WHITE)
                    : key.selectHintTextColor(params);
            hintIcon.setColorFilter(hintIconColor, PorterDuff.Mode.MULTIPLY);
            drawIcon(canvas, hintIcon, (int)hintX, (int)(hintBaseline + adjustmentY), iconSize, iconSize);
        } else if (key.getPopupKeys() != null && ! key.hasNoPanelAutoPopupKey()
                        && (key.hasActionKeyBackground() || key.getBackgroundType() == Key.BACKGROUND_TYPE_FUNCTIONAL)) {
            drawKeyPopupHint(key, canvas, paint, params);
        }

        // Draw key icon.
        if (label == null && icon != null) {
            int iconWidth = key.getCode() == Constants.CODE_SPACE && icon instanceof NinePatchDrawable
                ? (int) (keyWidth * mSpacebarIconWidthRatio * mIconScaleFactor)
                : (int) (Math.min(icon.getIntrinsicWidth(), keyWidth) * mIconScaleFactor);
            int iconHeight = (int) (icon.getIntrinsicHeight() * mIconScaleFactor);
            int iconY = key.isAlignIconToBottom()
                ? keyHeight - iconHeight
                : (keyHeight - iconHeight) / 2; // Align vertically center.
            int iconX = (keyWidth - iconWidth) / 2; // Align horizontally center.
            setKeyIconColor(key, icon, keyboard);
            drawIcon(canvas, icon, iconX, iconY, iconWidth, iconHeight);
        }
    }

    // Draw popup hint "..." at the center or bottom right corner of the key, depending on style.
    protected void drawKeyPopupHint(@NonNull final Key key, @NonNull final Canvas canvas,
            @NonNull final Paint paint, @NonNull final KeyDrawParams params) {
        if (TextUtils.isEmpty(mKeyPopupHintLetter)) {
            return;
        }
        final int keyWidth = key.getDrawWidth();
        final int keyHeight = key.getHeight();
        final float labelCharWidth = TypefaceUtils.getReferenceCharWidth(paint);
        final float hintX;
        final float hintBaseline = paint.ascent();
        paint.setTypeface(params.mTypeface);
        paint.setTextSize(params.mHintLetterSize);
        paint.setColor(params.mHintLabelColor);
        paint.setTextAlign(Align.CENTER);
        if (mColors.getThemeStyle().equals(STYLE_ROUNDED)) {
            if (key.getBackgroundType() == Key.BACKGROUND_TYPE_SPACEBAR)
                hintX = keyWidth + hintBaseline + labelCharWidth * 0.1f;
            else
                hintX = key.hasFunctionalBackground() || key.hasActionKeyBackground() ? keyWidth / 2.0f : keyWidth - mKeyHintLetterPadding - labelCharWidth / 2.0f;
        } else {
            hintX = keyWidth - mKeyHintLetterPadding - TypefaceUtils.getReferenceCharWidth(paint) / 2.0f;
        }
        final float hintY = keyHeight - mKeyPopupHintLetterPadding;
        canvas.drawText(mKeyPopupHintLetter, hintX, hintY, paint);
    }

    protected static void drawIcon(@NonNull final Canvas canvas,@NonNull final Drawable icon,
            final int x, final int y, final int width, final int height) {
        canvas.translate(x, y);
        icon.setBounds(0, 0, width, height);
        icon.draw(canvas);
        canvas.translate(-x, -y);
    }

    public Paint newLabelPaint(@Nullable final Key key) {
        final Paint paint = new Paint();
        paint.setAntiAlias(true);
        if (key == null) {
            paint.setTypeface(mKeyDrawParams.mTypeface);
            paint.setTextSize(mKeyDrawParams.mLabelSize);
        } else {
            paint.setColor(key.selectTextColor(mKeyDrawParams));
            paint.setTypeface(key.selectTypeface(mKeyDrawParams));
            paint.setTextSize(key.selectTextSize(mKeyDrawParams) * mFontSizeMultiplier);
        }
        return paint;
    }

    /**
     * Requests a redraw of the entire keyboard. Calling {@link #invalidate} is not sufficient
     * because the keyboard renders the keys to an off-screen buffer and an invalidate() only
     * draws the cached buffer.
     * @see #invalidateKey(Key)
     */
    public void invalidateAllKeys() {
        mInvalidatedKeys.clear();
        mInvalidateAllKeys = true;
        invalidate();
    }

    /**
     * Invalidates a key so that it will be redrawn on the next repaint. Use this method if only
     * one key is changing it's content. Any changes that affect the position or size of the key
     * may not be honored.
     * @param key key in the attached {@link Keyboard}.
     * @see #invalidateAllKeys
     */
    public void invalidateKey(@Nullable final Key key) {
        if (mInvalidateAllKeys || key == null) {
            return;
        }
        mInvalidatedKeys.add(key);
        final int x = key.getX() + getPaddingLeft();
        final int y = key.getY() + getPaddingTop();
        invalidate(x, y, x + key.getWidth(), y + key.getHeight());
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        mBb10GradientCache.clear();
        freeOffscreenBuffer();
    }

    public void deallocateMemory() {
        mBb10GradientCache.clear();
        freeOffscreenBuffer();
    }

    private void setKeyIconColor(Key key, Drawable icon, Keyboard keyboard) {
        final boolean isWpPressed = mColors.getThemeStyle().equals(STYLE_WINDOWS_PHONE)
                && key.isPressedOrLocked()
                && !(this instanceof MoreSuggestionsView);
        if (isWpPressed) {
            mColors.setColor(icon, ColorType.KEY_PREVIEW_TEXT);
        } else if (isBb10Style() && key.isShift() && keyboard != null
                && keyboard.mId.getElement().isAlphabetShifted()) {
            icon.setColorFilter(BB10_ACCENT, PorterDuff.Mode.SRC_IN);
        } else if (isBb10Style() && !ColorUtilKt.isBrightColor(mColors.get(ColorType.KEY_BACKGROUND))) {
            icon.setColorFilter(Color.WHITE, PorterDuff.Mode.SRC_IN);
        } else if (key.hasActionKeyBackground()) {
            mColors.setColor(icon, ColorType.ACTION_KEY_ICON);
        } else if (key.isShift() && keyboard != null) {
            if (keyboard.mId.getElement().isAlphabetShifted())
                mColors.setColor(icon, ColorType.SHIFT_KEY_ICON);
            else
                mColors.setColor(icon, ColorType.KEY_ICON); // normal key if not shifted
        } else if (key.getBackgroundType() != Key.BACKGROUND_TYPE_NORMAL) {
            mColors.setColor(icon, ColorType.KEY_ICON);
        } else if (this instanceof PopupKeysKeyboardView) {
            mColors.setColor(icon, ColorType.POPUP_KEY_ICON);
        } else if (key.getCode() == Constants.CODE_SPACE || key.getCode() == KeyCode.ZWNJ) {
            // set color of default number pad space bar icon for Holo style, or for zero-width non-joiner (zwnj) on some layouts like nepal
            mColors.setColor(icon, ColorType.KEY_ICON);
        } else {
            mColors.setColor(icon, ColorType.KEY_TEXT);
        }
    }

}
