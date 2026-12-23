package be.laurentmeersman.relay.mobile

// What runs, as a notification while Relay is not on the screen (mobile/src-tauri/src/progress.rs says what): leaving the
// app while an agent works starts ProgressService, coming back or the turn's end stops it. A foreground service, so Android
// leaves the connection open and the step it shows is the real one. The server pushes nothing to a phone that is
// connected, so what the push would have told (a card, a turn that ended) is told from here too.
import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import androidx.core.app.NotificationCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import org.json.JSONObject

@InvokeArg
class ProgressArgs {
    var turn: String = "" // {key, title, step, since, more}; "": nothing runs
    var notice: String = "" // a push's body (agent_core::notice)
}

// all of it on the main thread: the plugin's commands, the activity's lifecycle and the service
object Progress {
    var turn: JSONObject? = null
    var away = false
    var service: ProgressService? = null

    fun update(context: Context) {
        val running = service
        when {
            turn == null || !away -> context.stopService(Intent(context, ProgressService::class.java))
            running != null -> running.show()
            // nothing to see it by: then nothing keeps running either
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED && Build.VERSION.SDK_INT >= 33 -> {}
            // startService, not startForegroundService: coming straight back may stop it before it could show itself
            else -> try { context.startService(Intent(context, ProgressService::class.java)) } catch (e: IllegalStateException) {
                // a turn that began a while after leaving: Android starts no service from the background then
            }
        }
    }
}

@TauriPlugin
class ProgressPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun show(invoke: Invoke) {
        val turn = invoke.parseArgs(ProgressArgs::class.java).turn
        activity.runOnUiThread {
            Progress.turn = if (turn.isEmpty()) null else JSONObject(turn)
            Progress.update(activity)
        }
        invoke.resolve()
    }

    @Command
    fun tell(invoke: Invoke) {
        val notice = invoke.parseArgs(ProgressArgs::class.java).notice
        // on the screen the conversation says it itself
        activity.runOnUiThread { if (Progress.away) PushServiceImpl.tell(activity, JSONObject(notice)) }
        invoke.resolve()
    }

    override fun onStop() {
        Progress.away = true
        Progress.update(activity)
    }

    override fun onResume() {
        Progress.away = false
        Progress.update(activity)
    }
}

class ProgressService : Service() {
    companion object {
        private const val CHANNEL = "progress"
        private const val ID = 2 // 1 is the recording
        private const val PROMOTED = "android.requestPromotedOngoing" // Notification.EXTRA_REQUEST_PROMOTED_ONGOING, Android 16
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val turn = Progress.turn
        if (turn == null || !Progress.away) { stopSelf(); return START_NOT_STICKY }
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(ID, build(turn), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            else startForeground(ID, build(turn))
            Progress.service = this
        } catch (e: IllegalStateException) {
            // Android refuses it now (too long in the background, or its hours for today are used up)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    fun show() = Progress.turn?.let { getSystemService(NotificationManager::class.java).notify(ID, build(it)) } ?: Unit

    // Android 15: a service of this type may run 6 hours a day
    override fun onTimeout(startId: Int, fgsType: Int) = stopSelf()

    override fun onDestroy() {
        if (Progress.service === this) Progress.service = null
        super.onDestroy()
    }

    private fun build(turn: JSONObject): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Working", NotificationManager.IMPORTANCE_LOW))
        val key = turn.optString("key")
        val more = turn.optInt("more")
        val works = turn.optString("agent").ifEmpty { "Claude" } + " is working"
        val since = turn.optLong("since")
        val open = Intent(Intent.ACTION_VIEW, Uri.parse("relay://conversation/" + Uri.encode(key))).setPackage(packageName)
        val tap = PendingIntent.getActivity(this, key.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val stop = Intent(this, AnswerReceiver::class.java).setAction(AnswerReceiver.ANSWER).putExtra("key", key).putExtra("card", "").putExtra("action", "stop")
        val builder = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_relay)
            .setContentTitle(turn.optString("title").ifEmpty { works })
            .setContentText(turn.optString("step").ifEmpty { "Working" })
            .setSubText(if (more > 0) "+$more more" else null)
            .setContentIntent(tap)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(0, "Stop", PendingIntent.getBroadcast(this, (key + "stop").hashCode(), stop, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            // what it works on stays off the lock screen
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(NotificationCompat.Builder(this, CHANNEL).setSmallIcon(R.drawable.ic_stat_relay).setContentTitle(works).build())
            // Android 16 shows it in the status bar as a live update
            .addExtras(Bundle().apply { putBoolean(PROMOTED, true) })
        // Android counts the time itself; not known when it already ran when the phone came to it
        if (since > 0) builder.setWhen(since).setShowWhen(true).setUsesChronometer(true) else builder.setShowWhen(false)
        return builder.build()
    }
}
