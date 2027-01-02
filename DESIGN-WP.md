# Windows Phone 8.1 (Metro) Style & Themes for HeliBoard

This document summarizes the Windows Phone 8.1 (Metro) visual style (`WindowsPhone`) and matching color themes (`wp_dark`, `wp_light`) implemented across Phase 1 (`ca801045` + `3fcc6d51`) and Phase 2 (`feat/wp-theme-phase2`).

## Design Goals

- Deliver an authentic, flat **Windows Phone 8.1 Metro** keyboard aesthetic inside HeliBoard's native style/color architecture:
  - Crisp **0dp corner radius** rectangular tiles with zero 3D bottom bevels or soft drop shadows.
  - Balanced Metro key grid spacing (`horizontalGap="1.2%p"`, `verticalGap="2.2%p"`, `keyboardTopPadding="1.8%p"`, `keyboardBottomPadding="2.8%p"`).
  - Compact WP glyph sizing (`42%` letters, `18%` hints) with **top-left corner hint alignment** inside tiles (`keyHintLetterPadding="4dp"`).
  - Signature **`#0078D7` accent-colored pressed-state highlight** across normal keys, functional keys, neutral Enter/action key, spacebar, popup keys, key preview popups, and suggestion strip items (including a flat flush toolbar expand button with zero circular grey bubble).
  - Thin geometric clean-room Metro vector icons (`keyboardIconsWindowsPhone`), WP-style **`&123`** symbol toggle label, and centered **language name on the spacebar**.
  - Interactive **Windows Phone Caret Joystick** overlay (`WpCaretJoystickView`) anchored at the left `Shift` / `&123` / `,` junction for continuous 4-way precision cursor control.
- Keep `Defaults.PREF_THEME_STYLE = STYLE_MATERIAL` and preserve 100% compatibility with existing `Material`, `Holo`, and `Rounded` styles and color themes.
- Strict clean-room asset policy: **zero proprietary Microsoft fonts (`Segoe UI`, `Tahoma`, etc.) or Windows logos/trademarks**; all vector icons are clean-room geometric XML vectors.

## Color Palettes

Both `wp_dark` (always available) and `wp_light` (available in day mode, `!isNight`) are exposed globally in `KeyboardTheme.getAvailableDefaultColors(...)` so users can select them freely without losing their theme when switching keyboard styles.

| Token | `wp_dark` (Windows Phone Dark) | `wp_light` (Windows Phone Light) |
| --- | --- | --- |
| Accent / Pressed / Key Preview / Gesture | `#0078D7` | `#0078D7` |
| Keyboard & Strip Background | `#1F1F1F` (matte charcoal) | `#DCDCDC` |
| Normal Key Tiles | `#3B3B3B` | `#FFFFFF` |
| Functional & Idle Enter Key Tiles | `#2B2B2B` | `#C8C8C8` |
| Spacebar Tile | `#3B3B3B` | `#FFFFFF` |
| Key & Suggestion Text | `#FFFFFF` | `#000000` |
| Hint & Spacebar Text | `#9E9E9E` | `#555555` |
| Idle Enter Icon / Label | `#FFFFFF` (turns white/dkgray on `#0078D7` press) | `#000000` (turns white/dkgray on `#0078D7` press) |

## Identifiers & Architecture

- **Style constant:** `KeyboardTheme.STYLE_WINDOWS_PHONE = "WindowsPhone"` (appended to `KeyboardTheme.STYLES`).
- **Color theme constants:** `KeyboardTheme.THEME_WP_DARK = "wp_dark"`, `KeyboardTheme.THEME_WP_LIGHT = "wp_light"`.
- **Theme IDs (synced across `KeyboardTheme.kt` and both `attrs.xml` enum blocks):**
  - `THEME_ID_WP_BASE = 5` → `WindowsPhoneBase` → `R.style.KeyboardTheme_WindowsPhone_Base`
  - `THEME_ID_WP_BASE_BORDER = 6` → `WindowsPhoneBaseBorder` → `R.style.KeyboardTheme_WindowsPhone_Base_Border`
