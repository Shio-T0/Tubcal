// The sources: the ones here, the lists they come from, your own files, and the settings
// of one. The asking is the desktop room's (`shops.rs`).
package tubcal.read

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.activity.result.contract.ActivityResultContracts
import android.net.Uri
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.core.Files
import tubcal.ui.*
import tubcal.ui.Line
import tubcal.ui.Trouble

@Serializable
private data class Mine(val id: Long, val name: String, val line: String = "", val on: Boolean = true, val newer: Boolean = false, val local: Boolean = false)

@Serializable
private data class Tongue(val code: String, val name: String)

@Serializable
private data class Listed(val id: Long, val name: String, val line: String = "", val failed: Boolean = false)

@Serializable
private data class InList(val list: Long, val key: String, val name: String, val line: String = "", val adult: Boolean = false, val id: Long = 0)

@Serializable
private data class Stocked(val here: List<Mine> = emptyList(), val lists: List<Listed> = emptyList())

@Serializable
private data class Pick(val value: String, val name: String, val on: Boolean = false)

@Serializable
private data class Knob(
    val key: String = "", val kind: String = "", val label: String = "", val hint: String = "", val value: String = "", val choices: List<Pick> = emptyList(),
    val least: Double = 0.0, val most: Double = 0.0, val by: Double = 1.0,
)

@Serializable
private data class Filed(val name: String, val size: Long = 0)

/** Something done with the sources: one at a time, and what's shown is asked for again after it. */
private class Work(private val after: () -> Unit) {
    var on by mutableStateOf("")
        private set
    var bad by mutableStateOf("")

    fun run(what: String, said: String = "", done: () -> Unit = {}, does: suspend () -> Unit) {
        if (on.isNotEmpty()) return
        on = what
        bad = ""
        // not the page's: it goes on when you leave
        Core.scope.launch {
            try {
                does()
                main {
                    done()
                    if (said.isNotEmpty()) Say.it(said)
                }
                Sources.look()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                main { bad = e.words() }
            } finally {
                main {
                    on = ""
                    after()
                }
            }
        }
    }
}

@Composable
internal fun SourcesPage(e: Entry) = Page("Sources") { Stock(e) }

