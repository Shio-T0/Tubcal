package tubcal

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.core.Catalogue
import tubcal.core.Core
import tubcal.core.Fmt
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Places
import tubcal.core.Prefs
import tubcal.core.Rust
import tubcal.core.Releases
import tubcal.core.Saved
import tubcal.ui.Shell
import tubcal.ui.TubcalTheme
import tubcal.ui.Window

class MainActivity : ComponentActivity() {
    private var night by mutableStateOf(false)
    private var evening by mutableStateOf(Fmt.evening())

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        window.isNavigationBarContrastEnforced = false
        Window.activity = this
        night = resources.configuration.isNight()
        savedInstanceState?.getStringArray("pages")?.let(Nav::put)
        // what the phone itself says about motion
        val calm = Settings.Global.getFloat(contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        lifecycleScope.launch { Saved.start() }
        lifecycleScope.launch { Places.start() }
        lifecycleScope.launch {
            while (true) {
                delay(60_000)
                evening = Fmt.evening()
            }
        }
        lifecycleScope.launch {
            delay(20_000)
            runCatching { Releases.look() }
        }
        if (savedInstanceState == null) take(intent)
        setContent {
            val dark = when (Prefs.theme) {
                "light" -> false
                "dark" -> true
                "day" -> evening
                else -> night
            }
            LaunchedEffect(dark) { Window.dark = dark }
            TubcalTheme(dark, calm || Prefs.still) { Shell() }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    private fun take(i: Intent) {
        if (Core.debug) {
            i.getStringExtra("feed")?.let { Prefs.feed = it }
            i.getStringExtra("ask")?.let { Rust.debug(it) }
        }
        val route = i.getStringExtra("route")
        if (i.action == "tubcal.open" && route != null) {
            // what's asked for is to be seen, not what lies over it
            val own = Modules.ofPage(route.substringBefore(':'))
            tubcal.ui.Viewer.close()
            Modules.all.forEach { if (it !== own) it.uncover() }
            // in its own room, so that Back leads there
            if (own != null && Catalogue.of(own.id)?.room == true && Nav.room != own.id) Nav.go(own.id)
            Nav.open(route)
        } else if (i.action != Intent.ACTION_MAIN) {
            tubcal.ui.Viewer.close()
            Modules.all.forEach { it.uncover() }
            // a page none of the rooms has goes on to where it would have gone
            if (!Modules.link(i) && i.action == Intent.ACTION_VIEW) i.dataString?.let { Window.web(it) }
        }
    }

    override fun onStart() {
        super.onStart()
        Core.shown = true
    }

    override fun onStop() {
        Core.shown = false
        super.onStop()
    }

    override fun onDestroy() {
        if (Window.activity === this) Window.activity = null
        super.onDestroy()
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putStringArray("pages", Nav.written())
    }

    override fun onConfigurationChanged(c: Configuration) {
        super.onConfigurationChanged(c)
        night = c.isNight()
        // the bars are set up anew for a phone that's turned
        window.decorView.post {
            window.isNavigationBarContrastEnforced = false
            Window.tint()
        }
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        Window.leaving.toList().forEach { it() }
    }

    override fun onPictureInPictureModeChanged(on: Boolean, c: Configuration) {
        super.onPictureInPictureModeChanged(on, c)
        Window.small = on
    }

    private fun Configuration.isNight() = uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
}
