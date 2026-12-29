// Puts pieces of Tubcal in and takes them out, through Android's own installer: a
// module is a split APK, and Android only takes one signed with the same key as the
// app, of the same version. Nothing is loaded from a folder, ever.
package tubcal.core

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Process
import android.provider.Settings
import android.util.Log
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

object Installer {
    /** You've let Tubcal install (Android asks for that once, on a page of its own). */
    val allowed: Boolean get() = Core.app.packageManager.canRequestPackageInstalls()

    fun allow(): Intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${Core.app.packageName}"))

    /** Android needn't ask each time (12 and up), and needn't stop Tubcal for a module (14 and up). */
    val silent = Build.VERSION.SDK_INT >= 31
    private val alive = Build.VERSION.SDK_INT >= 34

    internal var answer: CompletableDeferred<String?>? = null

    /**
     * `add` are splits by name (`base` too, for a new version), `drop` the splits to
     * take out. Comes back once it's in, when Tubcal lives through it; it has to be
     * started again then.
     */
    suspend fun put(add: Map<String, File>, drop: Collection<String> = emptyList(), quietly: Boolean = false) {
        val whole = "base" in add
        val installer = Core.app.packageManager.packageInstaller
        io { installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } } }
        val params = PackageInstaller.SessionParams(if (whole) PackageInstaller.SessionParams.MODE_FULL_INSTALL else PackageInstaller.SessionParams.MODE_INHERIT_EXISTING)
        params.setAppPackageName(Core.app.packageName)
        params.setSize(add.values.sumOf { it.length() })
        if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        if (alive && !whole) params.setDontKillApp(true)
        val wait = CompletableDeferred<String?>()
        val id = installer.createSession(params)
        try {
            io {
                installer.openSession(id).use { s ->
                    for ((name, file) in add) s.openWrite(name, 0, file.length()).use { out ->
                        file.inputStream().use { it.copyTo(out, 1 shl 16) }
                        s.fsync(out)
                    }
                    drop.forEach(s::removeSplit)
                    answer = wait
                    val told = Intent(Core.app, Installed::class.java).putExtra("quietly", quietly)
                    s.commit(PendingIntent.getBroadcast(Core.app, id, told, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE).intentSender)
                }
            }
            wait.await()?.let { throw Trouble(it) }
        } catch (e: Throwable) {
            runCatching { installer.abandonSession(id) }
            throw e
        }
    }

    /** Tubcal starts again, with what's in now. */
    fun again(from: Context) {
        from.startActivity(Intent(from, Again::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION).putExtra("pid", Process.myPid()))
    }
}

/** How it went, from Android. */
class Installed : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val said = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
        Log.i("tubcal", "installer: $status $said")
        val wait = Installer.answer
        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val ask = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                if (ask == null || intent.getBooleanExtra("quietly", false) && !Core.shown) wait?.complete("Android needs your permission. Open Tubcal to install the new version.")
                else context.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            PackageInstaller.STATUS_SUCCESS -> if (wait != null) wait.complete(null) else if (!intent.getBooleanExtra("quietly", false)) back(context)
            else -> wait?.complete(
                when (status) {
                    PackageInstaller.STATUS_FAILURE_ABORTED -> "Nothing was changed."
                    PackageInstaller.STATUS_FAILURE_STORAGE -> "There isn't enough room on this phone."
                    PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "This module doesn't work on this phone."
                    PackageInstaller.STATUS_FAILURE_CONFLICT -> "It's signed with a different key from this copy of Tubcal, so Android refused it."
                    PackageInstaller.STATUS_FAILURE_BLOCKED -> "Something on this phone is blocking the installation."
                    else -> "Android couldn't install it" + (said?.let { " ($it)" } ?: "") + "."
                },
            )
        }
    }

    /** A new version ended the Tubcal that asked for it. Android may not let this one open its window by itself; a notice does then. */
    private fun back(context: Context) {
        runCatching { context.startActivity(Intent(context, tubcal.MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        val going = goAsync()
        Core.scope.launch {
            delay(1500)
            if (!Core.shown) {
                Notices.channel("tubcal", "Tubcal updates")
                Notices.show("version", Notices.make("tubcal", "Tubcal ${tubcal.BuildConfig.VERSION_NAME} is installed", "Tap to open", Nav.TODAY).build())
            }
            going.finish()
        }
    }
}

/** A new version went in. */
class Replaced : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Releases.tidy()
        Background.arrange()
    }
}

/** In a process of its own: ends the old Tubcal and opens the new. */
class Again : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Process.killProcess(intent.getIntExtra("pid", -1))
        window.decorView.postDelayed({
            startActivity(packageManager.getLaunchIntentForPackage(packageName)!!.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
            finish()
            Runtime.getRuntime().exit(0)
        }, 250)
    }
}
