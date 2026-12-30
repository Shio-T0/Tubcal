// How times, lengths and counts read, as on the desktop (desktop/core/src/fmt.rs).
package tubcal.core

import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.roundToLong

object Fmt {
    private val zone: ZoneId get() = ZoneId.systemDefault()
    // making one takes far longer than using it, and lists use one a row
    private val made = java.util.concurrent.ConcurrentHashMap<String, DateTimeFormatter>()
    private fun f(p: String) = made.getOrPut(p) { DateTimeFormatter.ofPattern(p, Locale.UK) }
    fun now(): Long = System.currentTimeMillis() / 1000
    fun day(t: Long): LocalDate = Instant.ofEpochSecond(t).atZone(zone).toLocalDate()
    fun local(t: Long): LocalDateTime = LocalDateTime.ofInstant(Instant.ofEpochSecond(t), zone)
    fun time(d: LocalDateTime): Long = d.atZone(zone).toEpochSecond()

    fun many(n: Number, one: String, more: String = one + "s") = if (n.toLong() == 1L) "1 $one" else "${grouped(n.toLong())} $more"

    fun ago(t: Long): String {
        if (t <= 0) return ""
        val d = now() - t
        return when {
            d < 0 -> until(t)
            d < 60 -> "just now"
            d < 3600 -> many(d / 60, "minute") + " ago"
            d < 86400 -> many(d / 3600, "hour") + " ago"
            d < 7 * 86400 -> many(d / 86400, "day") + " ago"
            d < 35 * 86400 -> many(d / (7 * 86400), "week") + " ago"
            d < 365 * 86400 -> many(d / (30 * 86400), "month") + " ago"
            else -> date(t)
        }
    }

    /** Years past a year, for times known only roughly: YouTube's lists say "4 years ago", and a date would claim more. */
    fun rough(t: Long): String {
        val d = now() - t
        return if (t > 0 && d >= 365 * 86400) many(Math.round(d / (365.25 * 86400)).coerceAtLeast(1), "year") + " ago" else ago(t)
    }

    /** "now", "12m", "3h", "2d": a time ago in a few letters. */
    fun brief(t: Long): String {
        if (t <= 0) return ""
        val d = (now() - t).coerceAtLeast(0)
        return when {
            d < 60 -> "now"
            d < 3600 -> "${d / 60}m"
            d < 86400 -> "${d / 3600}h"
            d < 7 * 86400 -> "${d / 86400}d"
            d < 60 * 86400 -> "${d / (7 * 86400)}w"
            d < 365 * 86400 -> "${d / (30 * 86400)}mo"
            else -> "${d / (365 * 86400)}y"
        }
    }

    fun until(t: Long): String {
        val d = t - now()
        return when {
            d <= 0 -> "any moment"
            d < 3600 -> "in " + many((d / 60).coerceAtLeast(1), "minute")
            d < 86400 -> "in " + many(d / 3600, "hour")
            day(t) == LocalDate.now().plusDays(1) -> "tomorrow at ${clock(t)}"
            else -> "${local(t).format(f("EEE d MMM"))} at ${clock(t)}"
        }
    }

    fun date(t: Long): String = if (t <= 0) "" else local(t).let { it.format(f(if (it.year == LocalDate.now().year) "d MMM" else "d MMM yyyy")) }
    fun longDate(t: Long): String = if (t <= 0) "" else local(t).format(f("d MMMM yyyy"))
    fun clock(t: Long): String = if (t <= 0) "" else local(t).format(f("HH:mm"))
    fun weekday(d: LocalDate = LocalDate.now()): String = d.format(f("EEEE"))
    fun dayMonth(d: LocalDate = LocalDate.now()): String = d.format(f("d MMMM"))

    /** "Today", "Yesterday", "Tuesday", "3 March", "3 March 2024". */
    fun dayLabel(t: Long): String {
        if (t <= 0) return "Undated"
        val d = day(t)
        val back = ChronoUnit.DAYS.between(d, LocalDate.now())
        return when {
            back == 0L -> "Today"
            back == 1L -> "Yesterday"
            back == -1L -> "Tomorrow"
            back in 2..6 || back in -6..-2 -> weekday(d)
            d.year == LocalDate.now().year -> dayMonth(d)
            else -> d.format(f("d MMMM yyyy"))
        }
    }

    /** "12:34" or "1:02:03". */
    fun length(secs: Double): String {
        if (!(secs > 0)) return ""
        return clockOf(secs)
    }

    fun clockOf(secs: Double): String {
        val t = secs.coerceAtLeast(0.0).roundToLong()
        val (h, m, s) = Triple(t / 3600, t % 3600 / 60, t % 60)
        return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
    }

    fun left(secs: Double): String {
        val m = (secs / 60).roundToLong()
        return if (m < 1) "a moment left" else if (m < 60) "$m min left" else "${m / 60} h ${m % 60} min left"
    }

    /** Seconds as "3 h 20 min", "45 min". */
    fun span(secs: Double): String {
        val m = (secs / 60).roundToLong()
        return if (m < 1) "under a minute" else if (m < 60) "$m min" else if (m % 60 == 0L) "${m / 60} h" else "${m / 60} h ${m % 60} min"
    }

    /** 94552 is "95K", 1200000 is "1.2M". */
    fun count(n: Long): String {
        fun short(v: Double, unit: String) = (if (v < 10 && (v * 10).roundToInt() % 10 != 0) "%.1f".format(Locale.UK, v) else v.roundToInt().toString()) + unit
        return when {
            n < 1000 -> n.toString()
            n < 1_000_000 -> short(n / 1e3, "K")
            n < 1_000_000_000 -> short(n / 1e6, "M")
            else -> "%.1fB".format(Locale.UK, n / 1e9)
        }
    }

    fun grouped(n: Long): String = (if (n < 0) "-" else "") + abs(n).toString().reversed().chunked(3).joinToString(",").reversed()

    fun size(bytes: Long): String = when {
        bytes < 1000 -> "$bytes B"
        bytes < 1_000_000 -> "${(bytes / 1e3).roundToInt()} KB"
        bytes < 1_000_000_000 -> if (bytes < 10_000_000) "%.1f MB".format(Locale.UK, bytes / 1e6) else "${(bytes / 1e6).roundToInt()} MB"
        else -> "%.1f GB".format(Locale.UK, bytes / 1e9)
    }

    fun partOfDay(): String = when (LocalDateTime.now().hour) {
        in 5..11 -> "Morning"
        in 12..17 -> "Afternoon"
        in 18..22 -> "Evening"
        else -> "Night"
    }

    /** The evening, for colours that follow the day: 19:00 to 6:30. */
    fun evening(): Boolean = LocalDateTime.now().let { it.hour * 60 + it.minute }.let { it >= 19 * 60 || it < 6 * 60 + 30 }

    fun host(url: String): String = runCatching { java.net.URI(url).host?.removePrefix("www.") }.getOrNull() ?: ""
}
