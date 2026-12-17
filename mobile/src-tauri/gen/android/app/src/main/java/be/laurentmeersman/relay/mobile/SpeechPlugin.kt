package be.laurentmeersman.relay.mobile

// Voice in the phone's composer (mobile/src-tauri/src/speech.rs): Android's own SpeechRecognizer, on the device where
// the phone has an offline model. It keeps listening across pauses (Android stops after a silence, this starts it
// again) until stop or cancel; `state` gives what was heard so far, the composer polls it. Voice mode (beta) also has
// it read answers out loud with the phone's own TextToSpeech: `speak`, `hush`, and `speaking` in `state`; and while
// it runs, `buttons` holds a media session so earbud taps and a Bluetooth remote reach Relay (`presses` in `state`).
import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.view.KeyEvent
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class ButtonsArgs {
    var on: Boolean = false
}

@InvokeArg
class SpeakArgs {
    var text: String = ""
}

@TauriPlugin
class SpeechPlugin(private val activity: Activity) : Plugin(activity) {
    private var recognizer: SpeechRecognizer? = null
    private var heard = ""       // the finished phrases
    private var partial = ""     // the phrase being said
    private var error = ""
    private var listening = false
    private var wanted = false   // the user has not stopped: a pause starts it again
    private var tts: TextToSpeech? = null
    private var speaking = false
    private var session: MediaSession? = null
    private val presses = mutableListOf<String>() // since the last `state`: "play" (one tap), "next", "previous"

