package be.laurentmeersman.relay.mobile

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

// Android 17 (API 37) blocks connections to the local network without ACCESS_LOCAL_NETWORK, a runtime permission:
// the relay-server is on the LAN, so without it every connection times out. Asked at start, it is all the app does.
private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"

private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Android 13+: notifications from relay-server (UnifiedPush) need a runtime permission too
    val missing = listOfNotNull(
      LOCAL_NETWORK.takeIf { Build.VERSION.SDK_INT >= 37 },
      POST_NOTIFICATIONS.takeIf { Build.VERSION.SDK_INT >= 33 },
    ).filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
    if (missing.isNotEmpty()) requestPermissions(missing.toTypedArray(), 1)
    // a share that started the app (a recreated activity has the same intent: already taken)
    if (savedInstanceState == null) ShareIntake.take(this, intent)
  }

  // a share while the app runs (launchMode singleTask)
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    ShareIntake.take(this, intent)
  }
}
