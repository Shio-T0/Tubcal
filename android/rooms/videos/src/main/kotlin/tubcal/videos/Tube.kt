// YouTube, read the way its own pages are, without an account: NewPipe's extractor
// does the reading, and this turns what it finds into Tubcal's own entries.
package tubcal.videos

import android.media.MediaCodecList
import android.util.Xml
import androidx.media3.common.MimeTypes
import java.time.OffsetDateTime
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runInterruptible
import kotlinx.serialization.json.JsonObject
import okhttp3.RequestBody.Companion.toRequestBody
import org.schabi.newpipe.extractor.Image
import org.schabi.newpipe.extractor.InfoItem
import org.schabi.newpipe.extractor.ListExtractor.InfoItemsPage
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.Page
import org.schabi.newpipe.extractor.ServiceList.YouTube
import org.schabi.newpipe.extractor.channel.ChannelInfo
import org.schabi.newpipe.extractor.channel.ChannelInfoItem
import org.schabi.newpipe.extractor.channel.tabs.ChannelTabInfo
import org.schabi.newpipe.extractor.comments.CommentsInfo
import org.schabi.newpipe.extractor.comments.CommentsInfoItem
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.exceptions.AgeRestrictedContentException
import org.schabi.newpipe.extractor.exceptions.ContentNotAvailableException
import org.schabi.newpipe.extractor.exceptions.ExtractionException
import org.schabi.newpipe.extractor.exceptions.GeographicRestrictionException
import org.schabi.newpipe.extractor.exceptions.PaidContentException
import org.schabi.newpipe.extractor.exceptions.PrivateContentException
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException
import org.schabi.newpipe.extractor.exceptions.SignInConfirmNotBotException
import org.schabi.newpipe.extractor.exceptions.UnsupportedContentInCountryException
import org.schabi.newpipe.extractor.exceptions.YoutubeMusicPremiumContentException
import org.schabi.newpipe.extractor.linkhandler.ListLinkHandler
import org.schabi.newpipe.extractor.localization.ContentCountry
import org.schabi.newpipe.extractor.localization.Localization
import org.schabi.newpipe.extractor.playlist.PlaylistInfo
import org.schabi.newpipe.extractor.playlist.PlaylistInfoItem
import org.schabi.newpipe.extractor.search.SearchInfo
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeChannelTabLinkHandlerFactory
import org.schabi.newpipe.extractor.stream.AudioStream
import org.schabi.newpipe.extractor.stream.AudioTrackType
import org.schabi.newpipe.extractor.stream.DeliveryMethod
import org.schabi.newpipe.extractor.stream.StreamInfo
import org.schabi.newpipe.extractor.stream.StreamInfoItem
import org.schabi.newpipe.extractor.stream.StreamType
import org.schabi.newpipe.extractor.stream.VideoStream
import org.xmlpull.v1.XmlPullParser
import tubcal.core.Net
import tubcal.core.Trouble
import tubcal.core.of
import tubcal.player.Frames
import tubcal.player.Mark
import tubcal.player.Stream
import tubcal.player.Words

object Tube {
    private const val SITE = "https://www.youtube.com"

    private val ready by lazy {
        NewPipe.init(Web, Localization("en", "GB"), ContentCountry(Locale.getDefault().country.ifEmpty { "US" }))
        true
    }

    private object Web : Downloader() {
        override fun execute(r: org.schabi.newpipe.extractor.downloader.Request): org.schabi.newpipe.extractor.downloader.Response {
            val b = okhttp3.Request.Builder().url(r.url()).method(r.httpMethod(), r.dataToSend()?.toRequestBody())
            b.header("User-Agent", Net.BROWSER)
            r.headers().forEach { (k, all) ->
                b.removeHeader(k)
                all.forEach { b.addHeader(k, it) }
            }
            Net.http.newCall(b.build()).execute().use { a ->
                if (a.code == 429) throw ReCaptchaException("asked too often", r.url())
                return org.schabi.newpipe.extractor.downloader.Response(a.code, a.message, a.headers.toMultimap(), a.body.string(), a.request.url.toString())
            }
        }
    }

    /** One thing asked of YouTube, off the main thread; what went wrong comes back in words. */
    private suspend fun <T> ask(does: () -> T): T = try {
        runInterruptible(Dispatchers.IO) {
            check(ready)
            does()
        }
    } catch (e: ExtractionException) {
        android.util.Log.w("tubcal", "youtube", e)
        throw Trouble(
            when (e) {
                is AgeRestrictedContentException -> "This video is age-restricted, and YouTube only plays it for signed-in adults."
                is PrivateContentException -> "This video is private."
                is PaidContentException -> "This video has to be paid for on YouTube."
                is YoutubeMusicPremiumContentException -> "This needs YouTube Music Premium."
                is GeographicRestrictionException, is UnsupportedContentInCountryException -> "This video isn't available in your country."
                is SignInConfirmNotBotException -> "YouTube is asking this connection to sign in. Try again later or on another network."
                is ReCaptchaException -> "YouTube is refusing this connection for now. Try again later."
                is ContentNotAvailableException -> said(e.message)
                else -> "YouTube's answer couldn't be read. You may need a newer version of Tubcal."
            },
        )
    }

