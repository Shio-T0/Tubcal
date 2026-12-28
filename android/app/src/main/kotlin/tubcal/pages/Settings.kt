package tubcal.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.launch
import tubcal.BuildConfig
import tubcal.R
import tubcal.core.Background
import tubcal.core.Catalogue
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Installer
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Notices
import tubcal.core.Prefs
import tubcal.core.Releases
import tubcal.core.Say
import tubcal.core.io
import tubcal.core.words
import tubcal.ui.Title
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Group
import tubcal.ui.Kind
import tubcal.ui.Page
import tubcal.ui.Pick
import tubcal.ui.Setting
import tubcal.ui.Switch
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink

@Composable
fun SettingsPage(e: Entry) {
    val room = Catalogue.of(e.arg)
    val module = Modules.find(e.arg)
    when {
        room != null && module != null -> Page(room.name) { Flow(e) { item { module.Settings() } } }
        e.arg == "updates" -> Page("New versions") { Flow(e) { item { Updates() } } }
        e.arg == "bar" -> Page("The bar") { Flow(e) { item { TheBar() } } }
        else -> Page("Settings") { Flow(e) { item { Index() } } }
    }
}

@Composable
private fun more() = Glyph(R.drawable.ic_chevron_right, 17.dp, ink.ink3)

@Composable
private fun Index() = Column {
    Group("Look") {
        Column(Modifier.padding(horizontal = 18.dp, vertical = 12.dp), Arrangement.spacedBy(10.dp)) {
            Text("Colours", style = Type.body)
            Pick(listOf("phone" to "Phone", "day" to "By the day", "light" to "Day", "dark" to "Evening"), Prefs.theme) { Prefs.theme = it }
        }
        Switch("Keep things still", "Pages change without moving.", Prefs.still) { Prefs.still = it }
        Setting("The bar", Modules.bar.joinToString { it.name }, does = { Nav.open("settings:bar") }) { more() }
    }
    Group("Modules") {
        Modules.here.forEach { c -> Setting(c.name, icon = c.icon, does = { Nav.open("settings:${c.id}") }) { more() } }
        Setting("Add or take off", "Which modules are on this phone", R.drawable.ic_package, does = { Nav.open("modules") }) { more() }
    }
    Group("While Tubcal is closed") {
        Switch("Look in the rooms", "Every quarter of an hour or so, for what's new.", Prefs.background) {
            Prefs.background = it
            Background.arrange()
        }
        var notices by remember { mutableStateOf(Notices.allowed) }
        LifecycleResumeEffect(Unit) {
            notices = Notices.allowed
            onPauseOrDispose {}
        }
        Setting("Notices", if (notices) "Android shows them. Each room has a channel of its own." else "Android doesn't show Tubcal's notices yet.", does = {
            Window.start(android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, BuildConfig.APPLICATION_ID))
        }) { more() }
    }
    Group("Your things") {
        Switch("Private session", "Nothing you play or read is kept until you turn this off.", Prefs.private) { Prefs.private = it; tubcal.core.Rust.private(it) }
        PicturesKept()
    }
    Group("Tubcal") {
        Setting("New versions", if (Releases.ready != null) "${Releases.ready!!.version} is here" else "This is ${BuildConfig.VERSION_NAME}", does = { Nav.open("settings:updates") }) { more() }
        Setting("What it's made of", "The licence, and everyone whose work is in here", does = { Nav.open("licences") }) { more() }
        Setting("On GitHub", "The code, and where to say something's wrong", does = { Window.web("https://github.com/Shio-T0/Tubcal") }) { Glyph(R.drawable.ic_external_link, 16.dp, ink.ink3) }
    }
}

@Composable
private fun PicturesKept() {
    val scope = rememberCoroutineScope()
    var kept by remember { mutableStateOf<Long?>(null) }
    androidx.compose.runtime.LaunchedEffect(Unit) { kept = io { tubcal.core.Core.app.cacheDir.walk().filter { it.isFile }.sumOf { it.length() } } }
    Setting("Clear the cache", kept?.let { "${Fmt.size(it)} of pictures and pages that can be fetched again" } ?: "Pictures and pages that can be fetched again", does = {
        scope.launch {
            io { tubcal.core.Core.app.cacheDir.listFiles()?.forEach { it.deleteRecursively() } }
            coil3.SingletonImageLoader.get(tubcal.core.Core.app).memoryCache?.clear()
            kept = 0
            Say.it("Cleared")
        }
    })
}

