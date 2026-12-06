package be.laurentmeersman.relay.mobile

// UnifiedPush from the app's side (mobile/src-tauri/src/push.rs): register with the distributor app on the phone (ntfy)
// and hand over the endpoint it gave, which PushServiceImpl stored. The pushes themselves arrive in PushServiceImpl.
import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.unifiedpush.android.connector.UnifiedPush

@TauriPlugin
class PushPlugin(private val activity: Activity) : Plugin(activity) {
    /** Use the distributor already chosen, or the default one (the user picks when there are several); false when none is installed. */
    @Command
    fun register(invoke: Invoke) {
        try {
            UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { found ->
                if (found) UnifiedPush.register(activity)
                val ret = JSObject()
                ret.put("distributor", found)
                invoke.resolve(ret)
            }
        } catch (e: Exception) {
            invoke.reject("register: ${e.message}")
        }
    }

    /** The endpoint PushServiceImpl stored, absent before the distributor gave one. */
    @Command
    fun endpoint(invoke: Invoke) {
        val ret = JSObject()
        ret.put("endpoint", PushServiceImpl.endpoint(activity))
        // the Web Push keys the connector made with it (base64url): the server seals the pushes with them
        PushServiceImpl.keys(activity)?.let { (p256dh, auth) -> ret.put("p256dh", p256dh); ret.put("auth", auth) }
        invoke.resolve(ret)
    }
}
