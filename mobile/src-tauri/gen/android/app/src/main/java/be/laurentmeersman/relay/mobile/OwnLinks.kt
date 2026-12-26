package be.laurentmeersman.relay.mobile

// relay:// is open to every app and web page. The links that turn the microphone on (a meeting's recording, voice mode)
// or open Capture, which dictates, count only from Relay's own widgets and tile: those carry a secret of this phone.
import android.content.Context
import android.content.Intent
import android.net.Uri
import java.util.UUID

object OwnLinks {
    private const val EXTRA = "own"
    private val HEARS = setOf("record", "voice", "capture")

    private fun secret(context: Context): String {
        val prefs = context.getSharedPreferences("links", Context.MODE_PRIVATE)
        return prefs.getString(EXTRA, null) ?: UUID.randomUUID().toString().also { prefs.edit().putString(EXTRA, it).apply() }
    }

    fun intent(context: Context, uri: String): Intent =
        Intent(Intent.ACTION_VIEW, Uri.parse(uri)).setPackage(context.packageName).putExtra(EXTRA, secret(context))

    /** A link from elsewhere to one of those only opens Relay. Before the activity hands its intent on. */
    fun check(context: Context, intent: Intent) {
        val uri = intent.data ?: return
        if (uri.scheme == "relay" && uri.host in HEARS && intent.getStringExtra(EXTRA) != secret(context)) intent.data = Uri.parse("relay://now")
    }
}
