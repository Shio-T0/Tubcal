// Settings → Calendar: where your calendars come from, and how the pages behave. An
// account is connected on a page of its own, there while Rust has its form open.
package tubcal.calendar

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import tubcal.R
import tubcal.core.Nav
import tubcal.core.Notices
import tubcal.ui.*

private class Way(val kind: String, val name: String, val words: String)

private val ways = listOf(
    Way("google", "Google Calendar", "With a registration of your own"),
    Way("notion", "Notion Calendar", "Every calendar connected there"),
    Way("icloud", "iCloud", "With an app password"),
    Way("outlook", "Outlook", "With a Microsoft sign-in"),
    Way("fastmail", "Fastmail", "With an app password"),
    Way("nextcloud", "Nextcloud", "With an app password"),
    Way("caldav", "Another server", "Anything with CalDAV"),
    Way("feed", "By its address", "Proton, holidays, any .ics link"),
)

@Composable
internal fun CalendarSettings() = Column(Modifier.padding(bottom = 20.dp)) {
    val s = Set
    var on by remember { mutableStateOf<String?>(null) }
    if (s.accounts.isNotEmpty()) Group("Accounts") {
        s.accounts.forEach { a ->
            Setting(a.name, listOf(a.kind, a.state).filter { it.isNotEmpty() }.joinToString("  ·  "), does = { on = a.id }) {
                if (a.busy) Turning(16.dp) else Dot(if (a.bad) ink.shu else ink.moss, size = 9.dp)
            }
        }
    }
    if (s.feeds.isNotEmpty()) Group("Subscribed") { s.feeds.forEach { CalSetting(it) } }
    if (s.own.isNotEmpty()) Group("On this phone") { s.own.forEach { CalSetting(it) } }
    Group("Connect") { ways.forEach { w -> Setting(w.name, w.words, if (w.kind == "feed") R.drawable.ic_link else if (w.kind == "caldav") R.drawable.ic_at_sign else R.drawable.ic_calendar_days, does = { s.does("open", w.kind) }) } }
    Group("Files") {
        Setting("Import", icon = R.drawable.ic_upload, about = "A calendar file (.ics), an export of Google Calendar (.zip), or a table (.csv) from Google, Outlook or Notion.", does = { s.does("bring_in") })
        Setting("Save everything", "Calendar files (.zip)", R.drawable.ic_download, about = "A calendar file for each of your calendars, which other programs can import.", does = { s.does("take_out", "zip") })
        Setting("Save a table", "For a spreadsheet (.csv)", R.drawable.ic_download, about = "With a year back and a year ahead.", does = { s.does("take_out", "csv") })
    }
    Group("The pages") {
        Choose("A week begins on", options = listOf("0" to "Monday", "6" to "Sunday", "5" to "Saturday"), on = s.weekFrom) { s.does("set", "week", it) }
        Switch("Weekends in the week", value = s.weekend) { s.does("set_on", "weekend", it) }
        Switch("Week numbers", value = s.numbers) { s.does("set_on", "numbers", it) }
        Choose("Hours", options = listOf(false to "15:00", true to "3 pm"), on = s.twelve) { s.does("set_on", "twelve", it) }
        Choose("Your day begins", options = (5..12).map { "$it:00" to "$it:00" }, on = s.begin, about = "Hours outside your day are darker, and don't count when you copy your free times.") { s.does("set", "begin", it) }
        Choose("Your day ends", options = (15..23).map { "$it:00" to "$it:00" }, on = s.till) { s.does("set", "till", it) }
        Choose("A new event takes", options = listOf("15" to "15 minutes", "30" to "30 minutes", "45" to "45 minutes", "60" to "An hour", "90" to "An hour and a half"), on = s.long) { s.does("set", "long", it) }
        Clocks()
    }
    Group("Reminders and syncing") {
        if (!Notices.allowed) Setting("Notifications are off", "Reminders can't be shown", R.drawable.ic_triangle_alert, does = { Window.notices() })
        Choose(
            "Look for changes", options = listOf("2" to "Every 2 minutes", "5" to "Every 5 minutes", "15" to "Every 15 minutes", "60" to "Every hour", "0" to "Only when I ask"), on = s.every,
            about = "This is while Tubcal is open. When it's closed, Android lets it look every 15 minutes or so. Your own changes go out a few seconds after you make them. Subscribed calendars are read every few hours.",
        ) { s.does("set", "every", it) }
    }
    s.accounts.find { it.id == on }?.let { a -> AccountSheet(a) { on = null } }
}

@Composable
private fun CalSetting(c: CalLine) = Setting(c.name, c.trouble, does = { Set.does("calendar", c.id) }) { Box(Modifier.size(12.dp).background(tint(c.tint).mark, CircleShape)) }

