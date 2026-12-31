// One player for every room: what's on, how it sounds, and where it got to.
package tubcal.player

import android.content.ComponentName
import android.net.Uri
import android.util.Log
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.dash.DashMediaSource
import androidx.media3.exoplayer.dash.manifest.DashManifestParser
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.extractor.ExtractorsFactory
import androidx.media3.extractor.text.DefaultSubtitleParserFactory
import androidx.media3.extractor.text.SubtitleExtractor
import androidx.media3.common.ForwardingPlayer
import androidx.media3.session.CommandButton
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionToken
import java.io.ByteArrayInputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import tubcal.core.Choices
import tubcal.core.Core
import tubcal.core.main
import tubcal.core.Trouble
import kotlinx.coroutines.flow.first
import androidx.compose.runtime.snapshotFlow
import tubcal.core.Modules
import tubcal.core.Net
import tubcal.core.Places
import tubcal.core.words

object Set {
    private val c = Choices("player")
    var speed by c("speed", 1f)

    /** The tallest picture to ask for: 0 is whatever the connection carries. */
    var height by c("height", 0)
    var heightMobile by c("height_mobile", 720)

    var words by c("words", true)
    var lang by c("lang", "en")
    var wordsSize by c("words_size", 1f)
    var wordsBack by c("words_back", "shadow")

    var behind by c("behind", true)
    var corner by c("corner", true)
    var skip by c("skip", false)
    var goOn by c("go_on", true)
    var jump by c("jump", 10)
    var askedLight by c("asked_light", false)
}

@OptIn(UnstableApi::class)
object Engine {
    var now by mutableStateOf<Play?>(null)
        private set
    var stream by mutableStateOf<Stream?>(null)
        private set
    val queue = mutableStateListOf<Play>()

    var paused by mutableStateOf(true)
        private set
    var waiting by mutableStateOf(false)
        private set
    var position by mutableDoubleStateOf(0.0)
        private set
    var duration by mutableDoubleStateOf(0.0)
        private set
    var loaded by mutableDoubleStateOf(0.0)
        private set
    var shape by mutableFloatStateOf(16f / 9f)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    var over by mutableStateOf(false)
        private set
    var cues by mutableStateOf<List<androidx.media3.common.text.Cue>>(emptyList())
        private set

    /** The heights it comes in, the one shown, and the one you asked for (0: as it goes). */
    var heights by mutableStateOf<List<Int>>(emptyList())
        private set
    var height by mutableStateOf(0)
        private set
    var asked by mutableStateOf(0)
        private set
    var wordsOn by mutableStateOf<Words?>(null)
        private set

    val exo: ExoPlayer by lazy(LazyThreadSafetyMode.NONE) { make() }
    val session: MediaSession by lazy(LazyThreadSafetyMode.NONE) {
        MediaSession.Builder(Core.app, Shade).setId("tubcal").setSessionActivity(tubcal.core.Notices.open("player:")).setCallback(Buttons).setMediaButtonPreferences(buttons(10, 10)).build()
    }

    private fun buttons(back: Int, ahead: Int) = listOf(
        CommandButton.Builder(when (back) { 15 -> CommandButton.ICON_SKIP_BACK_15; 30 -> CommandButton.ICON_SKIP_BACK_30; else -> CommandButton.ICON_SKIP_BACK_10 })
            .setDisplayName("Back $back seconds").setPlayerCommand(Player.COMMAND_SEEK_BACK).setSlots(CommandButton.SLOT_BACK).build(),
        CommandButton.Builder(when (ahead) { 15 -> CommandButton.ICON_SKIP_FORWARD_15; 30 -> CommandButton.ICON_SKIP_FORWARD_30; 10 -> CommandButton.ICON_SKIP_FORWARD_10; else -> CommandButton.ICON_SKIP_FORWARD })
            .setDisplayName("Forward $ahead seconds").setPlayerCommand(Player.COMMAND_SEEK_FORWARD).setSlots(CommandButton.SLOT_FORWARD).build(),
        CommandButton.Builder(CommandButton.ICON_NEXT).setDisplayName("Next").setSessionCommand(NEXT).setSlots(CommandButton.SLOT_FORWARD_SECONDARY, CommandButton.SLOT_OVERFLOW).build(),
    )

