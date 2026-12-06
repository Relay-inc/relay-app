package be.laurentmeersman.relay.mobile

// The home-screen widgets: "Needs you" (what waits on the user, what runs), Capture (one tap: the Capture sheet with
// dictation running) and "Next meeting" (the meeting from the app's Today, Record starts the phone recording for it;
// "in N min" is worked out when it draws, and an alarm redraws it at the meeting's start, end and every 5 minutes in the
// hour before, else with the 30-minute tick). They draw from a small store, never from the network: the app writes it when its list refreshes
// (WidgetPlugin), the push service and the periodic update (about every 30 minutes, the least Android allows) refresh it
// without the UI through Rust (widget.rs, the connection headless.rs uses), and a failed refresh keeps what was there,
// the "Updated" time telling how old it is. Taps are relay:// links, which the app routes (src/domain/mobile/links.ts).
import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.view.View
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

    /** The next meeting kept (null: none within a day), with when the Mac last published it; the widget redrawn. */
    fun storeMeeting(context: Context, m: MeetingArg?, updated: Long) {
        prefs(context).edit().putString("m_id", m?.id).putString("m_title", m?.title).putLong("m_start", m?.start ?: 0)
            .putLong("m_end", m?.end ?: 0).putLong("m_updated", updated).putBoolean("m_known", true).apply()
        updateAll(context)
    }

    fun updateAll(context: Context) {
        val manager = AppWidgetManager.getInstance(context)
        ids(context, MeetingWidget::class.java).let { all ->
            all.forEach { manager.updateAppWidget(it, meeting(context)) }
            schedule(context, all.isNotEmpty())
        }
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

    private const val MINUTE = 60_000L
    const val TICK = "be.laurentmeersman.relay.mobile.MEETING_TICK"

    /** The next redraw: the meeting's start, its end while it runs, and every 5 minutes in the hour before it. Inexact:
     *  Android may defer it a little, and the draw works from the clock, so a late one only shows a late minute. */
    private fun schedule(context: Context, any: Boolean) {
        val alarms = context.getSystemService(AlarmManager::class.java)
        val tick = PendingIntent.getBroadcast(
            context, 4, Intent(context, MeetingWidget::class.java).setAction(TICK),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        alarms.cancel(tick)
        val p = prefs(context)
        val now = System.currentTimeMillis()
        val start = p.getLong("m_start", 0)
        val end = p.getLong("m_end", 0)
        if (!any || p.getString("m_id", null) == null || end <= now) return
        val next = if (start <= now) end else minOf(start, if (start - now <= 60 * MINUTE) now + 5 * MINUTE else Long.MAX_VALUE)
        if (next != Long.MAX_VALUE) alarms.set(AlarmManager.RTC, next, tick)
    }

    private fun meeting(context: Context): RemoteViews {
        val p = prefs(context)
        val now = System.currentTimeMillis()
        val id = p.getString("m_id", null)
        val start = p.getLong("m_start", 0)
        val updated = p.getLong("m_updated", 0)
        val r = context.resources
        val views = RemoteViews(context.packageName, R.layout.widget_meeting)
        val time = DateFormat.getTimeFormat(context)
        // a meeting that has ended since the app last wrote is none; nothing stored yet says "Open Relay"
        val shown = if (id != null && p.getLong("m_end", 0) > now) id else null
        val when_ = when {
            shown == null -> ""
            start <= now -> context.getString(R.string.widget_meeting_now)
            else -> {
                val min = ((start - now + MINUTE - 1) / MINUTE).toInt()
                if (min < 60) r.getString(R.string.widget_meeting_in_min, min) else r.getString(R.string.widget_meeting_in_h, (min + 30) / 60)
            }
        }
        val head = if (shown == null) "" else time.format(Date(start)) + " · " + when_
        val title = when {
            shown != null -> p.getString("m_title", "") ?: ""
            p.getBoolean("m_known", false) -> context.getString(R.string.widget_meeting_none)
            else -> context.getString(R.string.widget_open)
        }
        views.setTextViewText(R.id.widget_when, head)
        views.setTextViewText(R.id.widget_title, title)
        // the Mac has not published for a while: say how old this is (the app writes it every 5 minutes while it shows the Mac's day)
        val stale = shown != null && updated != 0L && now - updated > 10 * MINUTE
        views.setTextViewText(R.id.widget_updated, if (stale) context.getString(R.string.widget_updated, time.format(Date(updated))) else "")
        views.setViewVisibility(R.id.widget_record, if (shown == null) View.GONE else View.VISIBLE)
        if (shown != null) views.setOnClickPendingIntent(R.id.widget_record, link(context, "relay://record?meeting=" + Uri.encode(shown), 5))
        views.setOnClickPendingIntent(R.id.widget_mic, link(context, "relay://capture", 6))
        views.setOnClickPendingIntent(R.id.widget_root, link(context, "relay://now", 7))
        views.setContentDescription(R.id.widget_text, listOf(head, title).filter { it.isNotEmpty() }.joinToString(". "))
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

class MeetingWidget : AppWidgetProvider() {
    // the 30-minute tick and the alarm both redraw from the store; no network
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = Widgets.updateAll(context)

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Widgets.TICK) Widgets.updateAll(context) else super.onReceive(context, intent)
    }

    override fun onDisabled(context: Context) = Widgets.updateAll(context) // schedule() cancels the alarm
}
