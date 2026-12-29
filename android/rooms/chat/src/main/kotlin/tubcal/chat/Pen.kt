package tubcal.chat

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID
import kotlin.math.max
import tubcal.BuildConfig
import tubcal.R
import tubcal.core.*
import tubcal.ui.*

/** Getting a file ready to go: a copy of its own, small enough, and in a form others can open. */
internal object Parcel {
    private const val MOST = 200L * 1024 * 1024
    private const val SIDE = 4096

    private fun folder() = File(Chat.parts, UUID.randomUUID().toString()).apply { mkdirs() }

    suspend fun take(from: Uri): Added = pack(Files.take(from, folder(), MOST))

    suspend fun pack(f: File): Added {
        val mime = io { Core.app.contentResolver.getType(Uri.fromFile(f)) } ?: android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(f.extension.lowercase()) ?: ""
        // a phone's own picture formats, which many others can't open
        val file = if (f.extension.lowercase() in setOf("heic", "heif", "avif")) io { runCatching { redraw(f) }.getOrDefault(f) } else f
        val said = Lib.ask("pack", "path" to file.path, "name" to file.name)
        val note = said.s("size")
        val warn = if (said.b("telling") && !said.b("stripped") && Set.strip) "It may still say where and when it was made" else ""
        if (said.b("video") || mime.startsWith("video/")) return io { film(file, note, warn) }
        val secs = if (mime.startsWith("audio/")) io { length(file) } else 0.0
        return Added(file.path, file.name, note, warn, said.b("picture"), secs)
    }

    private fun redraw(f: File): File {
        val b = ImageDecoder.decodeBitmap(ImageDecoder.createSource(f)) { d, info, _ ->
            d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val big = max(info.size.width, info.size.height)
            if (big > SIDE) d.setTargetSize(info.size.width * SIDE / big, info.size.height * SIDE / big)
        }
        val to = File(f.parentFile, "${f.nameWithoutExtension}.jpg")
        to.outputStream().use { b.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        f.delete()
        return to
    }

    private fun <T> asked(f: File, does: (MediaMetadataRetriever) -> T): T? = runCatching {
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(f.path)
            does(r)
        } finally {
            r.release()
        }
    }.getOrNull()

    private fun length(f: File) = asked(f) { it.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() }?.let { it / 1000.0 } ?: 0.0

    private fun film(f: File, note: String, warn: String): Added = asked(f) { r ->
        fun n(k: Int) = r.extractMetadata(k)?.toIntOrNull() ?: 0
        val turned = n(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION) % 180 != 0
        val w = n(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
        val h = n(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
        val still = r.getScaledFrameAtTime(-1, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 800, 800)?.let { b -> File(f.parentFile, "still.jpg").also { to -> to.outputStream().use { b.compress(Bitmap.CompressFormat.JPEG, 82, it) } }.path }
        Added(f.path, f.name, note, warn, false, n(MediaMetadataRetriever.METADATA_KEY_DURATION) / 1000.0, if (turned) h else w, if (turned) w else h, still ?: "")
    } ?: Added(f.path, f.name, note, warn, false)

    /** A photo, straight from the camera into the message. */
    fun camera(t: Talking) = Window.with(android.Manifest.permission.CAMERA, "Without the camera there's no photo to take.") {
        val f = File(folder(), "Photo ${java.time.LocalDateTime.now().format(java.time.format.DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss"))}.jpg")
        Window.ask(ActivityResultContracts.TakePicture(), FileProvider.getUriForFile(Core.app, "${BuildConfig.APPLICATION_ID}.files", f)) { if (it && f.length() > 0) t.add { listOf(pack(f)) } else f.parentFile?.deleteRecursively() }
    }

    fun pictures(t: Talking) = Window.ask(ActivityResultContracts.PickMultipleVisualMedia(10), PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) { l -> if (l.isNotEmpty()) t.add { l.map { take(it) } } }
    fun files(t: Talking) = Window.ask(ActivityResultContracts.OpenMultipleDocuments(), arrayOf("*/*")) { l -> if (l.isNotEmpty()) t.add { l.take(10).map { take(it) } } }
}

