package be.laurentmeersman.relay.mobile

// Where UnifiedPush delivers: the distributor (ntfy) wakes this service also when the app is closed. relay-server POSTs
// {"text", "key"} to the endpoint, and for a card that waits also "kind" ("tool", "question"), "card" and the
// "options" of a question; the notification is made here, in Relay's name, and a tap opens relay://conversation/<key>
// (src/application/mobile/phone.ts). Its buttons answer the card (AnswerReceiver.kt): Deny and Allow, an option or a Reply.
// With the Web Push keys the connector made (sent to the server with the endpoint) the push comes sealed, and the
// connector opens it here: then it also has the conversation's "title", the "question" and the answer ("said").
// A conversation is a chat (MessagingStyle, its agent the sender: "agent", Claude without) with Reply and Mark-as-read actions, which is what
// Android Auto reads out: Gemini announces it, reads it and sends a spoken reply (res/xml/automotive_app_desc.xml).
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
import androidx.core.app.Person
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
         *  `title` and `said`: what a sealed push told, the conversation's name and what its agent (`agent`) asked or answered; the
         *  lock screen shows only `text` then. */
        fun post(context: Context, key: String, text: String, autoCancel: Boolean = false, actions: List<NotificationCompat.Action> = emptyList(), title: String = "", said: String = "", chat: Boolean = false, agent: String = "Claude", invisible: List<NotificationCompat.Action> = emptyList()) {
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
            // for the car: a Reply where the buttons are options, and Mark as read (Android Auto wants both)
            invisible.forEach { builder.addInvisibleAction(it) }
            if (chat) builder.setStyle(chatOf(context, key, title, said.ifEmpty { text }, agent))
            // an answer's outcome is a glance, not something to keep
            if (autoCancel) builder.setTimeoutAfter(5000)
            NotificationManagerCompat.from(context).notify(key, 0, builder.build())
        }

        private const val HISTORY = 8

        // the conversation as a chat: the messages its notification already shows, then this one (the last few kept),
        // so the car reads what came before too
        private fun chatOf(context: Context, key: String, title: String, message: String, agent: String): NotificationCompat.MessagingStyle {
            val shown = context.getSystemService(NotificationManager::class.java).activeNotifications
                .firstOrNull { it.tag == key && it.id == 0 }?.notification
            val style = shown?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it) }
                ?: NotificationCompat.MessagingStyle(Person.Builder().setName("You").setKey("me").build())
            style.setConversationTitle(title.ifEmpty { "Relay" }).setGroupConversation(false)
            style.addMessage(message, System.currentTimeMillis(), Person.Builder().setName(agent).setKey(agent.lowercase()).build())
            while (style.messages.size > HISTORY) style.messages.removeAt(0)
            return style
        }

        /** What the car needs beside the visible buttons: Mark as read always, and a Reply for a question whose
         *  buttons are its options (a question without them has its Reply among the buttons already). */
        fun carActions(context: Context, key: String, kind: String, card: String, options: List<String>): List<NotificationCompat.Action> {
            val read = Intent(context, AnswerReceiver::class.java).setAction(AnswerReceiver.ANSWER)
                .putExtra("key", key).putExtra("card", card).putExtra("action", "read")
            val markRead = NotificationCompat.Action.Builder(0, "Mark as read",
                PendingIntent.getBroadcast(context, (key + "read").hashCode(), read, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
                .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ).setShowsUserInterface(false).build()
            val reply = if (card.isNotEmpty() && kind == "question" && options.size in 2..3 && !Lock.all(context))
                listOf(button(context, key, card, "Reply", "reply", reply = true)) else emptyList()
            return reply + markRead
        }

        // a button that answers the card: the receiver is explicit, so the reply's mutable intent cannot be hijacked
        private fun button(context: Context, key: String, card: String, label: String, action: String, text: String = "", reply: Boolean = false, unlock: Boolean = false): NotificationCompat.Action {
            val intent = Intent(context, AnswerReceiver::class.java).setAction(AnswerReceiver.ANSWER)
                .putExtra("key", key).putExtra("card", card).putExtra("action", action).putExtra("text", text)
            // its own request code per button: a PendingIntent that only differs in extras is the same one
            val code = (key + card + action + text).hashCode()
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (reply) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
            val builder = NotificationCompat.Action.Builder(0, label, PendingIntent.getBroadcast(context, code, intent, flags))
            // a reply is the chat's Reply: the car dictates into it, no screen opens
            if (reply) builder.addRemoteInput(RemoteInput.Builder(AnswerReceiver.REPLY).setLabel("Reply").build())
                .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY).setShowsUserInterface(false)
            // Allow lets the agent run something: on a locked phone it asks for the unlock first
            return builder.setAuthenticationRequired(unlock).build()
        }

        /** The buttons for the card a push names: Deny and Allow; for a question its options, else a Reply (3 at most).
         *  A finished turn (no card) has a Reply that sends a new message: in the car, the spoken answer. */
        fun actions(context: Context, key: String, kind: String, card: String, options: List<String>): List<NotificationCompat.Action> = when {
            // the whole app locked: no words for the agent from a notification (AnswerReceiver refuses them too)
            Lock.all(context) && kind != "tool" -> emptyList()
            card.isEmpty() -> listOf(button(context, key, "", "Reply", "message", reply = true))
            // with Relay's lock on, only the app allows (LockPlugin.kt)
            kind == "tool" -> listOfNotNull(
                button(context, key, card, "Deny", "deny"),
                button(context, key, card, "Allow", "allow", unlock = true).takeUnless { Lock.on(context) },
            )
            kind == "question" && options.size in 2..3 -> options.map { button(context, key, card, it, "reply", text = it) }
            kind == "question" -> listOf(button(context, key, card, "Reply", "reply", reply = true))
            else -> emptyList()
        }

        /** The notification a push's body describes (agent_core::notice); one without a text or a conversation is none. */
        fun tell(context: Context, json: JSONObject) {
            val text = json.optString("text")
            val key = json.optString("key")
            if (text.isEmpty() || key.isEmpty()) return
            val options = json.optJSONArray("options")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
            // a sealed push also says what was asked or answered; a plain one (a server without this phone's keys) does not
            val said = json.optString("question").ifEmpty { json.optString("said") }
            val (kind, card) = json.optString("kind") to json.optString("card")
            post(context, key, text, actions = actions(context, key, kind, card, options), title = json.optString("title"), said = said,
                chat = true, agent = json.optString("agent").ifEmpty { "Claude" }, invisible = carActions(context, key, kind, card, options))
            // a card raised or a turn ended: the widgets count again
            Widgets.refresh(context)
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
        tell(this, try { JSONObject(String(message.content)) } catch (e: Exception) { return })
    }
}