@Composable
private fun AccountSheet(a: Account, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(a.name, a.kind, a.state)
    if (a.shut) Line("Sign in again", R.drawable.ic_key_round) { close { Set.does("again", a.id) } }
    else Line("Sync now", R.drawable.ic_refresh_cw) { Set.does("look", a.id) }
    if (a.calendars.isNotEmpty()) Kicker("Synced to this phone", Modifier.padding(start = Gap.edge, top = 14.dp, bottom = 4.dp))
    a.calendars.forEach { c -> Switch(c.name, c.trouble.ifEmpty { if (c.fixed) "Read only" else "" }, c.shown) { Set.does("sync_calendar", c.id, it) } }
    Rule(Modifier.padding(vertical = 8.dp))
    Line("Remove", R.drawable.ic_trash_2, danger = true) { close { Set.does("remove", a.id) } }
}

/** Clocks of other places, beside the hours of a day. */
@Composable
private fun Clocks() {
    var open by remember { mutableStateOf(false) }
    Set.zones.forEach { z -> Setting(z.label, z.note, R.drawable.ic_globe) { RoundButton(R.drawable.ic_x, "Take off", glyph = 16.dp, tint = ink.ink3) { Set.does("drop_zone", z.key) } } }
    if (Set.zones.size < 2) Setting("Another place's clock", "Beside the hours", R.drawable.ic_globe, does = { open = true })
    if (open) Sheet({ open = false; Set.does("find_zone", "") }, tall = true) { close ->
        var words by remember { mutableStateOf("") }
        SheetTitle("Another place's clock")
        Field(words, { words = it; Set.does("find_zone", it) }, Modifier.padding(horizontal = Gap.edge), hint = "A town: Tokyo, New York…", icon = R.drawable.ic_search, open = true)
        Set.zoneFound.forEach { z -> Line(z.label, note = z.note) { close { Set.does("add_zone", z.key) } } }
    }
}

// ── connecting ──────────────────────────────────────────────────────────────

@Composable
internal fun AccountPage() {
    val last = remember { mutableStateOf(Set.form) }
    val now = Set.form
    if (now.isNotEmpty() && now != last.value) last.value = now
    val kind = last.value
    fun leave() = Set.does("close")
    BackHandler { leave() }
    LaunchedEffect(Unit) {
        Calendar.ready()
        delay(700)
        if (Set.form.isEmpty() && Nav.top.page == "calendar-account") Nav.back()
    }
    Column(Modifier.fillMaxSize()) {
        TopBar(ways.find { it.kind == kind }?.name ?: "", back = ::leave)
        Column(Modifier.weight(1f).imePadding().verticalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 12.dp, bottom = 30.dp), Arrangement.spacedBy(24.dp)) {
            when (kind) {
                "google" -> Google()
                "outlook" -> Outlook()
                "notion" -> Notion()
                "feed" -> Feed()
                "" -> Unit
                else -> Server(kind)
            }
        }
    }
}

/** A field of the form, which Rust has too. */
@Composable
private fun Filled(name: String, said: String, hint: String, label: String = "", secret: Boolean = false, type: KeyboardType = KeyboardType.Text, action: ImeAction = ImeAction.Next, done: (() -> Unit)? = null) {
    val t = typed(said) { Set.put(name, it) }
    Field(t.text, { t.type(it.trim()) }, hint = hint, label = label, secret = secret, type = type, action = action, done = done)
}

@Composable
private fun Step(n: Int, title: String, words: String, content: @Composable () -> Unit = {}) = Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    Text("$n", Modifier.width(18.dp), ink.ink3, style = Type.h3)
    Column(Modifier.weight(1f), Arrangement.spacedBy(9.dp)) {
        Text(title, style = Type.strong)
        Text(words, color = ink.ink2, style = Type.small)
        content()
    }
}

@Composable
private fun Open(url: String) = Button("Open the page", icon = R.drawable.ic_external_link, kind = Kind.Line, small = true) { Window.web(url) }

/** What's happening with it, and the button. */
@Composable
private fun Go(text: String, active: Boolean = true) = Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
    val busy = Set.check == "busy"
    if (Set.check == "bad") Trouble(Set.checkWords)
    else if (Set.checkWords.isNotEmpty()) Text(Set.checkWords, color = ink.ink2, style = Type.small)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button(text, on = active && !busy, busy = busy, caps = false) { Set.does("go") }
        if (busy) Button("Stop", kind = Kind.Line, caps = false) { Set.does("stop") }
    }
}

