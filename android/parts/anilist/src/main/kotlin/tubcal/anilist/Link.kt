package tubcal.anilist

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.words
import tubcal.ui.Button
import tubcal.ui.Face
import tubcal.ui.Field
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Group
import tubcal.ui.Kind
import tubcal.ui.Page
import tubcal.ui.RoundButton
import tubcal.ui.Setting
import tubcal.ui.Slip
import tubcal.ui.Sure
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink

/** In a room's settings: who you are on AniList, or the way in. */
@Composable
fun Account() = Group("AniList") {
    val me = AniList.me
    var out by remember { mutableStateOf(false) }
    if (!AniList.connected) Setting("Connect your account", "Your list, scores and place in every title, kept on AniList.", R.drawable.ic_user_plus, does = { Nav.open("anilist") }) { Glyph(R.drawable.ic_chevron_right, 17.dp, ink.ink3) }
    else Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Face(me?.face, me?.name ?: "", 44.dp)
        Column(Modifier.weight(1f)) {
            Text(me?.name ?: "Signed in", style = Type.strong)
            Text("Your list and scores are kept there", color = ink.ink3, style = Type.small)
        }
        Button("Sign out", kind = Kind.Line, small = true) { out = true }
    }
    if (out) Sure("Sign out of AniList?", "Your list stays on AniList. This phone forgets the sign-in and the client it was made with.", "Sign out", { out = false }) { AniList.signOut() }
}

/** What a page shows where your list would be. */
@Composable
fun Invitation(words: String, modifier: Modifier = Modifier) = Slip(modifier.fillMaxWidth()) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Title("Your AniList goes here", Type.h3)
        Text(words, color = ink.ink2, style = Type.small)
        Button("Connect AniList") { Nav.open("anilist") }
    }
}

@Composable
private fun Step(n: Int, title: String, content: @Composable () -> Unit) = Row(Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp), Arrangement.spacedBy(16.dp)) {
    Text("$n", Modifier.width(22.dp), ink.ink3, style = Type.h2)
    Column(Modifier.weight(1f).padding(top = 5.dp), Arrangement.spacedBy(12.dp)) {
        Text(title, style = Type.strong)
        content()
    }
}

/** AniList has no sign-in of Tubcal's own: each person makes a client there, once. */
@Composable
internal fun LinkPage() = Page("Connect AniList") {
    val scope = rememberCoroutineScope()
    var id by rememberSaveable { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var trouble by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun go(does: suspend () -> Unit) = scope.launch {
        busy = true
        trouble = null
        try {
            does()
        } catch (e: Exception) {
            trouble = e.words()
        } finally {
            busy = false
        }
    }.let {}
    Flow(null) {
        if (AniList.connected) {
            item { Account() }
            return@Flow
        }
        item { Title("Your list, with you", Type.h1, modifier = Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp)) }
        if (trouble != null) item { Trouble(trouble!!, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp)) }
        if (Modules.all.any { it.lends }) item {
            Slip(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 18.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Your computer is signed in already", style = Type.strong)
                    Text("Its sign-in comes over the encrypted link, which nobody else can read.", color = ink.ink2, style = Type.small)
                    Button("Use the computer's", busy = busy) { go { AniList.borrow() } }
                }
            }
        }
        if (AniList.configured) {
            item {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(14.dp)) {
                    Text("AniList asks you in the browser whether Tubcal may use your account. Come back here afterwards.", color = ink.ink2, style = Type.body)
                    Button("Sign in", Modifier.fillMaxWidth(), busy = AniList.waiting) { AniList.signIn() }
                    Button("Use another client", kind = Kind.Quiet, small = true) { AniList.signOut() }
                }
            }
            return@Flow
        }
        item { Text("AniList wants everyone who uses an app like this to register it once. It takes a minute.", Modifier.padding(horizontal = Gap.edge).padding(top = 10.dp), ink.ink2, style = Type.body) }
        item {
            Step(1, "Make a client on AniList") {
                Text("Under Settings, Developer, press Create New Client. Any name will do. The redirect address has to be exactly this:", color = ink.ink2, style = Type.small)
                Slip(Modifier.fillMaxWidth(), pad = androidx.compose.foundation.layout.PaddingValues(start = 14.dp, end = 4.dp, top = 4.dp, bottom = 4.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(AniList.redirect, Modifier.weight(1f), style = Type.small.copy(fontFamily = tubcal.ui.Face.mono))
                        RoundButton(R.drawable.ic_copy, "Copy the address") { Window.copy(AniList.redirect) }
                    }
                }
                Button("Open AniList's settings", icon = R.drawable.ic_external_link, kind = Kind.Line, small = true) { Window.web("https://anilist.co/settings/developer") }
            }
        }
        item {
            Step(2, "Bring back its ID and secret") {
                Field(id, { v -> id = v.filter { it.isDigit() } }, hint = "ID", type = KeyboardType.Number)
                Field(secret, { secret = it }, hint = "Secret", secret = true)
            }
        }
        item {
            Step(3, "Sign in") {
                Text("AniList asks you in the browser. Come back here afterwards.", color = ink.ink2, style = Type.small)
                Button("Sign in", Modifier.fillMaxWidth(), on = id.isNotBlank() && secret.isNotBlank(), busy = busy || AniList.waiting) {
                    go {
                        AniList.use(id, secret)
                        AniList.signIn()
                    }
                }
            }
        }
    }
}
