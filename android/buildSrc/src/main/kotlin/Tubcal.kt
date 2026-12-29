import java.io.File
import org.gradle.api.Project

/** What every part of the Android app is built with. */
object Tubcal {
    const val ID = "io.github.shio_t0.tubcal"
    const val MIN = 29
    const val COMPILE = 37
    const val COMPILE_MINOR = 2
    const val NDK = "29.0.14206865"

    /** One version for every Tubcal: the desktop's, in desktop/Cargo.toml. */
    fun version(p: Project): String {
        // to try an update: -Ptubcal.version=99.0.0
        (p.findProperty("tubcal.version") as String?)?.let { return it }
        val toml = p.providers.fileContents(p.rootProject.layout.projectDirectory.file("../desktop/Cargo.toml")).asText.get()
        return Regex("(?m)^version = \"(.*)\"$").find(toml)!!.groupValues[1]
    }

    /** 1.20.0 is 1020000: later versions always count higher. */
    fun code(version: String): Int {
        val (a, b, c) = version.split('.').map(String::toInt)
        return a * 1_000_000 + b * 1_000 + c
    }

    /** The processors to build for: a phone's, and the emulator's in a debug build. */
    fun abis(p: Project): List<String> =
        (p.findProperty("tubcal.abis") as String?)?.split(',') ?: listOf("arm64-v8a", "x86_64")
}

/** The Rust half of a module: a crate in native/, by the module's name. */
fun Project.hasRust(name: String): Boolean = File(rootDir, "native/$name/Cargo.toml").exists()
