// Which modules are on this phone. The first page there is, and later a page of
// Settings. A module's code comes to the phone only when it's ticked here.
package tubcal.pages

import android.content.ActivityNotFoundException
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import tubcal.R
import tubcal.core.Catalogue
import tubcal.core.Choice
import tubcal.core.Fmt
import tubcal.core.Installer
import tubcal.core.Modules
import tubcal.core.Prefs
import tubcal.core.Releases
import tubcal.core.words
import tubcal.ui.Button
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Round
import tubcal.ui.Rule
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.dim
import tubcal.ui.ink
import tubcal.ui.paper
import tubcal.ui.press

@Composable
fun Chooser(first: Boolean) {
    val here = remember(Modules.here) { Modules.here.map { it.id } }
    val on = remember(here) { mutableStateListOf<String>().apply { addAll(here) } }
    var trouble by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableStateOf(0) }
    var allowed by remember { mutableStateOf(Installer.allowed) }
    var asking by remember { mutableStateOf(false) }
    var going by remember { mutableStateOf<List<String>?>(null) }
    LifecycleResumeEffect(Unit) {
        allowed = Installer.allowed
        onPauseOrDispose {}
    }
    LaunchedEffect(tries) {
        trouble = null
        runCatching { Releases.own() }.onFailure { trouble = it.words() }
    }
    val list = Releases.mine
    val work = Releases.work
    val want = Catalogue.parts(on).toSet()
    val add = want - Modules.splits
    val gone = here.filter { it !in on }

    fun put(forget: List<String>) = Releases.arrange(on.toList(), forget) { Prefs.chosen = true }
    fun go() {
        if (!Installer.allowed) asking = true else if (gone.isNotEmpty()) going = gone else put(emptyList())
    }

    Column(Modifier.fillMaxSize()) {
        if (!first) TopBar("Modules")
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(bottom = 24.dp)) {
            if (first) item("head") {
                Box(Modifier.fillMaxWidth().height(300.dp)) {
                    Hills(Modifier.fillMaxSize())
                    Column(Modifier.statusBarsPadding().padding(horizontal = Gap.edge).padding(top = 34.dp), Arrangement.spacedBy(8.dp)) {
                        Glyph(R.drawable.mark, 38.dp, ink.ink)
                        Text("Tubcal", Modifier.semantics { heading() }, style = Type.h1)
                        Text("Pick what you'd like on this phone. The rest isn't downloaded, and you can change it in Settings.", color = ink.ink2, style = Type.body)
                    }
                }
            } else item("words") { Text("What isn't ticked isn't on this phone.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink2, style = Type.small) }
            if (trouble != null) item("trouble") { Trouble(trouble!!, Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp)) { tries++ } }
            items(Catalogue.all, { it.id }) { c ->
                // what comes with it and isn't chosen by itself adds to its size
                val brings = Catalogue.parts(listOf(c.id)).filter { it == c.id || it !in Modules.splits && it !in Catalogue.parts(on - c.id) }
                Tick(c, c.id in on, list?.size(brings) ?: 0, work == null) {
                    if (c.id in on) {
                        on -= c.id
                        on -= Catalogue.leaning(c.id).toSet()
                    } else {
                        on += c.needs.filter { it !in on }
                        on += c.id
                    }
                }
            }
        }
        val changed = on.toSet() != here.toSet()
        AnimatedVisibility(changed || first || work != null) {
            Column(Modifier.background(ink.side)) {
                Rule()
                Row(Modifier.fillMaxWidth().then(if (first) Modifier.navigationBarsPadding() else Modifier).padding(horizontal = Gap.edge, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    if (work != null) {
                        Column(Modifier.weight(1f), Arrangement.spacedBy(9.dp)) {
                            Row {
                                Text(work.words, Modifier.weight(1f), style = Type.strong)
                                work.part?.let { Text("${(it * 100).toInt()}%", color = ink.ink2, style = Type.small) }
                            }
                            Box(Modifier.fillMaxWidth().height(4.dp).background(ink.sunken, CircleShape)) { Box(Modifier.fillMaxWidth(work.part ?: 1f).height(4.dp).background(if (work.part == null) ink.ink3 else ink.ink, CircleShape)) }
                        }
                        Button("Stop", kind = Kind.Line, small = true, on = work.part != null) { Releases.stop() }
                    } else {
                        Column(Modifier.weight(1f)) {
                            Text(
                                when {
                                    on.isEmpty() && first -> "Nothing picked yet"
                                    add.isEmpty() && gone.isEmpty() -> "Ready"
                                    add.isEmpty() -> "Takes ${gone.singleOrNull()?.let { Catalogue.of(it)?.name } ?: Fmt.many(gone.size, "module")} off this phone"
                                    list != null -> "${Fmt.size(list.size(add))} to download"
                                    else -> Fmt.many(on.size, "module")
                                },
                                style = Type.strong,
                            )
                            Text("Tubcal starts again when it's done.", color = ink.ink3, style = Type.small)
                        }
                        Button(if (first) "Put in" else if (add.isEmpty() && gone.isNotEmpty()) "Take off" else "Change", on = (on.isNotEmpty() || !first) && changed && (add.isEmpty() || list != null), does = ::go)
                    }
                }
            }
        }
    }
    if (asking) Sheet({ asking = false }) { close ->
        SheetTitle("Android asks you first", note = "Tubcal puts its own modules and new versions in. Android wants your word for that: turn on \u201cAllow from this source\u201d for Tubcal, then come back here.")
        Button("Open the setting", Modifier.fillMaxWidth().padding(horizontal = Gap.edge, vertical = 8.dp)) { close { runCatching { Window.start(Installer.allow()) } } }
    }
    going?.let { ids ->
        var forget by remember { mutableStateOf(false) }
        val names = ids.mapNotNull { Catalogue.of(it) }
        Sheet({ going = null }) { close ->
            SheetTitle(if (names.size == 1) "Take off ${names[0].name}?" else "Take off ${names.size} modules?")
            names.forEach { c -> if (c.keeps.isNotEmpty()) Line(c.name, c.icon, c.keeps) }
            Line(
                "Delete what they kept, too".takeIf { names.size > 1 } ?: "Delete what it kept, too", note = if (forget) "It can't be brought back." else "Otherwise it's here when you put it back.",
                end = { Box(Modifier.size(24.dp).border(1.5.dp, if (forget) ink.shu else ink.ruleStrong, RoundedCornerShape(6.dp)).background(if (forget) ink.shu else ink.surface, RoundedCornerShape(6.dp)), Alignment.Center) { if (forget) Glyph(R.drawable.ic_check, 16.dp, ink.bg) } },
            ) { forget = !forget }
            Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 12.dp), Arrangement.spacedBy(10.dp)) {
                Button("Not now", Modifier.weight(1f), kind = Kind.Line, caps = false) { close {} }
                Button("Take off", Modifier.weight(1f), kind = if (forget) Kind.Danger else Kind.Paper, caps = false) { close { put(if (forget) ids else emptyList()) } }
            }
        }
    }
}