@Composable
private fun Google() {
    if (Set.shared) {
        Text("Google's sign-in opens in your browser.")
        return Go("Sign in with Google")
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Google only lets registered apps in", style = Type.h3)
        Text("Registering Tubcal is free and done once, best on a computer. The registration is yours: nobody else is asked about your calendars. If you made one for Tubcal on your computer, the same one works here, and you can go straight to step 4.", color = ink.ink2, style = Type.small)
    }
    Step(1, "Make a project", "In the Google Cloud console, signed in with the account your calendar is on. Any name will do.") { Open("https://console.cloud.google.com/projectcreate") }
    Step(2, "Switch on the Google Calendar API", "Tap Enable, with your new project chosen at the top.") { Open("https://console.cloud.google.com/apis/library/calendar-json.googleapis.com") }
    Step(3, "Say who it's for", "Tap Get started and give it a name and your address. If it offers Personal mode, take that: it's for your own account only and asks for no review. Otherwise choose External, and then Publish app under Audience: left on Testing, Google signs you out every week.") { Open("https://console.cloud.google.com/auth/overview") }
    Step(4, "Create a client", "Create client, with Desktop app as its type, for the phone too. Then download its JSON file and choose it here, or copy the two lines.") {
        Open("https://console.cloud.google.com/auth/clients")
        Button("Choose the file…", icon = R.drawable.ic_folder, kind = Kind.Soft, small = true) { Set.does("client_file") }
        Filled("client", Set.client, "Client ID: …apps.googleusercontent.com")
        Filled("secret", Set.secret, "Client secret", secret = true, action = ImeAction.Done)
    }
    Step(5, "Sign in", "Google may say it hasn't verified the app: that's your own registration. Tap Advanced, then the link to go on. Leave the box for your calendars ticked.")
    Go("Sign in with Google", Set.client.isNotEmpty())
}

@Composable
private fun Outlook() {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Microsoft only lets registered apps in", style = Type.h3)
        Text("Registering Tubcal is free and done once, best on a computer. If you did it for Mail, or for Tubcal on your computer, use the same ID.", color = ink.ink2, style = Type.small)
    }
    Step(1, "Register an app", "At entra.microsoft.com: App registrations → New registration, with any name and personal Microsoft accounts allowed. Then Authentication → Add a platform → Mobile and desktop applications, with the address http://localhost.") {
        Open("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade")
    }
    Step(2, "Application (client) ID", "On the app's Overview page.") { Filled("client", Set.client, "00000000-0000-0000-0000-000000000000", action = ImeAction.Done) }
    Go("Sign in with Microsoft", Set.client.isNotEmpty())
}

@Composable
private fun Notion() {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Notion opens in your browser and asks whether Tubcal may use your workspace.")
        Text("Notion lets a program into everything your account can reach. Tubcal only asks for the calendars.", color = ink.ink2, style = Type.small)
        Text("It brings the calendars you've connected in Notion Calendar. One you connect here directly as well is shown once. Notion doesn't tell Tubcal about tasks or reminders.", color = ink.ink3, style = Type.small)
    }
    Go("Sign in with Notion")
}

@Composable
private fun Server(kind: String) {
    val own = kind == "icloud" || kind == "fastmail"
    if (own) Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Make an app password first", style = Type.h3)
        Text(
            if (kind == "icloud") "At account.apple.com: Sign-In and Security → App-Specific Passwords. Your own Apple password doesn't work here." else "In Fastmail: Settings → Privacy & Security → App passwords, with access to calendars.",
            color = ink.ink2, style = Type.small,
        )
        Open(if (kind == "icloud") "https://account.apple.com/account/manage" else "https://app.fastmail.com/settings/security/apps")
    }
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        if (!own) {
            Filled("address", Set.address, if (kind == "nextcloud") "cloud.example.org" else "dav.example.org", "Address", type = KeyboardType.Uri)
            if (kind == "caldav") Text("Left empty, it's looked for by your mail address.", color = ink.ink3, style = Type.small)
        }
        Filled(
            "login", Set.login, when (kind) { "icloud" -> "you@icloud.com"; "fastmail" -> "you@fastmail.com"; "nextcloud" -> "you"; else -> "you@example.org" },
            when (kind) { "nextcloud" -> "Name"; "icloud" -> "Apple account"; else -> "Name or address" }, type = KeyboardType.Email,
        )
        Filled("password", Set.password, "", if (kind == "caldav") "Password" else "App password", secret = true, action = ImeAction.Done)
        if (kind == "nextcloud") Text("In Nextcloud: Settings → Security → Create new app password.", color = ink.ink3, style = Type.small)
    }
    Go("Connect", Set.login.isNotEmpty() && Set.password.isNotEmpty() && (kind != "nextcloud" || Set.address.isNotEmpty()))
}

@Composable
private fun Feed() {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Filled("address", Set.address, "https://…", "Address", type = KeyboardType.Uri, action = ImeAction.Done) { if (Set.address.isNotEmpty()) Set.does("go") }
        Text("It's read again every few hours, and can't be changed from here.", color = ink.ink2, style = Type.small)
        Text("Holidays, a club, a timetable: an address that ends in .ics or begins with webcal. Proton Calendar: Settings → Calendars → Share with anyone. Google without a registration: a calendar's settings → Secret address in iCal format. Whoever has such an address can read the calendar.", color = ink.ink3, style = Type.small)
    }
    Go("Subscribe", Set.address.isNotEmpty())
}
