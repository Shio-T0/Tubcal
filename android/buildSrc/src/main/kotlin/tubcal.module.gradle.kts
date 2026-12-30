// A module of Tubcal's: a split APK with a room in it, or something rooms share.
plugins {
    id("com.android.dynamic-feature")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

android {
    namespace = "tubcal.${project.name}"
    compileSdk { version = release(Tubcal.COMPILE) { minorApiLevel = Tubcal.COMPILE_MINOR } }
    ndkVersion = Tubcal.NDK
    defaultConfig {
        minSdk = Tubcal.MIN
        ndk { abiFilters += Tubcal.abis(project) }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
        isCoreLibraryDesugaringEnabled = true
    }
    buildTypes {
        release { proguardFiles("keep.pro") }
        create("daily") { initWith(getByName("release")) }
    }
    buildFeatures { compose = true }
}

val libs = the<VersionCatalogsExtension>().named("libs")
dependencies {
    implementation(project(":app"))
    coreLibraryDesugaring(libs.findLibrary("desugar").get())
    testImplementation(libs.findLibrary("junit").get())
}

val tubcal = extensions.create<TubcalModule>("tubcal")
val assets = tasks.register<AssetsTask>("desktopAssets") { files.from(tubcal.assets.map { l -> l.map { rootProject.file("../$it") } }) }
androidComponents.onVariants { it.sources.assets?.addGeneratedSourceDirectory(assets, AssetsTask::out) }

if (hasRust(project.name)) {
    val rust = rootProject.tasks.named<RustTask>("rust")
    val mine = tasks.register<RustLibTask>("rustLib") {
        from.set(rust.flatMap { it.out })
        crate.set(project.name)
    }
    androidComponents.onVariants { it.sources.jniLibs?.addGeneratedSourceDirectory(mine, RustLibTask::out) }
}
