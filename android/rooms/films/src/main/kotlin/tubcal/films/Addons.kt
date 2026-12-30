// Search, the add-ons, and the room's settings.
package tubcal.films

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Say
import tubcal.core.asList
import tubcal.core.text
import tubcal.core.texts
import tubcal.core.words
import tubcal.core.to
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Choose
import tubcal.ui.Empty
import tubcal.ui.Field
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Group
import tubcal.ui.Heading
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Page
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Setting
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Switch
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink

@Composable
fun SearchPage(e: Entry) {
    var words by rememberSaveable { mutableStateOf(e.arg) }
    var asked by rememberSaveable { mutableStateOf(e.arg.trim()) }
    // your add-ons see every search, so they aren't asked for half a word
    LaunchedEffect(words) {
        if (words.trim() == asked) return@LaunchedEffect
        if (words.isNotBlank()) delay(600)
        asked = words.trim()
    }
    Column(Modifier.imePadding()) {
        TopBar("Search")
        Search(words, { words = it }, "Search for a film, a series or a person", Modifier.padding(horizontal = Gap.edge).padding(top = 12.dp, bottom = 8.dp), open = e.arg.isEmpty()) { asked = words.trim() }
        if (asked.length > 1) key(asked) {
            val l = e.load("search $asked") { Lib.ask("search", "words" to asked).to<List<Card>>() }
            val all = l.value
            Flow(null) {
                if (all == null) item("wait") { if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("Asking your add-ons", Modifier.padding(Gap.edge)) }
                else if (all.isEmpty()) item("none") { Empty("Nothing found", "Your add-ons have nothing called “$asked”.", R.drawable.ic_search) }
                items(all.orEmpty(), { it.key }) { TitleRow(it) }
            }
        }
    }
}

// ── add-ons ─────────────────────────────────────────────────────────────────

@Serializable
internal data class Addon(val key: String, val name: String = "", val what: String = "", val words: String = "", val went: String = "", val on: Boolean = true, val own: Boolean = false, val page: Boolean = false)

@Serializable
private data class Offer(val url: String, val name: String = "", val what: String = "", val words: String = "", val setup: String = "")

@Composable
fun AddonsPage(e: Entry) {
    var all by remember { mutableStateOf<List<Addon>>(emptyList()) }
    var link by remember { mutableStateOf("") }
    var said by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var filter by rememberSaveable { mutableStateOf("") }
    var more by remember { mutableStateOf<String?>(null) }
    val offers = e.load("offers") { Lib.ask("offers").to<List<Offer>>() }
    suspend fun read() {
        all = Lib.ask("addons").to()
    }
    LaunchedEffect(Unit) {
        read()
        all = Lib.ask("addons_learn").to()
    }
    fun change(what: String, vararg with: Pair<String, Any?>) = Core.scope.launch {
        Lib.ask(what, *with)
        read()
        Front.afresh()
    }.let {}
    fun add(url: String) {
        if (busy || url.isBlank()) return
        busy = true
        said = ""
        Core.scope.launch {
            try {
                Say.it("${Lib.ask("addon_add", "link" to url.trim()).text()} added")
                if (url == link) link = ""
                read()
                Front.afresh()
            } catch (x: Exception) {
                if (url == link) said = x.words() else Say.bad(x.words())
            } finally {
                busy = false
            }
        }
    }
    Page("Add-ons") {
        Flow(null) {
            item("mine") {
                Heading("Your add-ons")
                Text("Every add-on that’s on can see what you look up.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink2, style = Type.small)
            }
            items(all, { it.key }) { a ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Switch(a.name, listOf(a.what, a.went).filter { it.isNotEmpty() }.joinToString(". "), a.on) { change("addon_on", "key" to a.key, "on" to it) } }
                    RoundButton(R.drawable.ic_ellipsis, "More about ${a.name}", Modifier.padding(end = 8.dp)) { more = a.key }
                }
            }
            item("add") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                    // a link can hold a sign-in: it isn't shown
                    Field(link, { link = it; said = "" }, Modifier.fillMaxWidth(), "Paste an add-on’s link", secret = true, type = KeyboardType.Uri) { add(link) }
                    if (said.isNotEmpty()) Text(said, color = ink.shu, style = Type.small)
                    Button(if (busy) "Checking…" else "Add", icon = R.drawable.ic_plus, kind = Kind.Line, busy = busy, on = link.isNotBlank(), caps = false) { add(link) }
                }
            }
            item("list") {
                Heading("From Stremio’s list")
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 8.dp), Arrangement.spacedBy(12.dp)) {
                    Text("Other people make and run these. Tubcal hasn’t checked them.", color = ink.ink2, style = Type.small)
                    Search(filter, { filter = it }, "Filter")
                }
            }
            val some = offers.value?.filter { filter.isBlank() || filter.trim().lowercase() in "${it.name} ${it.what} ${it.words}".lowercase() }
            if (some == null) item("wait") { if (offers.trouble != null) Trouble(offers.trouble!!, Modifier.padding(Gap.edge), does = offers::again) else Breathing("Reading the list", Modifier.padding(Gap.edge)) }
            else if (some.isEmpty()) item("none") { Text("No add-on by that name.", Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), ink.ink3, style = Type.body) }
            items(some.orEmpty(), { it.url }) { o ->
                Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = 14.dp).padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Text(o.name, style = Type.body)
                        if (o.what.isNotEmpty()) Text(o.what, color = ink.ink3, style = Type.small)
                        if (o.words.isNotEmpty()) Text(o.words, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                    Button(if (o.setup.isNotEmpty()) "Set up" else "Add", icon = if (o.setup.isNotEmpty()) R.drawable.ic_external_link else R.drawable.ic_plus, kind = Kind.Line, small = true, on = !busy, caps = false) {
                        if (o.setup.isNotEmpty()) {
                            Window.web(o.setup)
                            Say.it("Set it up in your browser, then paste its link here.")
                        } else add(o.url)
                    }
                }
            }
        }
    }
    val at = all.indexOfFirst { it.key == more }
    all.getOrNull(at)?.let { a ->
        Sheet({ more = null }) { close ->
            SheetTitle(a.name, note = a.words)
            if (at > 0) Line("Move up", R.drawable.ic_chevron_up, "Streams of the first add-on come first") { change("addon_move", "key" to a.key, "by" to -1) }
            if (at < all.size - 1) Line("Move down", R.drawable.ic_chevron_down) { change("addon_move", "key" to a.key, "by" to 1) }
            if (a.page) Line("Set up in your browser", R.drawable.ic_external_link) { close { Core.scope.launch { Window.web(Lib.ask("addon_page", "key" to a.key).text()) } } }
            if (!a.own) Line("Remove", R.drawable.ic_trash_2, danger = true) {
                close {
                    change("addon_drop", "key" to a.key)
                    Say.offer("Add-on removed", "Undo") { change("addon_back") }
                }
            }
        }
    }
}

