package tubcal.core

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import kotlinx.serialization.json.JsonElement

/** How something is set, kept as it changes: `var speed by choices("speed", 1f)`. A page that reads it follows it. */
class Choices(name: String) {
    private val file: SharedPreferences = Core.app.getSharedPreferences(name, Context.MODE_PRIVATE)

    operator fun <T : Any> invoke(key: String, first: T): ReadWriteProperty<Any?, T> = object : ReadWriteProperty<Any?, T> {
        @Suppress("UNCHECKED_CAST")
        private val state: MutableState<T> = mutableStateOf(
            when (first) {
                is Boolean -> file.getBoolean(key, first)
                is Int -> file.getInt(key, first)
                is Long -> file.getLong(key, first)
                is Float -> file.getFloat(key, first)
                is String -> file.getString(key, first)!!
                is JsonElement -> file.getString(key, null)?.let(::parse) ?: first
                else -> error("can't keep $first")
            } as T,
        )

        override fun getValue(thisRef: Any?, property: KProperty<*>) = state.value
        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            state.value = value
            file.edit().run {
                when (value) {
                    is Boolean -> putBoolean(key, value)
                    is Int -> putInt(key, value)
                    is Long -> putLong(key, value)
                    is Float -> putFloat(key, value)
                    else -> putString(key, value.toString())
                }
                apply()
            }
        }
    }

    fun forget() = file.edit().clear().apply()
}

/** What the window itself is set to. */
object Prefs {
    private val c = Choices("tubcal")

    /** "phone" follows the phone, "day" the time of day; or "light", "dark". */
    var theme by c("theme", "phone")
    var still by c("still", false)

    /** The three rooms on the bar. Empty: the first three there are. */
    var bar by c("bar", "")

    /** The chooser was gone through once. */
    var chosen by c("chosen", false)

    /** Look for new versions by itself; and fetch them over mobile data too. */
    var updates by c("updates", true)
    var updatesAnywhere by c("updates_anywhere", false)
    var lookedAt by c("looked_at", 0L)

    /** What the new version said it was, once it's in: told once. */
    var version by c("version", 0)

    /** Look in the rooms now and then while Tubcal is closed. */
    var background by c("background", true)

    /** Nothing you play or read is kept meanwhile. */
    var private by c("private", false)

    /** Only in a debug build: where releases are read from instead of GitHub. */
    var feed by c("feed", "")
}
