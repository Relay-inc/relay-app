package be.laurentmeersman.relay.mobile

// What another app shared to Relay (mobile/src-tauri/src/share.rs): the webview asks for the last share (ShareIntake
// keeps it) and says when it is done with it.
import android.app.Activity
import android.content.Intent
import androidx.core.content.FileProvider
import androidx.core.content.pm.ShortcutInfoCompat
import java.io.File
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

@InvokeArg
class OpenFile {
    lateinit var path: String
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

    /** A conversation's file fetched into the cache (file_fetch), in the app the user picks: the system's viewer by its
     *  type, through the FileProvider (cache-path in xml/file_paths.xml). */
    @Command
    fun open(invoke: Invoke) {
        try {
            val file = File(invoke.parseArgs(OpenFile::class.java).path)
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val view = Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, activity.contentResolver.getType(uri) ?: "*/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            activity.startActivity(Intent.createChooser(view, file.name))
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: "cannot open")
        }
    }
}
