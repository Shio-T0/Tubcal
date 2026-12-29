// What plays, for the rooms that play something (Videos, Anime, Films, Podcasts): one
// player for the whole of Tubcal, so it goes on whatever room you go to.
package tubcal.player

import android.app.PictureInPictureParams
import android.os.Build
import android.util.Rational
import android.media.AudioManager
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.launch
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Module
import tubcal.core.Nav
import tubcal.core.Playing
import tubcal.core.Trouble
import tubcal.core.main
import tubcal.ui.Choose
import tubcal.ui.Group
import tubcal.ui.Slide
import tubcal.ui.Switch
import tubcal.ui.Window

object Player : Module {
    override val id = "player"
    override val pages = setOf("player")

    override fun init() {
        // Home, while a film plays: it goes on in a corner (from Android 12 the system does it by itself)
        if (Build.VERSION.SDK_INT < 31) Window.leaving += { if (cornered()) runCatching { Window.activity?.enterPictureInPictureMode(params()) } }
        Core.scope.launch {
            snapshotFlow { Core.shown }.collect { shown ->
                val p = Engine.now ?: return@collect
                if (p.sound) return@collect
                if (!shown && !Set.behind) Engine.pause()
                Engine.unseen(!shown)
            }
        }
        Core.scope.launch { snapshotFlow { Triple(cornered(), Engine.shape, Stage.at) }.collect { if (Build.VERSION.SDK_INT >= 31) runCatching { Window.activity?.setPictureInPictureParams(params()) } } }
    }

    private fun cornered() = Set.corner && Engine.now?.sound == false && !Engine.paused && Engine.trouble == null

    private fun params(): PictureInPictureParams = PictureInPictureParams.Builder().apply {
        val s = Engine.shape.coerceIn(0.42f, 2.38f)
        setAspectRatio(Rational((s * 1000).toInt(), 1000))
        Stage.at?.let { setSourceRectHint(it) }
        if (Build.VERSION.SDK_INT >= 31) {
            setAutoEnterEnabled(cornered())
            setSeamlessResizeEnabled(true)
        }
    }.build()

    /** From the shade: up comes what's playing. */
    @Composable
    override fun Page(entry: Entry) = androidx.compose.runtime.LaunchedEffect(Unit) {
        Nav.back()
        if (Engine.now != null) Stage.open()
    }

    override val strip get() = Engine.now != null
    @Composable override fun Strip() = StripLine()

    override val over get() = Engine.now != null
    override val covers get() = Stage.shown
    override fun uncover() = Stage.down()
    @Composable override fun Over() = Theatre()

    override fun hush(who: String) {
        if (who != id) Engine.hush()
    }

    override val playing get() = Engine.now?.let { Playing(it.title, it.by, Engine.position, Engine.duration, Engine.paused) }

