// Reminders. Rust says what rings in the coming weeks (native/calendar/src/bells.rs);
// it's kept here, so that Android's alarm can show the notice with Tubcal closed and
// nothing else started. One alarm is set at a time, for the first of them. What was
// done with a reminder is told to Rust when it's there to hear it.
package tubcal.calendar

import android.app.AlarmManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.annotation.Keep
import androidx.core.app.NotificationCompat
import androidx.core.content.getSystemService
import java.io.File
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import tubcal.R
import tubcal.core.*
import tubcal.ui.Window

/** `at` it rings, `until` it's any use; `words` are read then: "10:00 – 11:00". */
@Serializable
internal data class Bell(
    val key: String, val mins: Long = 0, val at: Long = 0, val until: Long = 0, val title: String = "", val words: String = "", val place: String = "",
    val call: String = "", val task: Boolean = false,
) {
    val tag get() = "calendar.$key"
    val one get() = "$key $mins $at"
}

/** What was done with one: rang, done, tomorrow, or for how many minutes it's put off. */
@Serializable
private data class Done(val key: String, val mins: Long, val does: String)

@Serializable
private data class Book(
    val ahead: List<Bell> = emptyList(),
    /** Shown, and still any use: their buttons may be pressed. */
    val shown: List<Bell> = emptyList(),
    val done: List<Done> = emptyList(),
)

internal object Bells {
    private const val CHANNEL = "calendar"
    private val file get() = File(Core.folder("calendar"), "reminders.json")
    private var book: Book? = null
    private val alarms get() = Core.app.getSystemService<AlarmManager>()!!

    fun channel() = Notices.channel(CHANNEL, "Reminders", NotificationManager.IMPORTANCE_HIGH)

    private fun read(): Book = book ?: (runCatching { Loose.decodeFromString<Book>(file.readText()) }.getOrNull() ?: Book()).also { book = it }

    private fun write(b: Book) {
        book = b
        val new = File(file.path + ".new")
        new.writeText(Loose.encodeToString(Book.serializer(), b))
        new.renameTo(file)
    }

    /** All that's to ring, new from Rust. */
    @Synchronized
    fun take(all: JsonArray) {
        val b = read()
        val was = b.shown.map { it.one }.toSet()
        // Rust may not have heard yet that one is dealt with
        val dealt = b.done.map { it.key to it.mins }.toSet()
        val now = Fmt.now()
        write(b.copy(ahead = all.map { it.read<Bell>() }.filter { it.one !in was && (it.at > now || (it.key to it.mins) !in dealt) }))
        ring()
    }

    /** Shows what's due, and sets the alarm for what comes next. */
    @Synchronized
    fun ring() {
        channel()
        val now = Fmt.now()
        val b = read()
        val (due, ahead) = b.ahead.partition { it.at <= now }
        // one notice for a thing, however many reminders it has
        val new = due.filter { it.until > now }.groupBy { it.key }.map { (_, l) -> l.maxBy { it.at } }
        val shown = b.shown.filter { s -> s.until > now && new.none { it.key == s.key } } + new
        if (due.isNotEmpty() || shown.size != b.shown.size) write(Book(ahead, shown, b.done + due.map { Done(it.key, it.mins, "rang") }))
        new.forEach(::show)
        arm(ahead.minOfOrNull { it.at })
        if (due.isNotEmpty()) told()
    }

    private val rings get() = PendingIntent.getBroadcast(Core.app, 0, Intent(Core.app, Rings::class.java).setAction("tubcal.calendar.ring"), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    private fun arm(at: Long?) {
        if (at == null) return alarms.cancel(rings)
        val exact = android.os.Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms()
        if (exact) alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, rings)
        else alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, rings)
    }

    private fun show(b: Bell) {
        val words = listOf(b.words, b.place).filter { it.isNotBlank() }.joinToString("  ·  ")
        val n = Notices.make(CHANNEL, b.title, words, "calendar-to:${b.key}").setCategory(if (b.task) NotificationCompat.CATEGORY_REMINDER else NotificationCompat.CATEGORY_EVENT)
            .setPriority(NotificationCompat.PRIORITY_HIGH).setTimeoutAfter((b.until - Fmt.now()).coerceAtLeast(60) * 1000)
        val call = Window.webAddress(b.call)
        if (call != null) n.addAction(
            R.drawable.ic_video, "Join",
            PendingIntent.getActivity(Core.app, b.one.hashCode(), Intent(Intent.ACTION_VIEW, call).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE),
        )
        val id = "${b.mins}|${b.key}"
        if (b.task) n.addAction(R.drawable.ic_check, "Done", Notices.does("calendar", "done", id))
        n.addAction(R.drawable.ic_alarm_clock, "In 10 minutes", Notices.does("calendar", "10", id))
        if (b.task) n.addAction(R.drawable.ic_sunrise, "Tomorrow", Notices.does("calendar", "tomorrow", id))
        else if (call == null) n.addAction(R.drawable.ic_alarm_clock, "In an hour", Notices.does("calendar", "60", id))
        Notices.show(b.tag, n.build())
    }

    /** A button in a notice. It works without Rust: an hour later it rings again whether or not that's up by then. */
    @Synchronized
    fun pressed(what: String, arg: String) {
        val mins = arg.substringBefore('|').toLongOrNull() ?: return
        val key = arg.substringAfter('|')
        val b = read()
        val one = b.shown.find { it.key == key }
        val again = when (what) {
            "tomorrow" -> LocalDate.now().plusDays(1).atTime(LocalTime.of(9, 0)).atZone(ZoneId.systemDefault()).toEpochSecond()
            else -> what.toLongOrNull()?.let { Fmt.now() + it * 60 }
        }
        val later = if (one != null && again != null) listOf(one.copy(at = again, until = maxOf(one.until, again + 900))) else emptyList()
        write(Book(b.ahead + later, b.shown.filter { it.key != key }, b.done + Done(key, mins, what)))
        Notices.gone("calendar.$key")
        arm((b.ahead + later).minOfOrNull { it.at })
    }

    private fun told() = Core.scope.launch {
        withTimeoutOrNull(9_000) { Calendar.ready() } ?: return@launch
        tell()
    }

    /** What was done with them goes to Rust, in its order. */
    suspend fun tell() {
        while (true) {
            val d = synchronized(this) { read().done.firstOrNull() } ?: return
            runCatching { Lib.ask("heard", "key" to d.key, "mins" to d.mins, "does" to d.does) }.onFailure { Log.w("tubcal", "a reminder", it) }
            synchronized(this) { read().let { b -> write(b.copy(done = b.done.drop(1))) } }
        }
    }

    @Synchronized
    fun forget() {
        read().shown.forEach { Notices.gone(it.tag) }
        arm(null)
        book = Book()
        file.delete()
    }
}

/** The alarm; and the phone started, a new version went in, or the clock isn't what it was: its alarms are set again. */
@Keep
class Rings : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val until = goAsync()
        Core.scope.launch {
            try {
                io { Bells.ring() }
                if (i.action != "tubcal.calendar.ring") withTimeoutOrNull(9_000) {
                    Calendar.ready()
                    Lib.ask("minute", "zone" to ZoneId.systemDefault().id)
                    Lib.ask("bells")
                }
            } catch (e: Exception) {
                Log.w("tubcal", "reminders", e)
            } finally {
                until.finish()
            }
        }
    }
}
