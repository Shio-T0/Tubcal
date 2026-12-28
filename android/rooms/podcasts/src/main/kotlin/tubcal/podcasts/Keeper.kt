package tubcal.podcasts

import android.app.NotificationManager
import android.content.Context
import android.content.pm.ServiceInfo
import android.util.Log
import androidx.compose.runtime.mutableStateMapOf
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import tubcal.core.Core
import tubcal.core.Drawer
import tubcal.core.Fmt
import tubcal.core.Notices
import tubcal.core.Say
import tubcal.core.asList
import tubcal.core.b
import tubcal.core.f
import tubcal.core.i
import tubcal.core.json
import tubcal.core.list
import tubcal.core.main
import tubcal.core.s
import tubcal.core.text
import tubcal.core.words

/**
 * Episodes kept on the phone. What's still to come is written down, and Android's own
 * work queue fetches it: it goes on with the screen off, and after a restart.
 */
object Keeper {
    /** How far each one is, 0 to 1; what isn't in here isn't being fetched. */
    val going = mutableStateMapOf<Long, Float>()
    private val drawer by lazy { Drawer("podcasts", "keeping") }

    /** Those to come: whether its show asked for it. */
    private val line = ConcurrentHashMap<Long, Boolean>()

    suspend fun start() {
        Notices.channel("podcasts.keep", "Episodes on their way", NotificationManager.IMPORTANCE_LOW)
        Lib.on(Core.scope) {
            val id = it.i("id") ?: return@on
            if (it.s("what") == "keeping" && line.containsKey(id)) going[id] = ((it.f("have") ?: 0.0) / (it.f("whole") ?: 1.0).coerceAtLeast(1.0)).toFloat().coerceIn(0f, 1f)
        }
        drawer.read()?.asList?.forEach { x -> x.i("id")?.let { line[it] = x.b("show") } }
        main { line.keys.forEach { going[it] = 0f } }
        run()
    }

    private fun write() = drawer.write(JsonArray(line.map { (id, show) -> json(mapOf("id" to id, "show" to show)) }))

    private fun run() {
        for (shows in listOf(false, true)) if (line.values.any { it == shows }) {
            val net = if (shows && !Set.mobile) NetworkType.UNMETERED else NetworkType.CONNECTED
            WorkManager.getInstance(Core.app).enqueueUniqueWork(
                "podcasts.keep.$shows", ExistingWorkPolicy.KEEP,
                OneTimeWorkRequestBuilder<Work>().setConstraints(Constraints.Builder().setRequiredNetworkType(net).build()).setInputData(workDataOf("shows" to shows)).build(),
            )
        }
    }

    private fun fetch(ids: List<Long>, show: Boolean) {
        ids.forEach { if (line.putIfAbsent(it, show) == null) going[it] = 0f }
        write()
        run()
    }

    /** Fetch it, stop fetching it, or take it off the phone. */
    fun press(e: Episode) {
        when {
            e.id in going -> stop(e.id)
            e.kept -> Desk.act("unkeep", "id" to e.id) { Say.it("Taken off this phone. It still streams.") }
            else -> tubcal.ui.Window.notices { fetch(listOf(e.id), false) }
        }
    }

    private fun stop(id: Long) {
        line -= id
        going -= id
        write()
        Core.scope.launch { Lib.ask("stop", "id" to id) }
    }

    /** The shows that keep their newest: fetch what's missing, drop what has had its turn. */
    suspend fun newest() {
        val r = Lib.ask("keeping")
        for (id in r.list("drop").mapNotNull { it.text().toLongOrNull() }) if (Track.now?.e?.id != id) Lib.ask("unkeep", "id" to id)
        val ids = r.list("fetch").mapNotNull { it.text().toLongOrNull() }
        main { if (ids.isNotEmpty()) fetch(ids, true) }
    }

    /** Heard to the end: its file has done what it was for. */
    fun heard(id: Long) {
        if (Set.dropHeard && Track.now?.e?.id != id && Desk.kept.any { it.id == id }) Desk.act("unkeep", "id" to id)
    }

    fun forget() {
        val w = WorkManager.getInstance(Core.app)
        listOf(false, true).forEach { w.cancelUniqueWork("podcasts.keep.$it") }
        line.keys.toList().forEach(::stop)
    }

    class Work(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        private val shows = p.inputData.getBoolean("shows", false)

        override suspend fun doWork(): Result {
            // after a restart Android starts this before anything has read the list
            if (line.isEmpty()) start()
            while (true) {
                val id = line.entries.firstOrNull { it.value == shows }?.key ?: break
                val e = runCatching { Lib.ask("episode", "id" to id).to<Episode>() }.getOrNull()
                if (e != null) {
                    // not allowed while Tubcal is away: then it's fetched as ordinary work, a few minutes at a time
                    runCatching { setForeground(info(e)) }
                    fetch(e)
                }
                main {
                    line -= id
                    going -= id
                    write()
                }
                Desk.lay()
            }
            return Result.success()
        }

        private suspend fun fetch(e: Episode) {
            // Rust fetches it on a thread that can't be interrupted, only told
            val done = Core.scope.async { runCatching { Lib.ask("keep", "id" to e.id, "by_show" to shows) } }
            val r = try {
                done.await()
            } catch (x: CancellationException) {
                Lib.ask("stop", "id" to e.id)
                throw x
            }
            r.onSuccess { if (!shows && !it.b("stopped") && Core.shown) Say.it("It's on this phone now") }
                .onFailure {
                    Log.w("tubcal", "keeping ${e.id}", it)
                    if (!shows) Say.bad(it.words())
                }
        }

        private fun info(e: Episode): ForegroundInfo {
            val more = line.size - 1
            val n = Notices.make("podcasts.keep", e.title, if (more > 0) "${e.show}, and ${Fmt.many(more, "more", "more")}" else e.show, "podcasts:kept").setOngoing(true).setProgress(0, 0, true).setSilent(true).build()
            return ForegroundInfo(if (shows) 41 else 40, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        }
    }
}