@Composable
internal fun Pen(t: Talking, h: Head, sent: () -> Unit) {
    var adds by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    // answering and changing bring the keyboard
    LaunchedEffect(t.reply, t.editing) { if ((t.reply != null || t.editing != null) && t.state == "open" && !Recorder.on) runCatching { focus.requestFocus() } }
    BackHandler(t.editing != null) { t.stop() }
    if (Recorder.on) return Recording(t, sent)
    Column(Modifier.fillMaxWidth().animateContentSize()) {
        t.people?.second?.takeIf { it.isNotEmpty() }?.let { l ->
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 7.dp), Arrangement.spacedBy(8.dp)) {
                l.forEach { p ->
                    Row(Modifier.background(ink.raised, CircleShape).border(1.dp, ink.rule, CircleShape).press(CircleShape) { t.name(p) }.padding(start = 5.dp, end = 13.dp, top = 5.dp, bottom = 5.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                        Who(p.face, p.id, 28.dp)
                        Text(p.name, style = Type.small, maxLines = 1)
                    }
                }
            }
        }
        val about = t.reply
        if (about != null || t.editing != null) Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 6.dp, top = 8.dp), Arrangement.spacedBy(11.dp), Alignment.CenterVertically) {
            Glyph(if (t.editing != null) R.drawable.ic_pencil else R.drawable.ic_reply, 16.dp, ink.ink3)
            Column(Modifier.weight(1f)) {
                Text(if (t.editing != null) "Editing your message" else if (about!!.who == "You") "Replying to yourself" else "Replying to ${about.who}", color = ink.ink2, style = Type.tiny.copy(fontWeight = FontWeight.W600))
                if (about != null && t.editing == null) Text(about.words, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            RoundButton(R.drawable.ic_x, "Leave it", size = 40.dp) { t.stop() }
        }
        if (t.files.isNotEmpty() || t.adding) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            t.files.forEach { f -> Tray(f) { t.files.remove(f) } }
            if (t.adding) Box(Modifier.size(72.dp), Alignment.Center) { Turning() }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 7.dp), Arrangement.spacedBy(4.dp), Alignment.Bottom) {
            RoundButton(R.drawable.ic_plus, "Add a file or a picture", size = 48.dp, on = t.editing == null) { adds = true }
            val style = Type.body.copy(color = ink.ink, fontSize = 15.5.sp * Set.scale, lineHeight = 21.sp * Set.scale)
            BasicTextField(
                t.text, t::write, Modifier.weight(1f).focusRequester(focus), textStyle = style, maxLines = 7, cursorBrush = SolidColor(ink.shu),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            ) { inner ->
                val shape = RoundedCornerShape(24.dp)
                Box(Modifier.background(ink.sunken, shape).border(1.dp, ink.rule, shape).heightIn(min = 48.dp).padding(horizontal = 17.dp, vertical = 13.dp), Alignment.CenterStart) {
                    if (t.text.text.isEmpty()) Text(h.hint, color = ink.ink3, style = style.copy(color = ink.ink3), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    inner()
                }
            }
            val writes = t.text.text.isNotBlank() || t.files.isNotEmpty() || t.editing != null || t.sending || t.adding
            AnimatedContent(writes, transitionSpec = { fadeIn() + scaleIn(initialScale = 0.7f) togetherWith fadeOut() + scaleOut(targetScale = 0.7f) }, label = "send") { w ->
                if (w) Box(Modifier.size(48.dp).background(ink.paper, CircleShape).graphicsLayer { alpha = if (t.ready || t.sending) 1f else 0.5f }.press(CircleShape, on = t.ready && !h.held, label = if (t.editing != null) "Save the change" else "Send") { t.send(sent) }, Alignment.Center) {
                    if (t.sending) Turning(20.dp, ink.paperInk) else Glyph(if (t.editing != null) R.drawable.ic_check else R.drawable.ic_send_horizontal, 20.dp, ink.paperInk, label = if (t.editing != null) "Save the change" else "Send")
                } else RoundButton(R.drawable.ic_mic, "Say it", size = 48.dp, on = !h.held) { Window.with(android.Manifest.permission.RECORD_AUDIO, "Without the microphone there's nothing to record.") { Recorder.start() } }
            }
        }
    }
    if (adds) Sheet({ adds = false }) { close ->
        Line("Pictures and videos", R.drawable.ic_image) { close { Parcel.pictures(t) } }
        Line("Take a photo", R.drawable.ic_camera) { close { Parcel.camera(t) } }
        Line("A file", R.drawable.ic_file, "Up to 200 MB") { close { Parcel.files(t) } }
        if (Set.strip) Text("Where and when a picture was taken is removed before it's sent.", Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), ink.ink3, style = Type.tiny)
    }
}