// ── settings ────────────────────────────────────────────────────────────────

@Serializable
private data class Choices(val region: String = "", val archive: Boolean = true, val off_watchlist: Boolean = true, val p2p_off: Boolean = false, val follow_on: Boolean = true)

@Composable
internal fun FilmSettings() = Column {
    var c by remember { mutableStateOf<Choices?>(null) }
    var regions by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
    var addons by remember { mutableStateOf<List<Addon>>(emptyList()) }
    LaunchedEffect(Unit) {
        regions = listOf("" to "Same as this phone") + Lib.ask("regions").asList.map { (it as JsonArray)[0].text() to it[1].text() }
        addons = Lib.ask("addons").to()
        c = Lib.ask("choices").to()
    }
    val now = c ?: return@Column Breathing("", Modifier.padding(Gap.edge))
    fun choose(key: String, value: Any, new: Choices) {
        c = new
        Core.scope.launch {
            Lib.ask("choose", "key" to key, "value" to value)
            Streams.forget()
        }
    }
    Group {
        Setting("Add-ons", "${addons.count { it.on }} on", R.drawable.ic_layers, does = { Nav.open("films-addons") })
        Switch("Internet Archive", value = now.archive, about = "Plays films that are free to share from archive.org.") { choose("archive", it, now.copy(archive = it)) }
        if (Modules.all.any { it.peers != null }) {
            Switch("P2P streams", PEERS, !now.p2p_off, about = "Add-ons that only list torrents need this. Turning it off stops what’s streaming that way.") {
                choose("p2p_off", !it, now.copy(p2p_off = !it))
                if (!it) Showing.stopPeers()
            }
            Switch("P2P on mobile data", "A film is often over 1 GB", Set.peersAnywhere, !now.p2p_off) { Set.peersAnywhere = it }
        }
        Switch("Play the next episode", value = now.follow_on) { choose("follow_on", it, now.copy(follow_on = it)) }
        Switch("Remove watched films from To watch", value = now.off_watchlist) { choose("off_watchlist", it, now.copy(off_watchlist = it)) }
        Choose("Country", "", regions, now.region, "Used for JustWatch and for which old films are free where you live.") { choose("region", it, now.copy(region = it)) }
    }
    Group("Your folders") {
        Set.folders.texts().forEach { f -> Setting(Folders.name(f), icon = R.drawable.ic_folder) { RoundButton(R.drawable.ic_x, "Remove this folder") { Folders.drop(f) } } }
        Setting("Add a folder", icon = R.drawable.ic_plus, about = "Files are matched by name, like “Detour (1945).mkv” or “Twin Peaks S01E02.mkv”.", does = { Folders.add() })
        if (Set.folders.isNotEmpty()) Setting("Look through them again", icon = R.drawable.ic_refresh_cw, does = {
            Core.scope.launch { Folders.look()?.let { (all, _) -> Say.it("${Fmt.many(all, "file")} found") } }
        })
    }
}