@Composable
internal fun Stock(e: Entry) {
    val all = e.load("stock") { Lib.ask("stock").to<Stocked>() }
    val work = e.keep("work") { Work(all::again) }
    var words by rememberSaveable { mutableStateOf("") }
    var asked by rememberSaveable { mutableStateOf("") }
    var lang by rememberSaveable { mutableStateOf("") }
    var address by rememberSaveable { mutableStateOf("") }
    var more by remember { mutableStateOf<Mine?>(null) }
    var gone by remember { mutableStateOf<Mine?>(null) }
    var left by remember { mutableStateOf<Listed?>(null) }
    var picked by remember { mutableStateOf<List<Uri>>(emptyList()) }
    LaunchedEffect(words) {
        if (words.trim() == asked) return@LaunchedEffect
        if (words.isNotBlank()) delay(300)
        asked = words.trim()
    }
    val lists = all.value?.lists.orEmpty()
    val here = all.value?.here.orEmpty()
    // what's installed is part of the answer
    val key = "${lists.map { it.id to it.line }} ${here.map { it.id }}"
    val offers = if (lists.isEmpty()) null else e.load("offers $key $asked $lang") { Lib.ask("stock_offers", "q" to asked, "lang" to lang).to<List<InList>>() }
    val languages = if (lists.isEmpty()) null else e.load("languages $key") { Lib.ask("stock_languages").to<List<Tongue>>() }
    fun add() {
        if (address.isNotBlank()) work.run("list", done = { address = "" }) { Lib.ask("stock_list_add", "address" to address) }
    }
    Flow(null) {
        if (work.bad.isNotEmpty()) item("bad") { Trouble(work.bad, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), "OK") { work.bad = "" } }
        item("mine") { Heading("Your sources") }
        if (all.value == null) item("wait") { if (all.trouble != null) Trouble(all.trouble!!, Modifier.padding(horizontal = Gap.edge), does = all::again) else Breathing("Reading your sources", Modifier.padding(Gap.edge)) }
        else if (here.isEmpty()) item("none") { Text("None yet. Add your own files, or a list of sources.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink2, style = Type.small) }
        items(here, { "here ${it.id}" }) { s ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) { Switch(s.name, if (work.on == "${s.id}") "Working…" else if (s.newer) "${s.line} · update available" else s.line, s.on) { on -> work.run("${s.id}") { Lib.ask("stock_switch", "id" to s.id, "on" to on) } } }
                RoundButton(R.drawable.ic_ellipsis, "More about ${s.name}", Modifier.padding(end = 8.dp)) { more = s }
            }
        }
        item("own") {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                Button(if (work.on == "files") "Copying…" else "Add your own files", Modifier.fillMaxWidth(), R.drawable.ic_plus, Kind.Line, busy = work.on == "files", caps = false) {
                    Window.ask(ActivityResultContracts.OpenMultipleDocuments(), arrayOf("*/*")) { picked = it }
                }
            }
        }
        item("lists") {
            Heading("Lists of sources")
            // it runs what a stranger wrote: this stays in sight
            Text("Other people make these sources. Tubcal comes with none and hasn’t checked them.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink2, style = Type.small)
        }
        items(lists, { "list ${it.id}" }) { l ->
            Setting(l.name, l.line) { RoundButton(R.drawable.ic_x, "Remove ${l.name}") { left = l } }
        }
        item("list") {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 10.dp), Arrangement.spacedBy(10.dp)) {
                Field(address, { address = it }, Modifier.fillMaxWidth(), "A list’s address", type = KeyboardType.Uri) { add() }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Button(if (work.on == "list") "Checking…" else "Add", icon = R.drawable.ic_plus, kind = Kind.Line, busy = work.on == "list", on = address.isNotBlank(), caps = false) { add() }
                    if (lists.isNotEmpty()) Button("Check the lists", icon = R.drawable.ic_refresh_cw, kind = Kind.Line, busy = work.on == "lists", caps = false) { work.run("lists") { Lib.ask("stock_lists_read") } }
                }
            }
        }
        if (offers != null) {
            item("in") {
                Heading("In the lists")
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 8.dp)) { Search(words, { words = it }, "Search") }
                val some = languages?.value.orEmpty()
                if (some.size > 1) Choose("Language", "", listOf("" to "Every language") + some.map { it.code to it.name }, lang) { lang = it }
            }
            val fit = offers.value?.filter { Set.adult || !it.adult }
            if (fit == null) item("reading") { if (offers.trouble != null) Trouble(offers.trouble!!, Modifier.padding(Gap.edge), does = offers::again) else Breathing("Reading the lists", Modifier.padding(Gap.edge)) }
            else if (fit.isEmpty()) item("nothing") { Text("Nothing found.", Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), ink.ink3, style = Type.body) }
            items(fit.orEmpty(), { "offer ${it.list} ${it.key}" }) { o ->
                val name = "${o.list} ${o.key}"
                Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = Gap.edge).padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Text(o.name, style = Type.body)
                        if (o.line.isNotEmpty()) Text(o.line, color = ink.ink3, style = Type.small)
                    }
                    if (o.id > 0) Text("Installed", color = ink.ink3, style = Type.small)
                    else Button(if (work.on == name) "Installing…" else "Install", icon = R.drawable.ic_plus, kind = Kind.Line, small = true, busy = work.on == name, on = work.on.isEmpty() || work.on == name, caps = false) {
                        work.run(name, "${o.name} is installed") { Lib.ask("stock_install", "list" to o.list, "key" to o.key) }
                    }
                }
            }
            val out = offers.value.orEmpty().size - fit.orEmpty().size
            if (out > 0) item("out") { Text(if (out == 1) "One source for adults is left out (Settings → Read)." else "$out sources for adults are left out (Settings → Read).", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
        }
    }
    more?.let { s ->
        Sheet({ more = null }) { close ->
            SheetTitle(s.name, note = s.line)
            if (s.newer) Line("Update", R.drawable.ic_download) { close { work.run("${s.id}") { Lib.ask("stock_update", "id" to s.id) } } }
            Line(if (s.local) "Files" else "Settings", if (s.local) R.drawable.ic_folder else R.drawable.ic_settings) { close { Nav.open("read-source:${s.id}") } }
            Line("Remove", R.drawable.ic_trash_2, danger = true) { close { gone = s } }
        }
    }
    gone?.let { s ->
        Sure("Remove ${s.name}?", if (s.local) "Tubcal’s copies of the files go too, with your place in them." else "Its downloads go too. Your titles stay, to be read from another source.", "Remove", { gone = null }) {
            work.run("${s.id}") { Lib.ask("stock_remove", "id" to s.id) }
        }
    }
    left?.let { l -> Sure("Remove this list?", "The sources you installed from ${l.name} stay.", "Remove", { left = null }) { work.run("list") { Lib.ask("stock_list_drop", "id" to l.id) } } }
    if (picked.isNotEmpty()) Naming(picked, { picked = emptyList() }) { title, files ->
        var key = ""
        work.run("files", done = { Nav.open("book:$key") }) {
            val folder = File(Lib.ask("stock_files").text(), title)
            files.forEach { Files.take(it, folder, 4L shl 30) }
            key = Lib.ask("stock_files_changed", "name" to title).text()
            Desk.lay()
        }
    }
}

