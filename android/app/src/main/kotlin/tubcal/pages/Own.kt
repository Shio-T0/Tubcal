package tubcal.pages

import androidx.compose.runtime.Composable
import tubcal.core.Entry
import tubcal.core.Nav

/** The window's own pages: the ones no room has. */
@Composable
fun OwnPage(e: Entry) = when (e.page) {
    Nav.TODAY -> TodayPage(e)
    "saved" -> SavedPage(e)
    "find" -> FindPage(e)
    "settings" -> SettingsPage(e)
    "modules" -> Chooser(first = false)
    else -> LicencesPage(e)
}
