// SPDX-License-Identifier: GPL-3.0-only

package helium314.keyboard.compat;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.os.Build;
import android.os.PersistableBundle;

import androidx.annotation.Nullable;

public class ClipboardManagerCompat {

    public static void clearPrimaryClip(ClipboardManager cm) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            try {
                cm.clearPrimaryClip();
            } catch (Exception e) {
                // workaround for system-caused crash in https://github.com/HeliBorg/HeliBoard/issues/203
                cm.setPrimaryClip(ClipData.newPlainText("", ""));
            }
        } else {
            cm.setPrimaryClip(ClipData.newPlainText("", ""));
        }
    }

    public static Long getClipTimestamp(ClipData cd) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            final long timestamp = cd.getDescription().getTimestamp();
            if (timestamp > 0) // timestamp is 0 if not set
                return timestamp;
        }
        return System.currentTimeMillis();
    }

    public static boolean isClipSensitive(@Nullable final ClipDescription cd) {
        if (cd == null) {
            return false;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            final PersistableBundle extras = cd.getExtras();
            return extras != null && extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE, false);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            final PersistableBundle extras = cd.getExtras();
            return extras != null && extras.getBoolean("android.content.extra.IS_SENSITIVE", false);
        }
        return false;
    }

    @Nullable
    public static Boolean getClipSensitivity(@Nullable final ClipDescription cd) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            return isClipSensitive(cd);
        }
        return null; // can't determine
    }
}