/** Files of one title: they go in a folder by its name. */
@Composable
private fun Naming(files: List<Uri>, away: () -> Unit, add: (String, List<Uri>) -> Unit) = Sheet(away) { close ->
    var title by rememberSaveable { mutableStateOf("") }
    fun plain() = title.replace(Regex("[\\p{Cntrl}/\\\\:*?\"<>|]"), " ").trim().trimStart('.').take(100)
    fun go() {
        val t = plain()
        if (t.isNotEmpty()) close { add(t, files) }
    }
    SheetTitle(if (files.size == 1) "Add a file" else "Add ${files.size} files", note = "CBZ, ZIP and EPUB. Tubcal keeps its own copy.")
    Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
        Field(title, { title = it }, label = "Title", open = true) { go() }
        Button("Add", Modifier.fillMaxWidth(), on = plain().isNotEmpty()) { go() }
    }
}

// ── one source's settings ───────────────────────────────────────────────────

@Composable
internal fun SourcePage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: 0
    val of = e.load("source") { Lib.ask("stock").to<Stocked>().here.firstOrNull { it.id == id } ?: throw tubcal.core.Trouble("This source isn’t here any more.") }
    val knobs = e.load("knobs") { Lib.ask("knobs", "id" to id).to<List<Knob>>() }
    val work = e.keep("work") { Work(knobs::again) }
    val mine = of.value
    val files = if (mine?.local == true) e.load("files") { Lib.ask("stock_files_titles").to<List<Filed>>() } else null
    var gone by remember { mutableStateOf<Filed?>(null) }
    // how Tubcal looks through its own copies is nothing to set
    val rows = if (mine?.local == true) emptyList() else knobs.value.orEmpty()
    Page(mine?.name ?: "Source") {
        Flow(null) {
            if (work.bad.isNotEmpty()) item("bad") { Trouble(work.bad, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), "OK") { work.bad = "" } }
            files?.value?.takeIf { it.isNotEmpty() }?.let { l ->
                items(l, { "file ${it.name}" }) { f -> Setting(f.name, Fmt.size(f.size)) { RoundButton(R.drawable.ic_trash_2, "Delete ${f.name}") { gone = f } } }
            }
            val bad = of.trouble ?: knobs.trouble
            if (bad != null) item("trouble") { Trouble(bad, Modifier.padding(Gap.edge)) { of.again(); knobs.again() } }
            else if (knobs.value == null) item("wait") { Breathing("Reading its settings", Modifier.padding(Gap.edge)) }
            else if (rows.isEmpty() && mine?.local != true) item("none") { Text("This source has nothing to set.", Modifier.padding(Gap.edge), ink.ink2, style = Type.body) }
            itemsIndexed(rows, { i, k -> "$i ${k.kind} ${k.key}" }) { _, k -> Row1(k, id, work) }
        }
    }
    gone?.let { f ->
        Sure("Delete ${f.name}?", "Tubcal’s copy is deleted, with your place in it.", "Delete", { gone = null }) {
            work.run("files", done = { files?.again() }) { Lib.ask("stock_files_drop", "name" to f.name) }
        }
    }
}

