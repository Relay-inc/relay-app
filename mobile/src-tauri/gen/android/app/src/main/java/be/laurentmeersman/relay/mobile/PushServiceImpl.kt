package be.laurentmeersman.relay.mobile

// Where UnifiedPush delivers: the distributor (ntfy) wakes this service also when the app is closed. relay-server POSTs
// {"text", "key"} to the endpoint; the notification is made here, in Relay's name, and a tap opens
// relay://conversation/<key> (src/application/mobile/phone.ts).
import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

class PushServiceImpl : PushService() {
    companion object {
        private const val PREFS = "relay-push"
        private const val CHANNEL = "conversations"

        fun endpoint(context: Context): String? =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("endpoint", null)

        private fun store(context: Context, url: String?) =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("endpoint", url).apply()
    }

    // the app reads it at its next start and tells relay-server
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) = store(this, endpoint.url)

    override fun onUnregistered(instance: String) = store(this, null)

    override fun onRegistrationFailed(reason: FailedReason, instance: String) = store(this, null)

    override fun onMessage(message: PushMessage, instance: String) {
        val json = try { JSONObject(String(message.content)) } catch (e: Exception) { return }
        val text = json.optString("text")
        val key = json.optString("key")
        if (text.isEmpty() || key.isEmpty()) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Conversations", NotificationManager.IMPORTANCE_HIGH))
        val open = Intent(Intent.ACTION_VIEW, Uri.parse("relay://conversation/" + Uri.encode(key))).setPackage(packageName)
        val tap = PendingIntent.getActivity(this, key.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_relay)
            .setContentTitle("Relay")
            .setContentText(text)
            .setContentIntent(tap)
            .setAutoCancel(true)
            .build()
        // one per conversation: a newer push replaces the older
        NotificationManagerCompat.from(this).notify(key, 0, notification)
    }
}
