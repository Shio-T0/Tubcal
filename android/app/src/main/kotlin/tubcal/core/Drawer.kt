package tubcal.core

import android.util.AtomicFile
import java.io.File
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonElement

/** One of a room's lists, in a file of its own that's always written whole. In the cache it's only a copy to start with. */
class Drawer(module: String, name: String, cache: Boolean = false) {
    private val file = AtomicFile(File(if (cache) Core.cache(module) else Core.folder(module), "$name.json"))
    private val one = Mutex()

    suspend fun read(): JsonElement? = io { one.withLock { runCatching { parse(file.readFully().decodeToString()) }.getOrNull() } }

    fun write(v: JsonElement) {
        Core.scope.launch {
            io {
                one.withLock {
                    val out = file.startWrite()
                    try {
                        out.write(v.toString().toByteArray())
                        file.finishWrite(out)
                    } catch (e: java.io.IOException) {
                        file.failWrite(out)
                        throw e
                    }
                }
            }
        }
    }
}
