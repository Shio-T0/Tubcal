// Which page of the calendar you're on, and the pages themselves. A view has a row of
// them, counted from one day; Rust says what's on each (native/calendar/src/pages.rs).
package tubcal.calendar

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import tubcal.core.Choices
import tubcal.core.b
import tubcal.core.i
import tubcal.core.int
import tubcal.core.to

/** Something on the calendar, as it's drawn somewhere: in days across, in hours or lines down. */
@Immutable
@Serializable
data class Slip(
    val id: String = "", val title: String = "", val hours: String = "", val place: String = "", val calendar: String = "", val tint: Int = 1,
    val x: Float = 0f, val w: Float = 0f, val y: Float = 0f, val h: Float = 0f,
    /** Of its width, how much nothing covers where its name is. */
    val clear: Float = 1f,
    /** 0 certain, 1 not settled, 2 leaves the time free, 3 off. */
    val look: Int = 0,
    val task: Boolean = false, val done: Boolean = false, val past: Boolean = false, val repeats: Boolean = false, val call: Boolean = false,
    /** Its server wouldn't have it. */
    val trouble: Boolean = false,
    val begun: Boolean = false, val goes_on: Boolean = false, val bar: Boolean = false,
)

@Immutable
@Serializable
data class DayTop(
    val key: String = "", val label: String = "", val number: String = "", val month: String = "", val today: Boolean = false, val past: Boolean = false,
    val rest: Boolean = false, val out: Boolean = false,
)

@Immutable
@Serializable
data class Week(val number: String = "", val days: List<DayTop> = emptyList(), val slips: List<Slip> = emptyList(), val more: List<Int> = emptyList())

/** `full`: how much is on, 0 to 4. */
@Immutable
@Serializable
data class SmallDay(val key: String = "", val number: String = "", val today: Boolean = false, val out: Boolean = false, val on: Boolean = false, val full: Int = 0)

@Immutable
@Serializable
data class SmallMonth(val key: String = "", val name: String = "", val year: String = "", val heads: List<String> = emptyList(), val days: List<SmallDay> = emptyList(), val now: Boolean = false)

/** A line of the list of days: `kind` is day, slip or note. */
@Immutable
@Serializable
data class ListLine(
    val kind: String = "", val key: String = "", val number: String = "", val label: String = "", val note: String = "", val today: Boolean = false,
    val only: Boolean = false, val slip: Slip = Slip(),
)

@Immutable
@Serializable
data class Clock(val town: String = "", val hours: List<String> = emptyList())

@Immutable
@Serializable
data class Leaf(
    val view: String = "", val on: String = "", val first: String = "", val last: String = "", val title: String = "", val year: String = "",
    val season: String = "", val happening: String = "", val art: Int = 1,
    // by the hour
    val days: List<DayTop> = emptyList(), val bars: List<Slip> = emptyList(), val bar_lines: Int = 0, val slips: List<Slip> = emptyList(),
    val heads: List<String> = emptyList(), val clocks: List<Clock> = emptyList(), val here: String = "", val begin: Int = 8, val till: Int = 20,
    // and the others
    val weeks: List<Week> = emptyList(), val months: List<SmallMonth> = emptyList(), val list: List<ListLine> = emptyList(),
)

internal fun date(key: String): LocalDate? = runCatching { LocalDate.parse(key) }.getOrNull()

/** Where you are in the calendar. */
internal object Where {
    /** Pages go on for as long as anybody turns them. */
    const val MIDDLE = 6000

    /** day | days | week | month | year | agenda */
    var view by mutableStateOf("days")

    /** The tasks are shown in place of the days. */
    var tasks by mutableStateOf(false)
    var on: LocalDate by mutableStateOf(LocalDate.now())

    /** The day the pages are counted from: it's on the one in the middle. */
    var from: LocalDate by mutableStateOf(LocalDate.now())

    /** Asked to go to `on`, wherever the pages are. */
    var asked by mutableIntStateOf(0)

    /** Something in the calendars may have changed: goes up. */
    var turn by mutableIntStateOf(0)

    var week by mutableIntStateOf(0)
        private set
    var twelve by mutableStateOf(false)
        private set
    var long by mutableIntStateOf(60)
        private set
    var days by mutableIntStateOf(3)
        private set