/** A file that's waiting to go. */
@Composable
private fun Tray(f: Added, drop: () -> Unit) = Row(Modifier.widthIn(max = 270.dp).background(ink.raised, RoundedCornerShape(Round.m)).border(1.dp, ink.rule, RoundedCornerShape(Round.m)).padding(start = 7.dp, top = 7.dp, bottom = 7.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
    val shows = f.still.ifEmpty { if (f.picture) f.path else "" }
    if (shows.isNotEmpty()) Picture(File(shows), Modifier.size(56.dp), RoundedCornerShape(Round.s))
    else Box(Modifier.size(56.dp).clip(RoundedCornerShape(Round.s)).background(ink.sunken), Alignment.Center) { Glyph(R.drawable.ic_file, 20.dp, ink.ink2) }
    Column(Modifier.weight(1f, fill = false)) {
        Text(f.name, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(listOf(f.note, Fmt.length(f.secs)).filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.tiny)
        if (f.warn.isNotEmpty()) Text(f.warn, color = ink.shu, style = Type.tiny.copy(fontSize = 11.sp, lineHeight = 14.sp), maxLines = 2)
    }
    RoundButton(R.drawable.ic_x, "Leave ${f.name} out", size = 36.dp, does = drop)
}

/** Talking: the shape of your voice, and two ways out. */
@Composable
private fun Recording(t: Talking, sent: () -> Unit) {
    BackHandler { Recorder.drop() }
    // the screen stays on, or Android takes the microphone away
    DisposableEffect(Unit) {
        Window.stayAwake(true)
        onDispose { Window.stayAwake(false) }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 7.dp).height(48.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        RoundButton(R.drawable.ic_trash_2, "Throw it away", size = 48.dp, tint = ink.shu) { Recorder.drop() }
        Dot(ink.shu, size = 9.dp)
        Text(Fmt.length(Recorder.secs).ifEmpty { "0:00" }, Modifier.width(44.dp), style = Type.small.copy(fontWeight = FontWeight.W600))
        val c = ink.ink2
        Box(Modifier.weight(1f).height(32.dp).drawBehind {
            val step = 4.5.dp.toPx()
            val n = (size.width / step).toInt()
            val last = Recorder.wave.takeLast(n)
            last.forEachIndexed { i, v ->
                val tall = v.coerceIn(0.06f, 1f) * size.height
                drawRoundRect(c, Offset(size.width - (last.size - i) * step, (size.height - tall) / 2), Size(step * 0.55f, tall), CornerRadius(step))
            }
        })
        Box(Modifier.size(48.dp).background(ink.paper, CircleShape).press(CircleShape, label = "Send") {
            Recorder.send(t.reply?.event) {
                if (t.reply != null) t.stop()
                sent()
            }
        }, Alignment.Center) { Glyph(R.drawable.ic_send_horizontal, 20.dp, ink.paperInk, label = "Send") }
    }
}
