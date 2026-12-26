package be.laurentmeersman.relay.mobile

// Recording a meeting on the phone (mobile/src-tauri/src/record.rs): start and stop the foreground service and say where
// the recording is. The chunks are sent from Rust.
import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@TauriPlugin
class RecorderPlugin(private val activity: Activity) : Plugin(activity) {
    private fun status(): JSObject = JSObject().apply {
        put("recording", Recorder.recording)
        put("id", Recorder.id)
        put("started", Recorder.started)
        put("level", Recorder.level())
        put("root", Recorder.root(activity).absolutePath)
    }

    /** Start; rejects "permission" (after asking for the microphone), "busy" or the reason the recorder did not open. */
    @Command
    fun start(invoke: Invoke) {
        if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 3)
            invoke.reject("permission")
            return
        }
        if (Recorder.recording) { invoke.reject("busy"); return }
        try {
            // first what can fail: Android ends an app that stops its service before that came to the foreground
            Recorder.begin(activity)
            ContextCompat.startForegroundService(activity, Intent(activity, RecorderService::class.java))
            invoke.resolve(status())
        } catch (e: Exception) {
            Recorder.end()
            invoke.reject(e.message ?: "unavailable")
        }
    }

    /** Close the open chunk and stop. */
    @Command
    fun stop(invoke: Invoke) {
        Recorder.end()
        activity.stopService(Intent(activity, RecorderService::class.java))
        invoke.resolve()
    }

    @Command
    fun state(invoke: Invoke) = invoke.resolve(status())
}
