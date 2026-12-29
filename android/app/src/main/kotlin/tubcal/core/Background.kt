package tubcal.core

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import tubcal.MainActivity
import tubcal.R

/** What Tubcal does while it's closed: a look in the rooms now and then, and at new versions. */
object Background {
    fun arrange() {
        val w = WorkManager.getInstance(Core.app)
        val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
        if (Prefs.background && Modules.rooms.isNotEmpty()) {
            w.enqueueUniquePeriodicWork("rooms", ExistingPeriodicWorkPolicy.KEEP, PeriodicWorkRequestBuilder<Rooms>(15, TimeUnit.MINUTES).setConstraints(online).build())
        } else w.cancelUniqueWork("rooms")
        if (Prefs.updates) {
            w.enqueueUniquePeriodicWork("version", ExistingPeriodicWorkPolicy.KEEP, PeriodicWorkRequestBuilder<Version>(6, TimeUnit.HOURS).setConstraints(online).build())
        } else w.cancelUniqueWork("version")
    }

    /** One look in a room at a time of its own: a mail that waits to go. Again with another time moves it. */
    fun once(room: String, at: Long?) {
        val w = WorkManager.getInstance(Core.app)
        if (at == null) return w.cancelUniqueWork("once.$room").let {}
        val r = OneTimeWorkRequestBuilder<Once>().setInputData(workDataOf("room" to room)).setInitialDelay((at - Fmt.now()).coerceAtLeast(0), TimeUnit.SECONDS)
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).build()
        w.enqueueUniqueWork("once.$room", ExistingWorkPolicy.REPLACE, r)
    }

    class Once(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        override suspend fun doWork(): Result {
            // with the window open the room does it itself
            val m = Modules.all.find { it.id == inputData.getString("room") }.takeIf { !Core.shown } ?: return Result.success()
            withTimeoutOrNull(120_000) { runCatching { m.check() }.onFailure { Log.w("tubcal", "${m.id}: check", it) } }
            return Result.success()
        }
    }

    class Rooms(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        override suspend fun doWork(): Result {
            if (Core.shown) return Result.success()
            for (m in Modules.all) withTimeoutOrNull(60_000) { runCatching { m.check() }.onFailure { Log.w("tubcal", "${m.id}: check", it) } }
            return Result.success()
        }
    }

    class Version(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        override suspend fun doWork(): Result {
            val there = runCatching { Releases.look() }.onFailure { Log.w("tubcal", "looking for a new version", it) }.getOrDefault(false)
            if (there && Releases.quiet()) runCatching { Releases.put(quietly = true) }.onFailure { Log.w("tubcal", "the new version", it) }
            return Result.success()
        }
    }
}

/** A button in a notice was pressed. */
class Pressed : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val m = Modules.find(i.getStringExtra("room") ?: return) ?: return
        val words = RemoteInput.getResultsFromIntent(i)?.getCharSequence(WORDS)?.toString() ?: ""
        val until = goAsync()
        Core.scope.launch {
            try {
                withTimeoutOrNull(9_000) { io { m.noticed(i.getStringExtra("what") ?: "", i.getStringExtra("arg") ?: "", words) } }
            } catch (e: Exception) {
                Log.w("tubcal", "a notice's button", e)
            } finally {
                until.finish()
            }
        }
    }

    companion object {
        const val WORDS = "words"
    }
}

/** The phone has started. That alone starts the rooms, and one that waits for something says so (`Waiter`). */
class Booted : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        if (i.action != Intent.ACTION_BOOT_COMPLETED) return
        val until = goAsync()
        Core.scope.launch {
            delay(6_000)
            until.finish()
        }
    }
}

/** Notices, a channel for each room. A press opens a route. */
object Notices {
    private val manager get() = NotificationManagerCompat.from(Core.app)
    val allowed: Boolean
        get() = manager.areNotificationsEnabled() && (android.os.Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(Core.app, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)

    fun channel(id: String, name: String, importance: Int = NotificationManager.IMPORTANCE_DEFAULT) =
        manager.createNotificationChannel(NotificationChannel(id, name, importance))

    fun open(route: String): PendingIntent = PendingIntent.getActivity(
        Core.app, route.hashCode(),
        Intent(Core.app, MainActivity::class.java).setAction("tubcal.open").putExtra("route", route).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    fun make(channel: String, title: String, words: String, route: String): NotificationCompat.Builder =
        NotificationCompat.Builder(Core.app, channel).setSmallIcon(R.drawable.mark).setContentTitle(title).setContentText(words)
            .setStyle(NotificationCompat.BigTextStyle().bigText(words)).setAutoCancel(true).setContentIntent(open(route))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)

    fun show(tag: String, n: Notification) {
        if (allowed) @Suppress("MissingPermission") manager.notify(tag, 1, n)
    }

    fun gone(tag: String) = manager.cancel(tag, 1)

    /** What a button in a notice asks a room to do, without opening the window. With `words`, Android adds what's typed there. */
    fun does(room: String, what: String, arg: String, words: Boolean = false): PendingIntent = PendingIntent.getBroadcast(
        Core.app, "$room $what $arg".hashCode(),
        Intent(Core.app, Pressed::class.java).setAction("tubcal.$room.$what.${arg.hashCode()}").putExtra("room", room).putExtra("what", what).putExtra("arg", arg),
        PendingIntent.FLAG_UPDATE_CURRENT or if (words && android.os.Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else if (words) 0 else PendingIntent.FLAG_IMMUTABLE,
    )
}