    /** YouTube's own words for why not, out of the error they come in: `Got error LOGIN_REQUIRED: "Sign in to confirm your age"`. */
    internal fun said(m: String?): String {
        val own = m?.substringAfter('"', "")?.substringBeforeLast('"', "")?.ifEmpty { null } ?: m?.takeIf { "error" !in it.lowercase() } ?: ""
        return when {
            "age" in own.lowercase().split(' ', '.', ',') || "inappropriate" in own.lowercase() -> "This video is age-restricted, and YouTube only plays it for signed-in adults."
            "not a bot" in own.lowercase() -> "YouTube is asking this connection to sign in. Try again later or on another network."
            own.isEmpty() || own.length > 160 -> "This video isn't available."
            else -> own
        }
    }

    // ── entries ─────────────────────────────────────────────────────────────

    fun thumb(id: String) = "https://i.ytimg.com/vi/$id/hqdefault.jpg"

    /** Large enough for a phone's width, where there is one. */
    fun large(id: String) = "https://i.ytimg.com/vi/$id/hq720.jpg"

    private val idIn = Regex("(?:v=|youtu\\.be/|/shorts/|/live/|/embed/)([\\w-]{11})(?:[^\\w-]|$)")
    private val channelIn = Regex("/channel/(UC[\\w-]{22})")
    fun videoOf(url: String) = idIn.find(url)?.groupValues?.get(1)
    fun channelOf(url: String?) = url?.let { channelIn.find(it)?.groupValues?.get(1) } ?: ""
    fun best(images: List<Image>, over: Int = 160) = images.sortedBy { it.width }.let { l -> l.find { it.width >= over } ?: l.lastOrNull() }?.url ?: ""

    fun item(id: String, title: String, by: String, channel: String, at: Long? = null, views: Long? = null, length: Long? = null, live: String? = null, words: String? = null, short: Boolean = false): JsonObject = of(
        "id" to "yt:$id", "platform" to "youtube", "title" to title, "source" to by, "author" to by, "url" to "$SITE/watch?v=$id", "thumbnail" to thumb(id), "published_at" to at, "score" to views,
        "extra" to of("video_id" to id, "channel_id" to channel, "length_seconds" to length, "view_count" to views, "live_status" to live, "description" to words, "short" to (if (short) true else null)),
    )

    private fun live(t: StreamType) = if (t == StreamType.LIVE_STREAM || t == StreamType.AUDIO_LIVE_STREAM) "is_live" else null

    private fun video(i: StreamInfoItem, by: String, channel: String): JsonObject? {
        val id = videoOf(i.url) ?: return null
        val at = i.uploadDate?.instant?.epochSecond
        val soon = at != null && at > System.currentTimeMillis() / 1000 + 60
        return item(id, i.name, i.uploaderName?.ifEmpty { null } ?: by, channelOf(i.uploaderUrl).ifEmpty { channel }, at, i.viewCount.takeIf { it >= 0 }, i.duration.takeIf { it > 0 }, if (soon) "is_upcoming" else live(i.streamType))
    }

    fun item(i: InfoItem, by: String = "", channel: String = ""): JsonObject? = when (i) {
        is StreamInfoItem -> video(i, by, channel)
        is ChannelInfoItem -> channelOf(i.url).ifEmpty { null }?.let {
            of("kind" to "ytchannel", "id" to it, "title" to i.name, "subscribers" to i.subscriberCount.takeIf { n -> n > 0 }, "about" to i.description, "thumbnail" to best(i.thumbnails))
        }
        is PlaylistInfoItem -> i.url.substringAfter("list=", "").substringBefore('&').ifEmpty { null }?.let {
            of("kind" to "playlist", "id" to it, "title" to i.name, "by" to i.uploaderName, "count" to i.streamCount.takeIf { n -> n > 0 }, "thumbnail" to best(i.thumbnails, 300))
        }
        else -> null
    }

    // ── asking ──────────────────────────────────────────────────────────────

    suspend fun video(id: String): StreamInfo = ask { StreamInfo.getInfo(YouTube, "$SITE/watch?v=$id") }

    class Slice(val items: List<JsonObject>, val next: Any?)

