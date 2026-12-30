package tubcal.films

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Load
import tubcal.core.Nav
import tubcal.core.Saved
import tubcal.core.to
import tubcal.player.Engine
import tubcal.player.WordsList
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Heading
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.RoundButton
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Tab
import tubcal.ui.Tabs
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press
import tubcal.ui.scrolled

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TitlePage(e: Entry) {
    val key = e.arg
    val known = e.load("known") { Lib.here("known", "key" to key).let { if (it is kotlinx.serialization.json.JsonObject) it.to<Details>() else null } }
    val about = e.load("about") { Lib.here("title", "key" to key).to<Details>() }
    val mine = e.load("you ${Mine.turn} ${about.value != null}") { Lib.ask("you", "key" to key).to<You>() }
    var you by remember { mutableStateOf(You()) }
    mine.value?.let { you = it }
    val d = about.value ?: known.value
    val state = rememberLazyListState()
    var rating by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<Episode?>(null) }
    var picked by rememberSaveable { mutableStateOf<Long?>(null) }
    val season = picked ?: you.season ?: d?.seasons?.firstOrNull { it > 0 } ?: d?.seasons?.firstOrNull()
    var episodes by remember { mutableStateOf<Pair<Long, List<Episode>>?>(null) }
    if (d?.series == true && season != null) e.load("episodes $season ${Mine.turn} ${about.value != null}") { Lib.ask("episodes", "key" to key, "season" to season).to<List<Episode>>() }.value?.let { episodes = season to it }
    Column(Modifier.fillMaxSize()) {
        TopBar(d?.title ?: "", scrolled(state, 60.dp, 210.dp)) {
            val liked = key in Mine.favourites
            RoundButton(if (liked) R.drawable.ic_heart_fill else R.drawable.ic_heart, if (liked) "Remove from favourites" else "Add to favourites", tint = if (liked) ink.shu else null) { Mine.favourite(key) }
            val kept = d != null && Saved.has(d.saved)
            RoundButton(if (kept) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark, if (kept) "Remove from Saved" else "Save") { Films.save(key) }
        }
        Flow(null, Modifier.weight(1f), state) {
            if (about.trouble != null) item("bad") { Trouble(about.trouble!!, Modifier.padding(Gap.edge), does = about::again) }
            if (d == null) {
                if (about.busy) item("wait") { Breathing("", Modifier.padding(Gap.edge)) }
                return@Flow
            }
            item("still") { Still(d.still, d.band, d.series) }
            item("name") { Title(d.title, Type.h1.copy(fontSize = Type.name.fontSize * 1.24f, lineHeight = Type.name.lineHeight * 1.2f), modifier = Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), lines = 5) }
            item("does") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(10.dp)) {
                    val s = you.season
                    if (!d.series || s != null) Button(
                        (if (you.left > 0) "Resume" else "Play") + if (s != null && you.episode != null) (if (s == 0L) " special ${you.episode}" else " S$s E${you.episode}") else "", Modifier.fillMaxWidth(), R.drawable.ic_play_fill, on = you.plays.isNotEmpty(),
                    ) { Films.play(d.card, you.plays) }
                    if (you.`when`.isNotEmpty() && (!d.series || s != null)) Text(you.`when`, color = ink.ink3, style = Type.small)
                    else you.next?.let { Text(it, color = ink.ink3, style = Type.small) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val on = key in Mine.listed
                        Button("To watch", icon = if (on) R.drawable.ic_check else R.drawable.ic_plus, kind = if (on) Kind.Soft else Kind.Line, small = true, caps = false) { Mine.list(key) }
                        if (!d.series) Button(if (you.seen) "Watched" else "Mark as watched", icon = if (you.seen) R.drawable.ic_check else null, kind = if (you.seen) Kind.Soft else Kind.Line, small = true, caps = false) { Mine.watched(key, listOf(key), !you.seen, you.times) }
                        if (d.trailer.isNotEmpty()) Button("Trailer", icon = R.drawable.ic_play, kind = Kind.Line, small = true, caps = false) { trailer(d) }
                    }
                }
            }
            if (d.words.isNotEmpty()) item("words") { Text(d.words, Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), ink.ink2, style = Type.body) }
            item("rating") {
                Row(
                    Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp).fillMaxWidth().border(1.dp, ink.rule, RoundedCornerShape(5.dp)).press(RoundedCornerShape(5.dp)) { rating = true }.padding(horizontal = 14.dp, vertical = 12.dp).heightIn(min = 24.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Text("Your rating", Modifier.weight(1f), style = Type.body)
                    if (you.rating > 0) Stars(you.rating, 15.dp) else Text("Not rated", color = ink.ink3, style = Type.small)
                    Glyph(R.drawable.ic_pencil, 13.dp, ink.ink3)
                }
            }
            if (d.series) {
                val all = episodes?.takeIf { it.first == season }?.second
                item("eh") { Heading("Episodes") }
                if (d.seasons.size > 1 && season != null) item("seasons") { Seasons(d.seasons, season) { picked = it } }
                items(all.orEmpty(), { it.plays }) { x -> EpisodeRow(x) { open = x } }
                if (all != null && all.any { it.out }) item("all") {
                    val seen = all.filter { it.out }.all { it.watched }
                    Button(if (seen) "Mark season as not watched" else "Mark season as watched", Modifier.padding(horizontal = 6.dp, vertical = 6.dp), kind = Kind.Quiet, small = true) {
                        Mine.watched(key, all.filter { it.out && it.watched == seen }.map { it.plays }, !seen)
                    }
                }
                if (d.seasons.isEmpty() && !about.busy) item("noe") { Text("Your add-ons list no episodes for this series.", Modifier.padding(horizontal = Gap.edge), ink.ink2, style = Type.body) }
            } else {
                item("sh") { Heading("Streams") }
                item("streams") { StreamList(key, Streams.of(key), (Engine.now as? Showing)?.takeIf { it.plays == key }?.way ?: "") { Films.play(d.card, key, it) } }
            }
            if (d.facts.isNotEmpty()) item("dh") { Heading("Details") }
            items(d.facts, { "f${it.label}" }) { FactRow(it) }
            if (d.justwatch.isNotEmpty()) item("jw") { Button("Look it up on JustWatch", Modifier.padding(horizontal = 6.dp, vertical = 8.dp), R.drawable.ic_external_link, Kind.Quiet, small = true) { Window.web(d.justwatch) } }
        }
    }
    if (rating && d != null) RateSheet(d.title, you.rating, { rating = false }) { Mine.rate(key, it) }
    open?.let { x -> EpisodeSheet(d!!, x) { open = null } }
}

