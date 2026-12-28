package tubcal.mail

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.content.Intent
import android.net.Uri
import android.text.format.DateFormat
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.Calendar
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

@Serializable
data class Person(val name: String = "", val addr: String) {
    val shown get() = name.ifEmpty { addr }
    val fine get() = plausible.matches(addr)

    companion object {
        private val plausible = Regex("[^\\s@<>\",;]+@[^\\s@<>\",;]+\\.[^\\s@<>\",;.]+")

        /** "Anna <anna@x.org>, ben@y.org". */
        fun of(line: String): List<Person> = line.split(',', ';', '\n').map { it.trim() }.filter { it.isNotEmpty() }.map {
            val a = it.lastIndexOf('<')
            val b = it.lastIndexOf('>')
            if (a in 0..<b) Person(it.take(a).trim().trim('"').trim(), it.substring(a + 1, b).trim()) else Person("", it)
        }
    }
}

@Serializable
data class Known(val name: String = "", val addr: String, val initial: String = "", val tint: Int = 0, val note: String = "")

/** What another app gave to send. */
class Given(i: Intent) {
    val text = i.getStringExtra(Intent.EXTRA_TEXT) ?: ""
    val subject = i.getStringExtra(Intent.EXTRA_SUBJECT) ?: ""

    @Suppress("DEPRECATION")
    val files: List<Uri> = if (i.action == Intent.ACTION_SEND_MULTIPLE) i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty().take(20) else listOfNotNull(i.getParcelableExtra(Intent.EXTRA_STREAM))
}

internal object Composing {
    var given: Given? = null

    /** What the Assistant wrote, to go on with. */
    var asked: JsonObject? = null

    /** The draft you just threw away, for its Undo. */
    var thrown: JsonObject? = null
}

private const val MOST = 40L * 1024 * 1024

/** A mail being written. It's kept as you type, and again as its page closes. */
@OptIn(FlowPreview::class)
@Stable
internal class Writing(private val arg: String, private val scope: CoroutineScope) : AutoCloseable {
    private var draft by mutableStateOf<JsonObject?>(null)
    val here get() = draft != null
    var trouble by mutableStateOf<String?>(null)
        private set
    private var row = 0L
    var account by mutableStateOf("")
    var from by mutableStateOf("")
    val to = mutableStateListOf<Person>()
    val cc = mutableStateListOf<Person>()
    val bcc = mutableStateListOf<Person>()
    var copies by mutableStateOf(false)
    var subject by mutableStateOf("")
    var text by mutableStateOf(TextFieldValue())
    val files = mutableStateListOf<JsonObject>()
    var plain by mutableStateOf(false)
    var sign by mutableStateOf(true)
    var quote by mutableStateOf("")
        private set
    private var quoted: JsonElement = JsonNull
    var busy by mutableStateOf(false)
        private set
    var taking by mutableIntStateOf(0)
        private set
    private var done = false
    val answer get() = draft?.s("kind") in setOf("reply", "all")

    init {
        scope.launch {
            try {
                val rest = arg.substringAfter(' ', "")
                val v: JsonElement = when (arg.substringBefore(' ')) {
                    "reply" -> Lib.ask("answer", "id" to rest.toLong(), "how" to "reply")
                    "all" -> Lib.ask("answer", "id" to rest.toLong(), "how" to "all")
                    "forward" -> Lib.ask("answer", "id" to rest.toLong(), "how" to "forward")
                    "draft" -> Lib.ask("draft", "id" to rest)
                    "row" -> Lib.ask("draft", "row" to rest.toLong())
                    "out" -> Lib.ask("draft", "out" to rest.toLong())
                    "asked" -> Lib.ask("written", Composing.asked ?: throw Trouble("That letter isn't here any more."))
                    "thrown" -> of("draft" to (Composing.thrown ?: throw Trouble("That draft isn't here any more.")))
                    else -> Lib.ask("write", "account" to Desk.only, "to" to rest)
                }
                lay(v)
                Composing.given?.let { g ->
                    Composing.given = null
                    if (g.subject.isNotEmpty()) subject = g.subject
                    if (g.text.isNotEmpty()) text = TextFieldValue(g.text + "\n")
                    add(g.files, false)
                }
                snapshotFlow { whole() }.drop(1).debounce(900).collect { if (!done) Lib.ask("keep", "draft" to it) }
            } catch (e: Trouble) {
                trouble = e.message
            }
        }
    }

