package be.laurentmeersman.relay.mobile

// The phone's lock (mobile/src-tauri/src/lock.rs, which writes its mode to the file `lock`).
import android.app.Activity
import android.content.Context
import android.os.Build
import android.view.WindowManager
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.io.File

object Lock {
    /** Whether approving takes the user's fingerprint, face or screen lock: then only the app can do it. */
    fun on(context: Context): Boolean = listOf(context.dataDir, context.filesDir).any { File(it, "lock").exists() }

    /** Whether the whole app is locked: then a notification takes no words for an agent either. */
    fun all(context: Context): Boolean =
        listOf(context.dataDir, context.filesDir).map { File(it, "lock") }.any { it.exists() && it.readText().trim() != "approve" }
}

@InvokeArg
class HideArgs {
    var on: Boolean = false
}

@TauriPlugin
class LockPlugin(private val activity: Activity) : Plugin(activity) {
    /** No picture of the app in the app switcher. Before Android 13 that also refuses screenshots. */
    @Command
    fun hide(invoke: Invoke) {
        val on = invoke.parseArgs(HideArgs::class.java).on
        activity.runOnUiThread {
            when {
                Build.VERSION.SDK_INT >= 33 -> activity.setRecentsScreenshotEnabled(!on)
                on -> activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                else -> activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
            }
            invoke.resolve()
        }
    }
}