    /** `kind`: "all", "videos", "channels", "playlists". */
    suspend fun search(words: String, kind: String, after: Any?): Slice = ask {
        val q = YouTube.searchQHFactory.fromQuery(words, listOf(kind), "")
        if (after == null) SearchInfo.getInfo(YouTube, q).let { Slice(it.relatedItems.mapNotNull { i -> item(i) }, it.nextPage) }
        else SearchInfo.getMoreItems(YouTube, q, after as Page).slice { item(it) }
    }

    suspend fun suggest(words: String): List<String> = ask { YouTube.suggestionExtractor.suggestionList(words) }

    private fun <T : InfoItem> InfoItemsPage<T>.slice(of: (T) -> JsonObject?) = Slice(items.mapNotNull(of), nextPage)

    /** By its id, its @name or its page's address. */
    suspend fun channel(which: String): ChannelInfo {
        val w = which.trim()
        val url = when {
            w.startsWith("UC") && w.length == 24 -> "$SITE/channel/$w"
            w.startsWith("@") -> "$SITE/$w"
            "://" in w -> w
            else -> throw Trouble("That isn't a channel link.")
        }
        return ask { ChannelInfo.getInfo(YouTube, url) }
    }

    private fun tab(channel: String, tab: String): ListLinkHandler = YoutubeChannelTabLinkHandlerFactory.getInstance().fromQuery("channel/$channel", listOf(tab), "")

    /** `tab`: "videos", "shorts", "livestreams", "playlists". */
    suspend fun tab(channel: String, name: String, tab: String, after: Any?): Slice = ask {
        val h = tab(channel, tab)
        if (after == null) ChannelTabInfo.getInfo(YouTube, h).let { Slice(it.relatedItems.mapNotNull { i -> item(i, name, channel) }, it.nextPage) }
        else ChannelTabInfo.getMoreItems(YouTube, h, after as Page).slice { item(it, name, channel) }
    }

    suspend fun playlist(id: String): PlaylistInfo = ask { PlaylistInfo.getInfo(YouTube, "$SITE/playlist?list=$id") }
    suspend fun playlist(id: String, after: Any): Slice = ask { PlaylistInfo.getMoreItems(YouTube, "$SITE/playlist?list=$id", after as Page).slice { item(it) } }

    class Said(val items: List<CommentsInfoItem>, val next: Any?, val count: Int, val off: Boolean)

    suspend fun comments(id: String, after: Any?): Said = ask {
        val url = "$SITE/watch?v=$id"
        if (after == null) CommentsInfo.getInfo(YouTube, url).let { Said(it.relatedItems, it.nextPage, it.commentsCount, it.isCommentsDisabled) }
        else CommentsInfo.getMoreItems(YouTube, url, after as Page).let { Said(it.items, it.nextPage, 0, false) }
    }

    /** A channel's last fifteen, with the hour of each. */
    suspend fun newest(channel: String): List<JsonObject> {
        val xml = Net.text("$SITE/feeds/videos.xml?channel_id=$channel", Net.BROWSER)
        return runInterruptible(Dispatchers.Default) { read(xml, channel) }
    }

    private fun read(xml: String, channel: String): List<JsonObject> {
        // names come without their namespace here: media:title is a second "title", with the same words
        val x = Xml.newPullParser().apply { setInput(xml.reader()) }
        val out = mutableListOf<JsonObject>()
        var id = ""
        var title = ""
        var by = ""
        var at = 0L
        var words = ""
        var views: Long? = null
        var short = false
        var inside = false
        while (x.next() != XmlPullParser.END_DOCUMENT) {
            if (x.eventType == XmlPullParser.START_TAG) when (x.name) {
                "entry" -> {
                    inside = true
                    id = ""; title = ""; by = ""; words = ""; at = 0; views = null; short = false
                }
                "videoId" -> id = x.nextText()
                "title" -> if (inside) title = x.nextText()
                "link" -> if (inside && x.getAttributeValue(null, "href").orEmpty().contains("/shorts/")) short = true
                "name" -> if (inside) by = x.nextText()
                "published" -> if (inside) at = runCatching { OffsetDateTime.parse(x.nextText()).toEpochSecond() }.getOrDefault(0)
                "description" -> words = x.nextText().take(400)
                "statistics" -> views = x.getAttributeValue(null, "views")?.toLongOrNull()
            } else if (x.eventType == XmlPullParser.END_TAG && x.name == "entry") {
                inside = false
                if (id.length == 11) out += item(id, title, by, channel, at, views, words = words, short = short)
            }
        }
        return out
    }

    // ── playing ─────────────────────────────────────────────────────────────

    /** What this phone shows without burning its battery: hardware reads these. */
    private val hard: kotlin.collections.Set<String> by lazy {
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { !it.isEncoder && it.isHardwareAccelerated }.flatMap { it.supportedTypes.toList() }.mapTo(HashSet()) { it.lowercase() }
    }