@Composable
private fun Seasons(all: List<Long>, on: Long, pick: (Long) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row(Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp)) { Chip(season(on), false, icon = R.drawable.ic_chevron_down) { open = true } }
    if (open) Sheet({ open = false }) { close ->
        SheetTitle("Season")
        all.forEach { n -> Line(season(n), chosen = n == on) { close { pick(n) } } }
    }
}

/** A name in it leads to what else they made. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FactRow(f: Fact, go: (String) -> Unit = { Nav.open("films-search:$it") }) = Column(Modifier.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(7.dp)) {
    Text(f.label, color = ink.ink3, style = Type.small)
    if (f.search) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { f.values.forEach { v -> Chip(v, false) { go(v) } } }
    else Text(f.values.joinToString(", "), color = ink.ink, style = Type.body)
}

@Composable
private fun RateSheet(title: String, was: Double, away: () -> Unit, rate: (Double) -> Unit) = Sheet(away) { close ->
    var now by remember { mutableDoubleStateOf(was) }
    SheetTitle(title)
    Column(Modifier.fillMaxWidth().padding(vertical = 14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
        Stars(now, 44.dp) { now = it }
        Text(if (now > 0) starred(now) else "Tap the left of a star for a half", color = ink.ink2, style = Type.small)
    }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 8.dp), Arrangement.spacedBy(10.dp)) {
        if (was > 0) Button("Remove", Modifier.weight(1f), kind = Kind.Line, caps = false) { close { rate(0.0) } }
        Button("Save", Modifier.weight(1f), on = now > 0 && now != was) { close { rate(now) } }
    }
}

/** An episode: what happens in it, and every way to watch it. */
@Composable
private fun EpisodeSheet(d: Details, x: Episode, away: () -> Unit) = Sheet(away, tall = true) { close ->
    SheetTitle(x.title, note = listOf(x.place, x.`when`).filter { it.isNotEmpty() }.joinToString(", "))
    val card = d.card.copy(label = x.title, still = x.still.ifEmpty { d.still })
    if (x.out) Row(Modifier.padding(horizontal = Gap.edge).padding(bottom = 14.dp), Arrangement.spacedBy(10.dp)) {
        Button(if (x.part > 0) "Resume" else "Play", Modifier.weight(1f), R.drawable.ic_play_fill) { close { Films.play(card, x.plays) } }
        Button(if (x.watched) "Watched" else "Mark as watched", Modifier.weight(1.3f), if (x.watched) R.drawable.ic_check else null, if (x.watched) Kind.Soft else Kind.Line, caps = false) { close { Mine.watched(d.key, listOf(x.plays), !x.watched) } }
    }
    if (x.words.isNotEmpty()) Text(x.words, Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), ink.ink2, style = Type.body)
    if (x.out) {
        Heading("Streams")
        StreamList(x.plays, remember(x.plays) { Streams.of(x.plays) }, (Engine.now as? Showing)?.takeIf { it.plays == x.plays }?.way ?: "") { w -> close { Films.play(card, x.plays, w) } }
    }
}

