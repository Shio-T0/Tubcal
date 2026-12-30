import java.util.Properties

val sdkDir = providers.environmentVariable("ANDROID_HOME").orElse(
    providers.fileContents(layout.projectDirectory.file("local.properties")).asText.map { Properties().apply { load(it.reader()) }.getProperty("sdk.dir") },
)

// The Rust under the rooms: native/build.sh makes a library for each.
tasks.register<RustTask>("rust") {
    source = layout.projectDirectory.dir("native")
    abis = Tubcal.abis(project)
    sdk = sdkDir
    release = providers.gradleProperty("tubcal.release").map { it.toBoolean() }.orElse(false)
    // each kind apart: the script copies what is newer, and a slow library could stay in a quick build
    out = release.flatMap { layout.buildDirectory.dir(if (it) "rust" else "rust-debug") }
}

// The modules are signed with the app's key, and Gradle only looks at the key's path:
// another key in the same place left them signed with the one before.
val key = providers.environmentVariable("TUBCAL_KEYSTORE")
subprojects {
    tasks.matching { it.name == "packageRelease" }.configureEach {
        inputs.files(key.map { listOf(File(it)) }.orElse(emptyList())).withPropertyName("tubcalKey").withPathSensitivity(PathSensitivity.NONE)
    }
}
