// Films from other people's computers (BitTorrent). It has no room: Films finds them
// and this brings them, and without it nothing on the phone can do so.
package tubcal.p2p

import androidx.annotation.Keep
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import tubcal.core.*

@Keep
object Lib : Rust("p2p") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

object P2p : Module, Peers {
    override val id = "p2p"
    override val peers get() = this

    override suspend fun open(source: JsonObject): Pair<String, List<JsonObject>> {
        val at = Lib.ask("open", "peer" to source).text()
        // the subtitles beside it come from the same computers: the film doesn't wait long for them
        val words = Core.scope.async { runCatching { Lib.ask("subtitles", "lang" to java.util.Locale.getDefault().language).asList.objs() }.getOrDefault(emptyList()) }
        return at to (withTimeoutOrNull(8000) { words.await() } ?: emptyList())
    }

    override fun close() {
        Core.scope.launch { Lib.ask("close") }
    }
}
