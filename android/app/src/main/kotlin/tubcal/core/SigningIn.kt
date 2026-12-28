package tubcal.core

import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import tubcal.ui.Window

/**
 * A sign-in in the browser ends at an address on this phone (AniList, Outlook,
 * Lichess), so Tubcal has to be awake while the browser is in front. This holds it
 * for the three minutes Android allows such a thing.
 */
class SigningIn : Service() {
    override fun onBind(i: Intent?): IBinder? = null

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        val n = Notices.make(CHANNEL, i?.getStringExtra("words") ?: "Signing in", "Waiting for the browser. Come back here when it's done.", i?.getStringExtra("route") ?: Nav.TODAY).setOngoing(true).build()
        try {
            if (Build.VERSION.SDK_INT >= 34) startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE) else startForeground(ID, n)
        } catch (e: Exception) {
            Log.w("tubcal", "signing in", e)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int) = stopSelf()

    companion object {
        private const val CHANNEL = "signin"
        private const val ID = 71

        /** Opens `url` in the browser and waits until `there` is true. */
        suspend fun wait(who: String, url: String, route: String, there: suspend () -> Boolean): Boolean {
            Notices.channel(CHANNEL, "Signing in", NotificationManager.IMPORTANCE_LOW)
            val i = Intent(Core.app, SigningIn::class.java).putExtra("words", "Signing in to $who").putExtra("route", route)
            Core.app.startForegroundService(i)
            Window.web(url)
            try {
                val ok = withTimeoutOrNull(5.minutes) {
                    while (!runCatching { there() }.getOrDefault(false)) delay(1.seconds)
                    true
                } ?: false
                if (ok && !Core.shown) Notices.show("signed-in", Notices.make(CHANNEL, "$who is connected", "Press to go back to Tubcal.", route).build())
                if (ok) Core.scope.launch { snapshotFlow { Core.shown }.first { it }; Notices.gone("signed-in") }
                return ok
            } finally {
                Core.app.stopService(i)
            }
        }
    }
}