    /** The player as the shade, a watch and a headset have it: its buttons do what the page's do. */
    private object Shade : ForwardingPlayer(exo) {
        private val more = intArrayOf(Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_PREVIOUS)
        override fun getAvailableCommands(): Player.Commands = super.getAvailableCommands().buildUpon().addAll(*more).build()
        override fun isCommandAvailable(c: Int) = c in more || super.isCommandAvailable(c)
        override fun getSeekBackIncrement() = (now?.back ?: 10) * 1000L
        override fun getSeekForwardIncrement() = (now?.ahead ?: 10) * 1000L
        override fun seekBack() = jump(-(now?.back ?: 10).toDouble())
        override fun seekForward() = jump((now?.ahead ?: 10).toDouble())
        override fun play() = resume()

        // a headset's double and triple press: something said is gone through, not passed over
        override fun seekToNext() = if (now?.sound == true || next() == null) seekForward() else goNext()
        override fun seekToPrevious() = if (now?.sound == true || position > 5) (if (now?.sound == true) seekBack() else seek(0.0)) else now?.before()?.let { play(it, show = false) } ?: seek(0.0)
    }

    private val NEXT = SessionCommand("tubcal.next", android.os.Bundle.EMPTY)

    private object Buttons : MediaSession.Callback {
        override fun onConnect(s: MediaSession, c: MediaSession.ControllerInfo): MediaSession.ConnectionResult =
            MediaSession.ConnectionResult.AcceptedResultBuilder(s).setAvailableSessionCommands(MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon().add(NEXT).build()).build()

        override fun onCustomCommand(s: MediaSession, c: MediaSession.ControllerInfo, k: SessionCommand, a: android.os.Bundle): com.google.common.util.concurrent.ListenableFuture<SessionResult> {
            if (k.customAction == NEXT.customAction) goNext()
            return com.google.common.util.concurrent.Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
        }
    }

    private var controller: com.google.common.util.concurrent.ListenableFuture<MediaController>? = null
    private var opening: Job? = null
    private var ticking: Job? = null
    private var tries = 0
    private var headers: Map<String, String> = emptyMap()

    /** Which request was refused, for the log: never the whole address, it has yours in it. */
    private fun refused(e: Throwable): String {
        val c = generateSequence(e) { it.cause }.filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull() ?: return e.message ?: ""
        val u = c.dataSpec.uri
        fun q(k: String) = runCatching { u.getQueryParameter(k) }.getOrNull()
        return "${c.responseCode} from ${u.host}, itag ${q("itag")}, client ${q("c")}, ${c.dataSpec.position}+${c.dataSpec.length} of ${q("clen")}"
    }

    /** The web, with what the site wants to be told. */
    private val web by lazy { ResolvingDataSource.Factory(OkHttpDataSource.Factory(Net.http as okhttp3.Call.Factory).setUserAgent(Net.BROWSER)) { it.withAdditionalHeaders(headers) } }
    private val anywhere by lazy { DefaultDataSource.Factory(Core.app, web) }

    /** An MP3 that doesn't say where its parts are can be gone through all the same. */
    private val readers = androidx.media3.extractor.DefaultExtractorsFactory().setConstantBitrateSeekingEnabled(true)

    private fun make(): ExoPlayer {
        val load = DefaultLoadControl.Builder().setBufferDurationsMs(20_000, 90_000, 1_000, 2_500).setBackBuffer(30_000, true).build()
        return ExoPlayer.Builder(Core.app, DefaultRenderersFactory(Core.app).setEnableDecoderFallback(true))
            .setMediaSourceFactory(DefaultMediaSourceFactory(anywhere, readers))
            .setLoadControl(load).setHandleAudioBecomingNoisy(true).setWakeMode(C.WAKE_MODE_NETWORK)
            .setSeekBackIncrementMs(10_000).setSeekForwardIncrementMs(10_000)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
            .build().apply { addListener(Ear) }
    }

