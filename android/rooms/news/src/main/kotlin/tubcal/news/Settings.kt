package tubcal.news

import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.Core
import tubcal.core.Fmt
import tubcal.core.Say
import tubcal.core.asList
import tubcal.core.b
import tubcal.core.int
import tubcal.core.io
import tubcal.core.objs
import tubcal.core.s
import tubcal.core.text
import tubcal.core.words
import tubcal.ui.Button
import tubcal.ui.Choose
import tubcal.ui.Field
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Group
import tubcal.ui.Kicker
import tubcal.ui.Line
import tubcal.ui.Setting
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Sure
import tubcal.ui.Switch
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink

/** Any feed, by its address or its site's. */
@Composable
fun AddSheet(away: () -> Unit) = Sheet(away) { close ->
    var url by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf("") }
    var said by remember { mutableStateOf("") }
    var ideas by remember { mutableStateOf<List<JsonObject>>(emptyList()) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { ideas = Lib.ask("ideas").asList.objs().filter { !it.b("here") } }
    fun add(what: String) {
        if (what.isBlank() || busy.isNotEmpty()) return
        busy = what
        said = ""
        scope.launch {
            try {
                val r = Lib.ask("add", "url" to what, "keep" to Set.keep)
                Desk.lay()
                close {
                    Say.it(if (r.s("name").isNotEmpty()) "Added ${r.s("name")}, with ${Fmt.many(r.int("stories"), "story", "stories")}" else "Added ${Fmt.many(r.int("feeds"), "feed")}")
                    Core.scope.launch { Desk.look(false) }
                }
            } catch (e: Exception) {
                said = e.words()
            } finally {
                busy = ""
            }
        }
    }
    SheetTitle("Add a feed", note = "Enter the address of a feed or site.")
    Column(Modifier.imePadding().padding(horizontal = Gap.edge), Arrangement.spacedBy(12.dp)) {
        Field(url, { url = it }, hint = "example.org", type = KeyboardType.Uri, icon = R.drawable.ic_globe) { add(url) }
        if (said.isNotEmpty()) Text(said, color = ink.shu, style = Type.small)
        Button("Add", Modifier.fillMaxWidth(), on = url.isNotBlank(), busy = busy.isNotEmpty() && busy == url) { add(url) }
    }
    if (ideas.isNotEmpty()) Kicker("Suggestions", Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp, bottom = 6.dp))
    ideas.forEach { i -> Line(i.s("name"), note = i.s("words"), on = busy.isEmpty(), end = { if (busy == i.s("url")) tubcal.ui.Turning() else Glyph(R.drawable.ic_plus, 18.dp, ink.ink3) }) { add(i.s("url")) } }
}

@Composable
fun FeedSheet(f: Feed, away: () -> Unit, gone: () -> Unit) {
    var naming by remember { mutableStateOf(false) }
    var sure by remember { mutableStateOf(false) }
    if (sure) return Sure("Remove ${f.name}?", "This removes its stories. Saved stories stay.", "Remove", away) {
        gone()
        Core.scope.launch {
            Lib.ask("remove", "id" to f.id)
            Desk.lay()
        }
    }
    Sheet(away) { close ->
        SheetTitle(f.name, note = Fmt.host(f.site.ifEmpty { f.url }))
        if (naming) {
            var name by remember { mutableStateOf(f.name) }
            Column(Modifier.imePadding().padding(horizontal = Gap.edge), Arrangement.spacedBy(12.dp)) {
                Field(name, { name = it }, label = "Name", hint = f.title)
                Button("Save", Modifier.fillMaxWidth()) {
                    close {
                        Core.scope.launch {
                            Lib.ask("rename", "id" to f.id, "name" to name)
                            Desk.lay()
                        }
                    }
                }
            }
        } else {
            Line("Mark all as read", R.drawable.ic_check_check, on = f.unread > 0) { close { Desk.markAll(f.id) } }
            Line("Rename", R.drawable.ic_pencil) { naming = true }
            val at = Desk.paper?.feeds?.indexOfFirst { it.id == f.id } ?: 0
            if (at > 0) Line("Move to the top", R.drawable.ic_chevron_up) {
                close {
                    Core.scope.launch {
                        Lib.ask("order", "ids" to listOf(f.id) + Desk.paper!!.feeds.map { it.id }.filter { it != f.id })
                        Desk.lay()
                    }
                }
            }
            if (f.site.isNotEmpty()) Line("Open the site", R.drawable.ic_external_link) { close { Window.web(f.site) } }
            Line("Remove feed", R.drawable.ic_trash_2, danger = true) { sure = true }
        }
    }
}

@Composable
fun ColumnScope.NewsSettings() {
    val scope = rememberCoroutineScope()
    Group("Stories") {
        Choose("Check feeds", "", listOf(15 to "Every 15 minutes", 30 to "Every 30 minutes", 60 to "Every hour", 180 to "Every 3 hours", 0 to "Manually"), Set.every, "Android may check less often while Tubcal is closed.") { Set.every = it }
        Choose("Full articles", "", listOf("short" to "When the feed is short", "always" to "Always", "never" to "Never"), Set.whole, "Many feeds only carry a headline or a few lines. Tubcal can fetch the article's page for its text and pictures.") { Set.whole = it }
        Switch("Load articles in advance", words = "Their sites see a visit even if you never open them.", value = Set.ahead, about = "Fetches the newest articles before you open them.") { Set.ahead = it }
        Choose("Keep stories for", "", listOf(7 to "1 week", 30 to "1 month", 90 to "3 months"), Set.keep, "How long to keep a story after it leaves its feed. Saved stories stay.") { Set.keep = it }
    }
    Group("Import and export") {
        Setting("Import feeds", "From an OPML file", R.drawable.ic_folder_input, does = {
            Window.ask(ActivityResultContracts.OpenDocument(), arrayOf("*/*")) { uri ->
                if (uri != null) scope.launch {
                    try {
                        val text = io { Core.app.contentResolver.openInputStream(uri)!!.use { it.readNBytes(4_000_000).decodeToString() } }
                        val n = Lib.ask("opml", "text" to text).int("feeds")
                        Say.it(if (n == 0) "You already have every feed in that file" else "Added ${Fmt.many(n, "feed")}")
                        Desk.lay()
                        Desk.look(false)
                    } catch (e: Exception) {
                        Say.bad(e.words())
                    }
                }
            }
        })
        Setting("Export feeds", "As an OPML file", R.drawable.ic_download, does = {
            Window.ask(ActivityResultContracts.CreateDocument("text/x-opml"), "tubcal-feeds.opml") { uri ->
                if (uri != null) scope.launch {
                    val text = Lib.ask("to_opml").text()
                    io { Core.app.contentResolver.openOutputStream(uri)!!.use { it.write(text.toByteArray()) } }
                    Say.it("Feeds exported")
                }
            }
        })
    }
}
