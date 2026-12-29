package tubcal.chat

import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.os.Build
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.core.*

/** Voice messages, played from memory: nothing of them is written down. */
internal object Voice {
    /** The line that's playing or paused. */
    var line by mutableStateOf("")
        private set
    var on by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var at by mutableDoubleStateOf(0.0)
        private set
    var speed by mutableFloatStateOf(1f)
        private set
    private var key = ""
    private var player: MediaPlayer? = null
    private var follows: Job? = null
    private var turn = 0

    private val sound = Core.app.getSystemService(AudioManager::class.java)
    private val speech = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(speech).setOnAudioFocusChangeListener { if (it < 0) pause() }.build()

    private class Held(private val b: ByteArray) : MediaDataSource() {
        override fun getSize() = b.size.toLong()
        override fun readAt(from: Long, to: ByteArray, offset: Int, size: Int): Int {
            if (from >= b.size) return -1
            val n = minOf(size, b.size - from.toInt())
            b.copyInto(to, offset, from.toInt(), from.toInt() + n)
            return n
        }

        override fun close() {}
    }

    /** What comes after a voice message: the open conversation says. */
    var after: (Said) -> Said? = { null }

    /** Plays it, pauses it, or goes on. */
    fun press(talk: String, l: Said) {
        if (line == l.key && player != null) return if (on) pause() else go()
        stop()
        line = l.key
        key = talk
        busy = true
        val mine = ++turn
        Core.scope.launch {
            try {
                val b = lineBytes(l)
                if (mine != turn) return@launch
                val p = MediaPlayer()
                player = p
                p.setAudioAttributes(speech)
                p.setDataSource(Held(b))
                p.setOnCompletionListener {
                    val n = after(l)
                    stop()
                    // the next voice message follows by itself
                    if (n != null) press(talk, n)
                }
                p.setOnErrorListener { _, _, _ ->
                    stop()
                    Say.bad("This recording can't be played.")
                    true
                }
                io { p.prepare() }
                if (mine != turn) return@launch p.release()
                if (at > 0) p.seekTo((at * 1000).toInt())
                go()
            } catch (e: Exception) {
                if (mine != turn) return@launch
                stop()
                Say.bad((e as? Trouble)?.message ?: "This recording can't be played.")
            } finally {
                if (mine == turn) busy = false
            }
        }
    }

    private suspend fun lineBytes(l: Said): ByteArray {
        val v = Lib.ask("file", "line" to l.key, "into" to Chat.parts.path)
        val f = File(v.s("path"))
        return io { f.readBytes().also { _ -> f.delete() } }
    }

    private fun go() {
        val p = player ?: return
        Modules.sounds("chat")
        sound.requestAudioFocus(focus)
        p.start()
        runCatching { p.playbackParams = p.playbackParams.setSpeed(speed) }
        on = true
        follows?.cancel()
        follows = Core.scope.launch {
            while (on) {
                at = (player ?: break).currentPosition / 1000.0
                delay(60)
            }
        }
    }

    fun pause() {
        if (!on) return
        on = false
        player?.pause()
        sound.abandonAudioFocusRequest(focus)
    }

    fun seek(to: Double) {
        at = to
        player?.seekTo((to * 1000).toLong(), MediaPlayer.SEEK_CLOSEST)
    }

    fun faster() {
        speed = when (speed) { 1f -> 1.5f; 1.5f -> 2f; else -> 1f }
        if (on) player?.let { runCatching { it.playbackParams = it.playbackParams.setSpeed(speed) } }
    }

    fun stop() {
        turn++
        on = false
        busy = false
        player?.release()
        player = null
        line = ""
        at = 0.0
        sound.abandonAudioFocusRequest(focus)
    }

    /** The conversation it's from was left. */
    fun left(talk: String) {
        if (key == talk) stop()
        Recorder.drop()
    }
}

/** Your own voice, until you send it or throw it away. */
internal object Recorder {
    var on by mutableStateOf(false)
        private set
    var secs by mutableDoubleStateOf(0.0)
        private set
    val wave = mutableStateListOf<Float>()
    private var recorder: MediaRecorder? = null
    private var file: File? = null
    private var from = 0L

    fun start() {
        if (on) return
        Voice.pause()
        Modules.sounds("chat")
        val f = File(Chat.parts.apply { mkdirs() }, "voice.ogg")
        val r = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(Core.app) else @Suppress("DEPRECATION") MediaRecorder()
        try {
            r.setAudioSource(MediaRecorder.AudioSource.MIC)
            r.setOutputFormat(MediaRecorder.OutputFormat.OGG)
            r.setAudioEncoder(MediaRecorder.AudioEncoder.OPUS)
            r.setAudioChannels(1)
            r.setAudioSamplingRate(48_000)
            r.setAudioEncodingBitRate(32_000)
            r.setOutputFile(f)
            r.prepare()
            r.start()
        } catch (_: Exception) {
            r.release()
            return Say.bad("The microphone isn't available right now.")
        }
        recorder = r
        file = f
        from = SystemClock.elapsedRealtime()
        wave.clear()
        secs = 0.0
        on = true
        Core.scope.launch {
            while (recorder === r) {
                delay(80)
                if (recorder !== r) break
                secs = (SystemClock.elapsedRealtime() - from) / 1000.0
                // speech is quiet next to what a microphone can take
                wave += kotlin.math.sqrt((r.maxAmplitude / 16_000f).coerceIn(0f, 1f))
                // Android ends it when Tubcal is left: what was said until then is kept
                if (secs > 900) break
            }
        }
    }

    private fun end(): Boolean {
        val r = recorder ?: return false
        recorder = null
        on = false
        secs = (SystemClock.elapsedRealtime() - from) / 1000.0
        val fine = runCatching { r.stop() }.isSuccess
        r.release()
        return fine
    }

    fun drop() {
        end()
        file?.delete()
        file = null
    }

    fun send(reply: String?, done: () -> Unit) {
        val fine = end()
        val f = file ?: return
        file = null
        Core.scope.launch {
            try {
                if (!fine || secs < 0.6) throw Trouble("That was too short to send.")
                Lib.ask("voice", "path" to f.path, "secs" to secs, "wave" to wave.toList(), "reply" to reply)
                done()
            } finally {
                f.delete()
            }
        }
    }
}
