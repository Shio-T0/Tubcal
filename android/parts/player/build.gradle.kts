plugins { id("tubcal.module") }

dependencies {
    api(libs.media3.exo)
    api(libs.media3.hls)
    api(libs.media3.dash)
    api(libs.media3.session)
    api(libs.media3.okhttp)
    api(libs.media3.ui)
}
