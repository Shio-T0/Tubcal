plugins { id("tubcal.module") }

dependencies {
    // the camera that reads the computer's code
    implementation(libs.camera.core)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.compose)
    implementation(libs.zxing)
}
