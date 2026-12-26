package be.laurentmeersman.relay.mobile

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.window.OnBackInvokedDispatcher
import androidx.activity.enableEdgeToEdge
import androidx.annotation.RequiresApi

// Android 17 (API 37) blocks connections to the local network without ACCESS_LOCAL_NETWORK, a runtime permission:
// the relay-server is on the LAN, so without it every connection times out. Asked at start, it is all the app does.
private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"

private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"

class MainActivity : TauriActivity() {
  @get:RequiresApi(33)
  private val backGate by lazy { BackGate(super.getOnBackInvokedDispatcher()) }

  // every back callback of the app registers through this (BackPlugin.kt)
  @RequiresApi(33)
  override fun getOnBackInvokedDispatcher(): OnBackInvokedDispatcher = backGate

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    OwnLinks.check(this, intent)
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
    OwnLinks.check(this, intent)
    super.onNewIntent(intent)
    ShareIntake.take(this, intent)
  }
}