    private fun lay(v: JsonElement) {
        val d = v.obj("draft")
        row = v.i("row") ?: 0
        account = d.s("account")
        from = d.s("from")
        to += d.list("to").to<List<Person>>()
        cc += d.list("cc").to<List<Person>>()
        bcc += d.list("bcc").to<List<Person>>()
        copies = cc.isNotEmpty() || bcc.isNotEmpty()
        subject = d.s("subject")
        text = TextFieldValue(d.s("text"))
        files += d.list("files").objs()
        plain = d.b("plain")
        sign = d.b("sign")
        quoted = d.at("quote")
        quote = v.s("quote").ifEmpty { if (quoted is JsonObject) "The earlier mail" else "" }
        draft = d
    }

    fun whole(): JsonObject = draft!!.with(
        "account" to account, "from" to from, "to" to to.map { it.json() }, "cc" to cc.map { it.json() }, "bcc" to bcc.map { it.json() }, "subject" to subject, "text" to text.text, "files" to files.toList(),
        "plain" to plain, "sign" to sign, "quote" to if (quote.isEmpty()) JsonNull else quoted,
    )

    private fun Person.json() = of("name" to name, "addr" to addr)
    fun unquote() {
        quote = ""
    }

    /** Files of yours are copied in, so they're still there when the mail goes. */
    fun add(from: List<Uri>, inline: Boolean) {
        if (from.isEmpty()) return
        taking += from.size
        val folder = File(Core.folder("mail"), "attach/${draft!!.s("id")}")
        Core.scope.launch {
            for (u in from) {
                try {
                    val f = Files.take(u, folder, MOST)
                    val a = Lib.ask("attach", "path" to f.path, "inline" to inline).asObj
                    files += a
                    if (inline) insert("![${a.s("name").substringBeforeLast('.').replace(Regex("[\\[\\]]"), " ")}](cid:${a.s("cid")})")
                } catch (e: Exception) {
                    Say.failed(e)
                } finally {
                    taking--
                }
            }
            val all = files.sumOf { it.i("size") ?: 0 }
            if (all > 25_000_000) Say.bad("${size(all)} in all: most mail servers turn away mail over 25 MB.")
        }
    }

    fun drop(f: JsonObject) {
        files.remove(f)
        val cid = f.s("cid")
        val at = if (cid.isEmpty()) null else pictures(text.text).find { cid in it.value }?.range ?: return
        if (at != null) text = TextFieldValue(text.text.removeRange(at.first, (at.last + 1).let { if (text.text.getOrNull(it) == '\n') it + 1 else it }), TextRange(at.first))
    }

    /** What was typed. A picture among the words goes whole, however little of its mark was deleted. */
    fun typed(new: TextFieldValue) {
        val now = goOn(text, new)
        val whole = pictures(text.text).filter { it.value !in now.text }.toList()
        val hurt = whole.singleOrNull()?.takeIf { now.text.length == text.text.length - 1 && now.selection.start in it.range }
        if (hurt != null) {
            files.find { f -> f.s("cid").let { it.isNotEmpty() && it in hurt.value } }?.let { return drop(it) }
            text = TextFieldValue(text.text.removeRange(hurt.range), TextRange(hurt.range.first))
            return
        }
        text = now
        whole.forEach { m -> files.removeAll { f -> f.s("cid").let { it.isNotEmpty() && it in m.value && it !in now.text } } }
    }

    /** A line of its own, where you are. */
    private fun insert(line: String) {
        val t = text.text
        val at = text.selection.max
        val lead = if (at == 0 || t.take(at).endsWith("\n\n")) "" else if (t.take(at).endsWith("\n")) "\n" else "\n\n"
        val put = "$lead$line\n\n"
        text = TextFieldValue(t.take(at) + put + t.drop(at), TextRange(at + put.length))
    }

    // ── its end ──