@Composable
private fun TheBar() = Column {
    Text("Three rooms stand beside Today. The others are behind the last button.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink2, style = Type.small)
    Group {
        val bar = Modules.bar.map { it.id }
        Modules.rooms.forEach { r ->
            val at = bar.indexOf(r.id)
            Setting(r.name, icon = r.icon, does = {
                // a room that's on it moves to the front; another takes the last place
                Prefs.bar = (if (at >= 0) listOf(r.id) + (bar - r.id) else bar.take(2) + r.id).joinToString(",")
            }) { if (at >= 0) Text(listOf("First", "Second", "Third")[at], color = ink.ink2, style = Type.small) }
        }
    }
    Text("Press a room to give it a place, and press one that has a place to put it first.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink3, style = Type.small)
}

@Composable
private fun Updates() = Column {
    val scope = rememberCoroutineScope()
    var said by remember { mutableStateOf("") }
    var allowed by remember { mutableStateOf(Installer.allowed) }
    LifecycleResumeEffect(Unit) {
        allowed = Installer.allowed
        onPauseOrDispose {}
    }
    val ready = Releases.ready
    Group {
        Setting("Tubcal ${BuildConfig.VERSION_NAME}", when {
            ready != null -> "${ready.version} is downloaded. Tubcal closes while it goes in, and a notice says when it's ready."
            said.isNotEmpty() -> said
            Prefs.lookedAt > 0 -> "Looked ${Fmt.ago(Prefs.lookedAt)}."
            else -> ""
        }) {
            Button(if (ready != null) "Put in" else "Look now", kind = Kind.Line, small = true, busy = Releases.looking) {
                if (ready != null) Window.notices { Releases.putIn() }
                else scope.launch {
                    try {
                        said = if (Releases.look(asked = true)) "" else "This is the newest."
                    } catch (e: Throwable) {
                        said = e.words()
                    }
                }
            }
        }
    }
    Group {
        Switch("Put new versions in by themselves", if (Installer.silent) "They come from Tubcal's releases on GitHub, and go in while Tubcal is closed." else "They come from Tubcal's releases on GitHub. This Android asks you before each one.", Prefs.updates) {
            Prefs.updates = it
            Background.arrange()
        }
        Switch("Over mobile data, too", "Otherwise only on Wi-Fi.", Prefs.updatesAnywhere, Prefs.updates) { Prefs.updatesAnywhere = it }
        Setting("Installing", if (allowed) "Android lets Tubcal put its own pieces in." else "Android doesn't let Tubcal put its own pieces in yet.", does = { Window.start(Installer.allow()) }) { more() }
    }
}

@Composable
fun LicencesPage(e: Entry) = Page("What it's made of") {
    val all = e.keep { io -> tubcal.core.Load(io) { tubcal.core.io { tubcal.core.Core.app.assets.open("licences.txt").bufferedReader().readText() } } }
    Flow(e) {
        item { Text("Tubcal is free software under the GNU General Public License, version 3 or later. It comes with no warranty.", Modifier.padding(Gap.edge), style = Type.body) }
        all.value?.let { text ->
            items(text.split(Regex("\n\\s*\n"))) { p ->
                val head = p.trimStart().takeWhile { it == '#' }.length
                val words = p.trim().trimStart('#').trim()
                when {
                    head in 1..2 -> Title(words, Type.h3, modifier = Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp, bottom = 6.dp))
                    head > 2 -> Text(words, Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 3.dp), style = Type.strong)
                    // a list keeps its lines, the rest runs on
                    else -> Text(words.replace(Regex("\n(?!\\s*[-*•] )\\s*"), " ").replace(Regex("(?m)^\\s*[-*] "), "•  "), Modifier.padding(horizontal = Gap.edge, vertical = 5.dp), ink.ink2, style = Type.small)
                }
            }
        }
    }
}