@Composable
private fun Row1(k: Knob, id: Long, work: Work) {
    var open by remember { mutableStateOf(false) }
    val busy = work.on == k.key && k.key.isNotEmpty()
    fun set(value: String) = work.run(k.key) { Lib.ask("knob_set", "id" to id, "key" to k.key, "value" to value) }
    when (k.kind) {
        "head" -> {
            Heading(k.label)
            if (k.hint.isNotEmpty()) Text(k.hint, Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink3, style = Type.small)
        }
        "note" -> Text(k.label, Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), ink.ink3, style = Type.small)
        "switch" -> Switch(k.label, k.hint, k.value == "true", !busy) { set("$it") }
        "choose" -> Choose(k.label, "", k.choices.map { it.value to it.name }, k.value) { set(it) }
        "many" -> {
            val on = k.choices.filter { it.on }
            Setting(k.label, does = { open = true }) {
                Text(when (on.size) { 0 -> "None"; 1 -> on[0].name; else -> "${on.size} chosen" }, color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
                Glyph(R.drawable.ic_chevron_down, 16.dp, ink.ink3)
            }
            if (open) {
                var now by remember { mutableStateOf(on.map { it.value }.toSet()) }
                Sheet({ open = false }) { close ->
                    SheetTitle(k.label)
                    k.choices.forEach { c -> Line(c.name, chosen = c.value in now) { now = if (c.value in now) now - c.value else now + c.value } }
                    Button("Save", Modifier.padding(Gap.edge).fillMaxWidth()) { close { set(k.choices.filter { it.value in now }.joinToString("\n") { it.value }) } }
                }
            }
        }
        "step" -> {
            val at = k.value.toDoubleOrNull() ?: k.least
            Setting(k.label) {
                RoundButton(R.drawable.ic_minus, "Less", on = !busy && at > k.least) { set("${(at - k.by).coerceAtLeast(k.least)}") }
                Text(k.value, color = ink.ink, style = Type.body)
                RoundButton(R.drawable.ic_plus, "More", on = !busy && at < k.most) { set("${(at + k.by).coerceAtMost(k.most)}") }
            }
        }
        "link" -> Setting(k.label, k.value, does = { Window.web(k.value) }) { Glyph(R.drawable.ic_external_link, 17.dp, ink.ink3) }
        "button" -> Setting(k.label, does = { work.run(k.key, "Done") { Lib.ask("knob_press", "id" to id, "key" to k.key) } }) { Glyph(R.drawable.ic_chevron_right, 17.dp, ink.ink3) }
        "signed" -> Setting(k.label, "Signed in") { Button("Sign out", kind = Kind.Line, small = true, busy = busy) { work.run(k.key, "Signed out") { Lib.ask("knob_sign_out", "id" to id, "key" to k.key) } } }
        "text", "secret", "list" -> {
            Setting(k.label, if (k.kind == "secret") (if (k.value.isEmpty()) "Not set" else "Set") else k.value.ifEmpty { k.hint }, does = { open = true }) { Glyph(R.drawable.ic_pencil, 17.dp, ink.ink3) }
            if (open) Sheet({ open = false }) { close ->
                // a secret isn't written down with the page
                var words by remember { mutableStateOf(k.value) }
                SheetTitle(k.label, note = if (k.kind == "list") "One on each line." else "")
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
                    Field(words, { words = it }, hint = k.hint, secret = k.kind == "secret", lines = if (k.kind == "list") 5 else 1, open = true)
                    Button("Save", Modifier.fillMaxWidth()) { close { set(words) } }
                }
            }
        }
        "signin", "web", "cookies" -> {
            Setting(k.label, "Not signed in") { Button("Sign in", kind = Kind.Line, small = true, busy = busy) { open = true } }
            if (open) SignIn(k, id, work) { open = false }
        }
    }
}

@Composable
private fun SignIn(k: Knob, id: Long, work: Work, away: () -> Unit) = Sheet(away) { close ->
    var name by rememberSaveable { mutableStateOf("") }
    // never written down with the page
    var secret by remember { mutableStateOf("") }
    fun go() = close {
        work.run(k.key, "Signed in") {
            when (k.kind) {
                "signin" -> Lib.ask("knob_sign_in", "id" to id, "key" to k.key, "name" to name, "secret" to secret)
                "web" -> Lib.ask("knob_page_done", "id" to id, "key" to k.key, "words" to secret)
                else -> Lib.ask("knob_cookies", "id" to id, "key" to k.key, "words" to secret)
            }
        }
    }
    SheetTitle(k.label, note = when (k.kind) {
        "web" -> "Sign in on its page. Then paste the address your browser ended on."
        "cookies" -> "Sign in on its page in your browser, then paste that page’s cookies. They let Tubcal in as you."
        else -> ""
    })
    Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
        if (k.kind == "signin") Field(name, { name = it }, label = k.hint, action = ImeAction.Next, type = if (k.hint == "Email") KeyboardType.Email else KeyboardType.Text)
        if (k.kind == "web") Button("Open its page", Modifier.fillMaxWidth(), R.drawable.ic_external_link, Kind.Line, caps = false) {
            Core.scope.launch { Window.web(Lib.ask("knob_page", "id" to id, "key" to k.key).text()) }
        }
        if (k.kind == "cookies" && k.hint.isNotEmpty()) Button("Open its page", Modifier.fillMaxWidth(), R.drawable.ic_external_link, Kind.Line, caps = false) { Window.web(k.hint) }
        Field(secret, { secret = it }, label = when (k.kind) { "signin" -> "Password"; "web" -> "The address"; else -> "name=value; name=value" }, secret = k.kind != "web", type = if (k.kind == "web") KeyboardType.Uri else KeyboardType.Password, done = { if (secret.isNotBlank()) go() })
        Button("Sign in", Modifier.fillMaxWidth(), on = secret.isNotBlank() && (k.kind != "signin" || name.isNotBlank())) { go() }
    }
}