- **Icon pack:** `KeyboardIconsSet.keyboardIconsWindowsPhone` (selected automatically when `PREF_ICON_STYLE == STYLE_WINDOWS_PHONE`, which defaults to `PREF_THEME_STYLE`; falls back to `keyboardIconsMaterial` for all other toolbar/utility icons).
- **Settings labels (`strings.xml`, with `tools:keep`):**
  - `style_name_WindowsPhone` → `Windows Phone`
  - `theme_name_wp_dark` → `Windows Phone Dark`
  - `theme_name_wp_light` → `Windows Phone Light`

## Phase 1 + Popup Fix Summary (`ca801045`, `3fcc6d51`)

- Registered `STYLE_WINDOWS_PHONE`, `THEME_WP_DARK`, `THEME_WP_LIGHT`, `WindowsPhoneBase`, and `WindowsPhoneBaseBorder`.
- Added 14 flat 0dp drawables (`btn_keyboard_key_wp_base*.xml`, `btn_keyboard_spacebar_wp_base.xml`, `btn_keyboard_key_popup*_wp_base.xml`, `keyboard_popup_panel_background_wp_base.xml`, `keyboard_key_feedback_wp_base.xml`, `btn_suggestion_wp_base.xml`) and WP base/border theme XMLs.
- Fixed WP floating key preview popup placement (`KeyPreviewChoreographer.java`) so the `#0078D7` blue preview clears the pressed key tile cleanly with high-contrast white text and compact WP glyph ratios (`42%` letter, `18%` hint).

## Phase 2 Changes (`feat/wp-theme-phase2`)

### 1. Top-Left Hints, Balanced Gaps, & Flat Suggestion Strip Expand Button
- `KeyboardView.java` — aligned phone hint text (`Align.LEFT`) and hint icons cleanly to the top-left corner inside each tile for `STYLE_WINDOWS_PHONE` only (preserving `isWpPressed` contrasting colors and leaving `Material`/`Holo`/`Rounded` untouched).
- `themes-wp-base.xml` — refined Metro tile grid to `horizontalGap="1.2%p"`, `verticalGap="2.2%p"`, `keyboardTopPadding="1.8%p"`, `keyboardBottomPadding="2.8%p"`, and `keyHintLetterPadding="4dp"`.
- `SuggestionStripView.kt` — replaced the circular `toolbar_expand_key_background` bubble behind the `>` expand key with flat `btn_suggestion_wp_base` when `STYLE_WINDOWS_PHONE` is active, showing `#0078D7` accent highlight only on press.

### 2. Thin Geometric WP Icons, `&123` Label, & Spacebar Language Label
- Added 11 clean-room thin geometric vector drawables under `app/src/main/res/drawable/`:
  - `ic_shift_wp.xml`, `ic_shift_shifted_wp.xml`, `ic_shift_locked_wp.xml`
  - `ic_delete_wp.xml`
  - `ic_return_wp.xml`, `ic_search_wp.xml`, `ic_go_wp.xml`, `ic_next_wp.xml`, `ic_previous_wp.xml`, `ic_send_wp.xml`, `ic_done_wp.xml`
- `KeyboardIconsSet.kt` — wired `keyboardIconsWindowsPhone` (inheriting `keyboardIconsMaterial` for all other icons) into both `loadIcons(...)` and `getAllIcons(...)`.
- `KeyboardView.java` — renders `&123` instead of `?123` when `STYLE_WINDOWS_PHONE` is active without altering layout definitions or other styles.
- `MainKeyboardView.java` — renders the current language name centered on the spacebar on alpha/symbol layouts in `STYLE_WINDOWS_PHONE` (even with a single enabled subtype, never overlapping icons or existing labels, and switching to contrasting white/dkgray when the spacebar is pressed).

### 3. Matte Charcoal `wp_dark` Palette & Neutral Enter Key
- `KeyboardTheme.kt` — updated `THEME_WP_DARK` to matte charcoal (`#1F1F1F` background, `#3B3B3B` letter/spacebar tiles, `#2B2B2B` functional tiles, `#FFFFFF` text, `#9E9E9E` hints).
- `Colors.kt` & `KeyboardView.java` — made the Enter/Action key neutral (matching functional keys) while idle in `STYLE_WINDOWS_PHONE`, lighting up `#0078D7` accent blue on press, with legible idle icon/label color (`keyText`: white on dark `#2B2B2B`, black on light `#C8C8C8`) and high-contrast pressed icon/label color (`KEY_PREVIEW_TEXT`), while keeping the `#0078D7` key preview popup intact.