    /** Start listening; rejects "permission" (after asking for the microphone) or "unavailable". */
    @Command
    fun start(invoke: Invoke) {
        if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 2)
            invoke.reject("permission")
            return
        }
        if (!SpeechRecognizer.isRecognitionAvailable(activity)) {
            invoke.reject("unavailable")
            return
        }
        activity.runOnUiThread {
            synchronized(this) { heard = ""; partial = ""; error = ""; wanted = true }
            listen()
            invoke.resolve()
        }
    }

    /** Stop and keep what was heard: the last phrase arrives a moment later, `state` says when (listening false). */
    @Command
    fun stop(invoke: Invoke) {
        activity.runOnUiThread {
            synchronized(this) { wanted = false }
            recognizer?.stopListening()
            invoke.resolve()
        }
    }

    /** Stop and drop what was heard. */
    @Command
    fun cancel(invoke: Invoke) {
        activity.runOnUiThread {
            synchronized(this) { wanted = false; heard = ""; partial = ""; listening = false }
            recognizer?.destroy()
            recognizer = null
            invoke.resolve()
        }
    }

    /** What was heard so far, whether it still listens, and the error that ended it ("" when none). */
    @Command
    fun state(invoke: Invoke) {
        val ret = JSObject()
        synchronized(this) {
            ret.put("text", listOf(heard, partial).filter { it.isNotBlank() }.joinToString(" "))
            ret.put("listening", listening)
            ret.put("error", error)
            ret.put("speaking", speaking)
            ret.put("presses", org.json.JSONArray(presses.toList()))
            presses.clear()
        }
        invoke.resolve(ret)
    }

    /** Read the text out loud in the phone's language; rejects "unavailable" when the phone has no voice. */
    @Command
    fun speak(invoke: Invoke) {
        val text = invoke.parseArgs(SpeakArgs::class.java).text
        synchronized(this) { speaking = true }
        val say = { engine: TextToSpeech -> engine.speak(text, TextToSpeech.QUEUE_FLUSH, null, "relay") }
        val ready = tts
        if (ready != null) {
            say(ready)
            invoke.resolve()
            return
        }
        // the engine starts asynchronously: the first answer is said once it is up
        lateinit var engine: TextToSpeech
        engine = TextToSpeech(activity) { status ->
            if (status != TextToSpeech.SUCCESS) {
                synchronized(this) { speaking = false }
                invoke.reject("unavailable")
                return@TextToSpeech
            }
            engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                override fun onStart(id: String?) {}
                override fun onDone(id: String?) { synchronized(this@SpeechPlugin) { speaking = false } }
                @Deprecated("the older callback, still called by some engines")
                override fun onError(id: String?) { synchronized(this@SpeechPlugin) { speaking = false } }
                override fun onStop(id: String?, interrupted: Boolean) { synchronized(this@SpeechPlugin) { speaking = false } }
            })
            tts = engine
            say(engine)
            invoke.resolve()
        }
    }

    /** Hold (on) or let go of a media session, so the earbuds' and a remote's buttons come to Relay while voice mode
     *  runs. Android sends them to the session that last played: voice mode's answers make that Relay. */
    @Command
    fun buttons(invoke: Invoke) {
        val on = invoke.parseArgs(ButtonsArgs::class.java).on
        activity.runOnUiThread {
            if (!on) {
                session?.release()
                session = null
                synchronized(this) { presses.clear() }
            } else if (session == null) {
                session = MediaSession(activity, "relay-voice").apply {
                    setCallback(object : MediaSession.Callback() {
                        override fun onMediaButtonEvent(intent: Intent): Boolean {
                            @Suppress("DEPRECATION")
                            val key = intent.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT) ?: return false
                            if (key.action != KeyEvent.ACTION_DOWN || key.repeatCount > 0) return true
                            val press = when (key.keyCode) {
                                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
                                KeyEvent.KEYCODE_HEADSETHOOK -> "play"
                                KeyEvent.KEYCODE_MEDIA_NEXT -> "next"
                                KeyEvent.KEYCODE_MEDIA_PREVIOUS -> "previous"
                                else -> return false
                            }
                            synchronized(this@SpeechPlugin) { presses.add(press) }
                            return true
                        }
                    })
                    setPlaybackState(PlaybackState.Builder()
                        .setActions(PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS)
                        .setState(PlaybackState.STATE_PLAYING, 0, 1f)
                        .build())
                    isActive = true
                }
            }
            invoke.resolve()
        }
    }

    /** Stop reading out loud. */
    @Command
    fun hush(invoke: Invoke) {
        tts?.stop()
        synchronized(this) { speaking = false }
        invoke.resolve()
    }

    // on the main thread, as SpeechRecognizer wants
    private fun listen() {
        val r = recognizer ?: SpeechRecognizer.createSpeechRecognizer(activity).also { recognizer = it; it.setRecognitionListener(listener) }
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        synchronized(this) { listening = true }
        r.startListening(intent)
    }

    private fun first(results: Bundle?) = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()

    private val listener = object : RecognitionListener {
        override fun onPartialResults(results: Bundle?) { synchronized(this@SpeechPlugin) { partial = first(results) } }
        override fun onResults(results: Bundle?) {
            val again = synchronized(this@SpeechPlugin) {
                heard = listOf(heard, first(results)).filter { it.isNotBlank() }.joinToString(" ")
                partial = ""
                listening = wanted
                wanted
            }
            if (again) listen()
        }
        override fun onError(code: Int) {
            // a pause with nothing said ends a round, not the dictation
            val quiet = code == SpeechRecognizer.ERROR_NO_MATCH || code == SpeechRecognizer.ERROR_SPEECH_TIMEOUT
            val again = synchronized(this@SpeechPlugin) {
                if (partial.isNotBlank()) { heard = listOf(heard, partial).filter { it.isNotBlank() }.joinToString(" "); partial = "" }
                val again = wanted && quiet
                // after stop Android may still report a client error: not one the user should see
                if (wanted && !quiet) error = "error $code"
                listening = again
                again
            }
            if (again) listen()
        }
        override fun onReadyForSpeech(params: Bundle?) {}
        override fun onBeginningOfSpeech() {}
        override fun onRmsChanged(rmsdB: Float) {}
        override fun onBufferReceived(buffer: ByteArray?) {}
        override fun onEndOfSpeech() {}
        override fun onEvent(eventType: Int, params: Bundle?) {}
    }
}
