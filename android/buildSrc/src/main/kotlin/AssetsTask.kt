import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction

/** What a module's build file can say of it. */
interface TubcalModule {
    /** Files of the desktop's that it reads as they are (its assets), by their place in the repository. */
    val assets: ListProperty<String>
}

@CacheableTask
abstract class AssetsTask : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val files: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val out: DirectoryProperty

    @TaskAction
    fun put() {
        val dir = out.get().asFile
        dir.deleteRecursively()
        dir.mkdirs()
        files.files.forEach { it.copyTo(dir.resolve(it.name)) }
    }
}
