import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.FileSystemOperations
import org.gradle.api.provider.ListProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputDirectory
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.api.tasks.UntrackedTask
import org.gradle.process.ExecOperations

/** Builds native/, every module's Rust half in one go. Cargo knows best what's out of date. */
@UntrackedTask(because = "cargo keeps track itself")
abstract class RustTask : DefaultTask() {
    @get:Internal
    abstract val source: DirectoryProperty

    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val sdk: Property<String>

    @get:Input
    abstract val release: Property<Boolean>

    @get:OutputDirectory
    abstract val out: DirectoryProperty

    @get:Inject
    abstract val exec: ExecOperations

    @TaskAction
    fun build() {
        exec.exec {
            workingDir = source.get().asFile
            environment("ANDROID_NDK_HOME", "${sdk.get()}/ndk/${Tubcal.NDK}")
            commandLine(listOf("./build.sh", out.get().asFile.path, if (release.get()) "phone" else "phone-debug") + abis.get())
        }
    }
}

/** One module's library, out of what native/ made. */
abstract class RustLibTask : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val from: DirectoryProperty

    @get:Input
    abstract val crate: Property<String>

    @get:OutputDirectory
    abstract val out: DirectoryProperty

    @get:Inject
    abstract val files: FileSystemOperations

    @TaskAction
    fun copy() {
        files.sync {
            from(this@RustLibTask.from) { include("*/libphone_${crate.get()}.so") }
            into(out)
        }
    }
}
