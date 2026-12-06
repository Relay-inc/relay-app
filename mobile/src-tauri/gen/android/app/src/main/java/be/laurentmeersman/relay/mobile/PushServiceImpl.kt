package be.laurentmeersman.relay.mobile

// Where UnifiedPush delivers: the distributor (ntfy) wakes this service also when the app is closed. relay-server POSTs
// {"text", "key"} to the endpoint, and for a card that waits also "kind" ("tool", "question"), "card" and the
// "options" of a question; the notification is made here, in Relay's name, and a tap opens relay://conversation/<key>
// (src/application/mobile/phone.ts). Its buttons answer the card (AnswerReceiver.kt): Deny and Allow, an option or a Reply.
// With the Web Push keys the connector made (sent to the server with the endpoint) the push comes sealed, and the
// connector opens it here: then it also has the conversation's "title", the "question" and the answer ("said").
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
import androidx.core.app.RemoteInput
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

        /** The Web Push public key and auth secret (base64url) that came with the endpoint, absent without them. */
        fun keys(context: Context): Pair<String, String>? {
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val p256dh = prefs.getString("p256dh", null) ?: return null
            val auth = prefs.getString("auth", null) ?: return null
            return p256dh to auth
        }

        /** The conversation's notification (one per conversation, a newer one replaces the older); a tap opens it.
         *  `title` and `said`: what a sealed push told, the conversation's name and what Claude asked or answered; the
         *  lock screen shows only `text` then. */
        fun post(context: Context, key: String, text: String, autoCancel: Boolean = false, actions: List<NotificationCompat.Action> = emptyList(), title: String = "", said: String = "") {
            if (context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
            val manager = context.getSystemService(NotificationManager::class.java)
            manager.createNotificationChannel(NotificationChannel(CHANNEL, "Conversations", NotificationManager.IMPORTANCE_HIGH))
            val open = Intent(Intent.ACTION_VIEW, Uri.parse("relay://conversation/" + Uri.encode(key))).setPackage(context.packageName)
            val tap = PendingIntent.getActivity(context, key.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val builder = NotificationCompat.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_stat_relay)
                .setContentTitle(title.ifEmpty { "Relay" })
                .setContentText(said.ifEmpty { text })
                .setContentIntent(tap)
                .setAutoCancel(true)
            if (said.isNotEmpty()) {
                builder.setStyle(NotificationCompat.BigTextStyle().bigText(said))
                // what was said stays off the lock screen: there it is only "Claude finished on <machine>"
                builder.setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                builder.setPublicVersion(NotificationCompat.Builder(context, CHANNEL).setSmallIcon(R.drawable.ic_stat_relay)
                    .setContentTitle("Relay").setContentText(text).build())
            }
            actions.forEach { builder.addAction(it) }
            // an answer's outcome is a glance, not something to keep
            if (autoCancel) builder.setTimeoutAfter(5000)
            NotificationManagerCompat.from(context).notify(key, 0, builder.build())
        }

        // a button that answers the card: the receiver is explicit, so the reply's mutable intent cannot be hijacked
        private fun button(context: Context, key: String, card: String, label: String, action: String, text: String = "", reply: Boolean = false, unlock: Boolean = false): NotificationCompat.Action {
            val intent = Intent(context, AnswerReceiver::class.java).setAction(AnswerReceiver.ANSWER)
                .putExtra("key", key).putExtra("card", card).putExtra("action", action).putExtra("text", text)
            // its own request code per button: a PendingIntent that only differs in extras is the same one
            val code = (key + card + action + text).hashCode()
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (reply) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
            val builder = NotificationCompat.Action.Builder(0, label, PendingIntent.getBroadcast(context, code, intent, flags))
            if (reply) builder.addRemoteInput(RemoteInput.Builder(AnswerReceiver.REPLY).setLabel("Reply").build())
            // Allow lets Claude run something: on a locked phone it asks for the unlock first
            return builder.setAuthenticationRequired(unlock).build()
        }

        /** The buttons for the card a push names: Deny and Allow; for a question its options, else a Reply (3 at most). */
        fun actions(context: Context, key: String, kind: String, card: String, options: List<String>): List<NotificationCompat.Action> = when {
            card.isEmpty() -> emptyList()
            kind == "tool" -> listOf(
                button(context, key, card, "Deny", "deny"),
                button(context, key, card, "Allow", "allow", unlock = true),
            )
            kind == "question" && options.size in 2..3 -> options.map { button(context, key, card, it, "reply", text = it) }
            kind == "question" -> listOf(button(context, key, card, "Reply", "reply", reply = true))
            else -> emptyList()
        }

        private fun store(context: Context, url: String?, p256dh: String? = null, auth: String? = null) =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString("endpoint", url).putString("p256dh", p256dh).putString("auth", auth).apply()
    }

    // the app reads it at its next start and tells relay-server, with the keys to seal the pushes
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) =
        store(this, endpoint.url, endpoint.pubKeySet?.pubKey, endpoint.pubKeySet?.auth)

    override fun onUnregistered(instance: String) = store(this, null)

    override fun onRegistrationFailed(reason: FailedReason, instance: String) = store(this, null)

    override fun onMessage(message: PushMessage, instance: String) {
        val json = try { JSONObject(String(message.content)) } catch (e: Exception) { return }
        val text = json.optString("text")
        val key = json.optString("key")
        if (text.isEmpty() || key.isEmpty()) return
        val options = json.optJSONArray("options")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
        // a sealed push also says what was asked or answered; a plain one (a server without this phone's keys) does not
        val said = json.optString("question").ifEmpty { json.optString("said") }
        post(this, key, text, actions = actions(this, key, json.optString("kind"), json.optString("card"), options), title = json.optString("title"), said = said)
        // a card raised or a turn ended: the widgets count again
        Widgets.refresh(this)
    }
}