    fun send(at: Long = 0, sure: Boolean = false, ask: (String) -> Unit = {}): Unit = scope.launch {
        if (taking > 0) return@launch Say.it("A file is still being added.")
        busy = true
        try {
            val v = Lib.ask("send", "draft" to whole(), "row" to row, "at" to at, "sure" to sure)
            if (v.has("ask")) return@launch ask(v.s("ask"))
            done = true
            val out = v.s("out")
            Say.offer(v.s("said"), "Undo") { Nav.open("mail-write:out $out") }
            Nav.back()
        } finally {
            busy = false
        }
    }.let {}

    fun discard() {
        done = true
        val d = whole()
        Core.scope.launch {
            Lib.ask("discard", "draft" to d, "row" to row)
            Composing.thrown = d
            Say.offer("Draft thrown away", "Undo") { Nav.open("mail-write:thrown") }
        }
        Nav.back()
    }

    override fun close() {
        if (done || draft == null) return
        val d = whole()
        Core.scope.launch { if (Lib.ask("shut", "draft" to d, "row" to row).text() == "true") Say.it("Kept in your drafts") }
    }
}

internal fun size(n: Long) = when {
    n >= 1_000_000 -> "%.1f MB".format(java.util.Locale.UK, n / 1e6)
    n >= 1000 -> "${n / 1000} kB"
    else -> "$n bytes"
}

@Composable
fun Composer(e: Entry) {
    val w = e.keep("writing") { Writing(e.arg, it) }
    var more by remember { mutableStateOf(false) }
    var ask by remember { mutableStateOf("") }
    var shown by remember { mutableStateOf(false) }
    val body = remember { FocusRequester() }
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))) {
        TopBar("") {
            if (w.here) {
                RoundButton(if (shown) R.drawable.ic_pencil else R.drawable.ic_eye, if (shown) "Go on writing" else "As it will arrive", lit = shown) { shown = !shown }
                RoundButton(R.drawable.ic_ellipsis, "More") { more = true }
                Spacer(Modifier.width(4.dp))
                Button("Send", icon = R.drawable.ic_send, small = true, busy = w.busy) { w.send { ask = it } }
                Spacer(Modifier.width(10.dp))
            }
        }
        w.trouble?.let { return@Column Empty("It can't be opened", it, R.drawable.ic_file_pen) }
        if (!w.here) return@Column
        if (shown) return@Column Shown(w)
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            From(w)
            People("To", w.to, open = w.to.isEmpty(), next = body) { if (!w.copies) RoundButton(R.drawable.ic_chevron_down, "Copies to others", size = 40.dp, glyph = 17.dp) { w.copies = true } }
            if (w.copies) {
                People("Cc", w.cc, next = body)
                People("Bcc", w.bcc, next = body)
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge), verticalAlignment = Alignment.CenterVertically) {
                Plain(w.subject, { w.subject = it }, "Subject", Modifier.weight(1f).heightIn(min = 54.dp), Type.title.copy(color = ink.ink))
            }
            Rule(Modifier.padding(horizontal = Gap.edge))
            Body(w, body)
            Attached(w)
            if (w.quote.isNotEmpty()) Row(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp).fillMaxWidth().background(ink.sunken, RoundedCornerShape(Round.m)).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Glyph(R.drawable.ic_quote, 14.dp, ink.ink4)
                Text(w.quote, Modifier.weight(1f).padding(horizontal = 11.dp, vertical = 12.dp), ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                RoundButton(R.drawable.ic_x, "Leave the earlier mail out", glyph = 15.dp) { w.unquote() }
            }
            Spacer(Modifier.height(30.dp))
        }
        Tools(w)
        Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.ime.union(WindowInsets.navigationBars)))
    }
    if (ask.isNotEmpty()) Sure("Send it like this?", ask, "Send", { ask = "" }, danger = false) { w.send(sure = true) }
    if (more) Rest(w, { ask = it }) { more = false }
}

