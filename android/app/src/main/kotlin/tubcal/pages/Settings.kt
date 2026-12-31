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
        // a part the rooms share, with settings of its own
        e.arg == "player" && module != null -> Page("Player") { Flow(e) { item { module.Settings() } } }
        e.arg == "updates" -> Page("Updates") { Flow(e) { item { Updates() } } }
        e.arg == "bar" -> Page("Bottom bar") { Flow(e) { item { TheBar() } } }
        else -> Page("Settings") { Flow(e) { item { Index() } } }
    }
}

@Composable
private fun more() = Glyph(R.drawable.ic_chevron_right, 17.dp, ink.ink3)

@Composable
private fun Index() = Column {
    Group("Appearance") {
        Column(Modifier.padding(horizontal = 18.dp, vertical = 12.dp), Arrangement.spacedBy(10.dp)) {
            Text("Colours", style = Type.body)
            Pick(listOf("phone" to "System", "day" to "By time", "light" to "Light", "dark" to "Dark"), Prefs.theme) { Prefs.theme = it }
        }
        Switch("Turn off animations", value = Prefs.still) { Prefs.still = it }
        Setting("Bottom bar", Modules.bar.joinToString { it.name }, does = { Nav.open("settings:bar") }) { more() }
    }
    Group("Modules") {
        Modules.here.forEach { c -> Setting(c.name, icon = c.icon, does = { Nav.open("settings:${c.id}") }) { more() } }
        if (Modules.has("player")) Setting("Player", icon = R.drawable.ic_play, does = { Nav.open("settings:player") }) { more() }
        Setting("Add or remove modules", icon = R.drawable.ic_package, does = { Nav.open("modules") }) { more() }
    }
    Group("While Tubcal is closed") {
        Switch("Check for new things", "About every 15 minutes", Prefs.background) {
            Prefs.background = it
            Background.arrange()
        }
        var notices by remember { mutableStateOf(Notices.allowed) }
        LifecycleResumeEffect(Unit) {
            notices = Notices.allowed
            onPauseOrDispose {}
        }
        Setting("Notifications", if (notices) "On. Each room has its own setting." else "Off in Android's settings", does = {
            Window.start(android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, BuildConfig.APPLICATION_ID))
        }) { more() }
    }
    Group("Privacy and storage") {
        Switch("Private session", value = Prefs.private, about = "Nothing you play or read is kept while this is on.") { Prefs.private = it; tubcal.core.Rust.private(it) }
        PicturesKept()
    }
    Group("Tubcal") {
        Setting("Updates", if (Releases.ready != null) "${Releases.ready!!.version} is ready to install" else "Version ${BuildConfig.VERSION_NAME}", does = { Nav.open("settings:updates") }) { more() }
        Setting("Licences", does = { Nav.open("licences") }) { more() }
        Setting("GitHub", "Source code and issues", does = { Window.web("https://github.com/Shio-T0/Tubcal") }) { Glyph(R.drawable.ic_external_link, 16.dp, ink.ink3) }
    }
}

@Composable
private fun PicturesKept() {
    val scope = rememberCoroutineScope()
    var kept by remember { mutableStateOf<Long?>(null) }
    androidx.compose.runtime.LaunchedEffect(Unit) { kept = io { tubcal.core.Core.app.cacheDir.walk().filter { it.isFile }.sumOf { it.length() } } }
    Setting("Clear the cache", kept?.let { Fmt.size(it) } ?: "", about = "Pictures and pages. Tubcal downloads them again when it needs them.", does = {
        scope.launch {
            io { tubcal.core.Core.app.cacheDir.listFiles()?.forEach { it.deleteRecursively() } }
            coil3.SingletonImageLoader.get(tubcal.core.Core.app).memoryCache?.clear()
            kept = 0
            Say.it("Cache cleared")
        }
    })
}

@Composable
private fun TheBar() = Column {
    Text("Choose three rooms to show beside Today. The rest are under Rooms.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink2, style = Type.small)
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
    Text("Tap a room to add it to the bar. Tap one that's already there to move it to the front.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink3, style = Type.small)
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
            ready != null -> "${ready.version} is downloaded. Tubcal closes while it installs, and a notification tells you when it's done."
            said.isNotEmpty() -> said
            Prefs.lookedAt > 0 -> "Checked ${Fmt.ago(Prefs.lookedAt)}"
            else -> ""
        }) {
            Button(if (ready != null) "Install" else "Check", kind = Kind.Line, small = true, busy = Releases.looking) {
                if (ready != null) Window.notices { Releases.putIn() }
                else scope.launch {
                    try {
                        said = if (Releases.look(asked = true)) "" else "You have the latest version."
                    } catch (e: Throwable) {
                        said = e.words()
                    }
                }
            }
        }
    }
    Group {
        Switch("Update automatically", if (Installer.silent) "" else "Android asks you before each update.", Prefs.updates, about = if (Installer.silent) "Updates come from Tubcal's releases on GitHub and install while Tubcal is closed." else "Updates come from Tubcal's releases on GitHub.") {
            Prefs.updates = it
            Background.arrange()
        }
        Switch("Update over mobile data", value = Prefs.updatesAnywhere, active = Prefs.updates) { Prefs.updatesAnywhere = it }
        Setting("Permission to install", if (allowed) "Allowed" else "Not allowed yet", does = { Window.start(Installer.allow()) }) { more() }
    }
}

@Composable
fun LicencesPage(e: Entry) = Page("Licences") {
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
