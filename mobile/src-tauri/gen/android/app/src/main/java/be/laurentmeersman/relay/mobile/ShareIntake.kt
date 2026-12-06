package be.laurentmeersman.relay.mobile

// What another app shares to Relay (ACTION_SEND, ACTION_SEND_MULTIPLE): MainActivity hands every such intent to
// `take` (cold start and onNewIntent), which copies the streams into the app's cache and keeps one payload for the
// webview to collect through SharePlugin. The streams are copied at once: the grant on a content uri ends with the task.
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import java.io.File

object ShareIntake {
    // the same limit as the webview's (domain/mobile/share.ts): a bigger file is reported, not copied
    private const val MAX = 20L shl 20

    @Volatile private var pending: JSObject? = null

    /** The payload of the last share, once: {subject, text, where, files: [{name, mime, size, path, error?}]}. */
    fun collect(): JSObject? = pending.also { pending = null }

    private fun streams(intent: Intent): List<Uri> {
        val many = intent.action == Intent.ACTION_SEND_MULTIPLE
        val uris: List<Uri> = if (Build.VERSION.SDK_INT >= 33) {
            if (many) intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else listOfNotNull(intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java))
        } else @Suppress("DEPRECATION") {
            if (many) intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
            else listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
        }
        if (uris.isNotEmpty()) return uris
        val clip = intent.clipData ?: return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    }

    fun take(activity: Activity, intent: Intent?) {
        if (intent == null || (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE)) return
        val subject = intent.getStringExtra(Intent.EXTRA_SUBJECT).orEmpty()
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty()
        // only what another app granted: a file: uri, or Relay's own provider, would hand over the app's private files
        val uris = streams(intent).filter { it.scheme == "content" && it.authority != "${activity.packageName}.fileprovider" }
        if (subject.isBlank() && text.isBlank() && uris.isEmpty()) return
        val type = intent.type
        // a direct share target (SharePlugin.targets) names itself: its id is a conversation's key, or "new"
        val where = intent.getStringExtra(Intent.EXTRA_SHORTCUT_ID).orEmpty()
        Thread {
            val root = File(activity.cacheDir, "relay-share")
            root.listFiles()?.forEach { it.deleteRecursively() }
            val dir = File(root, System.currentTimeMillis().toString()).apply { mkdirs() }
            val files = JSArray()
            uris.forEachIndexed { i, uri -> files.put(copy(activity, uri, dir, i, type)) }
            pending = JSObject().apply { put("subject", subject); put("text", text); put("where", where); put("files", files) }
        }.start()
    }

    private fun copy(activity: Activity, uri: Uri, dir: File, i: Int, type: String?): JSObject {
        val resolver = activity.contentResolver
        var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
        var declared = -1L
        runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
                if (it.moveToFirst()) {
                    it.getString(0)?.let { n -> name = n }
                    if (!it.isNull(1)) declared = it.getLong(1)
                }
            }
        }
        // a multi-file share has no single type: the resolver knows each one's
        val mime = resolver.getType(uri) ?: type?.takeIf { !it.endsWith("/*") } ?: "application/octet-stream"
        val out = JSObject().apply { put("name", name); put("mime", mime) }
        val file = File(dir, "$i-${name.replace(Regex("[^A-Za-z0-9._-]"), "_").take(80)}")
        try {
            var size = 0L
            resolver.openInputStream(uri)!!.use { input ->
                file.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    while (size <= MAX) {
                        val n = input.read(buffer)
                        if (n < 0) break
                        output.write(buffer, 0, n)
                        size += n
                    }
                }
            }
            if (size > MAX) {
                file.delete()
                out.put("size", maxOf(size, declared)).put("error", "tooBig")
            } else out.put("size", size).put("path", file.absolutePath)
        } catch (e: Exception) {
            file.delete()
            out.put("size", maxOf(declared, 0L)).put("error", "unreadable")
        }
        return out
    }
}
