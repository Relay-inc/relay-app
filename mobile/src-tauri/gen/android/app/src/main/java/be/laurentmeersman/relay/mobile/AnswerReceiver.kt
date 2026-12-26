package be.laurentmeersman.relay.mobile

// The buttons of a notification (PushServiceImpl): Deny, Allow, an option, or Reply answer the card without opening the
// app; Stop under a running one (ProgressPlugin) stops it; Reply under a finished turn sends a new message to the conversation (the car's spoken answer). The answer is made in Rust (mobile/src-tauri/src/headless.rs): this opens the sealed secrets with the Keystore and
// calls it, the same mTLS connection and answer line as the app's own `answer`, with no webview. The notification then
// says what happened.
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import java.io.File

object Answer {
    init { System.loadLibrary("relay_mobile_lib") }

    // JNI (headless.rs): "ok", "gone" (the card is not open any more) or "error: why"
    external fun run(dataDir: String, secrets: String, key: String, card: String, action: String, text: String): String

    /** The app's data folder (where Tauri keeps server.json and secrets.bin, app_data_dir) and the secrets opened with the Keystore; throws when not paired. */
    fun secrets(context: Context): Pair<File, String> {
        val dir = context.dataDir
        val base = listOf(dir, File(dir, "files")).firstOrNull { File(it, "secrets.bin").exists() } ?: throw IllegalStateException("not paired")
        return base to String(Sealed.open(File(base, "secrets.bin").readBytes()))
    }

    fun of(context: Context, key: String, card: String, action: String, text: String): String = try {
        val (base, secrets) = secrets(context)
        run(base.path, secrets, key, card, action, text)
    } catch (e: Throwable) {
        "error: ${e.message}"
    }
}

class AnswerReceiver : BroadcastReceiver() {
    companion object {
        const val ANSWER = "be.laurentmeersman.relay.mobile.ANSWER"
        const val REPLY = "reply"
    }

    override fun onReceive(context: Context, intent: Intent) {
        val key = intent.getStringExtra("key") ?: return
        val card = intent.getStringExtra("card") ?: return
        val action = intent.getStringExtra("action") ?: return
        // Mark as read (the car, or a wearable): the conversation's notification goes, nothing is answered
        if (action == "read") { NotificationManagerCompat.from(context).cancel(key, 0); return }
        // a notification from before the lock was turned on still has its Allow
        if (action == "allow" && Lock.on(context)) { PushServiceImpl.post(context, key, "Open Relay to allow this"); return }
        // the whole app locked: what the agent is told comes from the app too (Deny and Stop only hold it back)
        if (action in listOf("reply", "message") && Lock.all(context)) { PushServiceImpl.post(context, key, "Open Relay to answer this"); return }
        // a typed reply, else the label of the option that was tapped
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REPLY)?.toString() ?: intent.getStringExtra("text") ?: ""
        val pending = goAsync()
        Thread {
            try {
                val done = Answer.of(context, key, card, action, text)
                val manager = NotificationManagerCompat.from(context)
                // the words stay on it, to say again; off the lock screen, like all that is said
                fun failed(why: String, actions: List<NotificationCompat.Action> = emptyList()) =
                    PushServiceImpl.post(context, key, why, actions = actions, said = if (text.isEmpty()) "" else "$why\n$text")
                when {
                    // a message to a conversation that no longer runs: the app starts it again, a notification never does
                    done == "gone" && action == "message" -> failed("Not sent: open Relay to continue this conversation")
                    // the progress notification goes by itself, with the turn
                    action == "stop" && done == "ok" -> {}
                    action == "stop" && done == "gone" -> PushServiceImpl.post(context, key, "Nothing to stop: it does not run any more", autoCancel = true)
                    action == "stop" -> PushServiceImpl.post(context, key, "Could not stop: " + done.removePrefix("error: "))
                    // answered elsewhere or ended: nothing left to answer
                    done == "gone" -> manager.cancel(key, 0)
                    done == "ok" -> PushServiceImpl.post(context, key, when (action) { "allow" -> "Allowed"; "deny" -> "Denied"; "message" -> "Sent"; else -> "Answered" }, autoCancel = true)
                    // with the buttons it had, or its Reply
                    else -> failed("Could not answer: " + done.removePrefix("error: "),
                        PushServiceImpl.actions(context, key, if (action == "reply") "question" else "tool", card, emptyList()))
                }
            } finally {
                // the card is answered or gone: the widgets count again
                Widgets.refresh(context) { pending.finish() }
            }
        }.start()
    }
}