/** Android's own way of holding the keyboard's place, and nothing else drawn: a line you write on. */
@Composable
private fun Plain(value: String, change: (String) -> Unit, hint: String, modifier: Modifier, style: androidx.compose.ui.text.TextStyle) = BasicTextField(
    value, change, modifier, textStyle = style, cursorBrush = SolidColor(ink.shu), singleLine = true, keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Next),
) { inner -> Box(contentAlignment = Alignment.CenterStart) { if (value.isEmpty()) Text(hint, color = ink.ink3, style = style.copy(color = ink.ink3)); inner() } }

@Composable
private fun From(w: Writing) {
    val all = Desk.on.flatMap { a -> a.from.ifEmpty { listOf(Identity(a.address)) }.map { a to it } }
    if (all.size < 2) return
    var open by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().press(label = "Send it from another address") { open = true }.padding(horizontal = Gap.edge).height(50.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text("From", Modifier.width(44.dp), ink.ink3, style = Type.small)
        Text(w.from, Modifier.weight(1f), style = Type.body, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        Glyph(R.drawable.ic_chevron_down, 16.dp, ink.ink3)
    }
    Rule(Modifier.padding(horizontal = Gap.edge))
    if (open) Sheet({ open = false }) { close ->
        SheetTitle("Send it from")
        all.forEach { (a, i) -> Line(i.address, note = i.name.ifEmpty { a.name }, chosen = i.address == w.from) { close { w.account = a.id; w.from = i.address } } }
    }
}

/** Who it goes to: an address becomes a slip as soon as it's whole. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun People(name: String, all: MutableList<Person>, open: Boolean = false, next: FocusRequester, end: @Composable () -> Unit = {}) {
    var typed by remember { mutableStateOf("") }
    var known by remember { mutableStateOf<List<Known>>(emptyList()) }
    var on by remember { mutableStateOf(false) }
    var held by remember { mutableStateOf<Person?>(null) }
    val focus = remember { FocusRequester() }
    fun put(p: List<Person>) {
        p.filter { n -> all.none { it.addr.equals(n.addr, true) } }.forEach { all += it }
        typed = ""
    }
    LaunchedEffect(Unit) {
        if (open) {
            delay(250)
            runCatching { focus.requestFocus() }
        }
    }
    LaunchedEffect(typed) {
        delay(80)
        known = if (typed.length < 2) emptyList() else Lib.ask("people", "words" to typed, "but" to all.map { it.addr }).to()
    }
    Column {
        Row(Modifier.fillMaxWidth().touch { runCatching { focus.requestFocus() } }.padding(start = Gap.edge, end = 8.dp).heightIn(min = 54.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.width(44.dp).align(Alignment.Top).padding(top = 18.dp), ink.ink3, style = Type.small)
            FlowRow(Modifier.weight(1f).padding(vertical = 8.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                all.forEach { p ->
                    val bad = !p.fine
                    Text(
                        p.shown, Modifier.background(if (bad) ink.shuSoft else ink.panel2, CircleShape).border(1.dp, if (bad) ink.shu else ink.rule, CircleShape).press(CircleShape) { held = p }.padding(horizontal = 13.dp, vertical = 7.dp),
                        if (bad) ink.shu else ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                BasicTextField(
                    typed, { t ->
                        // a comma, a space after a whole address, or a list that was pasted
                        if (t.any { it == ',' || it == ';' || it == '\n' } || t.endsWith(' ') && Person.of(t).singleOrNull()?.fine == true) put(Person.of(t)) else typed = t
                    },
                    Modifier.weight(1f).widthIn(min = 90.dp).heightIn(min = 36.dp).focusRequester(focus).semantics { contentDescription = name }
                        .onFocusChanged {
                            if (on && !it.isFocused && typed.isNotBlank()) put(Person.of(typed))
                            on = it.isFocused
                        }
                        .onPreviewKeyEvent {
                            if (it.type == KeyEventType.KeyDown && it.key == Key.Backspace && typed.isEmpty() && all.isNotEmpty()) {
                                all.removeAt(all.lastIndex)
                                true
                            } else false
                        },
                    textStyle = Type.body.copy(color = ink.ink), singleLine = true, cursorBrush = SolidColor(ink.shu),
                    keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, KeyboardType.Email, ImeAction.Next),
                    keyboardActions = KeyboardActions(onAny = {
                        if (typed.isNotBlank()) put(known.firstOrNull()?.takeIf { !Person.of(typed).first().fine }?.let { listOf(Person(it.name, it.addr)) } ?: Person.of(typed))
                        else runCatching { next.requestFocus() }
                    }),
                ) { inner -> Box(Modifier.heightIn(min = 36.dp), Alignment.CenterStart) { inner() } }
            }
            end()
        }
        Rule(Modifier.padding(horizontal = Gap.edge))
        if (on) known.forEach { k ->
            Row(Modifier.fillMaxWidth().background(ink.surface).press { put(listOf(Person(k.name, k.addr))) }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
                Mark(k.initial, k.tint, 34.dp)
                Column(Modifier.weight(1f)) {
                    Text(k.name, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(k.addr, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
    held?.let { p ->
        Sheet({ held = null }) { close ->
            SheetTitle(p.shown, note = if (p.name.isEmpty()) "" else p.addr)
            Line("Change the address", R.drawable.ic_pencil) { close { all.remove(p); typed = p.addr; runCatching { focus.requestFocus() } } }
            Line("Take them off", R.drawable.ic_x) { close { all.remove(p) } }
        }
    }
}

// ── the words ───────────────────────────────────────────────────────────────

/** Markdown keeps its marks as you write, and shows what they do. */
private class Dressed(val faint: androidx.compose.ui.graphics.Color, val tint: androidx.compose.ui.graphics.Color) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        val t = text.text
        val b = AnnotatedString.Builder(t)
        fun marks(r: Regex, style: SpanStyle, n: Int) = r.findAll(t).forEach { m ->
            b.addStyle(style, m.range.first, m.range.last + 1)
            b.addStyle(SpanStyle(faint), m.range.first, m.range.first + n)
            b.addStyle(SpanStyle(faint), m.range.last + 1 - n, m.range.last + 1)
        }
        marks(BOLD, SpanStyle(fontWeight = FontWeight.W700), 2)
        marks(ITALIC, SpanStyle(fontStyle = FontStyle.Italic), 1)
        marks(STRUCK, SpanStyle(textDecoration = androidx.compose.ui.text.style.TextDecoration.LineThrough), 2)
        marks(CODE, SpanStyle(fontFamily = tubcal.ui.Face.mono), 1)
        HEAD.findAll(t).forEach { m ->
            b.addStyle(SpanStyle(fontWeight = FontWeight.W700), m.range.first, m.range.last + 1)
            b.addStyle(SpanStyle(faint), m.range.first, m.range.first + m.groupValues[1].length)
        }
        LEAD.findAll(t).forEach { m -> b.addStyle(SpanStyle(tint), m.range.first, m.range.last + 1) }
        LINK.findAll(t).forEach { m -> b.addStyle(SpanStyle(tint), m.range.first, m.range.last + 1) }
        val all = b.toAnnotatedString()
        // a picture's mark is a line for the mail's program: its name is enough here
        val cuts = pictures(t).map { it.range.first to it.range.last + 1 to "\u25A3 " + it.groupValues[1].ifBlank { "Picture" } }.toList()
        if (cuts.isEmpty()) return TransformedText(all, OffsetMapping.Identity)
        val shown = AnnotatedString.Builder()
        var from = 0
        for ((r, words) in cuts) {
            shown.append(all.subSequence(from, r.first))
            shown.pushStyle(SpanStyle(tint, fontWeight = FontWeight.W600))
            shown.append(words)
            shown.pop()
            from = r.second
        }
        shown.append(all.subSequence(from, t.length))
        return TransformedText(shown.toAnnotatedString(), object : OffsetMapping {
            override fun originalToTransformed(offset: Int): Int {
                var less = 0
                for ((r, words) in cuts) {
                    if (offset <= r.first) break
                    if (offset < r.second) return r.first - less + words.length
                    less += r.second - r.first - words.length
                }
                return offset - less
            }

            override fun transformedToOriginal(offset: Int): Int {
                var less = 0
                for ((r, words) in cuts) {
                    val at = r.first - less
                    if (offset <= at) break
                    if (offset < at + words.length) return r.second
                    less += r.second - r.first - words.length
                }
                return offset + less
            }
        })
    }

    companion object {
        private val BOLD = Regex("\\*\\*(?=\\S)[^*\\n]+?(?<=\\S)\\*\\*")
        private val ITALIC = Regex("(?<![*\\w])\\*(?=[^\\s*])[^*\\n]+?(?<=[^\\s*])\\*(?![*\\w])")
        private val STRUCK = Regex("~~(?=\\S)[^~\\n]+?(?<=\\S)~~")
        private val CODE = Regex("`[^`\\n]+`")
        private val HEAD = Regex("(?m)^(#{1,3} )(.+)$")
        private val LEAD = Regex("(?m)^\\s*(?:[-*]|\\d+[.)]|>) ")
        private val LINK = Regex("!?\\[[^]\\n]*]\\([^)\\s]*\\)")
    }
}

