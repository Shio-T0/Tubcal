// One search over every room and Saved. Each room answers for itself, as soon as it can.
package tubcal.pages

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Found
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Saved
import tubcal.core.s
import tubcal.ui.Breathing
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Heading
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Title
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

private class Looking(private val scope: CoroutineScope) {
    val found = mutableStateMapOf<String, List<Found>>()
    var asked by mutableStateOf("")
    var left by mutableStateOf(0)
    private var job: Job? = null

    fun ask(words: String) {
        if (words == asked) return
        asked = words
        job?.cancel()
        found.clear()
        left = 0
        if (words.length < 2) return
        found["saved"] = Saved.items.filter { x -> words.split(' ').all { w -> x.s("title").contains(w, true) || x.s("source").contains(w, true) || x.s("note").contains(w, true) } }.take(8)
            .map { x -> Kept.of(x).let { k -> Found(x.s("title"), "${k.one} · ${x.s("source")}", x.s("thumbnail").takeIf { it.startsWith("http") }, k.tall, icon = k.icon) { Kept.open(x) } } }
        val rooms = Modules.all
        left = rooms.size
        job = scope.launch {
            rooms.forEach { m ->
                launch {
                    val r = withTimeoutOrNull(12_000) { runCatching { m.find(words) }.getOrNull() }.orEmpty()
                    if (r.isNotEmpty()) found[m.id] = r
                    left--
                }
            }
        }
    }
}

@Composable
fun FindPage(e: Entry) {
    var words by rememberSaveable { mutableStateOf("") }
    val look = e.keep { Looking(it) }
    LaunchedEffect(words) {
        if (words.trim() != look.asked) delay(350)
        look.ask(words.trim())
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(start = 6.dp, end = Gap.edge, top = 6.dp, bottom = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_arrow_left, "Back") { Nav.back() }
            Search(words, { words = it }, "Find in every room", Modifier.weight(1f), open = look.asked.isEmpty(), done = { look.ask(words.trim()) })
        }
        val order = look.found.entries.filter { it.value.isNotEmpty() }.sortedByDescending { r -> r.value.maxOf { it.sure } + if (r.key == "saved") 0.5f else 0f }
        Flow(e) {
            // rooms answer one after another, and a better one goes above: the page stays at its top
            item("top") { Spacer(Modifier.height(1.dp)) }
            if (look.asked.length < 2) item("hint") { Empty("Find something", "By its name: a channel, a show, a film, a book, a podcast, an article, a person you write to.", R.drawable.ic_search) }
            for ((id, all) in order) {
                item("h$id") { Heading(if (id == "saved") "Saved" else tubcal.core.Catalogue.of(id)?.name ?: id) }
                items(all) { f -> FoundRow(f) }
            }
            if (look.left > 0) item("left") { Breathing("Looking", Modifier.padding(Gap.edge)) }
            else if (look.asked.length >= 2 && order.isEmpty()) item("none") { Empty("Nothing by that name", icon = R.drawable.ic_search) }
        }
    }
}

@Composable
fun FoundRow(f: Found) = Row(Modifier.fillMaxWidth().press(does = f.open).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
    val m = if (f.round) Modifier.size(48.dp) else if (f.tall) Modifier.width(44.dp).height(62.dp) else Modifier.width(84.dp).height(48.dp)
    if (f.picture != null || f.icon == null) Picture(f.picture, m, if (f.round) CircleShape else RoundedCornerShape(Round.s))
    else Box(Modifier.size(44.dp), Alignment.Center) { Glyph(f.icon, 21.dp, ink.ink2) }
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Title(f.title, Type.title)
        Facts(f.note)
    }
}
