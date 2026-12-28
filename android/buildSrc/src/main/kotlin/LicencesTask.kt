import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction

/** The licence and the notices of everyone whose work is in here, as the app shows them. */
abstract class LicencesTask : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val notices: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val licence: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val fonts: RegularFileProperty

    @get:OutputDirectory
    abstract val out: DirectoryProperty

    @TaskAction
    fun make() {
        val dir = out.get().asFile
        dir.mkdirs()
        // "[name](address)" as "name (address)", and no other marks; a paragraph is one line
        val plain = notices.get().asFile.readText().replace("\r", "")
            .replace(Regex("\\[([^]]+)]\\(([^)\\s]+)\\)")) { m -> val (name, to) = m.destructured; if (to.startsWith("http") && to != name) "$name ($to)" else name }.replace(Regex("\\*\\*|`|(?m)^<|(?<=\\s)<(?=http)|(?<=\\S)>(?=[\\s.,)]|$)"), "")
        val fonts = fonts.get().asFile.readText().replace(Regex("(?m)^-{5,}$"), "")
        dir.resolve("licences.txt").writeText(plain + "\n\n## The fonts\n\n" + fonts + "\n\n## The GNU General Public License\n\n" + licence.get().asFile.readText().replace("\r", ""))
    }
}