private val PICTURE = Regex("!\\[([^]\\n]*)]\\(cid:[^)\\s]*\\)")
private fun pictures(t: String) = PICTURE.findAll(t)

private val item = Regex("^(\\s*)(?:([-*]) |(\\d+)([.)]) |(> ))(.*)$")

/** Enter in a list goes on with it, and on an empty line of it ends it. */
private fun goOn(old: TextFieldValue, new: TextFieldValue): TextFieldValue {
    val at = new.selection.start
    if (new.text.length != old.text.length + 1 || at < 1 || new.text[at - 1] != '\n' || !new.selection.collapsed || new.composition != null) return new
    val start = new.text.lastIndexOf('\n', at - 2).let { if (at < 2) 0 else it + 1 }
    val m = item.find(new.text.substring(start, at - 1)) ?: return new
    val (lead, dash, n, dot, quote, rest) = m.destructured
    // with an empty line after it: what comes next isn't the last item's any more
    if (rest.isBlank()) return TextFieldValue(new.text.take(start) + "\n" + new.text.drop(at), TextRange(start + 1))
    val put = lead + if (dash.isNotEmpty()) "$dash " else if (quote.isNotEmpty()) quote else "${n.toInt() + 1}$dot "
    return TextFieldValue(new.text.take(at) + put + new.text.drop(at), TextRange(at + put.length))
}

