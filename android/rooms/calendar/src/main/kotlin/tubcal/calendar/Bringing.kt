// Files from elsewhere: Android asks for them, and Rust gets a copy.
package tubcal.calendar

import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.launch
import tubcal.core.Core
import tubcal.core.Files
import tubcal.ui.Window

internal object Bringing {
    private const val MOST = 60L * 1024 * 1024
    private val folder get() = Core.cache("calendar").resolve("in")

    /** Rust asked for one. Android knows few of these by their kind, so everything can be chosen. */
    fun pick(ends: List<String>) {
        val kinds = if (ends == listOf("json")) arrayOf("application/json", "application/octet-stream", "text/plain") else arrayOf("*/*")
        Window.ask(ActivityResultContracts.OpenDocument(), kinds) { u -> if (u != null) copy(u, "picked") }
    }

    /** From another app. */
    fun take(from: Uri) = copy(from, "bring")

    private fun copy(from: Uri, how: String) {
        Core.scope.launch {
            val f = Files.take(from, folder, MOST)
            Calendar.ready()
            Lib.ask(how, "path" to f.path)
        }
    }
}