@Composable
private fun Tick(c: Choice, on: Boolean, size: Long, active: Boolean, does: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(on = active, role = Role.Checkbox, does = does).semantics { stateDescription = if (on) "Picked" else "Not picked" }.padding(horizontal = Gap.edge, vertical = 14.dp),
    Arrangement.spacedBy(16.dp),
) {
    Glyph(c.icon, 24.dp, if (on) ink.ink else ink.ink3, Modifier.padding(top = 1.dp))
    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
        Row(verticalAlignment = Alignment.Bottom) {
            Text(c.name, style = Type.title)
            if (size > 0) Text("  ${Fmt.size(size)}", color = ink.ink3, style = Type.tiny, modifier = Modifier.padding(bottom = 2.dp))
        }
        Text(c.words, color = ink.ink2, style = Type.small)
        if (c.needs.isNotEmpty()) Text("Comes with ${c.needs.joinToString { Catalogue.of(it)!!.name }}", color = ink.ink3, style = Type.tiny)
    }
    Box(Modifier.padding(top = 1.dp).size(24.dp).background(if (on) ink.paper else ink.bg, CircleShape).border(1.5.dp, if (on) ink.paper else ink.ruleStrong, CircleShape), Alignment.Center) {
        if (on) Glyph(R.drawable.ic_check, 15.dp, ink.paperInk)
    }
}
