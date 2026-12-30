plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

val version = Tubcal.version(project)

android {
    namespace = "tubcal"
    compileSdk { version = release(Tubcal.COMPILE) { minorApiLevel = Tubcal.COMPILE_MINOR } }
    ndkVersion = Tubcal.NDK
    defaultConfig {
        applicationId = Tubcal.ID
        minSdk = Tubcal.MIN
        targetSdk = 36
        versionCode = Tubcal.code(version)
        versionName = version
        ndk { abiFilters += Tubcal.abis(project) }
    }
    // Every room and every part rooms share. Each is an APK of its own.
    dynamicFeatures += rootProject.subprojects.filter { it.name != "app" && it.buildFile.exists() }.map { it.path }

    // The one lasting key, by which a phone knows an update is Tubcal's. It's never
    // in the repository: tools/key.sh makes it, and GitHub has it as a secret.
    signingConfigs {
        val store = providers.environmentVariable("TUBCAL_KEYSTORE").orNull
        if (store != null) create("release") {
            storeFile = file(store)
            storePassword = providers.environmentVariable("TUBCAL_KEYSTORE_PASSWORD").get()
            keyAlias = "tubcal"
            keyPassword = storePassword
        }
    }
    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            // NewPipe loads classes by name, so without Videos' rules for the shrinker
            // (rooms/videos/keep.pro) the app would build and not play a video
            isMinifyEnabled = file("../rooms/videos/keep.pro").exists()
            isShrinkResources = false // a base with dynamic features can't
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "keep.pro")
            signingConfig = signingConfigs.findByName("release")
        }
        // For using Tubcal, not for working on it: as quick as a release, in the debug build's place with all it
        // keeps. Android never compiles a debuggable app, and everything in one takes several times as long.
        create("daily") {
            initWith(getByName("release"))
            applicationIdSuffix = ".debug"
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
        isCoreLibraryDesugaringEnabled = true
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    packaging { resources.excludes += listOf("META-INF/{AL2.0,LGPL2.1}", "META-INF/*.version", "DebugProbesKt.bin") }
    // what would only break on another phone: calls an older Android hasn't got, and permissions
    lint {
        checkOnly += setOf("NewApi", "MissingPermission", "ForegroundServiceType", "ForegroundServicePermission", "UnspecifiedImmutableFlag", "UnsafeImplicitIntentLaunch")
        checkDependencies = true
        textReport = true
    }
    // everything is one language; the libraries bring eighty
    androidResources { localeFilters += "en" }
}

val icons = tasks.register<IconsTask>("icons") {
    icons.from(
        fileTree("../../desktop/core/ui/icons"),
        fileTree("../../desktop/modules") { include("*/ui/icons/*.svg") },
        fileTree("../icons"),
    )
}
val licences = tasks.register<LicencesTask>("licences") {
    notices = layout.projectDirectory.file("../../THIRD_PARTY_NOTICES.md")
    licence = layout.projectDirectory.file("../../LICENSE")
    fonts = layout.projectDirectory.file("fonts-OFL.txt")
}
androidComponents.onVariants {
    it.sources.res?.addGeneratedSourceDirectory(icons, IconsTask::out)
    it.sources.assets?.addGeneratedSourceDirectory(licences, LicencesTask::out)
}

dependencies {
    // what the core uses, and through it every room
    api(platform(libs.compose.bom))
    api(libs.core)
    api(libs.activity)
    api(libs.lifecycle)
    api(libs.lifecycle.process)
    api(libs.lifecycle.service)
    api(libs.work)
    api(libs.compose.ui)
    api(libs.compose.foundation)
    api(libs.compose.animation)
    api(libs.compose.material3)
    api(libs.serialization)
    api(libs.coroutines)
    api(libs.okhttp)
    api(libs.coil)
    implementation(libs.coil.okhttp)
    implementation(libs.coil.gif)
    implementation(libs.splash)
    // the player and the camera both use these, and two modules can't bring the same library
    implementation(libs.guava)
    implementation(libs.jsr305)
    // the app has to have what a module's libraries ask for: with an older one both are packed, and R8 stops
    constraints {
        implementation(libs.futures)
        implementation(libs.tracing)
    }
    coreLibraryDesugaring(libs.desugar)
    testImplementation(libs.junit)
}