@Composable
private fun Body(w: Writing, focus: FocusRequester) {
    val dress = Dressed(ink.ink4, ink.mist)
    LaunchedEffect(Unit) {
        if (w.answer && w.text.text.isEmpty()) {
            delay(250)
            runCatching { focus.requestFocus() }
        }
    }
    BasicTextField(
        w.text, { w.typed(it) }, Modifier.fillMaxWidth().heightIn(min = 220.dp).focusRequester(focus).padding(horizontal = Gap.edge, vertical = 16.dp),
        textStyle = Type.lead.copy(color = ink.ink), cursorBrush = SolidColor(ink.shu), visualTransformation = if (w.plain) VisualTransformation.None else dress, keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    ) { inner -> Box { if (w.text.text.isEmpty()) Text(if (w.answer) "Your answer" else "Write", color = ink.ink3, style = Type.lead); inner() } }
}

/** Around what's picked, or where you are with the cursor in the middle; pressed again, off. */
private fun around(v: TextFieldValue, mark: String): TextFieldValue {
    val (a, b) = v.selection.min to v.selection.max
    val t = v.text
    if (a >= mark.length && t.startsWith(mark, a - mark.length) && t.startsWith(mark, b)) return TextFieldValue(t.take(a - mark.length) + t.substring(a, b) + t.drop(b + mark.length), TextRange(a - mark.length, b - mark.length))
    return TextFieldValue(t.take(a) + mark + t.substring(a, b) + mark + t.drop(b), TextRange(a + mark.length, b + mark.length))
}

