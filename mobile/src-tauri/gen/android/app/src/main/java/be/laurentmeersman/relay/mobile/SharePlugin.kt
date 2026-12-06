package be.laurentmeersman.relay.mobile

// What another app shared to Relay (mobile/src-tauri/src/share.rs): the webview asks for the last share (ShareIntake
// keeps it) and says when it is done with it.
import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@TauriPlugin
class SharePlugin(private val activity: Activity) : Plugin(activity) {
    /** The share that came in since the last call: {share: {...}}, or {} when none. */
    @Command
    fun pending(invoke: Invoke) {
        val ret = JSObject()
        ShareIntake.collect()?.let { ret.put("share", it) }
        invoke.resolve(ret)
    }

    /** Back to the app that shared (Relay's task goes to the back; the next share or a tap on the icon brings it up). */
    @Command
    fun finish(invoke: Invoke) {
        activity.runOnUiThread { activity.moveTaskToBack(true) }
        invoke.resolve()
    }
}
