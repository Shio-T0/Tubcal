package tubcal.ui

import android.content.ContentValues
import android.content.Intent
import android.graphics.BitmapFactory
import android.provider.MediaStore
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import java.io.File
import kotlin.math.abs
import kotlinx.coroutines.launch
import okhttp3.Request
import tubcal.BuildConfig
import tubcal.R
import tubcal.core.Core
import tubcal.core.Net
import tubcal.core.Say
import tubcal.core.Trouble
import tubcal.core.io

/** A picture to look at: an address, a file or its bytes, with what's said about it. One that isn't on the web says how to `load` it, to keep or share it. */
class Shot(val data: Any, val words: String = "", val referer: String? = null, val name: String = "", val load: (suspend () -> ByteArray)? = null)

/** Pictures over the whole window: pinch or tap twice to come closer, sideways for the next, down to put it away. */
object Viewer {
    internal var shots by mutableStateOf<List<Shot>>(emptyList())
    internal var from = 0
    val open get() = shots.isNotEmpty()

    fun show(all: List<Shot>, at: Int = 0) {
        from = at.coerceIn(0, (all.size - 1).coerceAtLeast(0))
        shots = all
    }

    fun show(url: String, words: String = "", referer: String? = null) = show(listOf(Shot(url, words, referer)))
    fun close() {
        shots = emptyList()
    }

    private suspend fun bytes(s: Shot): ByteArray = s.load?.invoke() ?: io {
        when (val d = s.data) {
            is ByteArray -> d
            is File -> d.readBytes()
            is String -> if (d.startsWith("/")) File(d).readBytes() else {
                val r = Request.Builder().url(d).header("User-Agent", if ("wikimedia.org" in d) Net.AGENT else Net.BROWSER)
                s.referer?.let { r.header("Referer", it) }
                Net.call(r.build()).use { if (it.isSuccessful) it.peekBody(60_000_000).bytes() else throw Trouble("The picture couldn't be loaded (${it.code}).") }
            }
            else -> throw Trouble("This picture can't be copied.")
        }
    }

    /** What it is by its own first bytes, whatever its name says. */
    private fun kind(b: ByteArray): Pair<String, String> {
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(b, 0, b.size, o)
        val mime = o.outMimeType ?: throw Trouble("Android can't open this kind of picture.")
        return mime to when (mime) { "image/jpeg" -> "jpg"; "image/png" -> "png"; "image/webp" -> "webp"; "image/gif" -> "gif"; else -> mime.substringAfter('/') }
    }

    private fun name(s: Shot, end: String) = s.name.ifEmpty { (s.data as? String)?.substringBefore('?')?.substringAfterLast('/')?.let(android.net.Uri::decode) ?: "" }
        .substringBeforeLast('.').replace(Regex("[^\\p{L}\\p{N} ._()-]"), " ").trim().take(80).ifEmpty { "Picture" } + ".$end"

    internal fun keep(s: Shot) = Core.scope.launch {
        val b = bytes(s)
        val (mime, end) = kind(b)
        io {
            val r = Core.app.contentResolver
            val v = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name(s, end))
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "Pictures/Tubcal")
            }
            val at = r.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v) ?: throw Trouble("Android couldn't save the picture.")
            r.openOutputStream(at)!!.use { it.write(b) }
        }
        Say.it("Saved to your pictures, under Tubcal")
    }.let {}

    internal fun share(s: Shot) = Core.scope.launch {
        val b = bytes(s)
        val (mime, end) = kind(b)
        val f = File(Core.app.cacheDir, "shared/${name(s, end)}")
        io {
            f.parentFile?.deleteRecursively()
            f.parentFile?.mkdirs()
            f.writeBytes(b)
        }
        val uri = androidx.core.content.FileProvider.getUriForFile(Core.app, "${BuildConfig.APPLICATION_ID}.files", f)
        Window.start(Intent.createChooser(Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION).apply { clipData = android.content.ClipData.newRawUri("", uri) }, null))
    }.let {}
}