    fun stream(i: StreamInfo): Stream {
        val marks = i.streamSegments.map { Mark(it.startTimeSeconds.toDouble(), it.title) }
        val words = i.subtitles.sortedBy { it.isAutoGenerated }.map { Words(it.content, it.displayLanguageName + if (it.isAutoGenerated) " (auto-generated)" else "", it.languageTag, MimeTypes.APPLICATION_TTML) }
        val frames = i.previewFrames.filter { it.frameWidth <= 340 }.maxByOrNull { it.frameWidth }?.let {
            Frames(it.urls, it.framesPerPageX, it.framesPerPageY, it.frameWidth, it.frameHeight, it.totalCount, it.durationPerFrame / 1000.0)
        }
        val hls = i.hlsUrl.orEmpty()
        if (live(i.streamType) != null) {
            if (hls.isEmpty()) throw Trouble("The stream couldn't be opened.")
            return Stream(hls, mime = MimeTypes.APPLICATION_M3U8, live = true)
        }
        val manifest = manifest(i)
        if (manifest != null) return Stream(manifest = manifest, words = words, marks = marks, frames = frames)
        if (hls.isNotEmpty()) return Stream(hls, mime = MimeTypes.APPLICATION_M3U8, words = words, marks = marks, frames = frames)
        val v = i.videoStreams.filter { it.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP && it.isUrl }.maxByOrNull { it.height } ?: throw Trouble("YouTube sent no format this phone can play.")
        return Stream(v.content, words = words, marks = marks, frames = frames)
    }

    private fun esc(s: String) = s.replace("&", "&amp;").replace("\"", "&quot;").replace("<", "&lt;")

    /** The separate pictures and sounds YouTube has of it, written up as one stream that changes size as it goes. */
    private fun manifest(i: StreamInfo): String? {
        fun whole(v: VideoStream) = v.isUrl && v.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP && v.indexEnd > 0 && v.initEnd > 0 && !v.codec.isNullOrEmpty()
        val all = i.videoOnlyStreams.filter(::whole)
        fun kind(start: String) = all.filter { it.codec.startsWith(start) }
        val avc = kind("avc1")
        val top = avc.maxOfOrNull { it.height } ?: 0
        val set = listOf("av01" to MimeTypes.VIDEO_AV1, "vp" to MimeTypes.VIDEO_VP9).filter { it.second.lowercase() in hard }.map { kind(it.first) }.firstOrNull { l -> l.isNotEmpty() && l.maxOf { it.height } >= top }
            ?: avc.ifEmpty { kind("vp").ifEmpty { all } }
        // the creator's own voice, not a dub; the best of each kind
        val sounds = i.audioStreams.filter { it.isUrl && it.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP && it.indexEnd > 0 && !it.codec.isNullOrEmpty() }
        val own = sounds.filter { it.audioTrackType == null || it.audioTrackType == AudioTrackType.ORIGINAL }.ifEmpty { sounds }
        val sound = own.maxByOrNull(AudioStream::getAverageBitrate) ?: return null
        if (set.isEmpty()) return null
        val long = "PT${i.duration.coerceAtLeast(1)}S"
        return buildString {
            append("<?xml version=\"1.0\" encoding=\"UTF-8\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" profiles=\"urn:mpeg:dash:profile:full:2011\" type=\"static\" minBufferTime=\"PT1.5S\" mediaPresentationDuration=\"$long\"><Period>")
            append("<AdaptationSet id=\"0\" contentType=\"video\" mimeType=\"${set[0].format?.mimeType ?: "video/mp4"}\" subsegmentAlignment=\"true\">")
            set.distinctBy { it.height to it.fps }.forEach { v ->
                append("<Representation id=\"${v.itag}\" codecs=\"${esc(v.codec)}\" bandwidth=\"${v.bitrate.coerceAtLeast(1)}\" width=\"${v.width}\" height=\"${v.height}\" frameRate=\"${v.fps.coerceAtLeast(1)}\"><BaseURL>${esc(v.content)}</BaseURL><SegmentBase indexRange=\"${v.indexStart}-${v.indexEnd}\"><Initialization range=\"${v.initStart}-${v.initEnd}\"/></SegmentBase></Representation>")
            }
            append("</AdaptationSet><AdaptationSet id=\"1\" contentType=\"audio\" mimeType=\"${sound.format?.mimeType ?: "audio/mp4"}\" subsegmentAlignment=\"true\">")
            append("<Representation id=\"${sound.itag}\" codecs=\"${esc(sound.codec)}\" bandwidth=\"${sound.bitrate.coerceAtLeast(1)}\"><BaseURL>${esc(sound.content)}</BaseURL><SegmentBase indexRange=\"${sound.indexStart}-${sound.indexEnd}\"><Initialization range=\"${sound.initStart}-${sound.initEnd}\"/></SegmentBase></Representation>")
            append("</AdaptationSet></Period></MPD>")
        }
    }
}