### 4. Windows Phone Caret Joystick
- `app/src/main/java/helium314/keyboard/keyboard/WpCaretJoystickView.kt` — lightweight custom view rendering a `24dp` matte circular puck inside a `30dp` touch target with a `#0078D7` accent center dot that deflects smoothly toward the drag vector.
- `main_keyboard_frame.xml`, `KeyboardWrapperView.kt`, `KeyboardSwitcher.kt` — overlaid inside `KeyboardWrapperView` at the junction between left `Shift`, `&123`, and `,` keys without altering keyboard height or key hitboxes; supports one-handed mode offsets; visible only on alpha/symbol keyboards in `STYLE_WINDOWS_PHONE` (hidden on non-WP styles, emoji, clipboard, numpad, number, phone, and dpad panels).
- Dispatches continuous 4-way cursor movement (`KeyCode.ARROW_LEFT/RIGHT/UP/DOWN`) through HeliBoard's existing `KeyboardActionListener.onCodeInput(...)` hook with displacement-scaled repeat speed and axis hysteresis, canceling all `Handler` callbacks cleanly on `ACTION_UP`, `ACTION_CANCEL`, `onVisibilityChanged`, `onDetachedFromWindow`, `onHideWindow`, and `deallocateMemory`.

## Phase 3 — KeliBoard Privacy, Clipboard & Bugfix Ports (`feat/keliboard-ports`)

Built directly on top of `feat/wp-theme-polish` (`c6b070c9`, preserving all WP 8.1 styles, `Cursor joystick`, bundled `main_id.dict`, and CI keystore signing), adapting high-value GPL-3.0 improvements inspired by `GPLaider/KeliBoard`:

### 1. Privacy Defaults & Sensitive Clipboard Protection
- **`AndroidManifest.xml`** — disabled cloud/ADB auto-backup by default (`android:allowBackup="false"`).
- **`ClipboardManagerCompat.java`** — added `isClipSensitive(ClipDescription)` checking `ClipDescription.EXTRA_IS_SENSITIVE` on API 33+ (`Build.VERSION_CODES.TIRAMISU`) with `"android.content.extra.IS_SENSITIVE"` fallback on API 24–32.
- **`ClipboardHistoryManager.kt`** — excludes clips flagged as sensitive or copied while an active input connection is in a password/PIN field from persisted SQLite history (`fetchPrimaryClip()`), and masks sensitive previews on the suggestion strip.
- **`ClipboardPrivacyUtils.kt` + `ClipboardPrivacyUtilsTest.kt`** — pure-Kotlin detector and JVM unit test suite covering standalone OTPs (4–8 digits / grouped 3+3), Luhn-valid payment card numbers (13–19 digits ignoring spaces/hyphens), JWT tokens (`eyJ...`), PEM/SSH/PGP private key headers, and Bearer/API secret token prefixes, with normal-text false-positive checks.

### 2. Clipboard Pinned/Recent Split & Suggestion Strip Quick-Pin
- **`ClipboardAdapter.kt` + `clipboard_section_header.xml`** — splits clipboard history into full-span **Pinned** and **Recent** sections inside `StaggeredGridLayoutManager` (respecting `PREF_CLIPBOARD_HISTORY_PINNED_FIRST`, using `ColorType.CLIPBOARD_PIN` `#0078D7` accent on WP 8.1 for the Pinned header and `ColorType.KEY_HINT_TEXT` for Recent).
- **`ClipboardHistoryRecyclerView.kt` + `ClipboardHistoryView.kt` + `ClipboardDao.kt`** — updated swipe-to-delete and DAO change listeners to operate via stable entry IDs so section headers and pinned clips cannot be swiped away.
- **`clipboard_suggestion.xml` + `clipboard_suggestion_background_wp.xml` + `ClipboardHistoryManager.kt`** — added a quick-pin button on the clipboard suggestion strip (with flat `0dp` WP chip styling and `#0078D7` pinned accent feedback when `STYLE_WINDOWS_PHONE` is active) that is automatically hidden on sensitive/masked clips.

