package be.laurentmeersman.relay.mobile

// The app's counts for the home-screen widgets (mobile/src-tauri/src/widget.rs): its list hands them over whenever it
// refreshes, Widgets.kt keeps them and redraws.
import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class WidgetArgs {
    var needs: Int = 0
    var working: Int = 0
    var key: String? = null // the conversation to open when exactly one card waits
}

@InvokeArg
class MeetingArg {
    var id: String = ""
    var title: String = ""
    var start: Long = 0
    var end: Long = 0
}

@InvokeArg
class MeetingArgs {
    var meeting: MeetingArg? = null // null: no meeting within a day
    var updated: Long = 0 // when the Mac last published it
}

@TauriPlugin
class WidgetPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun set(invoke: Invoke) {
        val args = invoke.parseArgs(WidgetArgs::class.java)
        Widgets.store(activity, args.needs, args.working, args.key)
        invoke.resolve()
    }

    @Command
    fun meeting(invoke: Invoke) {
        val args = invoke.parseArgs(MeetingArgs::class.java)
        Widgets.storeMeeting(activity, args.meeting, args.updated)
        invoke.resolve()
    }
}
