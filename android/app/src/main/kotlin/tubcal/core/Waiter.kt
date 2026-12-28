package tubcal.core

import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Keeps Tubcal awake with the window closed, for the rooms that want to hear of
 * something straight away (mail, messages, a friend who sits down at your board):
 * their own connection stays open, and nothing goes through Google. Android asks for
 * a notice that says so, which stays at the bottom. Only while a room asks for it.
 */
class Waiter : Service() {
    override fun onBind(i: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        here = this
    }

    override fun onDestroy() {
        here = null
        super.onDestroy()
    }

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        say()
        // Android ended Tubcal and has brought it back: the rooms are only just waking,
        // and from the background none of them could start this anew
        if (who.isEmpty()) Core.scope.launch {
            if (i == null) delay(30_000)
            if (who.isEmpty()) stopSelf()
        }
        return START_STICKY
    }

    private fun say() = try {
        val n = notice()
        if (Build.VERSION.SDK_INT >= 34) startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(ID, n)
    } catch (e: Exception) {
        Log.w("tubcal", "waiting", e)
        stopSelf()
    }

    companion object {
        private const val CHANNEL = "waiter"
        private const val ID = 72
        private val who = sortedMapOf<String, String>()
        private var here: Waiter? = null

        private fun notice() = Notices.make(CHANNEL, "Waiting for ${who.values.joinToString(" and ").ifEmpty { "news" }}", "Hold this to put it away: Tubcal goes on waiting.", who.keys.firstOrNull() ?: Nav.TODAY)
            .setOngoing(true).setShowWhen(false).setSilent(true).build()

        /** A room waits for something ("new mail"), or doesn't any more. */
        fun want(room: String, what: String, on: Boolean) = Core.ui {
            Notices.channel(CHANNEL, "Waiting in the background", NotificationManager.IMPORTANCE_MIN)
            val had = who.toMap()
            if (on) who[room] = what else who.remove(room)
            if (who == had) return@ui
            val running = here
            // one that's only just been asked for stops itself, once it has shown Android its notice
            if (who.isEmpty()) running?.stopSelf()
            else if (running != null) running.say()
            // from the background Android may say no: the next time the window opens will do
            else runCatching { Core.app.startForegroundService(Intent(Core.app, Waiter::class.java)) }.onFailure {
                Log.w("tubcal", "waiting", it)
                who.remove(room)
            }
        }
    }
}