    private object Ear : Player.Listener {
        override fun onIsPlayingChanged(on: Boolean) = Unit
        override fun onPlayWhenReadyChanged(on: Boolean, why: Int) {
            paused = !on
            if (on) {
                Modules.sounds("player")
                over = false
            } else keep()
        }

        override fun onPlaybackStateChanged(state: Int) {
            waiting = state == Player.STATE_BUFFERING
            if (state == Player.STATE_READY) {
                tries = 0
                duration = exo.duration.takeIf { it != C.TIME_UNSET }?.div(1000.0) ?: 0.0
            }
            if (state == Player.STATE_ENDED) done()
        }

        override fun onVideoSizeChanged(s: VideoSize) {
            if (s.width > 0 && s.height > 0) {
                shape = s.width * s.pixelWidthHeightRatio / s.height
                height = minOf(s.width, s.height).let { if (s.width > s.height) s.height else it }
            }
        }

        override fun onCues(g: CueGroup) {
            cues = g.cues
        }

        override fun onTracksChanged(t: Tracks) {
            within(t)
            heights = stream?.rungs?.map { it.height }?.ifEmpty { null }
                ?: t.groups.filter { it.type == C.TRACK_TYPE_VIDEO }.flatMap { g -> (0 until g.length).filter { g.isTrackSupported(it) }.map { g.getTrackFormat(it).height } }.filter { it != Format.NO_VALUE }.distinct().sortedDescending()
        }

        override fun onPlayerError(e: PlaybackException) {
            Log.w("tubcal", "player: ${refused(e)}", e)
            // addresses run out, and connections break: ask for it again where it was
            val p = now ?: return
            if (tries < 3) {
                val at = position
                val wait = tries * 1500L
                tries++
                opening = Core.scope.launch {
                    waiting = true
                    delay(wait)
                    load(p, at, exo.playWhenReady)
                }
            } else {
                trouble = when (e.errorCode) {
                    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED, PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "The connection was lost."
                    PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> "The site stopped sending this video."
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED, PlaybackException.ERROR_CODE_DECODER_INIT_FAILED, PlaybackException.ERROR_CODE_DECODING_FAILED -> "This phone can't play this video format."
                    else -> "This couldn't be played."
                }
                waiting = false
            }
        }
    }

    // ── starting and stopping ───────────────────────────────────────────────

    /** Play it, from your place in it or `from`. */
    fun play(p: Play, from: Double? = null, show: Boolean = true) {
        if (now?.id == p.id && now?.voice == p.voice && trouble == null) {
            if (from != null) seek(from)
            resume()
            if (show) Stage.open()
            return
        }
        keep()
        now?.left()
        now = p
        trouble = null
        over = false
        tries = 0
        stream = null
        found = emptyList()
        inside = emptyList()
        wordsOn = null
        chosen = false
        reading?.cancel()
        cues = emptyList()
        heights = emptyList()
        asked = 0
        if (!p.sound) shape = 16f / 9f
        duration = 0.0
        position = from ?: 0.0
        loaded = 0.0
        exo.stop()
        exo.clearMediaItems()
        if (show) Stage.open()
        opening?.cancel()
        opening = Core.scope.launch {
            val at = from ?: p.from() ?: Places[p.id]?.takeIf { p.kept && !it.done && it.position > 5 }?.let { it.position - 2 } ?: 0.0
            position = at
            load(p, at, true)
        }
        connect()
        tick()
    }

    /** Plays it and waits until it's on, for the Assistant. False: it's still on its way. */
    suspend fun begin(p: Play, from: Double? = null): Boolean {
        main { play(p, from) }
        val on = kotlinx.coroutines.withTimeoutOrNull(18_000) {
            snapshotFlow { if (now?.id != p.id) "gone" else trouble ?: if (stream != null && !waiting && !paused && duration > 0) "" else null }.first { it != null }
        }
        if (!on.isNullOrEmpty()) throw Trouble(if (on == "gone") "Something else was started meanwhile." else on)
        return on != null
    }

