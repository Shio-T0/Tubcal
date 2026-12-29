package tubcal.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import tubcal.core.Core
import tubcal.core.Say

/** The window, for what's Android's: its bars, the way it's held, other apps. */
@SuppressLint("StaticFieldLeak")
object Window {
    var activity: ComponentActivity? = null
        internal set

    /** In a corner of the screen, over other apps (picture in picture). */
    var small by mutableStateOf(false)
        internal set

    /** Told when you go to another app by Home. */
    val leaving = mutableListOf<() -> Unit>()

    private val feet = androidx.compose.runtime.mutableStateMapOf<Any, androidx.compose.ui.unit.Dp>()

    /** How much of a page's foot has buttons of its own: what's said goes over them. */
    internal val foot get() = feet.values.maxOrNull() ?: androidx.compose.ui.unit.Dp(0f)

    @Composable
    fun Foot(height: androidx.compose.ui.unit.Dp) {
        val me = androidx.compose.runtime.remember { Any() }
        DisposableEffect(height) {
            feet[me] = height
            onDispose { feet.remove(me) }
        }
    }

    internal var dark = true
        set(v) {
            field = v
            tint()
        }

    /** How many dark things lie under the status bar: a picture, the theatre. */
    private var over by mutableIntStateOf(0)

    /** And under Android's own bar at the foot. */
    private var under by mutableIntStateOf(0)

    private val bars: WindowInsetsControllerCompat? get() = activity?.window?.let { WindowCompat.getInsetsController(it, it.decorView) }

    /** A page with paper of its own (the reader) says whether it's dark, whatever the rest is. */
    private var own: Boolean? = null

    internal fun tint() {
        bars?.isAppearanceLightStatusBars = !(own ?: (dark || over > 0))
        bars?.isAppearanceLightNavigationBars = !(own ?: (dark || under > 0))
    }

    @Composable
    fun OwnBars(dark: Boolean) = DisposableEffect(dark) {
        own = dark
        tint()
        onDispose {
            own = null
            tint()
        }
    }

    /** While it's here, the clock and such are drawn light: something dark is under them. */
    @Composable
    fun LightBars(on: Boolean = true, foot: Boolean = false) = DisposableEffect(on, foot) {
        if (on) over++
        if (on && foot) under++
        tint()
        onDispose {
            if (on) over--
            if (on && foot) under--
            tint()
        }
    }

    fun hideBars(hide: Boolean) {
        val b = bars ?: return
        b.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (hide) b.hide(WindowInsetsCompat.Type.systemBars()) else b.show(WindowInsetsCompat.Type.systemBars())
    }

    fun stayAwake(on: Boolean) {
        val w = activity?.window ?: return
        if (on) w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else w.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    /** What a page shows isn't kept in the app switcher or on a screenshot. */
    fun hidden(on: Boolean) {
        val w = activity?.window ?: return
        if (on) w.addFlags(WindowManager.LayoutParams.FLAG_SECURE) else w.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    fun hold(how: Int = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) {
        activity?.requestedOrientation = how
    }

    // ── asking Android ──────────────────────────────────────────────────────

    /** Opens something of Android's and brings back its answer: a permission, a file, a picture. */
    fun <I, O> ask(contract: ActivityResultContract<I, O>, with: I, done: (O) -> Unit) {
        val a = activity ?: return
        var l: ActivityResultLauncher<I>? = null
        l = a.activityResultRegistry.register("ask${asked++}", contract) {
            l?.unregister()
            done(it)
        }
        runCatching { l.launch(with) }.onFailure {
            l.unregister()
            Say.bad("No app on this phone can do that.")
        }
    }

    private var asked = 0

    fun may(permission: String) = Core.app.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    /** With this permission; Android asks for it the first time. */
    fun with(permission: String, no: String = "", does: () -> Unit) {
        if (may(permission)) does()
        else ask(ActivityResultContracts.RequestPermission(), permission) { if (it) does() else if (no.isNotEmpty()) Say.bad(no) }
    }

    /** Notices are asked about when there's first something to tell. */
    fun notices(then: () -> Unit = {}) {
        if (Build.VERSION.SDK_INT < 33 || may(Manifest.permission.POST_NOTIFICATIONS)) then()
        else ask(ActivityResultContracts.RequestPermission(), Manifest.permission.POST_NOTIFICATIONS) { then() }
    }

    // ── other apps ──────────────────────────────────────────────────────────

    /** An address from a page, a mail or a feed may only be the web's. */
    fun webAddress(url: String): Uri? {
        if (url.any { it.isISOControl() || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' }) return null
        val u = runCatching { Uri.parse(url.trim()) }.getOrNull() ?: return null
        return u.takeIf { it.scheme?.lowercase() in setOf("http", "https") && !it.host.isNullOrEmpty() && it.userInfo == null }
    }

    /** A link in something you read: a room that can show it does, else the browser. */
    fun follow(url: String) {
        if (tubcal.core.Modules.all.none { it.address(url) }) web(url)
    }

    fun web(url: String) {
        val u = webAddress(url) ?: return
        // (who sends it, so a browser doesn't hand it straight back)
        val i = Intent(Intent.ACTION_VIEW, u).addCategory(Intent.CATEGORY_BROWSABLE).putExtra(android.provider.Browser.EXTRA_APPLICATION_ID, Core.app.packageName)
        // Tubcal may be one of those that open such links, and this one is on its way out:
        // to the app it belongs to, or the browser
        val takers = takers(i)
        if (Core.app.packageName in takers) {
            val browsers = takers(Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com")).addCategory(Intent.CATEGORY_BROWSABLE))
            (takers.firstOrNull { it != Core.app.packageName && it !in browsers } ?: browsers.firstOrNull { it != Core.app.packageName })?.let(i::setPackage)
        }
        start(i)
    }

    /** The apps that would open it, the phone's own choice first. */
    private fun takers(i: Intent): List<String> {
        val pm = Core.app.packageManager
        val all = pm.queryIntentActivities(i, PackageManager.MATCH_DEFAULT_ONLY).map { it.activityInfo.packageName }.distinct()
        val first = pm.resolveActivity(i, PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName
        return all.sortedBy { it != first }
    }

    fun start(i: Intent) {
        val from = activity ?: Core.app
        if (from === Core.app) i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { from.startActivity(i) }.onFailure { Say.bad("No app on this phone can open that.") }
    }

    fun share(text: String, title: String = "") = start(
        Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text).apply { if (title.isNotEmpty()) putExtra(Intent.EXTRA_SUBJECT, title) }, null),
    )

    fun copy(text: String, secret: Boolean = false) {
        val c = ClipData.newPlainText("Tubcal", text)
        if (secret && android.os.Build.VERSION.SDK_INT >= 33) c.description.extras = android.os.PersistableBundle().apply { putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true) }
        Core.app.getSystemService(ClipboardManager::class.java).setPrimaryClip(c)
        // Android 13 and up says so itself
        if (android.os.Build.VERSION.SDK_INT < 33) Say.it("Copied")
    }
}
