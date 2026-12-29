// Letters from one person's Tubcal to another's, as on the desktop
// (desktop/core/src/post.rs): one room can carry them (Chat, in a conversation the
// two already have), another has something to say in them (Minigames: a game's
// moves). Neither knows the other: they meet here.
package tubcal.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

interface Carrier {
    /** What stands in the way ("Sign in to Chat first."), or null; and everybody it can reach: `{talk, who, name}`. */
    suspend fun reach(): Pair<String?, List<JsonObject>>

    /** `words` is what anybody reading the conversation sees; without them it isn't shown there. It fails with a reason. */
    suspend fun send(talk: String, body: JsonElement, words: String?)

    /** The last letters in a conversation, the oldest first: `{talk, who, name, mine, at, body}`. */
    suspend fun look(talk: String): List<JsonObject>
}

interface Reader {
    suspend fun came(letters: List<JsonObject>)

    /** Your last letter there couldn't go out, and never will by itself. */
    suspend fun unsent(talk: String, why: String)

    /** What the button says that opens it, in the conversation. Null: it isn't one of its letters. */
    fun label(body: JsonObject): String?

    /** It was pressed there. */
    fun open(letter: JsonObject)
}

object Post {
    var carrier by mutableStateOf<Carrier?>(null)
    var reader by mutableStateOf<Reader?>(null)
}