    /** How tall an hour is, in dp, as it was pulled last. */
    private val kept = Choices("calendar")
    var hour by kept("hour", 54f)

    /** The hour at the top: a little before now, until it's scrolled. */
    var top = (java.time.LocalTime.now().hour - 1.4f).coerceIn(0f, 17f)

    /** How many things a day of the month has room for. */
    var lines by mutableIntStateOf(2)

    fun set(o: JsonObject) {
        week = o.int("week")
        twelve = o.b("twelve")
        long = (o.i("long") ?: 60).toInt()
        days = o.int("days").coerceIn(2, 7)
    }

    private fun weekStart(d: LocalDate) = d.minusDays(((d.dayOfWeek.value - 1 - week + 7) % 7).toLong())

    /** The first day of a month's page, and how many weeks it has. */
    fun weeks(d: LocalDate): Pair<LocalDate, Int> {
        val first = d.withDayOfMonth(1)
        val a = weekStart(first)
        return a to ((ChronoUnit.DAYS.between(a, first) + d.lengthOfMonth() + 6) / 7).toInt()
    }

    /** A day on page `i`; today, when it has that. */
    fun day(i: Int, view: String = this.view): LocalDate {
        val n = (i - MIDDLE).toLong()
        if (n == 0L) return from
        val d = when (view) {
            "day" -> from.plusDays(n)
            "days" -> from.plusDays(n * days)
            "week" -> from.plusWeeks(n)
            "month" -> from.withDayOfMonth(1).plusMonths(n)
            else -> LocalDate.of(from.year, 1, 1).plusYears(n)
        }
        val today = LocalDate.now()
        return if (view != "day" && view != "days" && page(today, view) == i) today else d
    }

    fun page(d: LocalDate, view: String = this.view): Int = MIDDLE + when (view) {
        "day" -> ChronoUnit.DAYS.between(from, d)
        "days" -> Math.floorDiv(ChronoUnit.DAYS.between(from, d), days.toLong())
        "week" -> ChronoUnit.WEEKS.between(weekStart(from), weekStart(d))
        "month" -> ChronoUnit.MONTHS.between(from.withDayOfMonth(1), d.withDayOfMonth(1))
        else -> (d.year - from.year).toLong()
    }.toInt()

    /** Another view of the same days. */
    fun go(v: String, d: LocalDate = on) {
        tasks = false
        from = d
        on = d
        view = v
        asked++
        tell()
    }

    /** The same view, on another day. */
    fun to(d: LocalDate) {
        tasks = false
        // some days beside each other begin with the one that was asked for
        if (view == "days" && ChronoUnit.DAYS.between(from, d) % days != 0L) from = d
        on = d
        asked++
        tell()
    }

    /** The room went there itself. */
    fun jump(v: String, key: String) {
        val d = date(key) ?: return
        if (v == view && page(d) == page(on) && view != "day") {
            on = d
            return
        }
        if (v != view) go(v, d) else to(d)
    }

    /** Rust makes new things on the day you see, and copies what's on the page. */
    fun tell() {
        val (v, d) = view to on
        Hands.send { Lib.ask("at", "view" to v, "on" to d) }
    }
}

/** The pages asked for last, so one you go back to is there at once. */
private object Kept {
    private val all = object : LinkedHashMap<String, Leaf>(32, 0.75f, true) {
        override fun removeEldestEntry(e: MutableMap.MutableEntry<String, Leaf>?) = size > 30
    }

    @Synchronized operator fun get(k: String) = all[k]
    @Synchronized operator fun set(k: String, l: Leaf) {
        all[k] = l
    }
}

internal suspend fun leafOf(view: String, on: LocalDate, lines: Int = 0, least: Float = 0.25f): Leaf =
    Lib.ask("page", "view" to view, "on" to on, "lines" to lines, "least" to least).to()

/** A page, as it is now. Null until it's first known. */
@Composable
internal fun leaf(view: String, on: LocalDate, lines: Int = 0, least: Float = 0.25f): Leaf? {
    val key = "$view $on $lines $least"
    var got by remember(key) { mutableStateOf(Kept[key]) }
    val turn = Where.turn
    LaunchedEffect(key, turn) {
        Calendar.ready()
        got = leafOf(view, on, lines, least).also { Kept[key] = it }
    }
    return got
}