@Composable
internal fun ViewerPage() {
    val all = Viewer.shots
    if (all.isEmpty()) return
    val scope = rememberCoroutineScope()
    val here = remember { Animatable(0f) }
    val down = remember { mutableFloatStateOf(0f) }
    var bars by remember { mutableStateOf(true) }
    var close by remember { mutableFloatStateOf(1f) }
    val pager = rememberPagerState(Viewer.from) { all.size }
    fun away() = scope.launch {
        here.animateTo(0f, tween(160))
        Viewer.close()
    }.let {}
    LaunchedEffect(Unit) { here.animateTo(1f, tween(200)) }
    BackHandler { away() }
    Window.LightBars(true, true)
    Box(Modifier.fillMaxSize().graphicsLayer { alpha = here.value }.background(Color.Black.copy(alpha = (1f - abs(down.floatValue) / 1400f).coerceIn(0.3f, 1f)))) {
        HorizontalPager(pager, Modifier.fillMaxSize(), userScrollEnabled = close <= 1.01f, pageSpacing = 24.dp) { i ->
            Closer(all[i], i == pager.settledPage, down, { close = it }, { bars = !bars }, ::away)
        }
        val shot = all[pager.currentPage.coerceIn(0, all.size - 1)]
        if (bars && down.floatValue == 0f) {
            Row(Modifier.fillMaxWidth().background(Color(0x80000000)).statusBarsPadding().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                RoundButton(R.drawable.ic_x, "Close", tint = Color.White) { away() }
                Text(if (all.size > 1) "${pager.currentPage + 1} of ${all.size}" else "", Modifier.weight(1f).padding(horizontal = 6.dp), Color(0xCCFFFFFF), style = Type.small)
                RoundButton(R.drawable.ic_download, "Save to your pictures", tint = Color.White) { Viewer.keep(shot) }
                RoundButton(R.drawable.ic_share, "Share", tint = Color.White) { Viewer.share(shot) }
            }
            if (shot.words.isNotEmpty()) Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Color(0x99000000)).navigationBarsPadding().padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(4.dp)) {
                Text(shot.words, color = Color(0xE6FFFFFF), style = Type.small, maxLines = 6, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** One picture, that comes closer under two fingers. */
@Composable
private fun Closer(s: Shot, here: Boolean, down: androidx.compose.runtime.MutableFloatState, told: (Float) -> Unit, tap: () -> Unit, away: () -> Unit) {
    val scope = rememberCoroutineScope()
    var scale by remember { mutableFloatStateOf(1f) }
    var at by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(here) {
        if (!here) {
            scale = 1f
            at = Offset.Zero
        } else told(scale)
    }
    val context = LocalContext.current
    Box(
        Modifier.fillMaxSize()
            .pointerInput(Unit) {
                detectTapGestures(onTap = { tap() }, onDoubleTap = { p ->
                    val from = scale
                    val to = if (scale > 1.2f) 1f else 2.6f
                    val mid = Offset(size.width / 2f, size.height / 2f)
                    val start = at
                    val end = if (to == 1f) Offset.Zero else (mid - p) * (to - 1f)
                    scope.launch {
                        Animatable(0f).animateTo(1f, tween(240, easing = Calm.ease)) {
                            scale = from + (to - from) * value
                            at = start + (end - start) * value
                        }
                        told(to)
                    }
                })
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    var way = 0 // 1 sideways, which is the pager's; 2 down, to put it away
                    var gone = Offset.Zero
                    do {
                        val e = awaitPointerEvent()
                        val fingers = e.changes.count { it.pressed }
                        val pan = e.calculatePan()
                        if (fingers > 1 || scale > 1.01f) {
                            val zoom = e.calculateZoom()
                            val new = (scale * zoom).coerceIn(1f, 6f)
                            val mid = Offset(size.width / 2f, size.height / 2f)
                            val c = if (fingers > 1) e.calculateCentroid(false) - mid else Offset.Zero
                            val room = Offset(size.width * (new - 1) / 2, size.height * (new - 1) / 2)
                            val to = (at - c) * (new / scale) + c + pan
                            at = Offset(to.x.coerceIn(-room.x, room.x), to.y.coerceIn(-room.y, room.y))
                            scale = new
                            told(new)
                            e.changes.forEach { if (it.positionChanged()) it.consume() }
                        } else if (fingers == 1) {
                            gone += pan
                            if (way == 0 && gone.getDistance() > viewConfiguration.touchSlop) way = if (abs(gone.y) > abs(gone.x) * 1.4f) 2 else 1
                            if (way == 2) {
                                down.floatValue += pan.y
                                e.changes.forEach { if (it.positionChanged()) it.consume() }
                            }
                        }
                    } while (e.changes.any { it.pressed })
                    if (way == 2) {
                        if (abs(down.floatValue) > size.height * 0.14f) away()
                        else scope.launch { Animatable(down.floatValue).animateTo(0f, tween(200)) { down.floatValue = value } }
                    }
                }
            },
        Alignment.Center,
    ) {
        AsyncImage(
            remember(s) { picture(context, s.data, s.referer) }, s.words.ifEmpty { "Picture" },
            Modifier.fillMaxSize().graphicsLayer {
                scaleX = scale
                scaleY = scale
                translationX = at.x
                translationY = at.y + down.floatValue
            }, contentScale = ContentScale.Fit,
        )
    }
}