/** In front of every line that's picked; pressed again, off. */
private fun lead(v: TextFieldValue, mark: (Int) -> String, off: Regex): TextFieldValue {
    val t = v.text
    val from = t.lastIndexOf('\n', v.selection.min - 1).let { if (v.selection.min == 0) 0 else it + 1 }
    val to = t.indexOf('\n', v.selection.max).let { if (it < 0) t.length else it }
    val lines = t.substring(from, to).split('\n')
    val on = lines.all { off.containsMatchIn(it) }
    val new = lines.mapIndexed { i, l -> if (on) l.replaceFirst(off, "") else mark(i) + l.replaceFirst(any, "") }.joinToString("\n")
    val text = t.take(from) + new + t.drop(to)
    return TextFieldValue(text, if (v.selection.collapsed) TextRange((v.selection.min + new.length - (to - from)).coerceIn(from, from + new.length)) else TextRange(from, from + new.length))
}

private val any = Regex("^(?:#{1,3} |[-*] |\\d+[.)] |> )")

@Composable
private fun Tools(w: Writing) = Column(Modifier.background(ink.side)) {
    Window.Foot(50.dp)
    Rule()
    var link by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().height(50.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_paperclip, "Add files") { Window.ask(ActivityResultContracts.OpenMultipleDocuments(), arrayOf("*/*")) { w.add(it, false) } }
            RoundButton(R.drawable.ic_image, if (w.plain) "Add pictures" else "Put pictures in the words") {
                Window.ask(ActivityResultContracts.PickMultipleVisualMedia(12), PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) { w.add(it, !w.plain) }
            }
        }
        if (!w.plain) {
            Box(Modifier.padding(horizontal = 4.dp).size(1.dp, 22.dp).background(ink.ruleStrong))
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                fun set(v: TextFieldValue) {
                    w.text = v
                }
                RoundButton(R.drawable.ic_bold, "Bold") { set(around(w.text, "**")) }
                RoundButton(R.drawable.ic_italic, "Italic") { set(around(w.text, "*")) }
                RoundButton(R.drawable.ic_list, "A list") { set(lead(w.text, { "- " }, Regex("^[-*] "))) }
                RoundButton(R.drawable.ic_list_ordered, "A numbered list") { set(lead(w.text, { "${it + 1}. " }, Regex("^\\d+[.)] "))) }
                RoundButton(R.drawable.ic_quote, "A quote") { set(lead(w.text, { "> " }, Regex("^> "))) }
                RoundButton(R.drawable.ic_heading, "A heading") { set(lead(w.text, { "## " }, Regex("^#{1,3} "))) }
                RoundButton(R.drawable.ic_link, "A link") { link = true }
                RoundButton(R.drawable.ic_strikethrough, "Struck through") { set(around(w.text, "~~")) }
                RoundButton(R.drawable.ic_code, "Code") { set(around(w.text, "`")) }
            }
        }
    }
    if (link) {
        val v = w.text
        var name by remember { mutableStateOf(v.text.substring(v.selection.min, v.selection.max).replace('\n', ' ')) }
        var url by remember { mutableStateOf("") }
        Sheet({ link = false }) { close ->
            SheetTitle("A link")
            Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(14.dp)) {
                Field(url, { url = it }, hint = "https://", label = "Where to", type = KeyboardType.Uri, open = true)
                Field(name, { name = it }, label = "The words you press")
                Button("Put it in", Modifier.fillMaxWidth(), on = url.isNotBlank()) {
                    val to = url.trim().let { if (it.contains("://") || it.startsWith("mailto:")) it else if ('@' in it && '/' !in it) "mailto:$it" else "https://$it" }
                    if (Window.webAddress(to) == null && !to.startsWith("mailto:")) return@Button Say.bad("That isn't an address on the web.")
                    val put = "[${name.trim().ifEmpty { url.trim() }.replace(Regex("[\\[\\]]"), "")}](${to.replace(" ", "%20").replace("(", "%28").replace(")", "%29")})"
                    close { w.text = TextFieldValue(v.text.take(v.selection.min) + put + v.text.drop(v.selection.max), TextRange(v.selection.min + put.length)) }
                }
            }
        }
    }
}