    private suspend fun load(p: Play, at: Double, play: Boolean) {
        waiting = true
        try {
            val s = p.stream()
            if (now !== p) return
            stream = s
            trouble = null
            headers = s.headers
            exo.setPlaybackSpeed(if (s.live) 1f else p.speed ?: Set.speed)
            exo.skipSilenceEnabled = p.quiet
            Voice.even(p.even)
            session.setMediaButtonPreferences(buttons(p.back, p.ahead))
            exo.setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(if (p.sound) C.AUDIO_CONTENT_TYPE_SPEECH else C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
            // asked for afresh, it keeps the ones you've picked
            val w = if (chosen) wordsOn else if (Set.words) yours(s.words + found) else null
            if (w != null && w.at.isEmpty()) w.at = w.fetch?.let { f -> kotlinx.coroutines.withTimeoutOrNull(5_000) { runCatching { f() }.getOrNull() } }.orEmpty()
            if (now !== p) return
            wordsOn = w?.takeIf { it.at.isNotEmpty() || it.inside != null }
            choose(if (tubcal.core.Releases.metered()) Set.heightMobile else Set.height)
            exo.setMediaSource(source(p, s), if (s.live && at <= 0) C.TIME_UNSET else (at * 1000).toLong())
            exo.prepare()
            exo.playWhenReady = play
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            Log.w("tubcal", "opening ${p.id}", e)
            waiting = false
            trouble = e.words()
        }
    }

    private fun source(p: Play, s: Stream): MediaSource {
        val about = MediaMetadata.Builder().setTitle(p.title).setArtist(p.by).setArtworkUri(p.picture?.let(Uri::parse)).build()
        val rung = s.rungs.let { r -> r.find { it.height == asked } ?: r.filter { asked == 0 || it.height <= asked }.maxByOrNull { it.height } ?: r.minByOrNull { it.height } }
        val item = MediaItem.Builder().setMediaId(p.id).setUri(rung?.url ?: s.url).setMimeType(s.mime).setMediaMetadata(about).build()
        rung?.let { height = it.height }
        val main = if (s.manifest.isNotEmpty()) {
            val m = DashManifestParser().parse(Uri.parse("https://tubcal.invalid/manifest.mpd"), ByteArrayInputStream(s.manifest.toByteArray()))
            DashMediaSource.Factory(web).createMediaSource(m, item)
        } else DefaultMediaSourceFactory(anywhere, readers).createMediaSource(item)
        // the subtitles you've picked go along; another choice loads them anew
        val w = wordsOn?.takeIf { it.inside == null } ?: return main
        val format = Format.Builder().setSampleMimeType(if (w.at.endsWith(".vtt")) "text/vtt" else w.mime).setLabel(OURS).setLanguage(w.lang).setSelectionFlags(C.SELECTION_FLAG_DEFAULT).build()
        val read = ExtractorsFactory { arrayOf(SubtitleExtractor(DefaultSubtitleParserFactory().create(format), format)) }
        return MergingMediaSource(main, ProgressiveMediaSource.Factory(anywhere, read).setLoadErrorHandlingPolicy(Forgiving).createMediaSource(MediaItem.fromUri(w.at)))
    }

    /** Subtitles that don't come don't stop the picture. */
    private object Forgiving : DefaultLoadErrorHandlingPolicy(2)

    /** The shade's buttons and going on in the background are the session's service. */
    private fun connect() {
        if (controller != null) return
        controller = MediaController.Builder(Core.app, SessionToken(Core.app, ComponentName(Core.app, Sounding::class.java))).buildAsync()
    }

    fun toggle() = if (paused || over) resume() else pause()

    /** What the button does now, for those who hear it. */
    val does get() = if (over) "Play it again" else if (paused) "Play" else "Pause"
    fun pause() = exo.pause()

    fun resume() {
        val p = now ?: return
        if (trouble != null) return again()
        if (over) seek(0.0)
        if (exo.mediaItemCount == 0) {
            if (opening?.isActive != true) opening = Core.scope.launch { load(p, position, true) }
        } else {
            if (exo.playbackState == Player.STATE_IDLE) exo.prepare()
            exo.play()
        }
    }

    /** After it broke off: ask for it afresh. */
    fun again() {
        val p = now ?: return
        tries = 0
        trouble = null
        opening?.cancel()
        opening = Core.scope.launch { load(p, position, true) }
    }

    fun seek(to: Double) {
        over = false
        position = to.coerceIn(0.0, if (duration > 0) duration - 0.2 else to.coerceAtLeast(0.0))
        exo.seekTo((position * 1000).toLong())
    }

    fun jump(by: Double) = seek(position + by)

    /** Nothing plays any more. */
    fun close() {
        keep()
        opening?.cancel()
        ticking?.cancel()
        ticking = null
        now?.left()
        now = null
        stream = null
        queue.clear()
        cues = emptyList()
        exo.stop()
        exo.clearMediaItems()
        controller?.let(MediaController::releaseFuture)
        controller = null
        Sleep.off()
        Stage.closed()
    }

    fun next(): Play? = queue.firstOrNull() ?: now?.next()

    fun goNext() {
        val n = next() ?: return
        if (queue.firstOrNull() === n) queue.removeAt(0)
        play(n, show = false)
    }

    private fun done() {
        val p = now ?: return
        position = duration
        keep()
        p.ended()
        over = true
        if (Sleep.after) return Sleep.off()
        // something to hear is followed at once; a film leaves you a moment
        if (p.sound) {
            if (queue.isNotEmpty() || p.goesOn && p.next() != null) goNext()
        } else if (queue.isNotEmpty() || p.goesOn && Set.goOn && p.next() != null) Stage.count()
    }

    // ── how it's shown ──────────────────────────────────────────────────────

    fun speed(v: Float) {
        Set.speed = v
        exo.setPlaybackSpeed(v)
    }

    /** How what's on wants to be played has changed. */
    fun ways() {
        val p = now ?: return
        exo.setPlaybackSpeed(if (stream?.live == true) 1f else p.speed ?: Set.speed)
        exo.skipSilenceEnabled = p.quiet
        Voice.even(p.even)
        session.setMediaButtonPreferences(buttons(p.back, p.ahead))
    }

    /** For as long as a finger is held on the picture. */
    fun hurry(on: Boolean) = exo.setPlaybackSpeed(if (on) 2f else now?.speed ?: Set.speed)

    fun choose(h: Int) {
        asked = h
        if (stream?.rungs?.isNotEmpty() == true) return
        exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_VIDEO).setMaxVideoSize(Int.MAX_VALUE, if (h > 0) h else Int.MAX_VALUE).build()
    }