### 3. Targeted Upstream Bugfixes
- **Numpad ↔ D-pad return (`KeyboardState.kt`)** — switching directly between Numpad and D-pad no longer pushes the sibling panel onto `prevLayouts`, so closing either returns cleanly to the base layout instead of bouncing between them.
- **Inline emoji search space termination (`InputLogic.java`)** — pressing Space while `!mSuggestEmojis` cleanly exits active inline `:emoji` search and prevents re-entry across whitespace while preserving multi-word emoji search when `mSuggestEmojis` is enabled.
- **File picker MIME fallback (`IntentUtils.kt`, `DictionaryDialog.kt`, `DictionaryScreen.kt`, `BackupRestorePreference.kt`, `BackgroundImagePreference.kt`, `LoadGestureLibPreference.kt`)** — uses `*/*` `ACTION_OPEN_DOCUMENT` intents so unrecognized extensions (`.dict`, `.zip`, `.so`, images) are never greyed out, while retaining content validation (and adding explicit `BitmapFactory.decodeFile != null` validation for background images).
- **Direct Boot / locked-state crash guards (`IsLockedCompat.kt`, `DeviceProtectedUtils.java`, `ClipboardDao.kt`, `ClipboardHistoryManager.kt`, `ExpandableDictionaryUtils.kt`, `DictionaryInfoUtils.kt`, `AppUpgrade.kt`, `SystemBroadcastReceiver.java`)** — API 24+ guarded `UserManager.isUserUnlocked` checks and null/exception safety across storage migration, clipboard lazy init, dictionary cache scanning, and boot receiver handling.

## Phase 4 — Rust Core PoC (`biancaboard_core`) & CI Unit Tests (`feat/rust-core`)

Built on top of `main` (BiancaBoard branding inline), proving out an incremental Rust-native core path without inflating APK size or breaking JVM unit tests or persistent CI signing:

- **`rust/biancaboard-core/` (`biancaboard_core`)** — zero-regex, dependency-free (on host) pure-Rust implementation of the sensitive clipboard detector (`is_otp_code`, `is_payment_card_number` + `is_valid_luhn`, `is_jwt_token`, `is_private_key`, `is_bearer_or_secret_token`, `is_sensitive_text`) with a size-optimized release profile (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`) and an Android-only `jni = "0.21"` export that safely handles null/UTF-8 errors without panicking across JNI.
- **Safe JNI Bridge & ProGuard (`ClipboardPrivacyNative.kt`, `ClipboardPrivacyUtils.kt`, `app/proguard-rules.pro`)** — lazily loads `libbiancaboard_core.so`, catches `UnsatisfiedLinkError` / `SecurityException` so JVM unit tests and non-native environments fall back seamlessly to the pure-Kotlin implementation, and retains `ClipboardPrivacyNative` under R8 minification.
- **GitHub Actions CI (`.github/workflows/build-test-auto.yml`, `.github/workflows/build-debug-apk.yml`, `.github/workflows/build-release-apk.yml`)** — replaced the missing AGP 9.1.1 `testRunTestsUnitTest` task with `cargo test --manifest-path rust/biancaboard-core/Cargo.toml` + `./gradlew testDebugUnitTest` (with `CI=true` guards beside the upstream `runTests` skips), and wired `cargo-ndk` (NDK `28.0.13004108`, API 21, all 4 ABIs into `app/src/main/jniLibs`) into debug and release APK workflows while keeping persistent CI keystore signing, `CI_VERSION_CODE`, and keystore cleanup intact.
- **Next Rust Core Candidates:** hot-path native modules such as `ProximityInfo` key-distance scoring, dictionary lookup/prefix helpers, and text normalization / grapheme utilities.

## Remaining Roadmap Ideas (Phase 5+)

1. **Optional `keyBorders` Auto-Hint / Preset:** Offer a quick prompt or one-tap preset when selecting `WindowsPhone` style to enable key borders (recommended for the full Metro tile look) while preserving user choice.
2. **WP Accent Color Presets:** Quick Metro accent presets (Cobalt `#0078D7`, Cyan `#1BA1E2`, Emerald `#008A00`, Crimson `#A20025`, Amber `#F0A30A`, Magenta `#D80073`) on top of `wp_dark` / `wp_light`.
3. **Open-Licensed Humanist Sans Typography:** Optional bundled open-licensed humanist sans-serif font (e.g., Selawik / Inter / Noto Sans) without any proprietary Microsoft fonts.
4. **Optional Fork Rebrand / `applicationId`:** Separate debug/release `applicationId` suffix if installing side-by-side with upstream HeliBoard.
