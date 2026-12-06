package be.laurentmeersman.relay.mobile

// What another app shared to Relay (mobile/src-tauri/src/share.rs): the webview asks for the last share (ShareIntake
// keeps it) and says when it is done with it.
import android.app.Activity
import android.content.Intent
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class Targets {
    lateinit var ids: Array<String>
    lateinit var labels: Array<String>
}

@TauriPlugin
class SharePlugin(private val activity: Activity) : Plugin(activity) {
    /** The share that came in since the last call: {share: {...}}, or {} when none. */
    @Command
    fun pending(invoke: Invoke) {
        val ret = JSObject()
        ShareIntake.collect()?.let { ret.put("share", it) }
        invoke.resolve(ret)
    }

    /** The share sheet's direct targets: these shortcuts replace the last ones (ids[i] comes back as the share's `where`). */
    @Command
    fun targets(invoke: Invoke) {
        val args = invoke.parseArgs(Targets::class.java)
        val open = Intent(activity, MainActivity::class.java).setAction(Intent.ACTION_VIEW)
        val shortcuts = args.ids.indices.map { i ->
            ShortcutInfoCompat.Builder(activity, args.ids[i])
                .setShortLabel(args.labels[i].take(24).ifBlank { "Relay" })
                .setLongLabel(args.labels[i].ifBlank { "Relay" })
                .setCategories(setOf("be.laurentmeersman.relay.mobile.SHARE_TARGET"))
                .setLongLived(true)
                .setIntent(open)
                .build()
        }
        ShortcutManagerCompat.setDynamicShortcuts(activity, shortcuts)
        invoke.resolve()
    }

    /** Back to the app that shared (Relay's task goes to the back; the next share or a tap on the icon brings it up). */
    @Command
    fun finish(invoke: Invoke) {
        activity.runOnUiThread { activity.moveTaskToBack(true) }
        invoke.resolve()
    }
}