    /** You asked for this one, on this video. */
    fun pick(h: Int) {
        asked = h
        if (stream?.rungs?.isNotEmpty() == true) return afresh()
        val params = exo.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_VIDEO).setMaxVideoSize(Int.MAX_VALUE, Int.MAX_VALUE)
        if (h > 0) for (g in exo.currentTracks.groups.filter { it.type == C.TRACK_TYPE_VIDEO }) {
            val i = (0 until g.length).filter { g.getTrackFormat(it).height == h && g.isTrackSupported(it) }
            if (i.isNotEmpty()) params.addOverride(TrackSelectionOverride(g.mediaTrackGroup, i))
        }
        exo.trackSelectionParameters = params.build()
    }

    // ── subtitles ───────────────────────────────────────────────────────────

    /** The ones there are: in the video itself, with the stream, and what its room has found since. */
    val words get() = inside + stream?.words.orEmpty() + found
    private var inside by mutableStateOf<List<Words>>(emptyList())
    private var found by mutableStateOf<List<Words>>(emptyList())
    private var reading: Job? = null

    /** You picked them, or picked none. */
    private var chosen = false
    private const val OURS = "tubcal"

    private fun yours(all: List<Words>) = all.find { it.lang.isNotEmpty() && it.lang.startsWith(Set.lang) }

    fun words(w: Words?) {
        Set.words = w != null
        if (w != null && w.lang.isNotEmpty()) Set.lang = w.lang.substringBefore('-')
        chosen = true
        put(w)
    }

    /** Its room found more while it plays. */
    fun offer(p: Play, all: List<Words>) {
        if (now !== p) return
        found = all
        if (stream != null && Set.words && !chosen && wordsOn == null) yours(all)?.let(::put)
    }

    private fun put(w: Words?) {
        reading?.cancel()
        val p = now
        // from one in the video to another, or to none, nothing has to be read again
        val near = w?.inside != null || w == null
        if (near || w?.at?.isNotEmpty() == true) {
            wordsOn = w
            return if (near) steer() else afresh()
        }
        reading = Core.scope.launch {
            try {
                w!!.at = w.fetch!!()
                if (now !== p) return@launch
                wordsOn = w
                afresh()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (chosen) tubcal.core.Say.bad(e.words())
            }
        }
    }

    /** What the video itself has. Its own fit it best, so they come before others' in your language. */
    private fun within(t: Tracks) {
        // between two loads there are none
        if (t.isEmpty) return
        val own = t.groups.filter { g -> g.type == C.TRACK_TYPE_TEXT && g.length > 0 && g.isTrackSupported(0) }.map { it.mediaTrackGroup }.filter { g ->
            val f = g.getFormat(0)
            // pictures of words can't be drawn here
            f.label != OURS && listOf(f.sampleMimeType, f.codecs).none { m -> m != null && listOf("cea-", "pgs", "vobsub", "dvbsub").any { it in m } }
        }
        if (own != inside.mapNotNull { it.inside }) {
            inside = own.mapIndexed { i, g ->
                val f = g.getFormat(0)
                val lang = f.language.orEmpty()
                val name = java.util.Locale.forLanguageTag(lang).getDisplayLanguage(java.util.Locale.UK).takeIf { lang.isNotEmpty() && it != lang }.orEmpty()
                Words("in:$i", listOf(name, f.label.orEmpty().takeIf { !it.equals(name, true) }.orEmpty()).filter { it.isNotEmpty() }.joinToString(", ").ifEmpty { "Subtitles ${i + 1}" }, lang, "", "In the video").apply { inside = g }
            }
            val was = wordsOn?.takeIf { it.inside != null }?.url
            if (was != null) wordsOn = inside.find { it.url == was }
            if (Set.words && !chosen) yours(inside)?.let { wordsOn = it }
        }
        steer()
    }

    /** Only the ones you picked are shown, whatever the video would put on by itself. */
    private fun steer() {
        val on = wordsOn
        val group = on?.inside ?: exo.currentTracks.groups.map { it.mediaTrackGroup }.find { it.type == C.TRACK_TYPE_TEXT && it.getFormat(0).label == OURS }
        val new = exo.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_TEXT).setTrackTypeDisabled(C.TRACK_TYPE_TEXT, on == null)
        if (on != null && group != null) new.addOverride(TrackSelectionOverride(group, 0))
        if (on == null) cues = emptyList()
        new.build().let { if (it != exo.trackSelectionParameters) exo.trackSelectionParameters = it }
    }

    /** The same streams, put together another way, where it is. */
    private fun afresh() {
        val p = now ?: return
        val s = stream ?: return
        cues = emptyList()
        exo.setMediaSource(source(p, s), (position * 1000).toLong())
        exo.prepare()
    }

    // ── where it is ─────────────────────────────────────────────────────────

    private fun tick() {
        if (ticking?.isActive == true) return
        ticking = Core.scope.launch {
            var n = 0
            while (isActive) {
                if (exo.playbackState == Player.STATE_READY || exo.playbackState == Player.STATE_BUFFERING) {
                    position = exo.currentPosition / 1000.0
                    loaded = exo.bufferedPosition / 1000.0
                    exo.duration.takeIf { it != C.TIME_UNSET }?.let { duration = it / 1000.0 }
                    if (Set.skip && exo.isPlaying) stream?.skips?.find { position >= it.from && position < it.from + 1.5 }?.let { seek(it.to) }
                    if ((now?.short ?: 0.0) > 0 && duration > 60 && position >= duration - now!!.short && exo.isPlaying) {
                        exo.pause()
                        done()
                    }
                    if (++n % 20 == 0 && exo.isPlaying) keep()
                }
                delay(if (exo.isPlaying) 250 else 500)
            }
        }
    }

    private fun keep() {
        val p = now ?: return
        if (stream?.live == true || duration <= 0 && !p.sound || position <= 1) return
        if (p.kept) Places.at(p.module, p.item, position, duration)
        p.at(position, duration)
    }

    fun hush() {
        if (!paused) pause()
    }

    /** Nobody's looking: only the sound is fetched and worked out. */
    internal fun unseen(on: Boolean) {
        if (now?.sound != false) return
        exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_VIDEO, on).build()
    }
}