// ── under the picture while it plays ────────────────────────────────────────

/** Episodes, streams, subtitles and what it's about: one at a time. */
@Composable
internal fun Under(p: Showing) {
    val series = p.card.series
    val tabs = listOfNotNull("Episodes".takeIf { series }, "Streams", "Subtitles", "About")
    var on by rememberSaveable(p.card.key) { mutableStateOf(tabs[0]) }
    // nothing plays: another stream is what helps
    LaunchedEffect(Engine.trouble) { if (Engine.trouble != null) on = "Streams" }
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize()) {
        Tabs(tabs.map { Tab(it) }, tabs.indexOf(on)) { on = tabs[it] }
        when (on) {
            "Episodes" -> Beside(p, remember(p.card.key) { Load(scope) { Lib.here("title", "key" to p.card.key).to<Details>() } })
            "Streams" -> Flow(null, Modifier.weight(1f)) {
                item {
                    Spacer(Modifier.height(10.dp))
                    StreamList(p.plays, remember(p.plays) { Streams.of(p.plays) }, p.way) { Films.play(p.card, p.plays, it) }
                }
            }
            "Subtitles" -> Flow(null, Modifier.weight(1f)) {
                item {
                    Column(Modifier.padding(top = 10.dp)) {
                        if (Engine.words.isEmpty()) Text("No subtitles for this.", Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), ink.ink2, style = Type.body)
                        else WordsList { Engine.words(it) }
                    }
                }
            }
            else -> {
                val l = remember(p.card.key) { Load(scope) { Lib.here("title", "key" to p.card.key).to<Details>() } }
                fun leave(route: String) {
                    tubcal.player.Stage.down()
                    Nav.open(route)
                }
                Flow(null, Modifier.weight(1f)) {
                    item {
                        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(8.dp)) {
                            Title(p.title, Type.h3, lines = 3)
                            if (p.by.isNotEmpty()) Text(p.by, color = ink.ink3, style = Type.small)
                            p.about?.words?.takeIf { it.isNotEmpty() }?.let { Text(it, Modifier.padding(top = 4.dp), ink.ink2, style = Type.body) }
                        }
                    }
                    items(l.value?.facts.orEmpty(), { it.label }) { f -> FactRow(f) { leave("films-search:$it") } }
                    item { Button(if (series) "Open the series’ page" else "Open the film’s page", Modifier.padding(Gap.edge), kind = Kind.Line, caps = false) { leave("film:${p.card.key}") } }
                }
            }
        }
    }
}

@Composable
private fun Beside(p: Showing, l: Load<Details>) {
    val scope = rememberCoroutineScope()
    var picked by rememberSaveable(p.card.key) { mutableStateOf<Long?>(null) }
    val season = picked ?: p.about?.season
    if (season == null) return Box(Modifier.padding(Gap.edge)) { if (Engine.trouble == null) Breathing() }
    val all = remember(season, Mine.turn, l.value != null) { Load(scope) { Lib.ask("episodes", "key" to p.card.key, "season" to season).to<List<Episode>>() } }
    var shown by remember(season) { mutableStateOf<List<Episode>>(emptyList()) }
    all.value?.let { shown = it }
    val state = rememberLazyListState()
    // it opens on the one that plays
    LaunchedEffect(shown.isNotEmpty(), p.plays) { shown.indexOfFirst { it.plays == p.plays }.let { if (it > 2) state.scrollToItem(it - 1) } }
    Flow(null, state = state) {
        item("seasons") { Box(Modifier.padding(top = 14.dp)) { Seasons(l.value?.seasons ?: listOf(season), season) { picked = it } } }
        items(shown.filter { it.out }, { it.plays }) { x -> EpisodeRow(x, x.plays == p.plays) { Films.play(p.card.copy(label = x.title, still = x.still.ifEmpty { p.card.still }), x.plays) } }
    }
}
