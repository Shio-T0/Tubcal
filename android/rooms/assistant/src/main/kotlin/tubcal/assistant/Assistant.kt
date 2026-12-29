// The Assistant: Tubcal's own on your computer, asked from here. The model, the rooms
// it looks in and its voice are there (desktop/modules/assistant/src/far.rs); the page,
// the microphone, the loudspeaker and what it opens or plays are this phone's.
package tubcal.assistant

import androidx.compose.runtime.Composable
import tubcal.R
import tubcal.core.*

internal object Set {
    private val c = Choices("assistant")

    /** Answers to what's written are spoken too. */
    var aloud by c("aloud", false)

    /** It can be spoken over. */
    var over by c("over", true)

    fun forget() = c.forget()
}

object Assistant : Module {
    override val id = "assistant"
    override val pages = setOf(id, "assistant-past")

    override suspend fun start() = main { Talk.start() }
    override fun hush(who: String) = Core.ui { Talk.quietFor(who) }
    override suspend fun forget() = Set.forget()

    override fun full(entry: Entry) = entry.page != id

    @Composable
    override fun Page(entry: Entry) = if (entry.page == id) TalkPage(entry) else PastPage()

    @Composable
    override fun Settings() = Settled()

    override val strip get() = Nav.top.page !in pages && (Talk.aloud || Talk.recent)

    @Composable
    override fun Strip() = StripLine()

    /** What you look for can be asked instead. */
    override suspend fun find(words: String): List<Found> {
        if (words.length < 4 || Talk.way?.let { it.here && it.may && it.state.b("ready") } != true) return emptyList()
        return listOf(Found("Ask the Assistant", "“$words”", icon = R.drawable.ic_enso, sure = 0f) {
            Nav.go(id)
            Talk.ask(words)
        })
    }
}
