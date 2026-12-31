pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        mavenCentral()
        // NewPipe's extractor (Videos) is published here and nowhere else
        maven("https://jitpack.io") {
            content { includeGroupByRegex("(?i)com\\.github\\.teamnewpipe.*") }
        }
    }
}

rootProject.name = "Tubcal"

// The app itself: the window, Today, Saved, Settings and the list of modules.
include(":app")

// What rooms share, and each room: a split APK of its own, on the phone only when
// it's wanted. The names are the splits' names (Catalogue.kt).
listOf("player", "anilist").forEach {
    include(":$it")
    project(":$it").projectDir = file("parts/$it")
}
listOf("videos", "anime", "films", "p2p", "read", "podcasts", "news", "mail", "calendar", "chat", "games", "assistant", "computer").forEach {
    include(":$it")
    project(":$it").projectDir = file("rooms/$it")
}
