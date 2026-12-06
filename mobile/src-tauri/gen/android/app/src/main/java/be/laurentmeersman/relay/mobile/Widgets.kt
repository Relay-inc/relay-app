package be.laurentmeersman.relay.mobile

// The home-screen widgets: "Needs you" (what waits on the user, what runs) and Capture (one tap: the Capture sheet with
// dictation running). They draw from a small store, never from the network: the app writes it when its list refreshes
// (WidgetPlugin), the push service and the periodic update (about every 30 minutes, the least Android allows) refresh it
// without the UI through Rust (widget.rs, the connection headless.rs uses), and a failed refresh keeps what was there,
// the "Updated" time telling how old it is. Taps are relay:// links, which the app routes (src/domain/mobile/links.ts).
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.DateFormat
import android.widget.RemoteViews
import org.json.JSONObject
import java.util.Date

object Counts {
    init { System.loadLibrary("relay_mobile_lib") }

    // JNI (widget.rs): {"needs", "working", "key"} as JSON, or "error: why"
    external fun run(dataDir: String, secrets: String): String
}

object Widgets {
    private const val PREFS = "relay-widgets"

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun ids(context: Context, provider: Class<*>) =
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, provider))

    /** The counts kept, and every widget redrawn. */
    fun store(context: Context, needs: Int, working: Int, key: String?) {
        prefs(context).edit().putInt("needs", needs).putInt("working", working).putString("key", key)
            .putLong("at", System.currentTimeMillis()).apply()
        updateAll(context)
    }

    fun updateAll(context: Context) {
        val manager = AppWidgetManager.getInstance(context)
        ids(context, NeedsWidget::class.java).forEach { manager.updateAppWidget(it, needs(context)) }
        ids(context, CaptureWidget::class.java).forEach { manager.updateAppWidget(it, capture(context)) }
    }

    /** Ask the server for the counts without the UI, off the calling thread; `done` runs after. Nothing to do (and no
     *  network) when no "Needs you" widget is on a home screen. */
    fun refresh(context: Context, done: () -> Unit = {}) {
        val app = context.applicationContext
        if (ids(app, NeedsWidget::class.java).isEmpty()) return done()
        Thread {
            try {
                val (base, secrets) = Answer.secrets(app)
                val json = Counts.run(base.path, secrets)
                if (!json.startsWith("error")) JSONObject(json).let {
                    store(app, it.getInt("needs"), it.getInt("working"), if (it.isNull("key")) null else it.getString("key"))
                }
            } catch (e: Throwable) {
                // offline, not paired: the last counts stay, with their time
            } finally {
                done()
            }
        }.start()
    }

    private fun link(context: Context, uri: String, code: Int) = PendingIntent.getActivity(
        context, code, Intent(Intent.ACTION_VIEW, Uri.parse(uri)).setPackage(context.packageName),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun needs(context: Context): RemoteViews {
        val p = prefs(context)
        val at = p.getLong("at", 0)
        val n = p.getInt("needs", 0)
        val working = p.getInt("working", 0)
        val key = p.getString("key", null)
        val r = context.resources
        val views = RemoteViews(context.packageName, R.layout.widget_needs)
        val label = when {
            at == 0L -> context.getString(R.string.widget_open)
            n == 0 -> context.getString(R.string.widget_clear)
            else -> r.getQuantityString(R.plurals.widget_needs, n)
        }
        views.setTextViewText(R.id.widget_count, if (at == 0L) "–" else n.toString())
        views.setTextViewText(R.id.widget_label, label)
        val agents = if (at != 0L && working > 0) r.getQuantityString(R.plurals.widget_working, working, working) else ""
        views.setTextViewText(R.id.widget_working, agents)
        views.setTextViewText(R.id.widget_updated, if (at == 0L) "" else context.getString(R.string.widget_updated, DateFormat.getTimeFormat(context).format(Date(at))))
        // exactly one card waiting: the count opens its conversation, else Now
        views.setOnClickPendingIntent(R.id.widget_tap, link(context, if (key != null) "relay://conversation/" + Uri.encode(key) else "relay://now", 1))
        views.setOnClickPendingIntent(R.id.widget_root, link(context, "relay://now", 2))
        views.setContentDescription(R.id.widget_tap, listOf(if (at == 0L) "" else n.toString(), label, agents).filter { it.isNotEmpty() }.joinToString(". "))
        return views
    }

    private fun capture(context: Context) = RemoteViews(context.packageName, R.layout.widget_capture).apply {
        setOnClickPendingIntent(R.id.widget_root, link(context, "relay://capture", 3))
    }
}

class NeedsWidget : AppWidgetProvider() {
    // drawn from the store at once, then the server is asked (the periodic update, about every 30 minutes)
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        Widgets.updateAll(context)
        val pending = goAsync()
        Widgets.refresh(context) { pending.finish() }
    }
}

class CaptureWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = Widgets.updateAll(context)
}