@Composable
private fun Attached(w: Writing) {
    if (w.files.isEmpty() && w.taking == 0) return
    Column(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        w.files.toList().forEach { f ->
            Row(Modifier.fillMaxWidth().background(ink.panel, RoundedCornerShape(Round.m)).border(1.dp, ink.rule, RoundedCornerShape(Round.m)).padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                val picture = f.s("mime").startsWith("image/") && f.s("path").isNotEmpty()
                if (picture) Picture(f.s("path"), Modifier.size(38.dp), RoundedCornerShape(Round.s)) else Glyph(fileIcon("", f.s("mime")), 18.dp, ink.ink2)
                Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 9.dp)) {
                    Text(f.s("name"), style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    Text(size(f.i("size") ?: 0) + if (f.s("cid").isNotEmpty()) "  ·  in the words" else "", color = ink.ink3, style = Type.tiny)
                }
                RoundButton(R.drawable.ic_x, "Take ${f.s("name")} out", glyph = 16.dp) { w.drop(f) }
            }
        }
        if (w.taking > 0) Row(Modifier.padding(6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Turning(16.dp)
            Text("Adding ${Fmt.many(w.taking, "file")}", color = ink.ink3, style = Type.small)
        }
    }
}

@Composable
private fun Shown(w: Writing) {
    val blocks by produceState<List<JsonObject>?>(null) { value = Lib.ask("preview", "draft" to w.whole()).asList.objs() }
    Flow(null) {
        item("head") {
            Column(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
                Kicker("As it will arrive")
                Title(w.subject.ifEmpty { "No subject" }, Type.name, lines = 5)
                Text(if (w.to.isEmpty()) "To no one yet" else "to ${w.to.joinToString(", ") { it.shown }}", color = ink.ink3, style = Type.small)
            }
        }
        items(blocks?.size ?: 0) { Piece(blocks!![it]) }
    }
}

/** What isn't needed for every mail. */
@Composable
private fun Rest(w: Writing, ask: (String) -> Unit, away: () -> Unit) {
    var later by remember { mutableStateOf(false) }
    Sheet(away) { close ->
        if (later) {
            val times by produceState(emptyList<Triple<String, Long, String>>()) { value = Lib.ask("times").asList.objs().map { Triple(it.s("key"), it.i("at") ?: 0, it.s("when")) }.sortedBy { it.second } }
            SheetTitle("Send it later", note = "It goes from this phone, so the phone has to be on and online then. Until it goes it's in the Outbox, and can be changed or sent at once.")
            times.forEach { (k, at, t) -> Line(when (k) { "tomorrow" -> "Tomorrow morning"; "afternoon" -> if (Fmt.day(at) == Fmt.day(Fmt.now())) "This afternoon" else "Tomorrow afternoon"; else -> "Monday morning" }, R.drawable.ic_clock, t) { close { w.send(at, ask = ask) } } }
            Line("Another time", R.drawable.ic_calendar_clock) { close { pick { w.send(it, ask = ask) } } }
        } else {
            Line("Send it later", R.drawable.ic_calendar_clock) { later = true }
            if (!w.copies) Line("Copies to others", R.drawable.ic_users, "Cc and Bcc") { close { w.copies = true } }
            Line("Plain text only", R.drawable.ic_a_large_small, "Without bold, lists, links or pictures in the words", chosen = w.plain) { close { w.plain = !w.plain } }
            if (Desk.accounts.orEmpty().find { it.id == w.account }?.signature?.isNotBlank() == true) Line("Your signature", R.drawable.ic_pencil, chosen = w.sign) { close { w.sign = !w.sign } }
            Line("Throw this draft away", R.drawable.ic_trash_2, danger = true) { close { w.discard() } }
        }
    }
}

/** Android's own calendar and clock. */
private fun pick(does: (Long) -> Unit) {
    val a = Window.activity ?: return
    val c = Calendar.getInstance()
    DatePickerDialog(a, { _, y, m, d ->
        TimePickerDialog(a, { _, h, min ->
            c.set(y, m, d, h, min, 0)
            if (c.timeInMillis / 1000 <= Fmt.now()) Say.bad("That's in the past.") else does(c.timeInMillis / 1000)
        }, 9, 0, DateFormat.is24HourFormat(a)).show()
    }, c.get(Calendar.YEAR), c.get(Calendar.MONTH), c.get(Calendar.DAY_OF_MONTH)).apply { datePicker.minDate = System.currentTimeMillis() - 1000 }.show()
}