    /** Asked for in words. The same as the desktop's player says of itself. */
    override suspend fun control(what: String, to: Double?): String? = main {
        val p = Engine.now ?: return@main null
        val long = Engine.duration
        fun seek(t: Double): String {
            if (long > 0 && t >= long) throw Trouble("It's only ${Fmt.clockOf(long)} long, so it didn't move.")
            Engine.seek(t.coerceAtLeast(0.0))
            return "It's at ${Fmt.clockOf(Engine.position)} now."
        }
        // the phone's own loudness: there's no other here
        val sound = Core.app.getSystemService(AudioManager::class.java)
        fun loud(v: Double): String {
            val most = sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
            sound.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(v.coerceIn(0.0, 1.0) * most).toInt(), AudioManager.FLAG_SHOW_UI)
            return "The volume is at ${Math.round(sound.getStreamVolume(AudioManager.STREAM_MUSIC) * 100.0 / most)}%."
        }
        val now = sound.getStreamVolume(AudioManager.STREAM_MUSIC).toDouble() / sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        when (what) {
            "pause" -> "It's paused.".also { Engine.pause() }
            "resume" -> "It plays on.".also { Engine.resume() }
            "close" -> "The player is closed.".also { Engine.close() }
            "next" -> if (Engine.next() == null) throw Trouble("Nothing comes after this one.") else "The next one is starting.".also { Engine.goNext() }
            "restart" -> {
                Engine.seek(0.0)
                Engine.resume()
                "It plays from the beginning."
            }
            "jump_to" -> seek(to ?: 0.0)
            "forward" -> seek(Engine.position + (to ?: 10.0))
            "back" -> seek(Engine.position - (to ?: 10.0))
            "volume" -> loud((to ?: 50.0) / 100)
            "louder" -> loud(now + 0.15)
            "quieter" -> loud(now - 0.15)
            "mute", "unmute" -> {
                sound.adjustStreamVolume(AudioManager.STREAM_MUSIC, if (what == "mute") AudioManager.ADJUST_MUTE else AudioManager.ADJUST_UNMUTE, AudioManager.FLAG_SHOW_UI)
                if (what == "mute") "It's muted." else "Its sound is on."
            }
            "speed" -> {
                if (p.speed != null) throw Trouble("This show has a speed of its own. It's changed on the player's page, under Sound.")
                val v = (to ?: 1.0).toFloat().coerceIn(0.5f, 3f)
                Engine.speed(v)
                "It plays at ${"%.2f".format(java.util.Locale.UK, v).trimEnd('0').trimEnd('.')}× speed."
            }
            "minimize" -> "The player is small now, at the bottom.".also { Stage.down() }
            "enlarge" -> "The player fills the screen.".also { Stage.open() }
            "fullscreen" -> {
                if (p.sound) throw Trouble("It's something to hear: there's no picture.")
                Stage.open()
                Stage.wide = true
                "It's on the full screen."
            }
            "exit_fullscreen" -> "It's off the full screen.".also { Stage.wide = false }
            else -> null
        }
    }

    @Composable
    override fun Settings() = Column {
        Group("Playback") {
            val heights = listOf(0 to "Best available", 1440 to "1440p", 1080 to "1080p", 720 to "720p", 480 to "480p", 360 to "360p")
            Choose("Quality on Wi-Fi", "", heights, Set.height, "It drops automatically when your connection is slow.") { Set.height = it }
            Choose("Quality on mobile data", "", heights, Set.heightMobile, "It drops automatically when your connection is slow.") { Set.heightMobile = it }
            Choose("Speed", "", speeds, Set.speed) { Engine.speed(it) }
            Choose("Double tap to skip", "", listOf(5 to "5 seconds", 10 to "10 seconds", 15 to "15 seconds", 30 to "30 seconds"), Set.jump) { Set.jump = it }
        }
        Group("Automatic") {
            Switch("Play the next episode", value = Set.goOn) { Set.goOn = it }
            Switch("Skip openings and credits", value = Set.skip, about = "Works when the source gives their times. When this is off, the player shows a Skip button.") { Set.skip = it }
            Switch("Picture in picture", value = Set.corner, about = "Keeps playing in a small window when you leave Tubcal.") { Set.corner = it }
            Switch("Play with the screen off", value = Set.behind, about = "Only the sound is downloaded while the screen is off.") { Set.behind = it }
        }
        Group("Subtitles") {
            Switch("Show subtitles", value = Set.words, about = "When they're available in your language.") { Set.words = it }
            Choose("Language", "", languages, Set.lang) { Set.lang = it }
            Slide("Size", Set.wordsSize, 0.7f..1.8f, 0.1f, { "${Math.round(it * 100)}%" }) { Set.wordsSize = it }
            Choose("Background", "", backs, Set.wordsBack) { Set.wordsBack = it }
        }
    }
}

internal val speeds = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f, 2.5f, 3f).map { it to (if (it == 1f) "Normal" else "%s×".format(java.util.Locale.UK, it.toString().removeSuffix(".0"))) }
internal val backs = listOf("shadow" to "Shadow", "box" to "Dark box", "none" to "None")
internal val languages = listOf("en", "ja", "es", "pt", "fr", "de", "it", "nl", "pl", "sv", "tr", "ru", "uk", "ar", "hi", "id", "ko", "zh").map { it to java.util.Locale.forLanguageTag(it).getDisplayLanguage(java.util.Locale.UK) }
