package be.laurentmeersman.relay.mobile

// Recording a meeting (mobile/src-tauri/src/record.rs): MediaRecorder writes AAC in ADTS frames (chunks join by bytes, and
// one cut by a crash still plays), mono at 16 kHz and 32 kbps, which is plenty for speech. Every CHUNK_MS the file is
// closed and the next one starts, so a long meeting never makes one big file and a crash loses one chunk at most; the gap
// between two is the time MediaRecorder takes to reopen (not measured). The service is only what makes Android keep recording with the screen off: it holds the
// notification, `Recorder` does the recording.
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.MediaRecorder
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

object Recorder {
    private const val CHUNK_MS = 5 * 60 * 1000L
    private val handler = Handler(Looper.getMainLooper())
    private var recorder: MediaRecorder? = null
    private var dir: File? = null
    private var chunk = 0
    @Volatile var id = ""
    @Volatile var started = 0L
    @Volatile var recording = false

    fun root(context: Context) = File(context.filesDir, "recordings")

    @Synchronized fun begin(context: Context) {
        id = SimpleDateFormat("yyyyMMddHHmmss", Locale.US).format(Date())
        dir = File(root(context), id).also { it.mkdirs() }
        chunk = 0
        started = System.currentTimeMillis()
        open(context)
        recording = true
        handler.postDelayed(rotate(context), CHUNK_MS)
    }

    @Synchronized fun end() {
        recording = false
        handler.removeCallbacksAndMessages(null)
        close()
    }

    /** The loudness of the last moments, 0 to 1 (on a log scale: speech sits around 0.5). */
    @Synchronized fun level(): Double {
        val amp = try { recorder?.maxAmplitude ?: 0 } catch (e: Exception) { 0 }
        return if (amp <= 0) 0.0 else Math.max(0.0, Math.min(1.0, 1 + Math.log10(amp / 32767.0) / 3))
    }

    private fun rotate(context: Context): Runnable = Runnable {
        synchronized(this) {
            if (!recording) return@Runnable
            close()
            chunk++
            // no room left, say: what was recorded is safe, the rest is not coming, and the user must know
            try { open(context) } catch (e: Exception) {
                end()
                context.stopService(Intent(context, RecorderService::class.java))
                RecorderService.stopped(context)
                return@Runnable
            }
        }
        handler.postDelayed(rotate(context), CHUNK_MS)
    }

    private fun open(context: Context) {
        val part = File(dir, "chunk-%03d.part".format(chunk))
        val r = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(context) else @Suppress("DEPRECATION") MediaRecorder()
        r.setAudioSource(MediaRecorder.AudioSource.MIC)
        r.setOutputFormat(MediaRecorder.OutputFormat.AAC_ADTS)
        r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
        r.setAudioChannels(1)
        r.setAudioSamplingRate(16000)
        r.setAudioEncodingBitRate(32000)
        r.setOutputFile(part.absolutePath)
        try { r.prepare(); r.start() } catch (e: Exception) { r.release(); part.delete(); throw e }
        recorder = r
    }

    // the open chunk is closed and named for what it is; a chunk that never got audio (stop right after start) is dropped
    private fun close() {
        val r = recorder ?: return
        recorder = null
        val part = File(dir, "chunk-%03d.part".format(chunk))
        try { r.stop() } catch (e: RuntimeException) { part.delete() }
        r.release()
        if (part.exists()) part.renameTo(File(dir, "chunk-%03d.aac".format(chunk)))
    }
}

class RecorderService : Service() {
    companion object {
        /** The recording ended by itself: a notification of its own, the service's goes with it. */
        fun stopped(context: Context) = context.getSystemService(NotificationManager::class.java).notify(2, Notification.Builder(context, "recording")
            .setSmallIcon(R.drawable.ic_stat_relay)
            .setContentTitle("Recording stopped")
            .setContentText("Relay could not write more: is the storage full? What was recorded is kept.")
            .setAutoCancel(true)
            .build())
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel("recording", "Recording", NotificationManager.IMPORTANCE_LOW))
        val open = packageManager.getLaunchIntentForPackage(packageName)
        val tap = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = Notification.Builder(this, "recording")
            .setSmallIcon(R.drawable.ic_stat_relay)
            .setContentTitle("Recording a meeting")
            .setContentText("Relay is recording with the microphone")
            .setContentIntent(tap)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 29) startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        else startForeground(1, notification)
        return START_NOT_STICKY
    }
}