@OptIn(UnstableApi::class)
class Sounding : MediaSessionService() {
    override fun onCreate() {
        super.onCreate()
        setMediaNotificationProvider(DefaultMediaNotificationProvider.Builder(this).setChannelName(R.string.playing).build().apply { setSmallIcon(tubcal.R.drawable.mark) })
        addSession(Engine.session)
    }

    override fun onGetSession(c: MediaSession.ControllerInfo) = Engine.session

    override fun onTaskRemoved(root: android.content.Intent?) {
        // swiped away in the app switcher: a film stops, something to hear goes on
        if (Engine.now?.sound != true || Engine.paused) {
            Engine.close()
            stopSelf()
        }
    }
}

/** Quiet voices brought up to loud ones, by Android's own compressor. */
private object Voice {
    private var fx: android.media.audiofx.DynamicsProcessing? = null

    fun even(on: Boolean) {
        if (on == (fx != null)) return
        runCatching {
            fx?.release()
            fx = null
            if (on) fx = make()
        }.onFailure { Log.w("tubcal", "evening out voices", it) }
    }

    private fun make(): android.media.audiofx.DynamicsProcessing {
        val c = android.media.audiofx.DynamicsProcessing.Config.Builder(android.media.audiofx.DynamicsProcessing.VARIANT_FAVOR_FREQUENCY_RESOLUTION, 2, false, 0, true, 1, false, 0, true)
        val band = android.media.audiofx.DynamicsProcessing.MbcBand(true, 20_000f, 8f, 240f, 3.5f, -34f, 8f, -70f, 1f, 0f, 11f)
        val top = android.media.audiofx.DynamicsProcessing.Limiter(true, true, 0, 1f, 60f, 10f, -1.5f, 0f)
        val made = c.setMbcAllChannelsTo(android.media.audiofx.DynamicsProcessing.Mbc(true, true, 1).apply { setBand(0, band) }).setLimiterAllChannelsTo(top).build()
        return android.media.audiofx.DynamicsProcessing(0, Engine.exo.audioSessionId, made).apply { enabled = true }
    }
}

/** Quiet after a while: the sound sinks over the last seconds, and comes back as it was. */
object Sleep {
    /** When, in milliseconds; 0 is off. */
    var at by mutableStateOf(0L)
        private set

    /** At the end of what's on. */
    var after by mutableStateOf(false)
        private set
    private var job: Job? = null
    val on get() = at > 0 || after

    fun minutes(n: Int) {
        off()
        at = System.currentTimeMillis() + n * 60_000L
        job = Core.scope.launch {
            while (true) {
                val left = at - System.currentTimeMillis()
                if (left <= 0) break
                if (left < 12_000) Engine.exo.volume = left / 12_000f
                delay(if (left < 12_500) 100 else left - 12_000)
            }
            Engine.pause()
            at = 0
            delay(400)
            Engine.exo.volume = 1f
        }
    }

    fun end() {
        off()
        after = true
    }

    fun off() {
        job?.cancel()
        if (at > 0) Engine.exo.volume = 1f
        at = 0
        after = false
    }
}
