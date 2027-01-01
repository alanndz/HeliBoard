# Windows Phone 8.1 (Metro) Style & Themes for HeliBoard

This document summarizes Phase 1 of the Windows Phone 8.1 (Metro) visual style (`WindowsPhone`) and matching color themes (`wp_dark`, `wp_light`) implemented on branch `feat/wp-theme`.

## Design Goals

- Deliver an authentic, flat **Windows Phone 8.1 Metro** keyboard aesthetic inside HeliBoard's native style/color architecture:
  - Crisp **0dp corner radius** rectangular tiles with zero 3D bottom bevels or soft drop shadows.
  - Tighter Metro key grid spacing (`horizontalGap="0.9%p"`, `verticalGap="2.6%p"`, reduced top/bottom padding).
  - Signature **accent-colored pressed-state highlight** across normal keys, functional keys, spacebar, popup keys, and suggestion strip items, paired with automatic high-contrast pressed label/icon rendering.
  - Seamless flat suggestion strip matching the keyboard background.
- Keep `STYLE_MATERIAL` as the default style and preserve 100% compatibility with existing `Material`, `Holo`, and `Rounded` styles and color themes.
- Strict clean-room asset policy: **zero proprietary Microsoft fonts (`Segoe UI`, `Tahoma`, etc.) or Windows logos/trademarks**; Phase 1 uses HeliBoard's existing system sans-serif typeface and flat geometric material (`_lxx`) vector icons.

## Color Palettes

Both `wp_dark` (always available) and `wp_light` (available in day mode, `!isNight`) are exposed globally in `KeyboardTheme.getAvailableDefaultColors(...)` so users can select them freely without losing their theme when switching keyboard styles.

| Token | `wp_dark` (Windows Phone Dark) | `wp_light` (Windows Phone Light) |
| --- | --- | --- |
| Accent / Pressed / Action / Gesture | `#0078D7` | `#0078D7` |
| Keyboard & Strip Background | `#000000` | `#DCDCDC` |
| Normal Key Tiles | `#2D2D2D` | `#FFFFFF` |
| Functional Key Tiles | `#1A1A1A` | `#C8C8C8` |
| Spacebar Tile | `#2D2D2D` | `#FFFFFF` |
| Key & Suggestion Text | `#FFFFFF` | `#000000` |
| Hint & Spacebar Text | `#A0A0A0` | `#555555` |

## Identifiers & Architecture

- **Style constant:** `KeyboardTheme.STYLE_WINDOWS_PHONE = "WindowsPhone"` (appended to `KeyboardTheme.STYLES`).
- **Color theme constants:** `KeyboardTheme.THEME_WP_DARK = "wp_dark"`, `KeyboardTheme.THEME_WP_LIGHT = "wp_light"`.
- **Theme IDs (synced across `KeyboardTheme.kt` and both `attrs.xml` enum blocks):**
  - `THEME_ID_WP_BASE = 5` → `WindowsPhoneBase` → `R.style.KeyboardTheme_WindowsPhone_Base`
  - `THEME_ID_WP_BASE_BORDER = 6` → `WindowsPhoneBaseBorder` → `R.style.KeyboardTheme_WindowsPhone_Base_Border`
- **Settings labels (`strings.xml`, with `tools:keep`):**
  - `style_name_WindowsPhone` → `Windows Phone`
  - `theme_name_wp_dark` → `Windows Phone Dark`
  - `theme_name_wp_light` → `Windows Phone Light`

## Files Added & Modified

### Modified
- `app/src/main/java/helium314/keyboard/keyboard/KeyboardTheme.kt` — registered style, theme IDs, `KEYBOARD_THEMES` entries, `getKeyboardTheme(...)` mapping, `getAvailableDefaultColors(...)` entries, and `wp_dark`/`wp_light` palettes.
- `app/src/main/res/values/attrs.xml` — synced `WindowsPhoneBase` (`5`) and `WindowsPhoneBaseBorder` (`6`) in both `Keyboard.themeId` and `Keyboard_Case.keyboardTheme`.
- `app/src/main/java/helium314/keyboard/latin/common/Colors.kt` — added `STYLE_WINDOWS_PHONE` accent pressed-state `ColorStateList` and flat strip background handling across `DynamicColors`, `DefaultColors`, and `AllColors` without altering `Material`, `Holo`, or `Rounded`.
- `app/src/main/java/helium314/keyboard/keyboard/internal/KeyboardIconsSet.kt` — mapped `STYLE_WINDOWS_PHONE` cleanly to `keyboardIconsMaterial` in both `loadIcons(...)` and `getAllIcons(...)`.
- `app/src/main/java/helium314/keyboard/keyboard/Key.java` — exposed `isPressedOrLocked()` reflecting `mPressed || mLocked`.
- `app/src/main/java/helium314/keyboard/keyboard/KeyboardView.java` — ensured legible contrasting label, hint, and icon colors on accent-highlighted pressed keys for `STYLE_WINDOWS_PHONE` (excluding `MoreSuggestionsView`).
- `app/src/main/res/values/strings.xml` — added `style_name_WindowsPhone`, `theme_name_wp_dark`, and `theme_name_wp_light` with `tools:keep`.

### Added
- `app/src/main/res/values/themes-wp-base.xml`
- `app/src/main/res/values/themes-wp-base-border.xml`
- Flat 0dp drawables under `app/src/main/res/drawable/`:
  - `btn_keyboard_key_wp_base.xml`
  - `btn_keyboard_key_pressed_wp_base.xml`
  - `btn_keyboard_key_wp_base_border.xml`
  - `btn_keyboard_key_functional_wp_base_border.xml`
  - `btn_keyboard_key_normal_wp_base_border.xml`
  - `btn_keyboard_key_pressed_wp_base_border.xml`
  - `btn_keyboard_key_normal_functional_wp_base_border.xml`
  - `btn_keyboard_key_pressed_functional_wp_base_border.xml`
  - `btn_keyboard_spacebar_wp_base.xml`
  - `btn_keyboard_key_popup_wp_base.xml`
  - `btn_keyboard_key_popup_action_wp_base.xml`
  - `keyboard_popup_panel_background_wp_base.xml`
  - `keyboard_key_feedback_wp_base.xml`
  - `btn_suggestion_wp_base.xml`

## Phase 2 Roadmap Ideas

1. **WP 8.1 Caret Joystick ("Precision Cursor Nub"):** Optional small circular/square touch-pad cursor nub embedded in the keyboard layout (classic WP 8.1/10M feature) for 2D text cursor control.
2. **Typography & Hint Polish:** Optional open-licensed humanist sans-serif font (e.g., Selawik / Inter / Noto Sans) and WP-style lowercase/uppercase shift visual polish plus compact top-right symbol hints.
3. **WP Accent Presets:** Quick Metro accent color presets (Cobalt `#0078D7`, Cyan `#1BA1E2`, Emerald `#008A00`, Crimson `#A20025`, Amber `#F0A30A`, Magenta `#D80073`) built on top of `wp_dark` / `wp_light`.
4. **Indonesian Dictionary Bundling:** Bundle an open-licensed Indonesian (`id`) `.dict` wordlist for out-of-the-box autocorrect and Word Flow-style swipe typing.
5. **Optional Fork Rebrand / `applicationId`:** Separate debug/release `applicationId` suffix if installing side-by-side with upstream HeliBoard.
