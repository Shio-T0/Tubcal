// A room's links from other apps, once that's switched on in its settings.
package tubcal.ui

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import tubcal.R
import tubcal.core.Core

/** An activity-alias in a room's manifest that's off until you ask for it (`tubcal.read.Links`). */
class Links(alias: String) {
    private val name = ComponentName(Core.app, alias)
    private val pm = Core.app.packageManager
    var on by mutableStateOf(pm.getComponentEnabledSetting(name) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED)
        private set

    fun turn(to: Boolean) {
        pm.setComponentEnabledSetting(name, if (to) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, PackageManager.DONT_KILL_APP)
        on = to
    }
}

/** Its switch, and from Android 12 on the way to Android's own page, which has a say in it. */
@Composable
fun LinksHere(title: String, links: Links) = Group("Links") {
    val twice = Build.VERSION.SDK_INT >= 31
    Switch(title, if (twice) "From other apps. Android has to be told too, once: its page comes up under this switch." else "From other apps.", links.on) { links.turn(it) }
    if (links.on && twice) Setting("Android's page for it", "Press Add link there and tick them", R.drawable.ic_external_link, does = {
        Window.start(Intent(Settings.ACTION_APP_OPEN_BY_DEFAULT_SETTINGS, Uri.parse("package:${Core.app.packageName}")))
    })
}
