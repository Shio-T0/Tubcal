// A conversation aloud. The computer hears, understands and speaks; this phone is its
// microphone and its loudspeaker. The sound of the room goes over the line only while
// a conversation is on, and nothing of it is kept.
package tubcal.assistant

import android.Manifest
import android.annotation.SuppressLint
import android.media.*
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.os.Process
import android.util.Base64
import android.util.Log
import java.util.ArrayDeque
import kotlin.concurrent.thread
import kotlin.math.sqrt
import kotlinx.serialization.json.JsonObject
import tubcal.core.*

internal object Aloud {
    val eye = Eye()

    /** The phone takes its own voice out of what it hears, so it can be spoken over. */
    val over: Boolean by lazy { AcousticEchoCanceler.isAvailable() }

    private val sound = Core.app.getSystemService(AudioManager::class.java)
    private val speech = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()

    /** Another app wants to be heard, or somebody calls. */
    var taken: () -> Unit = {}
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(speech).setOnAudioFocusChangeListener { if (it < 0) Core.ui { taken() } }.build()

    // ── the microphone ──
    @Volatile
    private var hears: Thread? = null

    /** What it hears is looked at for the ring, but not while the computer speaks. */
    @Volatile
    var mine = true

    /** `to` gets 40 ms at a time, off the main thread. False: there's no microphone to use. */
    @SuppressLint("MissingPermission")
    fun listen(to: (String) -> Unit): Boolean {
        deaf()
        val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val mic = try {
            AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(least, RATE / 2))
        } catch (e: Exception) {
            Log.w("tubcal", "microphone", e)
            return false
        }
        if (mic.state != AudioRecord.STATE_INITIALIZED) {
            mic.release()
            return false
        }
        sound.requestAudioFocus(focus)
        hears = thread(name = "assistant-mic") {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val echo = if (over) runCatching { AcousticEchoCanceler.create(mic.audioSessionId)?.apply { enabled = true } }.getOrNull() else null
            val noise = if (NoiseSuppressor.isAvailable()) runCatching { NoiseSuppressor.create(mic.audioSessionId)?.apply { enabled = true } }.getOrNull() else null
            try {
                mic.startRecording()
                val b = ByteArray(RATE / 25 * 2)
                // to try it without a voice: a debug build hears this file, once, and then nothing
                val file = if (Core.debug) java.io.File(Core.folder("assistant"), "ear.pcm").takeIf { it.exists() }?.inputStream()?.buffered() else null
                while (hears === Thread.currentThread()) {
                    val n = mic.read(b, 0, b.size)
                    if (n <= 0) break
                    if (file != null) {
                        b.fill(0)
                        file.read(b)
                    }
                    if (mine) eye.push(floats(b, n))
                    to(Base64.encodeToString(b, 0, n, Base64.NO_WRAP))
                }
            } catch (e: Exception) {
                Log.w("tubcal", "microphone", e)
            } finally {
                runCatching { mic.stop() }
                mic.release()
                echo?.release()
                noise?.release()
            }
        }
        return true
    }

    fun deaf() {
        hears = null
        eye.clear()
        sound.abandonAudioFocusRequest(focus)
    }

    // ── the loudspeaker ──
    /** A sentence: its sound comes in pieces, `left` of it still to come. */
    private class Sentence(val id: Long, val rate: Int, var left: Int) {
        val pcm = ArrayDeque<FloatArray>()
        var begun = false
    }

    private val one = Object()
    private val line = ArrayDeque<Sentence>()

    /** The sentence whose sound is arriving. */
    private var coming: Sentence? = null

    /** How many have been put in since the line was opened: the computer counts them too. */
    private var said = 0L
    private var hushed = false
    private var plays: Thread? = null

    /** More may come: it stays ready, and says when it has run dry. */
    @Volatile
    var speaking = false

    /** What was played, for the computer: `{began, dry, loud}`. */
    var report: (JsonObject) -> Unit = {}

    fun begin() = synchronized(one) {
        line.clear()
        coming = null
        said = 0
        hushed = plays != null
    }

    fun say(id: Long, rate: Int, samples: Int): Unit = synchronized(one) {
        val s = Sentence(id, rate.coerceIn(8_000, 48_000), samples)
        coming = s
        line.add(s)
        said++
        if (plays == null) plays = thread(name = "assistant-voice") { play() }
    }

    fun sound(b: ByteArray): Unit = synchronized(one) {
        val s = coming ?: return
        s.pcm.add(floats(b, b.size))
        s.left -= b.size / 2
        if (s.left <= 0) coming = null
    }

    fun hush() = synchronized(one) {
        line.clear()
        coming = null
        hushed = true
    }

    /** The next bit of it, and the sentence that begins with it. Null: there's nothing yet. */
    private fun next(rate: Int, n: Int): Pair<FloatArray, Long?>? {
        while (true) {
            val s = line.peek() ?: return null
            if (s.rate != rate) return null
            val p = s.pcm.peek()
            if (p == null) {
                if (s.left > 0) return null
                line.poll()
                continue
            }
            s.pcm.poll()
            val bit = if (p.size <= n) p else p.copyOf(n).also { s.pcm.addFirst(p.copyOfRange(n, p.size)) }
            val id = if (s.begun) null else s.id
            s.begun = true
            return bit to id
        }
    }

    private fun play() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        var track: AudioTrack? = null
        try {
            while (true) {
                val rate = synchronized(one) { line.peek()?.rate } ?: break
                track = AudioTrack.Builder().setAudioAttributes(speech)
                    .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT), rate * 4 * 12 / 100)).build()
                at(track, rate)
                track.release()
                track = null
            }
        } catch (e: Exception) {
            Log.w("tubcal", "loudspeaker", e)
            // the computer waits for the end of it
            hush()
            report(of("played" to of("began" to emptyList<Long>(), "dry" to synchronized(one) { said }, "loud" to 0)))
        } finally {
            track?.release()
            synchronized(one) {
                plays = null
                // what came in the meantime isn't left lying
                if (line.isNotEmpty()) plays = thread(name = "assistant-voice") { play() }
            }
        }
    }

    /** All that has this rate. Silence is played between sentences, so it never has to start again. */
    private fun at(track: AudioTrack, rate: Int) {
        val n = rate / 50
        val none = FloatArray(n)
        var written = 0L
        var real = 0L
        val marks = ArrayDeque<Pair<Long, Long>>()
        val seen = ArrayDeque<Pair<Long, FloatArray>>()
        var idle = 0
        var told = 0L
        var loud = 0f
        track.play()
        while (true) {
            if (synchronized(one) { hushed.also { hushed = false } }) {
                for (i in 6 downTo 0) {
                    track.setVolume(i / 7f)
                    Thread.sleep(10)
                }
                track.pause()
                track.flush()
                track.setVolume(1f)
                written = 0
                real = 0
                marks.clear()
                seen.clear()
                track.play()
            }
            val bit = synchronized(one) { next(rate, n) }
            val pcm = bit?.first ?: none
            bit?.second?.let { marks.add(written to it) }
            if (track.write(pcm, 0, pcm.size, AudioTrack.WRITE_BLOCKING) < 0) return
            seen.add(written to pcm)
            written += pcm.size
            if (bit != null) real = written
            val head = track.playbackHeadPosition.toLong() and 0xffffffffL
            while (seen.isNotEmpty() && seen.peek()!!.first <= head) {
                val p = seen.poll()!!.second
                loud = maxOf(rms(p), loud * 0.7f)
                if (!mine) eye.push(slower(p, rate))
            }
            val began = buildList { while (marks.isNotEmpty() && marks.peek()!!.first <= head) add(marks.poll()!!.second) }
            val dry = synchronized(one) { if (line.isEmpty() && head >= real) said else null }
            val now = System.nanoTime() / 1_000_000
            if (began.isNotEmpty() || now - told > 100) {
                told = now
                report(of("played" to of("began" to began, "dry" to dry, "loud" to loud)))
            }
            if (dry != null) {
                idle = if (speaking) 0 else idle + 1
                if (idle > 75) return
            } else {
                idle = 0
                // another voice may speak at another rate
                if (head >= real && synchronized(one) { line.peek()?.let { it.rate != rate } == true }) return
            }
        }
    }

    // ── pieces ──
    private fun floats(b: ByteArray, n: Int) = FloatArray(n / 2) { ((b[it * 2].toInt() and 255) or (b[it * 2 + 1].toInt() shl 8)) / 32768f }
    private fun rms(p: FloatArray): Float {
        var s = 0f
        for (x in p) s += x * x
        return if (p.isEmpty()) 0f else sqrt(s / p.size)
    }

    /** At 16 kHz, for the ring only. */
    private fun slower(p: FloatArray, rate: Int): FloatArray {
        if (rate == RATE) return p
        val n = (p.size.toLong() * RATE / rate).toInt()
        return FloatArray(n) {
            val x = it.toFloat() * rate / RATE
            val i = x.toInt().coerceAtMost(p.size - 1)
            p[i] + (p[(i + 1).coerceAtMost(p.size - 1)] - p[i]) * (x - i)
        }
    }

    const val MIC = Manifest.permission.RECORD_AUDIO
}
