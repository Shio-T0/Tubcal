// How bright the screen is: the phone's own brightness, on the scale of the phone's own slider, so each
// moves the other. Android wants a permission for that. Without it only Tubcal's window can be made
// brighter or darker, and Android locks the phone's slider for as long: so that's let go of as soon as you
// leave the whole screen or pull down the shade.
package tubcal.player

import android.content.Intent
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.Display
import android.view.WindowManager
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.roundToInt
import kotlin.math.sqrt
import tubcal.core.Core
import tubcal.ui.Window

internal object Light {
    /** You've let Tubcal change the phone's brightness. */
    val allowed: Boolean get() = Settings.System.canWrite(Core.app)

    fun allow(): Intent = Intent(Settings.ACTION_MANAGE_WRITE_SETTINGS, Uri.parse("package:${Core.app.packageName}"))

    /** What only the window has, while it has it. */
    private var own: Float? = null

    /** How far the phone's slider goes now, of all the screen could do: in the dark, Android stops it early. */
    private var most = 1f

    /** Where the slider is, from 0 to 1. */
    fun now(): Float = own ?: share() ?: curve(raw())

    fun set(to: Float) {
        if (allowed && runCatching { put(to) }.isSuccess) return free()
        if (own == null) most = share()?.let(::power)?.takeIf { it > 0 }?.let { (raw() / it).coerceIn(0.2f, 1f) } ?: 1f
        own = to
        window((power(to) * most).coerceIn(0f, 1f))
    }

    /** The phone's own brightness again. */
    fun free() {
        if (own == null) return
        own = null
        window(WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE)
    }

    private fun window(to: Float) = Window.activity?.window?.let { w -> w.attributes = w.attributes.apply { screenBrightness = to } }

    private fun put(to: Float) {
        if (Build.VERSION.SDK_INT >= 36 && Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1)
            Core.app.getSystemService(DisplayManager::class.java).setBrightness(Display.DEFAULT_DISPLAY, to * 100, DisplayManager.BRIGHTNESS_UNIT_PERCENTAGE)
        else Settings.System.putInt(Core.app.contentResolver, Settings.System.SCREEN_BRIGHTNESS, 1 + (power(to) * 254).roundToInt())
    }

    /** The slider's own number, which Android tells since the second Android 16. */
    private fun share(): Float? =
        if (Build.VERSION.SDK_INT >= 36 && Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1)
            runCatching { Core.app.getSystemService(DisplayManager::class.java).getBrightness(Display.DEFAULT_DISPLAY, DisplayManager.BRIGHTNESS_UNIT_PERCENTAGE) / 100 }.getOrNull()?.takeIf { it in 0f..1f }
        else null

    /** The setting is kept from 1 to 255, by the light the screen gives. */
    private fun raw(): Float = ((Settings.System.getInt(Core.app.contentResolver, Settings.System.SCREEN_BRIGHTNESS, 128) - 1) / 254f).coerceIn(0f, 1f)

    // The slider goes by what eyes see, not by the light: its middle is a twelfth of all the light.
    // This is the curve Android draws it with (hybrid log-gamma).
    internal fun power(share: Float): Float = (if (share <= 0.5f) share * share * 4 else exp((share - C) / A) + B).coerceIn(0f, 12f) / 12
    internal fun curve(power: Float): Float = (power * 12).let { if (it <= 1) sqrt(it) / 2 else A * ln(it - B) + C }.coerceIn(0f, 1f)

    private const val A = 0.17883277f
    private const val B = 0.28466892f
    private const val C = 0.55991073f
}
