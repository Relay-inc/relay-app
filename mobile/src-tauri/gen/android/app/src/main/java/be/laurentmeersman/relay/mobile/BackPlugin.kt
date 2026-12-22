package be.laurentmeersman.relay.mobile

// Android's back gesture (mobile/src-tauri/src/back.rs). The system shows its preview of the home screen under a back
// swipe only while the app has no back callback registered, and Tauri keeps one registered all the time. So the
// activity gives its callbacks to this gate, which passes them on only while the app has something of its own to close.
import android.app.Activity
import android.os.Build
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.annotation.RequiresApi
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@RequiresApi(33)
class BackGate(private val system: OnBackInvokedDispatcher) : OnBackInvokedDispatcher {
    private val callbacks = LinkedHashMap<OnBackInvokedCallback, Int>()

    init {
        current = this
    }

    override fun registerOnBackInvokedCallback(priority: Int, callback: OnBackInvokedCallback) {
        callbacks[callback] = priority
        if (ours) system.registerOnBackInvokedCallback(priority, callback)
    }

    override fun unregisterOnBackInvokedCallback(callback: OnBackInvokedCallback) {
        callbacks.remove(callback)
        system.unregisterOnBackInvokedCallback(callback)
    }

    companion object {
        private var current: BackGate? = null // the activity's; a recreated activity makes a new one
        private var ours = false

        /** Whether back is the app's (a conversation, a sheet) or the system's (to the home screen). Main thread. */
        fun set(now: Boolean) {
            if (now == ours) return
            ours = now
            current?.run {
                for ((callback, priority) in callbacks)
                    if (now) system.registerOnBackInvokedCallback(priority, callback)
                    else system.unregisterOnBackInvokedCallback(callback)
            }
        }
    }
}

@InvokeArg
class BackArgs {
    var ours: Boolean = false
}

@TauriPlugin
class BackPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun set(invoke: Invoke) {
        val ours = invoke.parseArgs(BackArgs::class.java).ours
        activity.runOnUiThread {
            if (Build.VERSION.SDK_INT >= 33) BackGate.set(ours)
            invoke.resolve()
        }
    }
}
